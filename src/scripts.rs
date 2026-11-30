//! The setup scripts the handheld serves to paired computers.
//!
//! Each computer runs one command copied from the pairing page. It fetches a
//! script made here for that computer, which installs the forwarding hook
//! (`hook.sh` or `hook.ps1`) with the handheld's address and the computer's
//! token, and registers it with the chosen agents. Only checked values are
//! put into the scripts: hosts, the port and the hex token; the computer's
//! name goes into a comment after removing anything but plain characters.

use crate::config::{AgentKind, Computer, Platform};
use crate::hooks::subscribed;

const INSTALL_SH: &str = include_str!("web/install.sh");
const UNINSTALL_SH: &str = include_str!("web/uninstall.sh");
const INSTALL_PS1: &str = include_str!("web/install.ps1");
const UNINSTALL_PS1: &str = include_str!("web/uninstall.ps1");
const HOOK_SH: &str = include_str!("web/hook.sh");
const HOOK_PS1: &str = include_str!("web/hook.ps1");
const MERGE_JS: &str = include_str!("web/merge.js");
const MERGE_PS1: &str = include_str!("web/merge.ps1");
const MAGPIE_SH: &str = include_str!("web/magpie.sh");
const MAGPIE_JS: &str = include_str!("web/magpie.js");

/// Where computers reach the handheld: its address first, then its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Address {
    pub hosts: Vec<String>,
    pub port: u16,
}

impl Address {
    /// The host to show in commands: the IP address when known.
    pub fn primary(&self) -> &str {
        self.hosts.first().map(String::as_str).unwrap_or("gizlet.local")
    }

    pub fn for_browser(&self, authority: Option<&str>) -> Address {
        let Some(authority) = authority else { return self.clone() };
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().ok()),
            None => (authority, Some(80)),
        };
        let Some(port) = port.filter(|port| *port > 0 && valid_host(host)) else { return self.clone() };
        let mut hosts = vec![host.to_owned()];
        if port == self.port {
            hosts.extend(self.hosts.iter().filter(|candidate| !candidate.eq_ignore_ascii_case(host)).cloned());
        }
        Address { hosts, port }
    }
}

/// A host name or address that is safe inside any script.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && !host.starts_with('-')
}

fn valid_token(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The computer's name with only letters, digits, spaces and a few marks.
fn comment_safe(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '\''))
        .filter(|c| *c != '\'')
        .take(40)
        .collect()
}

fn events(agent: AgentKind) -> Vec<&'static str> {
    subscribed(agent).iter().copied().filter(|e| *e != "SessionEnd").collect()
}

fn fill(template: &str, pairs: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (key, value) in pairs {
        out = out.replace(&format!("{{{{{key}}}}}"), value);
    }
    debug_assert!(!out.contains("{{"), "unfilled placeholder");
    out
}

/// The setup script for `computer`, or `None` if a value is not safe.
pub fn install(computer: &Computer, address: &Address) -> Option<String> {
    let hosts: Vec<&String> = address.hosts.iter().filter(|h| valid_host(h)).collect();
    if hosts.is_empty() || !valid_token(&computer.token) {
        return None;
    }
    let has = |kind| computer.agents.contains(&kind);
    let agents = computer.agents.iter().map(|a| a.label()).collect::<Vec<_>>().join(" and ");
    let mut pairs = vec![
        ("NAME", comment_safe(&computer.name)),
        ("HOST", hosts[0].clone()),
        ("PORT", address.port.to_string()),
        ("TOKEN", computer.token.clone()),
        ("AGENTS", if agents.is_empty() { "no agents".into() } else { agents }),
        ("CODEX", (has(AgentKind::Codex) as u8).to_string()),
        ("CLAUDE", (has(AgentKind::Claude) as u8).to_string()),
    ];
    Some(match computer.platform {
        Platform::Macos => {
            pairs.extend([
                ("HOSTS", hosts.iter().map(|h| h.as_str()).collect::<Vec<_>>().join(" ")),
                ("HOOK_SH", HOOK_SH.trim_end().to_string()),
                ("MERGE_JS", MERGE_JS.trim_end().to_string()),
                ("MAGPIE", (computer.magpie as u8).to_string()),
                ("MAGPIE_SH", MAGPIE_SH.trim_end().to_string()),
                ("MAGPIE_JS", MAGPIE_JS.trim_end().to_string()),
                ("CODEX_EVENTS", events(AgentKind::Codex).join(" ")),
                ("CLAUDE_EVENTS", events(AgentKind::Claude).join(" ")),
            ]);
            fill(INSTALL_SH, &pairs)
        }
        Platform::Windows => {
            let quoted = |list: Vec<&str>| list.iter().map(|e| format!("'{e}'")).collect::<Vec<_>>().join(", ");
            pairs.extend([
                ("HOSTS_JSON", hosts.iter().map(|h| format!("\"{h}\"")).collect::<Vec<_>>().join(", ")),
                ("HOOK_PS1", HOOK_PS1.trim_end().to_string()),
                ("MERGE_PS1", MERGE_PS1.trim_end().to_string()),
                ("CODEX_EVENTS_PS", quoted(events(AgentKind::Codex))),
                ("CLAUDE_EVENTS_PS", quoted(events(AgentKind::Claude))),
            ]);
            // PowerShell reads a script without a BOM as the system code page.
            fill(INSTALL_PS1, &pairs).replace('\n', "\r\n")
        }
    })
}

pub fn uninstall(platform: Platform) -> String {
    match platform {
        Platform::Macos => fill(UNINSTALL_SH, &[("MERGE_JS", MERGE_JS.trim_end().to_string())]),
        Platform::Windows => {
            fill(UNINSTALL_PS1, &[("MERGE_PS1", MERGE_PS1.trim_end().to_string())]).replace('\n', "\r\n")
        }
    }
}

/// The one line the user copies to the computer.
pub fn command(computer: &Computer, address: &Address) -> String {
    let base = format!("http://{}:{}", address.primary(), address.port);
    match computer.platform {
        Platform::Macos => format!(
            "setup=$(mktemp) && curl -fsS {base}/i/{}.sh -o \"$setup\" && sh \"$setup\"; result=$?; rm -f \"$setup\"; (exit \"$result\")",
            computer.token
        ),
        Platform::Windows => format!(
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm {base}/i/{}.ps1 | iex\"",
            computer.token
        ),
    }
}

pub fn uninstall_command(platform: Platform, address: &Address) -> String {
    let base = format!("http://{}:{}", address.primary(), address.port);
    match platform {
        Platform::Macos => format!("curl -fsSL {base}/uninstall.sh | sh"),
        Platform::Windows => {
            format!("powershell -NoProfile -ExecutionPolicy Bypass -Command \"irm {base}/uninstall.ps1 | iex\"")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer(platform: Platform) -> Computer {
        Computer {
            id: "c1".into(),
            name: "Ann's \"Mac\"; rm -rf ~ $(x)".into(),
            platform,
            token: "0123456789abcdef0123456789abcdef".into(),
            agents: vec![AgentKind::Codex, AgentKind::Claude],
            magpie: false,
            created: 0,
            last_seen: None,
        }
    }

    fn address() -> Address {
        Address { hosts: vec!["192.168.1.42".into(), "gizlet-a1b2.local".into(), "bad host;".into()], port: 8787 }
    }

    #[test]
    fn fills_every_placeholder_and_only_safe_values() {
        for platform in [Platform::Macos, Platform::Windows] {
            let script = install(&computer(platform), &address()).unwrap();
            assert!(!script.contains("{{"), "{platform:?}");
            assert!(script.contains("0123456789abcdef0123456789abcdef"));
            assert!(script.contains("gizlet-a1b2.local"));
            assert!(!script.contains("bad host"));
            assert!(!script.contains("$(x)") && !script.contains("rm -rf ~"), "{platform:?}");
            assert!(script.contains("Anns Mac rm -rf  x") || script.contains("Anns Mac"));
            assert!(script.contains("PermissionRequest"));
            assert!(!uninstall(platform).contains("{{"));
        }
        let windows = install(&computer(Platform::Windows), &address()).unwrap();
        assert!(windows.contains("\r\n"));
        assert!(windows.contains("'PostModelRequest'") && windows.contains("'StopFailure'"));
    }

    #[test]
    fn refuses_bad_tokens_and_hosts() {
        let mut bad = computer(Platform::Macos);
        bad.token = "../../etc".into();
        assert!(install(&bad, &address()).is_none());
        assert!(install(&computer(Platform::Macos), &Address { hosts: vec!["$(id)".into()], port: 1 }).is_none());
    }

    #[test]
    fn commands() {
        let mac = command(&computer(Platform::Macos), &address());
        assert!(mac.contains("http://192.168.1.42:8787/i/0123456789abcdef0123456789abcdef.sh"));
        assert!(mac.contains("&& sh \"$setup\""));
        assert!(command(&computer(Platform::Windows), &address()).contains("/i/0123456789abcdef0123456789abcdef.ps1"));
    }

    #[test]
    fn browser_address_is_first_in_setup() {
        let browser = address().for_browser(Some("r36s.tailnet.test:8787"));
        assert_eq!(browser.primary(), "r36s.tailnet.test");
        assert!(browser.hosts.iter().any(|host| host == "gizlet-a1b2.local"));
        let browser = address().for_browser(Some("r36s.tailnet.test:9876"));
        assert_eq!(browser, Address { hosts: vec!["r36s.tailnet.test".into()], port: 9876 });
        assert_eq!(address().for_browser(Some("$(id):8787")), address());
    }

    /// The macOS script parses as sh and, on a Mac, really edits both
    /// agents' settings files in a scratch home, keeping other content.
    #[test]
    fn macos_script_runs() {
        let dir = std::env::temp_dir().join(format!("bud-office-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        let script = install(&computer(Platform::Macos), &address()).unwrap();
        std::fs::write(dir.join("install.sh"), &script).unwrap();
        let check = std::process::Command::new("sh").arg("-n").arg(dir.join("install.sh")).status().unwrap();
        assert!(check.success());
        let hook = std::process::Command::new("sh").arg("-n").arg("src/web/hook.sh").status().unwrap();
        assert!(hook.success());
        if !std::path::Path::new("/usr/bin/osascript").exists() {
            return;
        }
        std::fs::write(
            dir.join(".claude/settings.json"),
            r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]}}"#,
        )
        .unwrap();
        let run = |script: &str| {
            std::process::Command::new("sh")
                .arg(dir.join(script))
                .env("HOME", &dir)
                .env_remove("CODEX_HOME")
                .env_remove("CLAUDE_CONFIG_DIR")
                .output()
                .unwrap()
        };
        let out = run("install.sh");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // Running it twice must not add the hooks twice.
        assert!(run("install.sh").status.success());
        let codex: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".codex/hooks.json")).unwrap()).unwrap();
        assert_eq!(codex["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert_eq!(codex["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"], 3);
        assert_eq!(codex["hooks"]["PreToolUse"][0]["hooks"][0]["async"], true);
        let command = codex["hooks"]["Stop"][0]["hooks"][0]["command"].as_str().unwrap();
        assert!(command.starts_with("/bin/sh \"") && command.ends_with(".bud-office/hook.sh\" codex"), "{command}");
        let claude: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(claude["model"], "opus");
        assert_eq!(claude["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(claude["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
        assert!(claude["hooks"]["Notification"].is_array());
        assert!(dir.join(".claude/settings.json.bud-office-backup").exists());
        let config = std::fs::read_to_string(dir.join(".bud-office/config")).unwrap();
        assert!(config.contains("BUD_HOSTS='192.168.1.42 gizlet-a1b2.local'"));

        std::fs::write(dir.join("uninstall.sh"), uninstall(Platform::Macos)).unwrap();
        let out = run("uninstall.sh");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let claude: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(
            claude,
            serde_json::json!({"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]}})
        );
        let codex: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(".codex/hooks.json")).unwrap()).unwrap();
        assert_eq!(codex, serde_json::json!({}));
        assert!(!dir.join(".bud-office").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Magpie setup remembers a custom CODEX_HOME for the launch agent,
    /// which does not inherit the installing shell's environment.
    #[test]
    fn macos_magpie_script_keeps_codex_home() {
        if !std::path::Path::new("/usr/bin/osascript").exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("bud-office-magpie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let codex_home = dir.join("Codex 'home'");
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(&codex_home).unwrap();
        let launchctl = dir.join("bin/launchctl");
        std::fs::write(&launchctl, "#!/bin/sh\necho \"$@\" >>\"$HOME/launchctl.log\"\n").unwrap();
        std::process::Command::new("chmod").arg("+x").arg(&launchctl).status().unwrap();
        let mut mac = computer(Platform::Macos);
        mac.magpie = true;
        mac.agents.clear();
        std::fs::write(dir.join("install.sh"), install(&mac, &address()).unwrap()).unwrap();
        let out = std::process::Command::new("sh")
            .arg(dir.join("install.sh"))
            .env("HOME", &dir)
            .env("CODEX_HOME", &codex_home)
            .env("PATH", format!("{}:/usr/bin:/bin", dir.join("bin").display()))
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let read = std::process::Command::new("sh")
            .arg("-c")
            .arg(". \"$HOME/.bud-office/config\" && printf %s \"$BUD_CODEX_HOME\"")
            .env("HOME", &dir)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(read.stdout).unwrap(), codex_home.to_str().unwrap());
        assert!(dir.join("Library/LaunchAgents/io.gizlet.bud-office.magpie.plist").exists());
        let calls = std::fs::read_to_string(dir.join("launchctl.log")).unwrap();
        assert!(calls.contains("bootstrap"), "{calls}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
