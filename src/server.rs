//! The handheld's web server on port 8787.
//!
//! | Path | For |
//! | --- | --- |
//! | `GET /` | The pairing page |
//! | `GET /chars/NN.png` | A character's picture for the page |
//! | `POST /api/login` | The pairing code, answered with a session cookie |
//! | `GET /api/state`, `POST /api/computers`, `DELETE /api/computers/ID`, `PUT /api/settings` | The page, signed in |
//! | `GET /i/TOKEN.sh`, `GET /i/TOKEN.ps1` | A computer's setup script |
//! | `GET /uninstall.sh`, `GET /uninstall.ps1` | Removing Bud Office from a computer |
//! | `POST /v1/hook/AGENT/TOKEN` | One hook event from a paired computer |
//! | `POST /v1/hello/TOKEN` | A computer finished its hook setup |
//! | `POST /v1/magpie/TOKEN` | Active sessions from a paired Magpie relay |
//!
//! Requests that change something must carry `X-Bud-Office: 1`, which a page
//! on another site cannot send without the browser asking first, and the
//! session cookie is `SameSite=Strict`. A wrong pairing code costs half a
//! second, and after five the handheld shows a new one.

use crate::config::{AgentKind, Computer, Config, Platform, Store, MAX_COMPUTERS};
use crate::hooks::{self, Event};
use crate::scripts::{self, Address};
use crate::{catalog, jsonish, secret};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PAGE: &str = include_str!("web/index.html");
const CHARS: [&[u8]; crate::sprites::COUNT] = [
    include_bytes!("../assets/chars/00.png"),
    include_bytes!("../assets/chars/01.png"),
    include_bytes!("../assets/chars/02.png"),
    include_bytes!("../assets/chars/03.png"),
    include_bytes!("../assets/chars/04.png"),
    include_bytes!("../assets/chars/05.png"),
    include_bytes!("../assets/chars/06.png"),
    include_bytes!("../assets/chars/07.png"),
    include_bytes!("../assets/chars/08.png"),
    include_bytes!("../assets/chars/09.png"),
    include_bytes!("../assets/chars/10.png"),
    include_bytes!("../assets/chars/11.png"),
];
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 24;
/// How long a client has to send its whole request.
const REQUEST_TIME: Duration = Duration::from_secs(10);
const SESSION_DAYS: u64 = 30;
const MAX_FAILURES: u32 = 5;

pub struct Shared {
    pub config: Config,
    /// The pairing code on the screen.
    pub code: String,
    failures: u32,
    /// No pairing code is checked before this.
    locked_until: Instant,
    sessions: Vec<(String, Instant)>,
    /// Hook events for the office, in arrival order.
    pub inbox: Vec<Event>,
    /// Computers that just finished their setup.
    pub hellos: Vec<String>,
    /// The agents as the pairing page shows them, refreshed by the office.
    pub agents: Value,
    pub address: Address,
    /// The page changed the settings; the office applies them.
    pub settings_changed: bool,
    last_seen_saved: Instant,
    magpie_relays: HashMap<String, crate::magpie::Relay>,
}

pub type SharedRef = Arc<Mutex<Shared>>;

impl Shared {
    pub fn new(config: Config, address: Address) -> Shared {
        Shared {
            config,
            code: secret::pairing_code(),
            failures: 0,
            locked_until: Instant::now(),
            sessions: Vec::new(),
            inbox: Vec::new(),
            hellos: Vec::new(),
            agents: json!([]),
            address,
            settings_changed: false,
            last_seen_saved: Instant::now(),
            magpie_relays: HashMap::new(),
        }
    }

    fn signed_in(&mut self, cookie: Option<&str>) -> bool {
        let now = Instant::now();
        self.sessions.retain(|(_, until)| *until > now);
        let Some(token) = cookie else { return false };
        self.sessions.iter().any(|(s, _)| secret::same(s, token))
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn cookie(&self, name: &str) -> Option<&str> {
        self.header("cookie")?.split(';').find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then_some(v)
        })
    }

    /// Sent by the pairing page's own script only.
    fn from_page(&self) -> bool {
        self.header("x-bud-office") == Some("1")
    }
}

struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    cache: &'static str,
    extra: Vec<(&'static str, String)>,
}

impl Response {
    fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Response {
        Response { status, content_type, body: body.into(), cache: "no-store", extra: Vec::new() }
    }

    fn json(status: u16, value: Value) -> Response {
        Response::new(status, "application/json; charset=utf-8", value.to_string())
    }

    fn error(status: u16, message: &str) -> Response {
        Response::json(status, json!({ "error": message }))
    }

    fn empty() -> Response {
        Response::new(204, "text/plain", Vec::new())
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    }
}

/// Starts serving on `port` in the background. Fails if the port is taken.
pub fn start(shared: SharedRef, store: Arc<Store>, port: u16) -> std::io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port))?;
    let open = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new().name("http".into()).spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                open.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let (shared, store, slot) = (shared.clone(), store.clone(), open.clone());
            let spawned = std::thread::Builder::new().name("http-conn".into()).spawn(move || {
                serve(stream, &shared, &store);
                slot.fetch_sub(1, Ordering::SeqCst);
            });
            if spawned.is_err() {
                open.fetch_sub(1, Ordering::SeqCst);
            }
        }
    })?;
    Ok(())
}

/// Reads from a connection until a deadline for the whole request, so a
/// slow client cannot hold a connection slot for long.
struct Deadline<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        let mut stream = self.stream;
        stream.read(buf)
    }
}

fn serve(mut stream: TcpStream, shared: &SharedRef, store: &Store) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = Deadline { stream: &stream, until: Instant::now() + REQUEST_TIME };
    let response = match read_request(&mut reader) {
        Ok(request) => route(&request, shared, store),
        Err(status) => Response::error(status, reason(status)),
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: {}\r\nX-Content-Type-Options: nosniff\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len(),
        response.cache
    );
    for (name, value) in &response.extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

fn read_request(stream: &mut impl Read) -> Result<Request, u16> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return Err(431);
        }
        let n = stream.read(&mut chunk).map_err(|_| 400u16)?;
        if n == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| 400u16)?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let path = first.next().unwrap_or("").to_string();
    if method.is_empty() || !path.starts_with('/') {
        return Err(400);
    }
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let length = match headers.iter().find(|(k, _)| k == "content-length") {
        Some((_, v)) => v.parse::<usize>().map_err(|_| 400u16)?,
        None => 0,
    };
    if length > MAX_BODY {
        return Err(413);
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).map_err(|_| 400u16)?;
        if n == 0 {
            return Err(400);
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Ok(Request { method, path, headers, body })
}

fn route(request: &Request, shared: &SharedRef, store: &Store) -> Response {
    let path = request.path.split('?').next().unwrap_or("");
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    match (request.method.as_str(), parts.as_slice()) {
        ("GET", [""]) => Response::new(200, "text/html; charset=utf-8", PAGE),
        ("GET", ["chars", file]) => character(file),
        ("GET", ["uninstall.sh"]) => {
            Response::new(200, "text/x-shellscript; charset=utf-8", scripts::uninstall(Platform::Macos))
        }
        ("GET", ["uninstall.ps1"]) => {
            Response::new(200, "text/plain; charset=utf-8", scripts::uninstall(Platform::Windows))
        }
        ("GET", ["i", file]) => setup_script(file, request.header("host"), shared),
        ("POST", ["v1", "hook", agent, token]) => hook(agent, token, &request.body, shared, store),
        ("POST", ["v1", "magpie", token]) => magpie_snapshot(token, &request.body, shared, store),
        ("POST", ["v1", "hello", token]) => hello(token, shared, store),
        ("POST", ["api", "login"]) => login(request, shared),
        (_, ["api", ..]) => {
            let mut guard = shared.lock().unwrap();
            if !guard.signed_in(request.cookie("bud")) {
                return Response::error(401, "sign in with the pairing code");
            }
            drop(guard);
            if request.method != "GET" && !request.from_page() {
                return Response::error(403, "missing X-Bud-Office header");
            }
            api(request, &parts[1..], shared, store)
        }
        _ => Response::error(404, "not found"),
    }
}

fn setup_script(file: &str, authority: Option<&str>, shared: &SharedRef) -> Response {
    let guard = shared.lock().unwrap();
    let (token, platform) = match file.rsplit_once('.') {
        Some((token, "sh")) => (token, Platform::Macos),
        Some((token, "ps1")) => (token, Platform::Windows),
        _ => return Response::error(404, "not found"),
    };
    let Some(computer) = guard.config.computer_by_token(token).filter(|c| c.platform == platform) else {
        return Response::error(404, "this setup link is no longer valid; make a new one on the pairing page");
    };
    match scripts::install(computer, &guard.address.for_browser(authority)) {
        Some(script) => Response::new(200, "text/plain; charset=utf-8", script),
        None => Response::error(409, "the handheld has no network address yet"),
    }
}

fn character(file: &str) -> Response {
    let index = file
        .strip_suffix(".png")
        .filter(|number| number.len() == 2 && number.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|number| number.parse::<usize>().ok());
    match index.and_then(|index| CHARS.get(index)) {
        Some(bytes) => {
            let mut response = Response::new(200, "image/png", *bytes);
            response.cache = "public, max-age=604800";
            response
        }
        None => Response::error(404, "not found"),
    }
}

/// Records that `token`'s computer reached the handheld; saves now and then.
fn seen(guard: &mut Shared, token: &str, store: &Store) -> Option<Computer> {
    let now = now_unix();
    let computer = guard.config.computers.iter_mut().find(|c| secret::same(&c.token, token))?;
    let first = computer.last_seen.is_none();
    computer.last_seen = Some(now);
    let copy = computer.clone();
    if first || guard.last_seen_saved.elapsed() > Duration::from_secs(600) {
        guard.last_seen_saved = Instant::now();
        let _ = store.save(&guard.config);
    }
    Some(copy)
}

fn hook(agent: &str, token: &str, body: &[u8], shared: &SharedRef, store: &Store) -> Response {
    let Some(kind) = AgentKind::from_path(agent) else { return Response::error(404, "unknown agent") };
    let mut guard = shared.lock().unwrap();
    let Some(computer) = seen(&mut guard, token, store) else { return Response::error(401, "unknown token") };
    let Some(payload) = jsonish::parse(body) else { return Response::error(400, "not JSON") };
    if std::env::var_os("BUD_OFFICE_LOG").is_some() {
        let name = payload.get("hook_event_name").and_then(Value::as_str).unwrap_or("?");
        eprintln!("bud-office: {} {name} from {} ({} bytes)", kind.short(), computer.name, body.len());
    }
    if let Some(event) = hooks::interpret(kind, &computer.id, &payload) {
        if guard.inbox.len() < 512 {
            guard.inbox.push(event);
        }
    }
    Response::empty()
}

fn hello(token: &str, shared: &SharedRef, store: &Store) -> Response {
    let mut guard = shared.lock().unwrap();
    let Some(computer) = seen(&mut guard, token, store) else { return Response::error(401, "unknown token") };
    guard.hellos.push(computer.id);
    Response::empty()
}

fn magpie_snapshot(token: &str, body: &[u8], shared: &SharedRef, store: &Store) -> Response {
    let mut guard = shared.lock().unwrap();
    let Some(computer) = guard.config.computer_by_token(token).filter(|computer| computer.magpie) else {
        return Response::error(401, "unknown Magpie token");
    };
    let computer = computer.id.clone();
    let Some(events) = guard.magpie_relays.entry(computer.clone()).or_default().update(body, &computer) else {
        return Response::error(400, "invalid Magpie snapshot");
    };
    seen(&mut guard, token, store);
    let slots = 512usize.saturating_sub(guard.inbox.len());
    guard.inbox.extend(events.into_iter().take(slots));
    Response::empty()
}

fn login(request: &Request, shared: &SharedRef) -> Response {
    if !request.from_page() {
        return Response::error(403, "missing X-Bud-Office header");
    }
    let code: String = serde_json::from_slice::<Value>(&request.body)
        .ok()
        .and_then(|v| v.get("code").and_then(Value::as_str).map(|s| s.chars().filter(char::is_ascii_digit).collect()))
        .unwrap_or_default();
    let mut guard = shared.lock().unwrap();
    // One guess a second at most, from all connections together, and a
    // minute's pause with a new code after MAX_FAILURES wrong ones.
    let now = Instant::now();
    if now < guard.locked_until {
        return Response::error(429, "too many tries");
    }
    if !secret::same(&code, &guard.code) {
        guard.failures += 1;
        guard.locked_until = now + Duration::from_secs(1);
        if guard.failures >= MAX_FAILURES {
            guard.failures = 0;
            guard.code = secret::pairing_code();
            guard.locked_until = now + Duration::from_secs(60);
        }
        return Response::error(401, "wrong code");
    }
    guard.failures = 0;
    let token = secret::token();
    guard.sessions.push((token.clone(), Instant::now() + Duration::from_secs(SESSION_DAYS * 86400)));
    if guard.sessions.len() > 32 {
        guard.sessions.remove(0);
    }
    let mut response = Response::json(200, json!({ "ok": true }));
    response.extra.push((
        "Set-Cookie",
        format!("bud={token}; Path=/; Max-Age={}; HttpOnly; SameSite=Strict", SESSION_DAYS * 86400),
    ));
    response
}

fn computer_json(computer: &Computer, address: &Address) -> Value {
    json!({
        "id": computer.id,
        "name": computer.name,
        "platform": computer.platform,
        "agents": computer.agents,
        "magpie": computer.magpie,
        "created": computer.created,
        "last_seen": computer.last_seen,
        "command": scripts::command(computer, address),
        "uninstall": scripts::uninstall_command(computer.platform, address),
    })
}

fn state(guard: &Shared, setup_address: &Address) -> Value {
    let choices = |list: &[catalog::Choice]| -> Vec<Value> {
        list.iter().map(|c| json!({ "id": c.id, "zh": c.zh, "en": c.en })).collect()
    };
    json!({
        "now": now_unix(),
        "address": { "hosts": guard.address.hosts, "port": guard.address.port },
        "computers": guard.config.computers.iter().map(|c| computer_json(c, setup_address)).collect::<Vec<_>>(),
        "settings": guard.config.settings,
        "agents": guard.agents,
        "scenes": choices(&catalog::SCENES),
        "music": catalog::MUSIC.iter().map(|t| json!({ "id": t.id, "zh": t.zh, "en": t.en })).collect::<Vec<_>>(),
    })
}

fn api(request: &Request, parts: &[&str], shared: &SharedRef, store: &Store) -> Response {
    let body = || serde_json::from_slice::<Value>(&request.body).unwrap_or(Value::Null);
    let mut guard = shared.lock().unwrap();
    let setup_address = || guard.address.for_browser(request.header("host"));
    match (request.method.as_str(), parts) {
        ("GET", ["state"]) => Response::json(200, state(&guard, &setup_address())),
        ("POST", ["logout"]) => {
            if let Some(token) = request.cookie("bud") {
                guard.sessions.retain(|(s, _)| !secret::same(s, token));
            }
            Response::json(200, json!({ "ok": true }))
        }
        ("POST", ["computers"]) => {
            let body = body();
            let name: String = body.get("name").and_then(Value::as_str).unwrap_or("").trim().chars().take(40).collect();
            let platform = match body.get("platform").and_then(Value::as_str) {
                Some("macos") => Platform::Macos,
                Some("windows") => Platform::Windows,
                _ => return Response::error(400, "platform must be macos or windows"),
            };
            let mut agents: Vec<AgentKind> = body
                .get("agents")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(|a| a.as_str().and_then(AgentKind::from_path)).collect())
                .unwrap_or_default();
            agents.dedup();
            let magpie = body.get("magpie").and_then(Value::as_bool).unwrap_or(false);
            if magpie && (platform != Platform::Macos || !agents.is_empty()) {
                return Response::error(400, "Magpie mode requires macOS and no hooks");
            }
            if !magpie && agents.is_empty() {
                return Response::error(400, "choose at least one agent");
            }
            if guard.config.computers.len() >= MAX_COMPUTERS {
                return Response::error(409, "too many computers; remove one first");
            }
            let computer = Computer {
                id: secret::id(),
                name: if name.is_empty() { "Computer".into() } else { name },
                platform,
                token: secret::token(),
                agents,
                magpie,
                created: now_unix(),
                last_seen: None,
            };
            let setup_address = setup_address();
            guard.config.computers.push(computer.clone());
            if let Err(error) = store.save(&guard.config) {
                guard.config.computers.pop();
                return Response::error(500, &format!("could not save: {error}"));
            }
            Response::json(200, computer_json(&computer, &setup_address))
        }
        ("DELETE", ["computers", id]) => {
            let Some(index) = guard.config.computers.iter().position(|c| c.id == *id) else {
                return Response::error(404, "no such computer");
            };
            let removed = guard.config.computers.remove(index);
            // A removal that is not saved would come back after a restart,
            // with its token valid again.
            if let Err(error) = store.save(&guard.config) {
                guard.config.computers.insert(index, removed);
                return Response::error(500, &format!("could not save: {error}"));
            }
            guard.magpie_relays.remove(*id);
            Response::json(200, json!({ "ok": true }))
        }
        ("PUT", ["settings"]) => {
            let body = body();
            let settings = &mut guard.config.settings;
            if let Some(scene) = body.get("scene").and_then(Value::as_str) {
                if catalog::SCENES.iter().any(|s| s.id == scene) {
                    settings.scene = scene.into();
                }
            }
            if let Some(music) = body.get("music").and_then(Value::as_str) {
                if catalog::MUSIC.iter().any(|t| t.id == music) {
                    settings.music = music.into();
                }
            }
            if let Some(v) = body.get("music_volume").and_then(Value::as_u64) {
                settings.music_volume = v.min(100) as u8;
            }
            if let Some(v) = body.get("sfx_volume").and_then(Value::as_u64) {
                settings.sfx_volume = v.min(100) as u8;
            }
            if let Some(v) = body.get("voice").and_then(Value::as_bool) {
                settings.voice = v;
            }
            if let Some(v) = body.get("stale_minutes").and_then(Value::as_u64) {
                settings.stale_minutes = v.clamp(1, 240) as u32;
            }
            guard.settings_changed = true;
            let _ = store.save(&guard.config);
            Response::json(200, json!(guard.config.settings))
        }
        _ => Response::error(404, "not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, path: &str, body: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn setup() -> (SharedRef, Store) {
        let address = Address { hosts: vec!["10.0.0.5".into(), "gizlet-a1b2.local".into()], port: 8787 };
        (Arc::new(Mutex::new(Shared::new(Config::default(), address))), Store::from_env(false))
    }

    fn sign_in(shared: &SharedRef, store: &Store) -> String {
        let code = shared.lock().unwrap().code.clone();
        let body = format!(r#"{{"code":"{code}"}}"#);
        let response = route(&request("POST", "/api/login", &body, &[("x-bud-office", "1")]), shared, store);
        assert_eq!(response.status, 200);
        let cookie = &response.extra[0].1;
        cookie.split(';').next().unwrap().to_string()
    }

    #[test]
    fn pairs_a_computer_and_takes_its_events() {
        let (shared, store) = setup();
        let cookie = sign_in(&shared, &store);
        let page = [("cookie", cookie.as_str()), ("x-bud-office", "1"), ("host", "r36s.tailnet.test:8787")];
        let created = route(
            &request(
                "POST",
                "/api/computers",
                r#"{"name":"MacBook","platform":"macos","agents":["codex","claude"]}"#,
                &page,
            ),
            &shared,
            &store,
        );
        assert_eq!(created.status, 200);
        let computer: Value = serde_json::from_slice(&created.body).unwrap();
        let token = shared.lock().unwrap().config.computers[0].token.clone();
        assert!(computer["command"].as_str().unwrap().contains(&format!("r36s.tailnet.test:8787/i/{token}.sh")));

        let script = route(&request("GET", &format!("/i/{token}.sh"), "", &page), &shared, &store);
        assert_eq!(script.status, 200);
        assert!(String::from_utf8(script.body).unwrap().contains("BUD_HOSTS='r36s.tailnet.test 10.0.0.5"));
        assert_eq!(route(&request("GET", &format!("/i/{token}.ps1"), "", &[]), &shared, &store).status, 404);

        let event = r#"{"session_id":"s","cwd":"/w/os","hook_event_name":"UserPromptSubmit","prompt":"hi"}"#;
        let ok = route(&request("POST", &format!("/v1/hook/codex/{token}"), event, &[]), &shared, &store);
        assert_eq!(ok.status, 204);
        let bad = route(&request("POST", "/v1/hook/codex/0000", event, &[]), &shared, &store);
        assert_eq!(bad.status, 401);
        let guard = shared.lock().unwrap();
        assert_eq!(guard.inbox.len(), 1);
        assert!(guard.config.computers[0].last_seen.is_some());
    }

    #[test]
    fn takes_magpie_snapshots_only_from_a_paired_relay() {
        let (shared, store) = setup();
        let cookie = sign_in(&shared, &store);
        let page = [("cookie", cookie.as_str()), ("x-bud-office", "1")];
        let create = |body| route(&request("POST", "/api/computers", body, &page), &shared, &store);
        assert_eq!(create(r#"{"platform":"windows","magpie":true}"#).status, 400);
        assert_eq!(create(r#"{"platform":"macos","magpie":true,"agents":["codex"]}"#).status, 400);
        assert_eq!(create(r#"{"platform":"macos","magpie":true}"#).status, 200);

        let computer = shared.lock().unwrap().config.computers[0].clone();
        let path = format!("/v1/magpie/{}", computer.token);
        let post = |path, body| route(&request("POST", path, body, &[]), &shared, &store);
        assert_eq!(post("/v1/magpie/invalid", r#"{"active":[]}"#).status, 401);
        assert_eq!(post(&path, r#"{"invalid":[]}"#).status, 400);
        let snapshot = r#"{"active":[{"session":"s","agent":"codex"}]}"#;
        assert_eq!(post(&path, snapshot).status, 204);
        assert_eq!(post(&path, snapshot).status, 204);
        let guard = shared.lock().unwrap();
        assert!(guard.config.computers[0].last_seen.is_some());
        let actions: Vec<_> = guard.inbox.iter().map(|event| &event.action).collect();
        assert_eq!(actions.len(), 4, "{actions:?}");
        assert_eq!(actions[3], &crate::hooks::Action::Active);
        assert!(guard.inbox.iter().all(|event| event.computer == computer.id && event.session == "s"));
    }

    #[test]
    fn guards_the_api() {
        let (shared, store) = setup();
        assert_eq!(route(&request("GET", "/api/state", "", &[]), &shared, &store).status, 401);
        let cookie = sign_in(&shared, &store);
        let signed = [("cookie", cookie.as_str())];
        assert_eq!(route(&request("GET", "/api/state", "", &signed), &shared, &store).status, 200);
        // A form posted from another site carries the cookie but not the header.
        let posted = route(&request("PUT", "/api/settings", r#"{"scene":"cafe"}"#, &signed), &shared, &store);
        assert_eq!(posted.status, 403);
        let page = [("cookie", cookie.as_str()), ("x-bud-office", "1")];
        let put =
            route(&request("PUT", "/api/settings", r#"{"scene":"cafe","music_volume":400}"#, &page), &shared, &store);
        assert_eq!(put.status, 200);
        let guard = shared.lock().unwrap();
        assert_eq!((guard.config.settings.scene.as_str(), guard.config.settings.music_volume), ("cafe", 100));
        assert!(guard.settings_changed);
    }

    #[test]
    fn serves_only_the_known_characters() {
        let (shared, store) = setup();
        let get = |path: &str| route(&request("GET", path, "", &[]), &shared, &store);
        let sprite = get("/chars/11.png");
        assert_eq!((sprite.status, sprite.content_type), (200, "image/png"));
        assert!(sprite.body.starts_with(b"\x89PNG"));
        for path in ["/chars/12.png", "/chars/3.png", "/chars/..png", "/chars/00.png.png", "/chars/00"] {
            assert_eq!(get(path).status, 404, "{path}");
        }
    }

    #[test]
    fn rotates_the_code_after_repeated_failures() {
        let (shared, store) = setup();
        let first = shared.lock().unwrap().code.clone();
        let wrong = if first == "000000" { "111111" } else { "000000" };
        let login = |code: &str| {
            let body = format!(r#"{{"code":"{code}"}}"#);
            route(&request("POST", "/api/login", &body, &[("x-bud-office", "1")]), &shared, &store).status
        };
        assert_eq!(login(wrong), 401);
        // Another guess right away is not even checked.
        assert_eq!(login(&first), 429);
        for _ in 1..MAX_FAILURES {
            shared.lock().unwrap().locked_until = Instant::now();
            assert_eq!(login(wrong), 401);
        }
        // A new code was drawn (it may rarely equal the old one) and
        // pairing pauses for a minute.
        assert_eq!(shared.lock().unwrap().failures, 0);
        let code = shared.lock().unwrap().code.clone();
        assert_eq!(login(&code), 429);
        shared.lock().unwrap().locked_until = Instant::now();
        assert_eq!(login(&code), 200);
    }

    #[test]
    fn reads_requests_over_the_wire_format() {
        let raw = b"POST /v1/hook/codex/t HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nabcdEXTRA";
        let request = read_request(&mut &raw[..]).ok().unwrap();
        assert_eq!(
            (request.method.as_str(), request.path.as_str(), request.body.as_slice()),
            ("POST", "/v1/hook/codex/t", &b"abcd"[..])
        );
        let huge = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
        assert_eq!(read_request(&mut huge.as_bytes()).err(), Some(413));
    }
}
