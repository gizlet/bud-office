//! What the office keeps across restarts: the paired computers and the
//! user's settings, as `config.json` in the app's save folder
//! (`GIZLET_SAVE_DIR`). Agent activity is never stored.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Macos,
    Windows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Codex,
    Claude,
}

impl AgentKind {
    pub fn label(self) -> &'static str {
        match self {
            AgentKind::Codex => "Codex",
            AgentKind::Claude => "Claude Code",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            AgentKind::Codex => "Codex",
            AgentKind::Claude => "Claude",
        }
    }

    pub fn from_path(name: &str) -> Option<AgentKind> {
        match name {
            "codex" => Some(AgentKind::Codex),
            "claude" => Some(AgentKind::Claude),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    /// The secret its hook script sends with every event.
    pub token: String,
    pub agents: Vec<AgentKind>,
    #[serde(default)]
    pub magpie: bool,
    /// Unix seconds.
    pub created: u64,
    /// When an event last arrived from it, Unix seconds.
    #[serde(default)]
    pub last_seen: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub scene: String,
    #[serde(deserialize_with = "deserialize_music")]
    pub music: String,
    /// 0 to 100.
    pub music_volume: u8,
    /// 0 to 100.
    pub sfx_volume: u8,
    /// Whether characters play recorded voice cues for approvals and completion.
    pub voice: bool,
    /// Minutes without events before a busy agent shows as unknown.
    pub stale_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            scene: "office".into(),
            music: crate::catalog::DEFAULT_MUSIC.into(),
            music_volume: 45,
            sfx_volume: 80,
            voice: true,
            stale_minutes: 10,
        }
    }
}

fn deserialize_music<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let id = String::deserialize(deserializer)?;
    Ok(crate::catalog::MUSIC[crate::catalog::track_index(&id)].id.into())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub computers: Vec<Computer>,
    pub settings: Settings,
}

pub const MAX_COMPUTERS: usize = 16;

impl Config {
    pub fn computer_by_token(&self, token: &str) -> Option<&Computer> {
        self.computers.iter().find(|c| crate::secret::same(&c.token, token))
    }
}

/// Where the config lives; `None` keeps everything in memory (captures).
pub struct Store {
    path: Option<PathBuf>,
}

impl Store {
    pub fn from_env(persist: bool) -> Store {
        if !persist {
            return Store { path: None };
        }
        let dir = std::env::var_os("GIZLET_SAVE_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("save"));
        Store { path: Some(dir.join("config.json")) }
    }

    #[cfg(test)]
    pub fn at(path: &Path) -> Store {
        Store { path: Some(path.to_path_buf()) }
    }

    /// The saved config, or the defaults when there is none or it is unreadable.
    pub fn load(&self) -> Config {
        let Some(path) = &self.path else { return Config::default() };
        let mut text = String::new();
        let read = std::fs::File::open(path).and_then(|mut f| f.read_to_string(&mut text));
        if read.is_err() {
            return Config::default();
        }
        match serde_json::from_str(&text) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("bud-office: {} is unreadable ({error}); starting fresh", path.display());
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                Config::default()
            }
        }
    }

    /// Writes the config through a temporary file, so a power cut leaves the
    /// old or the new one.
    pub fn save(&self, config: &Config) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        write_atomic(path, serde_json::to_string_pretty(config)?.as_bytes())
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_old_music_settings_and_preserves_valid_choices() {
        for (saved, expected) in [
            ("box-canon", crate::catalog::DEFAULT_MUSIC),
            ("box-minuet", crate::catalog::DEFAULT_MUSIC),
            ("box-joy", crate::catalog::DEFAULT_MUSIC),
            ("off", "off"),
            ("martini-sunset", "martini-sunset"),
            ("shuffle", "shuffle"),
        ] {
            let config: Config = serde_json::from_value(serde_json::json!({ "settings": { "music": saved } })).unwrap();
            assert_eq!(config.settings.music, expected);
        }
    }

    #[test]
    fn round_trips_and_survives_a_damaged_file() {
        let dir = std::env::temp_dir().join(format!("bud-office-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(&dir.join("config.json"));
        assert_eq!(store.load(), Config::default());
        let mut config = Config::default();
        config.settings.scene = "cafe".into();
        config.computers.push(Computer {
            id: "c1".into(),
            name: "MacBook".into(),
            platform: Platform::Macos,
            token: "t".repeat(32),
            agents: vec![AgentKind::Codex, AgentKind::Claude],
            magpie: false,
            created: 1,
            last_seen: None,
        });
        store.save(&config).unwrap();
        assert_eq!(store.load(), config);
        std::fs::write(dir.join("config.json"), "{not json").unwrap();
        assert_eq!(store.load(), Config::default());
        assert!(dir.join("config.json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fills_in_settings_added_later() {
        let config: Config = serde_json::from_str(r#"{"settings":{"scene":"space"}}"#).unwrap();
        assert_eq!(config.settings.scene, "space");
        assert_eq!(config.settings.music_volume, Settings::default().music_volume);
    }
}
