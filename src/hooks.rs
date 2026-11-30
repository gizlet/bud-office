//! Codex and Claude Code hook events, read into what the office shows.
//!
//! Both agents send one JSON object per event with `hook_event_name`,
//! `session_id` and `cwd`; tool events add `tool_name` and `tool_input`.
//! Codex: <https://learn.chatgpt.com/docs/hooks>. Claude Code:
//! <https://code.claude.com/docs/en/hooks>.

use crate::config::AgentKind;
use serde_json::Value;

/// The longest text kept from a prompt, command or reply.
const MAX_TEXT: usize = 600;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A session started (or resumed): its character comes in.
    Arrive,
    /// The user sent a prompt: work begins.
    Prompt(String),
    /// What the agent is doing, without a tool call to show.
    Observe(String),
    /// A relay still lists the session as working; it is not stale.
    Active,
    /// A tool is about to run or has run; `id` names the call when the
    /// agent does.
    Tool {
        name: String,
        summary: String,
        after: bool,
        id: Option<String>,
    },
    /// The agent asks the user to approve something: the tool and the
    /// summary of its input (or the call's id) when known, and what to show.
    NeedsYou {
        tool: Option<String>,
        call: String,
        id: Option<String>,
        text: String,
    },
    /// The turn finished; the reply, when known.
    Done(Option<String>),
    /// The turn failed.
    Failed(String),
    /// The user interrupted the turn.
    Interrupted,
    SubagentStart,
    SubagentStop,
    /// The session ended: its character leaves.
    Leave,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub computer: String,
    pub agent: AgentKind,
    pub session: String,
    pub cwd: Option<String>,
    /// The turn the event belongs to (Codex `turn_id`, Claude `prompt_id`).
    pub turn: Option<String>,
    pub action: Action,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(clip)
}

/// At most `MAX_TEXT` characters, ending with an ellipsis when cut.
pub fn clip(text: &str) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(MAX_TEXT).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// The first meaningful line of a tool's input: the command, file, pattern
/// or URL it works on.
pub fn tool_summary(name: &str, input: Option<&Value>) -> String {
    let Some(input) = input else { return String::new() };
    if let Some(command) = input.get("command") {
        let command = match command {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
            _ => String::new(),
        };
        if name == "apply_patch" {
            if let Some(file) = command.lines().find_map(|line| {
                ["*** Update File: ", "*** Add File: ", "*** Delete File: "].iter().find_map(|p| line.strip_prefix(p))
            }) {
                return clip(file.trim());
            }
        }
        return first_line(&command);
    }
    for key in ["file_path", "path", "pattern", "url", "query", "description", "prompt", "cmd"] {
        if let Some(value) = input.get(key).and_then(Value::as_str) {
            let line = first_line(value);
            if !line.is_empty() {
                return line;
            }
        }
    }
    match input {
        Value::String(s) => first_line(s),
        _ => String::new(),
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    clip(line)
}

/// Reads one hook payload from `agent` on `computer`. `None` for events the
/// office ignores or payloads without a session.
pub fn interpret(agent: AgentKind, computer: &str, payload: &Value) -> Option<Event> {
    let name = payload.get("hook_event_name").and_then(Value::as_str)?;
    let session = text(payload, "session_id")?;
    let tool = || text(payload, "tool_name").unwrap_or_default();
    let action = match name {
        "SessionStart" => Action::Arrive,
        "UserPromptSubmit" => Action::Prompt(text(payload, "prompt").unwrap_or_default()),
        "PreToolUse" | "PostToolUse" | "PostToolUseFailure" => {
            let name = tool();
            let summary = tool_summary(&name, payload.get("tool_input"));
            Action::Tool { name, summary, after: !name_is(payload, "PreToolUse"), id: text(payload, "tool_use_id") }
        }
        "PermissionRequest" => {
            let name = tool();
            let input = payload.get("tool_input");
            let why = input.and_then(|i| i.get("description")).and_then(Value::as_str).map(first_line);
            let what = tool_summary(&name, input);
            let id = text(payload, "tool_use_id");
            let text = match why.filter(|w| !w.is_empty()) {
                Some(why) if !what.is_empty() => format!("{why}\n{what}"),
                Some(why) => why,
                None if !what.is_empty() => format!("{name}: {what}"),
                None => name.clone(),
            };
            Action::NeedsYou { tool: (!name.is_empty()).then_some(name), call: what, id, text }
        }
        "Notification" => match payload.get("notification_type").and_then(Value::as_str) {
            Some("permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input") => {
                Action::NeedsYou {
                    tool: None,
                    call: String::new(),
                    id: None,
                    text: text(payload, "message").unwrap_or_default(),
                }
            }
            _ => return None,
        },
        "Stop" => Action::Done(text(payload, "last_assistant_message")),
        "StopFailure" => Action::Failed(
            text(payload, "error_details")
                .or_else(|| text(payload, "last_assistant_message"))
                .or_else(|| text(payload, "error"))
                .unwrap_or_default(),
        ),
        "PostModelRequest" => match payload.get("status").and_then(Value::as_str) {
            Some("failed") => Action::Failed(text(payload, "error").unwrap_or_default()),
            _ => return None,
        },
        "Interrupt" => Action::Interrupted,
        "SubagentStart" => Action::SubagentStart,
        "SubagentStop" => Action::SubagentStop,
        "SessionEnd" => Action::Leave,
        _ => return None,
    };
    Some(Event {
        computer: computer.to_string(),
        agent,
        session,
        cwd: text(payload, "cwd"),
        turn: text(payload, "turn_id").or_else(|| text(payload, "prompt_id")),
        action,
    })
}

fn name_is(payload: &Value, name: &str) -> bool {
    payload.get("hook_event_name").and_then(Value::as_str) == Some(name)
}

/// The events each agent's hooks subscribe to; kept in step with the
/// install scripts.
pub fn subscribed(agent: AgentKind) -> &'static [&'static str] {
    match agent {
        AgentKind::Codex => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostModelRequest",
            "SubagentStart",
            "SubagentStop",
            "Stop",
            "Interrupt",
            "SessionEnd",
        ],
        AgentKind::Claude => &[
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostToolUseFailure",
            "Notification",
            "SubagentStart",
            "SubagentStop",
            "Stop",
            "StopFailure",
            "SessionEnd",
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(agent: AgentKind, payload: Value) -> Option<Action> {
        interpret(agent, "c1", &payload).map(|e| e.action)
    }

    #[test]
    fn reads_codex_events() {
        let base = |name: &str| json!({"session_id":"s","cwd":"/w/os","hook_event_name":name,"turn_id":"t1"});
        let mut prompt = base("UserPromptSubmit");
        prompt["prompt"] = json!("修复 CI");
        assert_eq!(read(AgentKind::Codex, prompt), Some(Action::Prompt("修复 CI".into())));
        let mut tool = base("PreToolUse");
        tool["tool_name"] = json!("Bash");
        tool["tool_input"] = json!({"command":"cargo test --locked\necho done"});
        assert_eq!(
            read(AgentKind::Codex, tool),
            Some(Action::Tool { name: "Bash".into(), summary: "cargo test --locked".into(), after: false, id: None })
        );
        let mut patch = base("PostToolUse");
        patch["tool_name"] = json!("apply_patch");
        patch["tool_input"] = json!({"command":"*** Begin Patch\n*** Update File: src/main.rs\n@@"});
        assert_eq!(
            read(AgentKind::Codex, patch),
            Some(Action::Tool { name: "apply_patch".into(), summary: "src/main.rs".into(), after: true, id: None })
        );
        let mut ask = base("PermissionRequest");
        ask["tool_name"] = json!("Bash");
        ask["tool_input"] = json!({"command":"git push","description":"Push the branch"});
        assert_eq!(
            read(AgentKind::Codex, ask),
            Some(Action::NeedsYou {
                tool: Some("Bash".into()),
                call: "git push".into(),
                id: None,
                text: "Push the branch\ngit push".into()
            })
        );
        let mut stop = base("Stop");
        stop["last_assistant_message"] = json!("All tests pass.");
        assert_eq!(read(AgentKind::Codex, stop), Some(Action::Done(Some("All tests pass.".into()))));
        let mut failed = base("PostModelRequest");
        failed["status"] = json!("failed");
        failed["error"] = json!("stream disconnected");
        assert_eq!(read(AgentKind::Codex, failed.clone()), Some(Action::Failed("stream disconnected".into())));
        failed["status"] = json!("completed");
        assert_eq!(read(AgentKind::Codex, failed), None);
        let event = interpret(AgentKind::Codex, "c1", &base("SessionEnd")).unwrap();
        assert_eq!(
            (event.action, event.turn.as_deref(), event.cwd.as_deref()),
            (Action::Leave, Some("t1"), Some("/w/os"))
        );
    }

    #[test]
    fn reads_claude_events() {
        let base = |name: &str| json!({"session_id":"s","prompt_id":"p","cwd":"/w","hook_event_name":name});
        let mut note = base("Notification");
        note["notification_type"] = json!("permission_prompt");
        note["message"] = json!("Claude needs your permission to use Bash");
        assert_eq!(
            read(AgentKind::Claude, note.clone()),
            Some(Action::NeedsYou {
                tool: None,
                call: String::new(),
                id: None,
                text: "Claude needs your permission to use Bash".into()
            })
        );
        note["notification_type"] = json!("idle_prompt");
        assert_eq!(read(AgentKind::Claude, note), None);
        let mut fail = base("StopFailure");
        fail["error"] = json!("rate_limit");
        assert_eq!(read(AgentKind::Claude, fail), Some(Action::Failed("rate_limit".into())));
        let mut edit = base("PreToolUse");
        edit["tool_name"] = json!("Edit");
        edit["tool_input"] = json!({"file_path":"/w/src/lib.rs","old_string":"a"});
        assert_eq!(
            read(AgentKind::Claude, edit),
            Some(Action::Tool { name: "Edit".into(), summary: "/w/src/lib.rs".into(), after: false, id: None })
        );
        assert_eq!(interpret(AgentKind::Claude, "c1", &base("Stop")).unwrap().turn.as_deref(), Some("p"));
    }

    #[test]
    fn ignores_unknown_events_and_payloads_without_a_session() {
        assert_eq!(read(AgentKind::Codex, json!({"hook_event_name":"PreCompact","session_id":"s"})), None);
        assert_eq!(read(AgentKind::Codex, json!({"hook_event_name":"Stop"})), None);
        assert_eq!(read(AgentKind::Codex, json!([1, 2])), None);
    }

    #[test]
    fn clips_long_text() {
        let long = "字".repeat(MAX_TEXT + 10);
        let clipped = clip(&long);
        assert_eq!(clipped.chars().count(), MAX_TEXT + 1);
        assert!(clipped.ends_with('…'));
    }
}
