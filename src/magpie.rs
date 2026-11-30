//! A local Magpie gateway as a source of agents, for the desktop build.
//!
//! With `BUD_OFFICE_MAGPIE=http://127.0.0.1:3425`, a thread polls Magpie's
//! `/v1/magpie/concurrency` (every 2 s while someone works, every 5 s when
//! the office is quiet): each session with requests in flight is a character
//! at work. For Codex sessions, the session's rollout file in
//! `~/.codex/sessions` adds the project, the prompt, the tools and the reply;
//! it is read again only when it has grown.

use crate::config::AgentKind;
use crate::hooks::{clip, tool_summary, Action, Event};
use crate::server::SharedRef;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The computer id of Magpie's agents; the office names it "Magpie".
pub const COMPUTER: &str = "magpie";

/// How long a session without a rollout file stays at work after its last
/// request.
const QUIET: Duration = Duration::from_secs(8);
/// Polling intervals while someone works and while the office is quiet.
const BUSY_EVERY: Duration = Duration::from_secs(2);
const IDLE_EVERY: Duration = Duration::from_secs(5);
/// Sessions idle this long are forgotten.
const FORGET: Duration = Duration::from_secs(30 * 60);
/// How much of the end of a rollout file is read for the latest events.
const TAIL: u64 = 512 * 1024;

#[derive(Default)]
struct Session {
    kind: Option<AgentKind>,
    rollout: Option<PathBuf>,
    looked: bool,
    /// The rollout file's size when `latest` was read.
    size: u64,
    latest: Latest,
    working: bool,
    last_active: Option<Instant>,
    turn: String,
    turns: u32,
    tool: String,
    done_turn: String,
    relay_turn: Option<String>,
    relay_task: Option<String>,
    relay_model: Option<String>,
    /// The relay's turn ID behind the office turn, once the relay names it.
    relay_of_turn: Option<String>,
}

/// Starts polling when `BUD_OFFICE_MAGPIE` is set.
pub fn start(shared: SharedRef) {
    let Ok(url) = std::env::var("BUD_OFFICE_MAGPIE") else { return };
    let Some(host) = url.strip_prefix("http://").map(|h| h.trim_end_matches('/').to_string()) else {
        eprintln!("bud-office: BUD_OFFICE_MAGPIE must be an http:// address");
        return;
    };
    eprintln!("bud-office: watching Magpie at http://{host}");
    let _ = std::thread::Builder::new().name("magpie".into()).spawn(move || {
        let mut sessions: HashMap<String, Session> = HashMap::new();
        loop {
            let events = match get(&host, "/v1/magpie/concurrency") {
                Some(body) => poll(&body, &mut sessions),
                None => Vec::new(),
            };
            if !events.is_empty() {
                let mut guard = shared.lock().unwrap();
                for event in events {
                    if guard.inbox.len() < 512 {
                        guard.inbox.push(event);
                    }
                }
            }
            let busy = sessions.values().any(|s| s.working);
            std::thread::sleep(if busy { BUSY_EVERY } else { IDLE_EVERY });
        }
    });
}

fn kind_of(agent: &str) -> AgentKind {
    match agent {
        "claude" | "claude-code" => AgentKind::Claude,
        _ => AgentKind::Codex,
    }
}

fn poll(body: &str, sessions: &mut HashMap<String, Session>) -> Vec<Event> {
    snapshot(body.as_bytes())
        .map(|(active, recent)| reconcile(active, &recent, sessions, COMPUTER, true))
        .unwrap_or_default()
}

/// A turn ID for a session that names none; never reused, so a session the
/// relay forgot and saw again starts a new turn in the office.
fn next_turn() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("magpie-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

struct Request {
    kind: AgentKind,
    turn: Option<String>,
    task: Option<String>,
    project: Option<String>,
    model: Option<String>,
    /// The rollout shows `turn` finished, cancelled when `aborted`.
    done: bool,
    aborted: bool,
    reply: Option<String>,
}

/// A relay snapshot: the sessions with requests in flight, and recently
/// active sessions with what their rollouts say about the current turn.
fn snapshot(body: &[u8]) -> Option<(HashMap<String, Request>, HashMap<String, Request>)> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let active = requests(value.get("active")?.as_array()?);
    let recent = value.get("recent").and_then(Value::as_array).map(|list| requests(list)).unwrap_or_default();
    Some((active, recent))
}

fn requests(list: &[Value]) -> HashMap<String, Request> {
    let mut requests = HashMap::new();
    for request in list.iter().take(64) {
        let Some(session) = request.get("session").and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= 128)
        else {
            continue;
        };
        let agent = request.get("agent").and_then(Value::as_str).unwrap_or("codex");
        let text =
            |key| request.get(key).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(clip);
        let flag = |key| request.get(key).and_then(Value::as_bool).unwrap_or(false);
        requests.entry(session.to_owned()).or_insert_with(|| Request {
            kind: kind_of(agent),
            turn: text("turn"),
            task: text("task"),
            project: text("project"),
            model: text("model"),
            done: flag("done"),
            aborted: flag("aborted"),
            reply: text("reply"),
        });
    }
    requests
}

#[derive(Default)]
pub struct Relay(HashMap<String, Session>);

impl Relay {
    pub fn update(&mut self, body: &[u8], computer: &str) -> Option<Vec<Event>> {
        let (active, recent) = snapshot(body)?;
        Some(reconcile(active, &recent, &mut self.0, computer, false))
    }
}

fn reconcile(
    active: HashMap<String, Request>,
    recent: &HashMap<String, Request>,
    sessions: &mut HashMap<String, Session>,
    computer: &str,
    local_rollouts: bool,
) -> Vec<Event> {
    let now = Instant::now();
    let mut events = Vec::new();
    for (id, request) in &active {
        let session = sessions.entry(id.clone()).or_default();
        session.kind = Some(request.kind);
        session.last_active = Some(now);
    }
    for (id, session) in sessions.iter_mut() {
        let Some(kind) = session.kind else { continue };
        if local_rollouts && !session.looked {
            session.looked = true;
            session.rollout = find_rollout(id);
        }
        let event = |action: Action, cwd: Option<String>, turn: &str| Event {
            computer: computer.into(),
            agent: kind,
            session: id.clone(),
            cwd,
            turn: Some(turn.to_string()),
            action,
        };
        let request = active.get(id);
        let is_active = request.is_some();
        let relay = request.filter(|_| !local_rollouts);
        // What the relay read in the session's rollout, with or without
        // requests in flight: a gap between requests is not the turn's end.
        let news = if local_rollouts { None } else { request.or_else(|| recent.get(id)) };
        let over = news.is_some_and(|news| news.done);
        let new_relay_turn = relay
            .and_then(|request| request.turn.as_ref())
            .is_some_and(|turn| session.relay_turn.as_ref().is_some_and(|previous| previous != turn));
        if let Some(turn) = relay.and_then(|request| request.turn.as_ref()) {
            session.relay_turn = Some(turn.clone());
        }
        if let Some(path) = session.rollout.as_deref() {
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if size != session.size {
                session.size = size;
                session.latest = read_tail(path).as_deref().map(latest).unwrap_or_default();
            }
        }
        let latest = session.latest.clone();
        let finished = match &latest.done {
            Some((turn, _, _)) => latest.started.as_deref().is_none_or(|s| s == turn) && *turn != session.done_turn,
            None => false,
        };
        let resumed = session.rollout.is_some()
            && latest.started.is_some()
            && latest.started.as_deref() == Some(session.done_turn.as_str());
        let starting = is_active && !session.working && !resumed && !over;
        let new_turn = latest.started.as_deref().is_some_and(|t| t != session.turn && t != session.done_turn);
        let began = starting || new_relay_turn || (new_turn && is_active);
        if began {
            session.working = true;
            session.turns += 1;
            // A turn the office already closed starts afresh under a new ID.
            session.turn = latest
                .started
                .clone()
                .or_else(|| relay.and_then(|request| request.turn.clone()))
                .filter(|turn| *turn != session.done_turn)
                .unwrap_or_else(next_turn);
            session.relay_of_turn = relay.and_then(|request| request.turn.clone());
            session.tool.clear();
            let cwd = relay
                .and_then(|request| request.project.clone())
                .or_else(|| session.rollout.as_deref().and_then(rollout_cwd));
            if session.turns == 1 {
                events.push(event(Action::Arrive, cwd.clone(), &session.turn));
            }
            let task = relay.and_then(|request| request.task.clone()).or_else(|| latest.prompt.clone());
            session.relay_task = task.clone();
            events.push(event(Action::Prompt(task.unwrap_or_default()), cwd, &session.turn));
        }
        if !session.working {
            continue;
        }
        if let Some(request) = relay {
            if let Some(task) = request.task.as_ref().filter(|task| session.relay_task.as_ref() != Some(*task)) {
                session.relay_task = Some(task.clone());
                events.push(event(Action::Prompt(task.clone()), request.project.clone(), &session.turn));
            }
            if let Some(model) =
                request.model.as_ref().filter(|model| began || session.relay_model.as_ref() != Some(*model))
            {
                session.relay_model = Some(model.clone());
                events.push(event(
                    Action::Observe(format!("Magpie · {model}")),
                    request.project.clone(),
                    &session.turn,
                ));
            }
        }
        if let Some((call, name, summary)) = &latest.tool {
            if *call != session.tool {
                session.tool = call.clone();
                events.push(event(
                    Action::Tool { name: name.clone(), summary: summary.clone(), after: false, id: Some(call.clone()) },
                    None,
                    &session.turn,
                ));
            }
        }
        if session.relay_of_turn.is_none() {
            session.relay_of_turn = news.and_then(|news| news.turn.clone());
        }
        let this_turn = news.is_some_and(|news| news.turn.is_some() && news.turn == session.relay_of_turn);
        let ongoing = this_turn && !over;
        let relay_done = this_turn && over;
        if is_active || ongoing {
            events.push(event(Action::Active, None, &session.turn));
        }
        let quiet = session.last_active.is_none_or(|t| now.duration_since(t) > QUIET);
        if let Some(news) = news.filter(|_| relay_done) {
            let action = if news.aborted { Action::Interrupted } else { Action::Done(news.reply.clone()) };
            session.done_turn = session.turn.clone();
            session.working = false;
            events.push(event(action, None, &session.turn));
        } else if finished || (session.rollout.is_none() && quiet && !ongoing) {
            let action = match &latest.done {
                Some((_, _, true)) => Action::Interrupted,
                Some((_, reply, false)) => Action::Done(reply.clone()),
                None => Action::Done(None),
            };
            session.done_turn = latest.done.map(|(turn, _, _)| turn).unwrap_or_else(|| session.turn.clone());
            session.working = false;
            events.push(event(action, None, &session.turn));
        }
    }
    sessions.retain(|_, s| s.working || s.last_active.is_some_and(|t| now.duration_since(t) < FORGET));
    events
}

#[derive(Clone, Default)]
struct Latest {
    /// The turn last started.
    started: Option<String>,
    /// The turn last finished: its id, its reply and whether it was
    /// cancelled.
    done: Option<(String, Option<String>, bool)>,
    prompt: Option<String>,
    /// The last tool call: its id, name and summary.
    tool: Option<(String, String, String)>,
}

fn latest(tail: &str) -> Latest {
    let mut out = Latest::default();
    for line in tail.lines() {
        let Ok(item) = serde_json::from_str::<Value>(line) else { continue };
        let Some(payload) = item.get("payload") else { continue };
        let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
        let turn = || {
            payload
                .get("turn_id")
                .or_else(|| payload.pointer("/turn_attribution/turn_id"))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        match kind {
            "task_started" => {
                out.started = turn();
                out.tool = None;
            }
            "task_complete" | "turn_aborted" => {
                if let Some(turn) = turn().or_else(|| out.started.clone()) {
                    let reply = payload.get("last_agent_message").and_then(Value::as_str).map(clip);
                    out.done = Some((turn, reply, kind == "turn_aborted"));
                }
            }
            "user_message" => {
                if let Some(text) = payload.get("message").and_then(Value::as_str) {
                    out.prompt = Some(clip(text.trim()));
                }
            }
            "message" if payload.get("role").and_then(Value::as_str) == Some("user") => {
                let text: String = payload
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.get("text").and_then(Value::as_str))
                    .filter(|t| !t.starts_with('<'))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.trim().is_empty() {
                    out.prompt = Some(clip(text.trim()));
                }
            }
            "function_call" | "custom_tool_call" | "local_shell_call" | "web_search_call" => {
                let name = payload.get("name").and_then(Value::as_str).unwrap_or(kind).to_string();
                let id = payload
                    .get("call_id")
                    .or_else(|| payload.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or(line)
                    .to_string();
                let input = match payload.get("arguments").and_then(Value::as_str) {
                    Some(args) => serde_json::from_str::<Value>(args).ok(),
                    None => payload.get("input").cloned(),
                };
                let input = match (name.as_str(), input) {
                    ("apply_patch", Some(Value::String(patch))) => Some(serde_json::json!({ "command": patch })),
                    (_, input) => input,
                };
                out.tool = Some((id, name.clone(), tool_summary(&name, input.as_ref())));
            }
            _ => {}
        }
    }
    out
}

/// The rollout file of Codex session `id`, searched in the last days'
/// folders of `~/.codex/sessions/YYYY/MM/DD`.
fn find_rollout(id: &str) -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".codex")))?;
    let mut days = Vec::new();
    for year in dirs(&home.join("sessions")) {
        for month in dirs(&year) {
            days.extend(dirs(&month));
        }
    }
    days.sort();
    let suffix = format!("{id}.jsonl");
    days.iter().rev().take(60).find_map(|day| {
        std::fs::read_dir(day)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(&suffix)))
    })
}

fn dirs(path: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(path) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

fn rollout_cwd(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = vec![0; 64 * 1024];
    let n = file.read(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head[..n]);
    let first: Value = serde_json::from_str(head.lines().next()?).ok()?;
    first.pointer("/payload/cwd").and_then(Value::as_str).map(str::to_string)
}

fn read_tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(if start > 0 { text.split_once('\n').map(|(_, rest)| rest.to_string()).unwrap_or_default() } else { text })
}

/// A plain HTTP GET, without proxies.
fn get(host: &str, path: &str) -> Option<String> {
    let address = host.parse().ok().or_else(|| std::net::ToSocketAddrs::to_socket_addrs(host).ok()?.next())?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\nAccept: application/json\r\n\r\n").ok()?;
    let mut response = Vec::new();
    stream.take(4 * 1024 * 1024).read_to_end(&mut response).ok()?;
    let response = String::from_utf8_lossy(&response);
    let (head, body) = response.split_once("\r\n\r\n")?;
    head.starts_with("HTTP/1.").then_some(())?;
    head.split(' ').nth(1).filter(|code| *code == "200")?;
    Some(body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_latest_turn_tool_and_reply() {
        let tail = [
            r#"{"type":"event_msg","payload":{"type":"task_started","turn_attribution":{"turn_id":"t1"}}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"fix the build"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"function_call","call_id":"c1","name":"exec_command","arguments":"{\"cmd\":\"cargo test\"}"}}"#,
            r#"{"type":"event_msg","payload":{"type":"task_complete","turn_id":"t1","last_agent_message":"Fixed."}}"#,
        ]
        .join("\n");
        let latest = latest(&tail);
        assert_eq!(latest.started.as_deref(), Some("t1"));
        assert_eq!(latest.prompt.as_deref(), Some("fix the build"));
        assert_eq!(latest.tool, Some(("c1".into(), "exec_command".into(), "cargo test".into())));
        assert_eq!(latest.done, Some(("t1".into(), Some("Fixed.".into()), false)));
        let cancelled = r#"{"type":"event_msg","payload":{"type":"turn_aborted","turn_id":"t2"}}"#;
        assert_eq!(super::latest(cancelled).done, Some(("t2".into(), None, true)));
    }

    #[test]
    fn an_active_session_without_a_rollout_works_then_finishes() {
        let mut sessions = HashMap::new();
        let body = r#"{"active":[{"agent":"claude","session":"zz-no-such-session"}]}"#;
        let events = poll(body, &mut sessions);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].action, Action::Arrive);
        assert_eq!(events[1].agent, AgentKind::Claude);
        assert_eq!(events[2].action, Action::Active);
        let again = poll(body, &mut sessions);
        assert!(again.iter().all(|event| event.action == Action::Active), "{again:?}");
        sessions.get_mut("zz-no-such-session").unwrap().last_active = Some(Instant::now() - QUIET * 2);
        let events = poll(r#"{"active":[]}"#, &mut sessions);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, Action::Done(None));
    }

    #[test]
    fn relay_namespaces_sessions_and_ignores_invalid_snapshots() {
        let mut relay = Relay::default();
        let active = br#"{"active":[{"agent":"codex","session":"shared-session"}]}"#;
        let events = relay.update(active, "macbook").unwrap();
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|event| event.computer == "macbook"));
        assert!(relay.update(br#"{"error":"offline"}"#, "macbook").is_none());
        assert_eq!(
            relay.update(active, "macbook").unwrap().iter().map(|event| &event.action).collect::<Vec<_>>(),
            [&Action::Active]
        );
        relay.0.get_mut("shared-session").unwrap().last_active = Some(Instant::now() - QUIET * 2);
        assert_eq!(relay.update(br#"{"active":[]}"#, "macbook").unwrap()[0].action, Action::Done(None));
    }

    #[test]
    fn relay_updates_the_same_character_when_the_next_turn_arrives() {
        let mut relay = Relay::default();
        let mut office = crate::office::Office::default();
        let mut send = |body: &[u8], time| {
            for event in relay.update(body, "macbook").unwrap() {
                office.apply(event, "MacBook", time);
            }
            let agent = &office.agents[0];
            (office.agents.len(), agent.id, agent.turns, agent.prompt.clone())
        };
        assert_eq!(send(br#"{"active":[{"session":"chat"}]}"#, 0.0), (1, 1, 1, None));
        assert_eq!(
            send(br#"{"active":[{"session":"chat","turn":"t1","task":"First task"}]}"#, 1.0),
            (1, 1, 1, Some("First task".into()))
        );
        assert_eq!(
            send(
                br#"{"active":[{"session":"chat","turn":"t2","task":"Follow-up"},{"session":"chat","turn":"t2"}]}"#,
                2.0
            ),
            (1, 1, 2, Some("Follow-up".into()))
        );
    }

    #[test]
    fn relay_keeps_a_long_turn_working() {
        let mut relay = Relay::default();
        let mut office = crate::office::Office::default();
        let snapshot = br#"{"active":[{"session":"chat","turn":"t1","task":"Long build"}]}"#;
        let mut send = |office: &mut crate::office::Office, now: f64| {
            for event in relay.update(snapshot, "macbook").unwrap() {
                office.apply(event, "MacBook", now);
            }
        };
        for minute in 0..30 {
            let now = minute as f64 * 60.0;
            send(&mut office, now);
            office.tick(now + 1.0, 600.0);
        }
        assert_eq!((office.agents[0].state, office.agents[0].turns), (crate::office::State::Working, 1));
        office.tick(10_000.0, 600.0);
        assert_eq!(office.agents[0].state, crate::office::State::Unknown);
        send(&mut office, 10_001.0);
        assert_eq!((office.agents[0].state, office.agents[0].turns), (crate::office::State::Working, 1));
    }

    #[test]
    fn relay_resumes_a_session_it_forgot() {
        for (first, resumed) in [
            (
                &br#"{"active":[{"session":"chat","turn":"t1","task":"First"}]}"#[..],
                &br#"{"active":[{"session":"chat","turn":"t2","task":"Second"}]}"#[..],
            ),
            (&br#"{"active":[{"session":"chat"}]}"#[..], &br#"{"active":[{"session":"chat"}]}"#[..]),
        ] {
            let mut relay = Relay::default();
            let mut office = crate::office::Office::default();
            feed(&mut relay, &mut office, first, 0.0);
            relay.0.get_mut("chat").unwrap().last_active = Some(Instant::now() - QUIET * 2);
            feed(&mut relay, &mut office, br#"{"active":[]}"#, 20.0);
            assert_eq!(office.agents[0].state, crate::office::State::Done);
            relay.0.clear();
            feed(&mut relay, &mut office, resumed, 4000.0);
            assert_eq!((office.agents[0].state, office.agents[0].turns), (crate::office::State::Working, 2));
        }
    }

    fn feed(relay: &mut Relay, office: &mut crate::office::Office, body: &[u8], now: f64) {
        for event in relay.update(body, "macbook").unwrap() {
            office.apply(event, "MacBook", now);
        }
    }

    fn go_quiet(relay: &mut Relay) {
        relay.0.get_mut("chat").unwrap().last_active = Some(Instant::now() - QUIET * 2);
    }

    #[test]
    fn relay_resumes_the_same_turn_after_a_quiet_gap() {
        let mut relay = Relay::default();
        let mut office = crate::office::Office::default();
        let active = br#"{"active":[{"session":"chat","turn":"t1","task":"Build it"}]}"#;
        feed(&mut relay, &mut office, active, 0.0);
        go_quiet(&mut relay);
        feed(&mut relay, &mut office, br#"{"active":[]}"#, 10.0);
        assert_eq!(office.agents[0].state, crate::office::State::Done);
        feed(&mut relay, &mut office, active, 20.0);
        assert_eq!(office.agents[0].state, crate::office::State::Working);
    }

    #[test]
    fn relay_keeps_a_turn_working_until_its_rollout_finishes() {
        let mut relay = Relay::default();
        let mut office = crate::office::Office::default();
        feed(&mut relay, &mut office, br#"{"active":[{"session":"chat","turn":"t1","task":"Build it"}]}"#, 0.0);
        go_quiet(&mut relay);
        let running = br#"{"active":[],"recent":[{"session":"chat","turn":"t1"}]}"#;
        let events = relay.update(running, "macbook").unwrap();
        assert_eq!(events.iter().map(|event| &event.action).collect::<Vec<_>>(), [&Action::Active]);
        feed(&mut relay, &mut office, running, 10.0);
        assert_eq!(office.agents[0].state, crate::office::State::Working);
        let finished = br#"{"active":[],"recent":[{"session":"chat","turn":"t1","done":true,"reply":"Built."}]}"#;
        feed(&mut relay, &mut office, finished, 20.0);
        assert_eq!(office.agents[0].state, crate::office::State::Done);
        assert_eq!(office.agents[0].reply.as_deref(), Some("Built."));
        feed(&mut relay, &mut office, br#"{"active":[{"session":"chat","turn":"t1","done":true}]}"#, 30.0);
        assert_eq!((office.agents[0].state, office.agents[0].turns), (crate::office::State::Done, 1));
    }

    #[test]
    fn relay_follows_a_turn_named_only_later() {
        let mut relay = Relay::default();
        let mut office = crate::office::Office::default();
        feed(&mut relay, &mut office, br#"{"active":[{"session":"chat"}]}"#, 0.0);
        feed(&mut relay, &mut office, br#"{"active":[{"session":"chat","turn":"t1","task":"Build it"}]}"#, 5.0);
        go_quiet(&mut relay);
        feed(&mut relay, &mut office, br#"{"active":[],"recent":[{"session":"chat","turn":"t1"}]}"#, 10.0);
        assert_eq!((office.agents[0].state, office.agents[0].turns), (crate::office::State::Working, 1));
        let finished = br#"{"active":[],"recent":[{"session":"chat","turn":"t1","done":true,"reply":"Built."}]}"#;
        feed(&mut relay, &mut office, finished, 20.0);
        assert_eq!(office.agents[0].state, crate::office::State::Done);
        assert_eq!(office.agents[0].reply.as_deref(), Some("Built."));
    }
}
