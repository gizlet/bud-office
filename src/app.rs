//! The office on screen: characters walking to their desks and working,
//! the panels opened with the buttons, sounds for every change, and the
//! link to the web server's shared state.
//!
//! The room, furniture and characters are pixel art drawn one to one on the
//! 640×480 canvas. Everything with words (the bars, name tags, bubbles and
//! panels) is drawn with smooth fonts so it stays readable. Desks sit in rows
//! of four; when more agents arrive the office grows downward and the camera
//! follows the selected desk.

use crate::audio::{Audio, Sfx};
use crate::catalog::{self, MUSIC, SCENES};
use crate::config::{AgentKind, Settings, Store};
use crate::gfx::*;
use crate::hooks::{Action, Event};
use crate::input::{Button, Controls};
use crate::office::{Agent, Cue, Office, State, DESKS};
use crate::scene::{self, Art, Prop};
use crate::scripts::Address;
use crate::server::SharedRef;
use crate::sprites::{Anim, Sprites, FRAME_H, FRAME_W};
use crate::text::{Lang, Text, Weight};
use raylib_sys::Color;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

const WALK_SPEED: f32 = 90.0;
/// In front of the door, as a character's top-left.
const DOOR: (f32, f32) = (21.0, 100.0);
/// The walkway along the back wall.
const HALL_Y: f32 = 112.0;
/// The first row of desks (the desk top's y) and the distance between rows.
const ROW0: i32 = 278;
const ROW_GAP: i32 = 124;
const COLS: [i32; 4] = [110, 250, 390, 530];
const BAR_H: i32 = 26;
const HINT_Y: i32 = 456;

const INK: u32 = 0x3a2a22;
const MUTED: u32 = 0x8a7462;
const CARD: u32 = 0xfbf3e6;
const FRAME_BROWN: u32 = 0x8a5a3c;
const CREAM: u32 = 0xfdf6ea;
const NIGHT: u32 = 0x1e1620;

pub fn desk_center(desk: usize) -> (i32, i32) {
    (COLS[desk % 4], ROW0 + (desk / 4) as i32 * ROW_GAP)
}

fn seat(desk: usize) -> (f32, f32) {
    let (cx, top) = desk_center(desk);
    ((cx - FRAME_W / 2) as f32, (top - 70) as f32)
}

/// The way from the door to a desk, as a character's top-left: along the
/// back wall, down the aisle left of the desk, then over to the seat.
fn path_to(desk: usize) -> Vec<(f32, f32)> {
    let (sx, sy) = seat(desk);
    let (cx, _) = desk_center(desk);
    let aisle = (cx - 70 - FRAME_W / 2) as f32;
    vec![DOOR, (DOOR.0, HALL_Y), (aisle, HALL_Y), (aisle, sy), (sx, sy)]
}

fn agent_color(kind: AgentKind) -> Color {
    match kind {
        AgentKind::Codex => rgb(0x6fb4ff),
        AgentKind::Claude => rgb(0xf0915f),
    }
}

/// State colours for the dark bars and the scene.
fn state_color(state: State) -> Color {
    match state {
        State::Working => rgb(0xffa94d),
        State::Waiting => rgb(0xffcf3f),
        State::Done => rgb(0x7fd98b),
        State::Failed => rgb(0xff6b6b),
        State::Idle | State::Unknown => rgb(0xb9b2c4),
    }
}

/// State colours for text on the cream cards.
fn state_ink(state: State) -> Color {
    match state {
        State::Working => rgb(0xc0620e),
        State::Waiting => rgb(0x9c6f00),
        State::Done => rgb(0x2f8a45),
        State::Failed => rgb(0xc23b3b),
        State::Idle | State::Unknown => rgb(0x76698a),
    }
}

/// A short line for what an agent's latest tool call is doing.
fn progress_words(lang: Lang, activity: Option<&str>) -> String {
    let Some(activity) = activity.filter(|a| !a.trim().is_empty()) else {
        return lang.s("在想…", "Thinking…").to_string();
    };
    let (tool, what) = activity.split_once(" · ").unwrap_or((activity, ""));
    let file = matches!(tool, "apply_patch" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "Read");
    let verb = match tool {
        "Bash" | "exec_command" | "shell" | "PowerShell" => lang.s("跑命令", "Running"),
        "apply_patch" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => lang.s("改文件", "Editing"),
        "Read" | "view_image" => lang.s("看文件", "Reading"),
        "Grep" | "Glob" | "LS" => lang.s("在搜索", "Searching"),
        "WebSearch" | "WebFetch" | "web_search" => lang.s("查资料", "Looking up"),
        "Task" | "Agent" => lang.s("派帮手", "Delegating"),
        _ => lang.s("在忙", "Working"),
    };
    let what = if file { what.rsplit(['/', '\\']).next().unwrap_or(what) } else { what };
    let mut short: String = what.trim().to_string();
    if short.chars().count() > 22 {
        short = short.chars().take(21).collect::<String>() + "…";
    }
    match (short.is_empty(), lang) {
        (true, _) => format!("{verb}…"),
        (false, Lang::Zh) => format!("{verb}：{short}"),
        (false, Lang::En) => format!("{verb} {short}"),
    }
}

#[cfg(test)]
mod progress_tests {
    use super::progress_words;
    use crate::text::Lang;

    #[test]
    fn short_lines_for_tools() {
        assert_eq!(progress_words(Lang::Zh, Some("Bash · cargo test --locked")), "跑命令：cargo test --locked");
        assert_eq!(progress_words(Lang::Zh, Some("apply_patch · src/app.rs")), "改文件：app.rs");
        assert_eq!(progress_words(Lang::En, Some("Edit · C:\\code\\api\\main.rs")), "Editing main.rs");
        assert_eq!(progress_words(Lang::Zh, None), "在想…");
        assert_eq!(progress_words(Lang::En, Some("Grep")), "Searching…");
        let long = progress_words(Lang::En, Some("Bash · bazel test //targets/sd_image/gameconsole/r36s:boot_test"));
        assert!(long.ends_with('…') && long.chars().count() <= 30, "{long}");
    }
}

struct Actor {
    x: f32,
    y: f32,
    path: Vec<(f32, f32)>,
    anim: Anim,
    leaving: bool,
    celebrate_until: f64,
    alert_until: f64,
    say: Option<(String, f64)>,
    next_yawn: f64,
    /// When this character may next say what it is working on.
    next_progress: f64,
    desk: Option<usize>,
}

impl Actor {
    fn seated(&self) -> bool {
        self.path.is_empty() && !self.leaving
    }
}

struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    age: f32,
    color: Color,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    None,
    Detail(u64),
    Pending(usize),
    Menu(usize),
    Pairing,
    About,
}

const MENU_ITEMS: usize = 8;

pub struct App {
    pub lang: Lang,
    pub office: Office,
    shared: SharedRef,
    store: Arc<Store>,
    pub audio: Audio,
    pub text: Text,
    sprites: Sprites,
    art: Art,
    pub settings: Settings,
    scene: usize,
    actors: HashMap<u64, Actor>,
    pub selected: usize,
    pub panel: Panel,
    toasts: Vec<(String, f64)>,
    particles: Vec<Particle>,
    delayed: Vec<(f64, Sfx)>,
    pub t: f64,
    /// How far the office is scrolled down.
    cam: f32,
    address: Address,
    next_address: f64,
    next_snapshot: f64,
    pub server_error: Option<String>,
    pub hour_override: Option<f32>,
    seed: u64,
    /// When any character last said what it is working on.
    last_progress: f64,
}

impl App {
    pub fn new(lang: Lang, shared: SharedRef, store: Arc<Store>, audio: Audio, text: Text) -> App {
        let (settings, address, empty) = {
            let guard = shared.lock().unwrap();
            (guard.config.settings.clone(), guard.address.clone(), guard.config.computers.is_empty())
        };
        let mut app = App {
            lang,
            office: Office::default(),
            shared,
            store,
            audio,
            text,
            sprites: Sprites::load(),
            scene: 0,
            art: Art::load(),
            cam: 0.0,
            settings,
            actors: HashMap::new(),
            selected: 0,
            panel: if empty { Panel::Pairing } else { Panel::None },
            toasts: Vec::new(),
            particles: Vec::new(),
            delayed: Vec::new(),
            t: 0.0,
            address,
            next_address: 0.0,
            next_snapshot: 0.0,
            server_error: None,
            hour_override: None,
            seed: 0x9E3779B97F4A7C15,
            last_progress: f64::NEG_INFINITY,
        };
        app.apply_settings();
        app
    }

    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 40) as f32 / (1u64 << 24) as f32
    }

    fn apply_settings(&mut self) {
        self.scene = catalog::scene_index(&self.settings.scene);
        self.audio.sfx_volume = self.settings.sfx_volume as f32 / 100.0;
        self.audio.music_volume = self.settings.music_volume as f32 / 100.0;
        self.audio.set_track(catalog::track_index(&self.settings.music));
    }

    /// Saves a settings change made on the handheld.
    fn save_settings(&mut self) {
        self.apply_settings();
        let mut guard = self.shared.lock().unwrap();
        guard.config.settings = self.settings.clone();
        let _ = self.store.save(&guard.config);
    }

    /// Applies `settings` after it was changed directly (demo, captures).
    pub fn refresh_settings(&mut self) {
        self.apply_settings();
    }

    /// Opens a panel by name, for captures.
    pub fn open_view(&mut self, view: &str) {
        self.panel = match view {
            "detail" => {
                let pick = self.office.agents.iter().find(|a| a.state == crate::office::State::Done).map(|a| a.id);
                match pick.or_else(|| self.office.agents.first().map(|a| a.id)) {
                    Some(id) => {
                        self.open_detail(id);
                        if let Some(agent) = self.office.get_mut(id) {
                            agent.unread = true;
                        }
                        Panel::Detail(id)
                    }
                    None => Panel::None,
                }
            }
            "pending" => Panel::Pending(0),
            "menu" => Panel::Menu(1),
            "pairing" => Panel::Pairing,
            "about" => Panel::About,
            _ => Panel::None,
        };
        if let Panel::None = self.panel {
            self.selected = 5;
        }
    }

    pub fn hour(&self) -> f32 {
        self.hour_override.unwrap_or_else(local_hours)
    }

    fn say(&mut self, id: u64, zh: &'static str, en: &'static str) {
        let text = self.lang.s(zh, en).to_string();
        if let Some(actor) = self.actors.get_mut(&id) {
            actor.say = Some((text, self.t + 2.8));
        }
    }

    fn toast(&mut self, text: String) {
        self.text.ensure(&text);
        self.toasts.push((text, self.t + 3.5));
    }

    fn burst(&mut self, x: f32, y: f32, count: usize, colors: &[u32]) {
        for i in 0..count {
            let a = self.random() * std::f32::consts::TAU;
            let speed = 20.0 + self.random() * 40.0;
            let life = 0.9 + self.random() * 0.8;
            self.particles.push(Particle {
                x,
                y,
                vx: a.cos() * speed,
                vy: a.sin() * speed - 30.0,
                life,
                age: 0.0,
                color: rgb(colors[i % colors.len()]),
            });
        }
    }

    fn head(&self, id: u64) -> (f32, f32) {
        self.actors.get(&id).map(|a| (a.x + FRAME_W as f32 / 2.0, a.y + 6.0)).unwrap_or((320.0, 240.0))
    }

    /// Turns office changes into sounds, animations and words.
    fn cue(&mut self, cue: Cue) {
        let t = self.t;
        let voice = self.settings.voice;
        match cue {
            Cue::Arrived(id) => {
                let desk = self.office.get(id).and_then(|a| a.desk);
                let path = desk.map(path_to).unwrap_or_default();
                let (x, y) = path.first().copied().unwrap_or(DOOR);
                let next_yawn = t + 60.0 + self.random() as f64 * 60.0;
                self.actors.insert(
                    id,
                    Actor {
                        x,
                        y,
                        path: path.into_iter().skip(1).collect(),
                        anim: Anim::FrontWalk,
                        leaving: false,
                        celebrate_until: 0.0,
                        alert_until: 0.0,
                        say: None,
                        next_yawn,
                        next_progress: t + 8.0,
                        desk,
                    },
                );
                self.audio.play(Sfx::Select, 0.6, t);
                self.say(id, "来啦~", "Morning!");
            }
            Cue::Started(id) => {
                self.audio.play(Sfx::Start, 0.7, t);
                self.say(id, "开工！", "On it!");
            }
            Cue::Tool(_) => self.audio.play(Sfx::Typing, 0.35, t),
            Cue::Spawned(id) => {
                self.audio.play(Sfx::Spawn, 0.7, t);
                let (x, y) = self.head(id);
                self.burst(x, y, 10, &[0xffffff, 0x8fc8ff]);
                self.say(id, "叫个帮手！", "Calling a helper!");
            }
            Cue::NeedsYou(id) => {
                self.audio.play(Sfx::NeedYou, 1.0, t);
                if voice {
                    self.delayed.push((t + 0.34, Sfx::NeedYouVoice));
                }
                if let Some(actor) = self.actors.get_mut(&id) {
                    actor.alert_until = t + 2.5;
                }
                self.say(id, "在吗？", "You there?");
            }
            Cue::Done(id) => {
                self.audio.play(Sfx::Done, 0.9, t);
                if voice {
                    let sprite = self.office.get(id).map_or(0, |agent| agent.sprite);
                    let clip = if sprite % 2 == 0 { Sfx::DoneVoiceA } else { Sfx::DoneVoiceB };
                    self.delayed.push((t + 0.18, clip));
                }
                if let Some(actor) = self.actors.get_mut(&id) {
                    actor.celebrate_until = t + 3.6;
                }
                let (x, y) = self.head(id);
                self.burst(x, y - 4.0, 18, &[0xffd84a, 0x7fe08a, 0xff8fb1, 0x8fc8ff]);
                self.say(id, "我好了！", "All done!");
            }
            Cue::Failed(id) => {
                self.audio.play(Sfx::Failed, 0.8, t);
                self.say(id, "呜…出错了", "Oops, it failed");
            }
            Cue::Stopped(id) => {
                self.audio.play(Sfx::Back, 0.6, t);
                self.say(id, "好，停下了", "Stopped.");
            }
            Cue::Unknown(id) => {
                self.audio.play(Sfx::Unknown, 0.6, t);
                self.say(id, "嗯？", "Hmm?");
            }
            Cue::Leaving(id) => {
                self.say(id, "下班啦", "Bye!");
                let desk = self.actors.get(&id).and_then(|a| a.desk);
                if let Some(actor) = self.actors.get_mut(&id) {
                    actor.leaving = true;
                    let mut back = desk.map(path_to).unwrap_or_else(|| vec![DOOR]);
                    back.reverse();
                    actor.path = back.into_iter().skip(1).collect();
                }
            }
        }
    }

    /// Feeds one hook event into the office (also used by the demo).
    pub fn apply(&mut self, event: Event, computer_name: &str) {
        self.text.ensure(computer_name);
        if let Some(cwd) = &event.cwd {
            let cwd = cwd.trim_end_matches(['/', '\\']);
            self.text.ensure(cwd.rsplit(['/', '\\']).next().unwrap_or(cwd));
        }
        match &event.action {
            Action::Prompt(text) | Action::Observe(text) | Action::Failed(text) | Action::Done(Some(text)) => {
                self.text.ensure(text)
            }
            Action::Tool { name, summary, .. } => {
                self.text.ensure(name);
                self.text.ensure(summary);
            }
            Action::NeedsYou { text, .. } => self.text.ensure(text),
            _ => {}
        }
        let cues = self.office.apply(event, computer_name, self.t);
        for cue in cues {
            self.cue(cue);
        }
    }

    fn sync(&mut self) {
        let (events, hellos, changed) = {
            let mut guard = self.shared.lock().unwrap();
            let events = std::mem::take(&mut guard.inbox);
            let hellos = std::mem::take(&mut guard.hellos);
            let changed = std::mem::replace(&mut guard.settings_changed, false).then(|| guard.config.settings.clone());
            let named: Vec<(Event, String)> = events
                .into_iter()
                .map(|e| {
                    let name = guard.config.computers.iter().find(|c| c.id == e.computer).map(|c| c.name.clone());
                    let fallback = if e.computer == crate::magpie::COMPUTER { "Magpie" } else { "?" };
                    (e, name.unwrap_or_else(|| fallback.into()))
                })
                .collect();
            let hellos: Vec<String> = hellos
                .iter()
                .filter_map(|id| guard.config.computers.iter().find(|c| &c.id == id).map(|c| c.name.clone()))
                .collect();
            (named, hellos, changed)
        };
        for (event, name) in events {
            self.apply(event, &name);
        }
        for name in hellos {
            self.audio.play(Sfx::Paired, 1.0, self.t);
            let text = match self.lang {
                Lang::Zh => format!("{name} 已连接！"),
                Lang::En => format!("{name} is connected!"),
            };
            self.toast(text);
            if self.panel == Panel::Pairing {
                self.panel = Panel::None;
            }
        }
        if let Some(settings) = changed {
            self.settings = settings;
            self.apply_settings();
        }
        if self.t >= self.next_address {
            self.next_address = self.t + 5.0;
            self.address = crate::net::address(self.address.port);
            self.shared.lock().unwrap().address = self.address.clone();
        }
        if self.t >= self.next_snapshot {
            self.next_snapshot = self.t + 1.0;
            let agents: Vec<_> = self
                .office
                .agents
                .iter()
                .filter(|a| a.leaving.is_none())
                .map(|a| {
                    json!({
                        "id": a.id,
                        "kind": a.kind.label(),
                        "agent": a.kind,
                        "computer_id": a.computer,
                        "computer": a.computer_name,
                        "project": a.project,
                        "state": format!("{:?}", a.state).to_lowercase(),
                        "since": (self.t - a.since).max(0.0) as u64,
                        "sprite": a.sprite,
                        "desk": a.desk.map(|desk| desk + 1),
                        "prompt": a.prompt,
                        "activity": a.activity,
                        "waiting": a.waiting,
                        "reply": a.reply,
                        "error": if a.state == State::Failed { a.error.clone() } else { None },
                        "turns": a.turns,
                        "tools": a.tools,
                        "subagents": a.subagents,
                        "unread": a.unread,
                    })
                })
                .collect();
            self.shared.lock().unwrap().agents = json!(agents);
        }
    }

    fn move_actors(&mut self, dt: f32) {
        let mut gone = Vec::new();
        for (id, actor) in self.actors.iter_mut() {
            // An agent given a desk from the lobby walks to it.
            if let Some(agent) = self.office.get(*id) {
                if actor.leaving && agent.leaving.is_none() {
                    // The session came back before its character got out:
                    // it turns around, back along the way it came.
                    actor.leaving = false;
                    if let Some(desk) = actor.desk {
                        let way = path_to(desk);
                        actor.path = way[actor.path.len().min(way.len())..].to_vec();
                    }
                }
                if agent.desk != actor.desk && !actor.leaving {
                    actor.desk = agent.desk;
                    if let Some(desk) = agent.desk {
                        actor.x = DOOR.0;
                        actor.y = DOOR.1;
                        actor.path = path_to(desk).into_iter().skip(1).collect();
                    }
                }
            } else {
                gone.push(*id);
                continue;
            }
            let mut budget = WALK_SPEED * dt;
            while budget > 0.0 {
                let Some(&(tx, ty)) = actor.path.first() else { break };
                let (dx, dy) = (tx - actor.x, ty - actor.y);
                let distance = dx.hypot(dy);
                actor.anim = if dx.abs() > dy.abs() {
                    if dx > 0.0 {
                        Anim::RightWalk
                    } else {
                        Anim::LeftWalk
                    }
                } else if dy > 0.0 {
                    Anim::FrontWalk
                } else {
                    Anim::BackWalk
                };
                if distance <= budget {
                    actor.x = tx;
                    actor.y = ty;
                    actor.path.remove(0);
                    budget -= distance;
                } else {
                    actor.x += dx / distance * budget;
                    actor.y += dy / distance * budget;
                    budget = 0.0;
                }
            }
        }
        for id in gone {
            self.actors.remove(&id);
        }
    }

    /// Now and then a working character says what it is doing. One at a
    /// time, at most every four seconds, and each at most every 15 seconds,
    /// so the office never fills with words.
    fn progress_bubbles(&mut self) {
        let t = self.t;
        if t - self.last_progress < 4.0 {
            return;
        }
        let lang = self.lang;
        let pick = self
            .actors
            .iter()
            .filter(|(_, a)| a.seated() && a.next_progress <= t && a.say.as_ref().is_none_or(|(_, until)| *until <= t))
            .filter_map(|(id, _)| {
                let agent = self.office.get(*id)?;
                (agent.state == State::Working).then(|| (*id, progress_words(lang, agent.activity.as_deref())))
            })
            .min_by_key(|(id, _)| *id);
        if let Some((id, words)) = pick {
            if let Some(actor) = self.actors.get_mut(&id) {
                actor.say = Some((words, t + 3.0));
                actor.next_progress = t + 15.0 + (id % 5) as f64 * 3.0;
            }
            self.last_progress = t;
        }
    }

    fn idle_life(&mut self) {
        let t = self.t;
        let mut yawns = Vec::new();
        for (id, actor) in self.actors.iter_mut() {
            let Some(agent) = self.office.get(*id) else { continue };
            if actor.seated() && matches!(agent.state, State::Idle) && t > actor.next_yawn {
                actor.next_yawn = t + 90.0 + (id % 7) as f64 * 20.0;
                yawns.push(*id);
            } else if !matches!(agent.state, State::Idle) {
                actor.next_yawn = actor.next_yawn.max(t + 60.0);
            }
        }
        for id in yawns {
            self.audio.play(Sfx::Yawn, 0.35, t);
            self.say(id, "哈~欠", "*yawn*");
        }
    }

    pub fn update(&mut self, dt: f32, controls: &Controls) {
        self.t += dt as f64;
        self.sync();
        let stale = self.settings.stale_minutes as f64 * 60.0;
        for cue in self.office.tick(self.t, stale) {
            self.cue(cue);
        }
        let t = self.t;
        let due: Vec<_> = self.delayed.iter().filter(|d| d.0 <= t).copied().collect();
        self.delayed.retain(|d| d.0 > t);
        for (_, sfx) in due {
            self.audio.play(sfx, 1.0, t);
        }
        self.move_actors(dt);
        self.follow(dt);
        self.idle_life();
        self.progress_bubbles();
        for p in &mut self.particles {
            p.age += dt;
            p.vy += 90.0 * dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
        }
        self.particles.retain(|p| p.age < p.life);
        self.toasts.retain(|(_, until)| *until > t);
        self.audio.update(t, dt);
        self.handle_input(controls);
    }

    fn desk_agent(&self, desk: usize) -> Option<&Agent> {
        self.office.agents.iter().find(|a| a.desk == Some(desk) && a.leaving.is_none())
    }

    fn open_detail(&mut self, id: u64) {
        if let Some(agent) = self.office.get_mut(id) {
            if agent.state != State::Waiting {
                agent.unread = false;
            }
            if let Some(desk) = agent.desk {
                self.selected = desk;
            }
        }
        self.panel = Panel::Detail(id);
    }

    fn handle_input(&mut self, c: &Controls) {
        let t = self.t;
        let nav = |b| c.nav(b);
        match self.panel {
            Panel::None => {
                let before = self.selected;
                if nav(Button::Left) && self.selected % 4 > 0 {
                    self.selected -= 1;
                }
                if nav(Button::Right) && self.selected % 4 < 3 {
                    self.selected += 1;
                }
                if nav(Button::Up) && self.selected >= 4 {
                    self.selected -= 4;
                }
                if nav(Button::Down) && self.selected + 4 < self.slots() {
                    self.selected += 4;
                }
                if self.selected != before {
                    self.audio.play(Sfx::Move, 0.5, t);
                }
                if c.pressed(Button::A) {
                    if let Some(id) = self.desk_agent(self.selected).map(|a| a.id) {
                        self.audio.play(Sfx::Select, 0.6, t);
                        self.open_detail(id);
                    }
                }
                if c.pressed(Button::X) {
                    self.audio.play(Sfx::Select, 0.6, t);
                    self.panel = Panel::Pending(0);
                }
                if c.pressed(Button::Y) {
                    let next = (catalog::scene_index(&self.settings.scene) + 1) % SCENES.len();
                    self.settings.scene = SCENES[next].id.into();
                    self.save_settings();
                    self.audio.play(Sfx::Select, 0.6, t);
                    self.toast(self.lang.s(SCENES[next].zh, SCENES[next].en).to_string());
                }
                if c.pressed(Button::L1) || c.pressed(Button::R1) {
                    let step = if c.pressed(Button::R1) { 1 } else { MUSIC.len() - 1 };
                    let next = (catalog::track_index(&self.settings.music) + step) % MUSIC.len();
                    self.settings.music = MUSIC[next].id.into();
                    self.save_settings();
                    self.audio.play(Sfx::Move, 0.5, t);
                    self.toast(format!("♪ {}", self.lang.s(MUSIC[next].zh, MUSIC[next].en)));
                }
                if c.pressed(Button::Start) {
                    self.audio.play(Sfx::Select, 0.6, t);
                    self.panel = Panel::Menu(0);
                }
            }
            Panel::Detail(id) => {
                if c.pressed(Button::B) || c.pressed(Button::A) {
                    self.audio.play(Sfx::Back, 0.5, t);
                    self.panel = Panel::None;
                }
                let ids: Vec<u64> = (0..DESKS).filter_map(|d| self.desk_agent(d).map(|a| a.id)).collect();
                if let Some(i) = ids.iter().position(|x| *x == id) {
                    let step = if nav(Button::Down) || nav(Button::Right) {
                        Some(1)
                    } else if nav(Button::Up) || nav(Button::Left) {
                        Some(ids.len() - 1)
                    } else {
                        None
                    };
                    if let Some(step) = step {
                        self.audio.play(Sfx::Move, 0.5, t);
                        self.open_detail(ids[(i + step) % ids.len()]);
                    }
                }
                if self.office.get(id).is_none() {
                    self.panel = Panel::None;
                }
            }
            Panel::Pending(sel) => {
                let list = self.office.pending();
                let mut sel = sel.min(list.len().saturating_sub(1));
                if nav(Button::Down) && sel + 1 < list.len() {
                    sel += 1;
                    self.audio.play(Sfx::Move, 0.5, t);
                }
                if nav(Button::Up) && sel > 0 {
                    sel -= 1;
                    self.audio.play(Sfx::Move, 0.5, t);
                }
                self.panel = Panel::Pending(sel);
                if c.pressed(Button::A) {
                    if let Some(id) = list.get(sel) {
                        self.audio.play(Sfx::Select, 0.6, t);
                        self.open_detail(*id);
                    }
                }
                if c.pressed(Button::B) || c.pressed(Button::X) {
                    self.audio.play(Sfx::Back, 0.5, t);
                    self.panel = Panel::None;
                }
            }
            Panel::Menu(sel) => self.menu_input(sel, c),
            Panel::Pairing | Panel::About => {
                if c.pressed(Button::B) || c.pressed(Button::A) || c.pressed(Button::Start) {
                    self.audio.play(Sfx::Back, 0.5, t);
                    self.panel = if self.panel == Panel::About { Panel::Menu(7) } else { Panel::None };
                }
            }
        }
    }

    fn menu_input(&mut self, sel: usize, c: &Controls) {
        let t = self.t;
        let mut sel = sel;
        if c.nav(Button::Down) {
            sel = (sel + 1) % MENU_ITEMS;
            self.audio.play(Sfx::Move, 0.5, t);
        }
        if c.nav(Button::Up) {
            sel = (sel + MENU_ITEMS - 1) % MENU_ITEMS;
            self.audio.play(Sfx::Move, 0.5, t);
        }
        self.panel = Panel::Menu(sel);
        let step: i32 = if c.nav(Button::Right) {
            1
        } else if c.nav(Button::Left) {
            -1
        } else {
            0
        };
        let cycle = |i: usize, n: usize, s: i32| ((i as i32 + s).rem_euclid(n as i32)) as usize;
        if step != 0 {
            match sel {
                0 => {
                    self.settings.scene =
                        SCENES[cycle(catalog::scene_index(&self.settings.scene), SCENES.len(), step)].id.into()
                }
                1 => {
                    self.settings.music =
                        MUSIC[cycle(catalog::track_index(&self.settings.music), MUSIC.len(), step)].id.into()
                }
                2 => self.settings.music_volume = (self.settings.music_volume as i32 + step * 10).clamp(0, 100) as u8,
                3 => self.settings.sfx_volume = (self.settings.sfx_volume as i32 + step * 10).clamp(0, 100) as u8,
                4 => self.settings.voice = !self.settings.voice,
                5 => {
                    const STEPS: [u32; 5] = [5, 10, 20, 30, 60];
                    let i = STEPS.iter().position(|m| *m >= self.settings.stale_minutes).unwrap_or(1);
                    self.settings.stale_minutes = STEPS[cycle(i, STEPS.len(), step)];
                }
                _ => {}
            }
            if sel <= 5 {
                self.save_settings();
                self.audio.play(Sfx::Move, 0.6, t);
            }
        }
        if c.pressed(Button::A) {
            match sel {
                4 => {
                    self.settings.voice = !self.settings.voice;
                    self.save_settings();
                }
                6 => self.panel = Panel::Pairing,
                7 => self.panel = Panel::About,
                _ => {}
            }
            self.audio.play(Sfx::Select, 0.6, t);
        }
        if c.pressed(Button::B) || c.pressed(Button::Start) {
            self.audio.play(Sfx::Back, 0.5, t);
            self.panel = Panel::None;
        }
    }

    // ---- Layout -------------------------------------------------------------

    /// Desks shown: whole rows, at least two, enough for every seated agent.
    fn slots(&self) -> usize {
        let used = self.office.agents.iter().filter_map(|a| a.desk).max().map(|d| d + 1).unwrap_or(0);
        used.max(self.selected + 1).max(8).div_ceil(4).saturating_mul(4).min(DESKS)
    }

    fn world_h(&self) -> i32 {
        let rows = (self.slots() / 4) as i32;
        (ROW0 + (rows - 1) * ROW_GAP + 70).max(H)
    }

    /// Scrolls so the selected desk stays in view.
    fn follow(&mut self, dt: f32) {
        let (_, top) = desk_center(self.selected);
        let max = (self.world_h() - H).max(0) as f32;
        let target = ((top - 250) as f32).clamp(0.0, max);
        self.cam += (target - self.cam) * (dt * 8.0).min(1.0);
        if (target - self.cam).abs() < 0.5 {
            self.cam = target;
        }
    }

    fn cam(&self) -> i32 {
        self.cam.round() as i32
    }

    // ---- Drawing ------------------------------------------------------------

    pub fn draw(&mut self) {
        let hour = self.hour();
        let cam = self.cam();
        self.art.draw_room(self.scene, cam, self.world_h());
        let mut lights = Vec::new();
        let mut walkers: Vec<(u64, f32)> =
            self.actors.iter().filter(|(_, a)| !a.seated()).map(|(id, a)| (*id, a.y)).collect();
        walkers.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut next = 0;
        for row in 0..self.slots() / 4 {
            let top = ROW0 + row as i32 * ROW_GAP;
            // Whoever walks behind this row is drawn before its desks.
            while next < walkers.len() && walkers[next].1 + (FRAME_H as f32) <= (top - 16) as f32 {
                self.draw_walker(walkers[next].0);
                next += 1;
            }
            for col in 0..4 {
                self.draw_desk(row * 4 + col, &mut lights);
            }
        }
        while next < walkers.len() {
            self.draw_walker(walkers[next].0);
            next += 1;
        }
        scene::draw_light(hour, &lights);
        self.draw_scene_marks();
        for p in &self.particles {
            let alpha = 1.0 - p.age / p.life;
            rect(p.x as i32, p.y as i32 - cam, 3, 3, fade(p.color, alpha));
        }
        self.draw_offscreen();
        self.draw_bar();
        self.draw_hints();
        self.draw_toasts();
        match self.panel {
            Panel::None => {}
            Panel::Detail(id) => self.draw_detail(id),
            Panel::Pending(sel) => self.draw_pending(sel),
            Panel::Menu(sel) => self.draw_menu(sel),
            Panel::Pairing => self.draw_pairing(),
            Panel::About => self.draw_about(),
        }
    }

    fn draw_desk(&mut self, desk: usize, lights: &mut Vec<(f32, f32, Color)>) {
        let cam = self.cam();
        let (cx, top) = desk_center(desk);
        let ty = top - cam;
        if ty < -100 || ty > H + 90 {
            return;
        }
        let agent = self.desk_agent(desk).cloned();
        let (chair_w, _) = self.art.size(Prop::Chair);
        self.art.prop(Prop::Chair, cx - chair_w / 2, ty - 66, rgb(0xffffff));
        if let Some(agent) = &agent {
            if let Some(actor) = self.actors.get(&agent.id).filter(|a| a.seated()) {
                let (anim, fps) = if self.t < actor.celebrate_until {
                    (Anim::Dance, 7.0)
                } else if self.t < actor.alert_until {
                    (Anim::Alert, 6.0)
                } else if agent.state == State::Working {
                    (Anim::FrontType, 5.0)
                } else {
                    (Anim::FrontSit, 1.5)
                };
                let frame = ((self.t * fps) as usize + agent.id as usize) % 4;
                let tint = if agent.state == State::Unknown { rgb(0xc8c2d4) } else { rgb(0xffffff) };
                self.sprites.draw(agent.sprite, anim, frame, actor.x as i32, actor.y as i32 - cam, tint);
            }
        }
        let (desk_w, _) = self.art.size(Prop::Desk);
        let tint = if agent.is_some() { rgb(0xffffff) } else { rgb(0xd6cabd) };
        self.art.prop(Prop::Desk, cx - desk_w / 2, ty - 26, tint);
        if let Some(agent) = &agent {
            if agent.state == State::Working {
                let flicker = 0.85 + 0.15 * ((self.t * 9.0 + agent.id as f64).sin() as f32);
                lights.push((cx as f32, (ty - 16) as f32, fade(agent_color(agent.kind), flicker)));
            }
        }
        self.draw_plate(desk, agent.as_ref(), cx, ty + 27);
    }

    /// The name tag under a desk: the project, or the computer's name.
    fn draw_plate(&mut self, desk: usize, agent: Option<&Agent>, cx: i32, y: i32) {
        let selected = self.selected == desk && self.panel == Panel::None;
        let (label, dot) = match agent {
            Some(a) => {
                let label = if a.project.is_empty() { a.computer_name.clone() } else { a.project.clone() };
                (label, Some(agent_color(a.kind)))
            }
            None if selected => (self.lang.s("空位", "Free desk").to_string(), None),
            None => return,
        };
        let label = self.text.fit(&label, 100.0, 12.0, Weight::Bold);
        let pad = if dot.is_some() { 24 } else { 14 };
        let w = self.text.width(&label, 12.0, Weight::Bold).ceil() as i32 + pad;
        let x = cx - w / 2;
        if selected {
            rounded(x - 3, y - 3, w + 6, 24, 12, rgb(0x24202b));
            rounded(x - 2, y - 2, w + 4, 22, 11, rgb(0xffd353));
        }
        rounded(x, y, w, 18, 9, rgba(0x2a1f2c, if selected { 245 } else { 195 }));
        let mut tx = x + 7;
        if let Some(color) = dot {
            disc((x + 11) as f32, (y + 9) as f32, 3.5, color);
            tx = x + 18;
        }
        self.text.draw(&label, tx as f32, (y + 2) as f32, 12.0, Weight::Bold, rgb(CREAM));
        if let Some(a) = agent {
            if a.unread && a.state != State::Waiting {
                disc((x + w - 2) as f32, (y + 2) as f32, 4.0, state_color(a.state));
            }
        }
    }

    fn draw_walker(&mut self, id: u64) {
        let cam = self.cam();
        let (Some(actor), Some(agent)) = (self.actors.get(&id), self.office.get(id)) else { return };
        let walking = !actor.path.is_empty();
        let anim = if walking { actor.anim } else { Anim::FrontIdle };
        let frame = (self.t * 8.0) as usize % 4;
        let alpha = if actor.leaving && !walking {
            let left = agent.leaving.map(|l| self.t - l).unwrap_or(0.0);
            (1.0 - (left as f32 - 2.5).max(0.0) / 1.5).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let (x, y) = (actor.x as i32, actor.y as i32 - cam);
        rounded(x + 7, y + FRAME_H - 4, FRAME_W - 14, 5, 2, rgba(0x3a2418, (60.0 * alpha) as u8));
        self.sprites.draw(agent.sprite, anim, frame, x, y, rgba(0xffffff, (alpha * 255.0) as u8));
    }

    /// A small rounded badge next to a head, pointing at it.
    fn badge(&mut self, x: i32, y: i32, color: Color) {
        rounded(x - 12, y - 11, 24, 21, 8, rgba(0x2a1f2c, 225));
        triangle(
            ((x - 9) as f32, (y + 8) as f32),
            ((x - 3) as f32, (y + 8) as f32),
            ((x - 15) as f32, (y + 14) as f32),
            rgba(0x2a1f2c, 225),
        );
        rounded(x - 11, y - 10, 22, 19, 7, color);
    }

    /// The selection marker, status badges and speech bubbles.
    fn draw_scene_marks(&mut self) {
        let t = self.t;
        let cam = self.cam();
        if self.panel == Panel::None {
            let (cx, top) = desk_center(self.selected);
            let (left, upper, right, lower) = (cx - 57, top - 84 - cam, cx + 57, top + 51 - cam);
            let pulse = ((t * 4.0).sin() * 0.5 + 0.5) as f32;
            let fill = mix(rgb(0xffc441), rgb(0xffdf62), pulse);
            let edge = rgb(0x24202b);
            for (x, y, from_left, from_top) in [
                (left, upper, true, true),
                (right, upper, false, true),
                (left, lower, true, false),
                (right, lower, false, false),
            ] {
                let (horizontal_x, horizontal_y) =
                    (if from_left { x } else { x - 21 }, if from_top { y } else { y - 4 });
                let (vertical_x, vertical_y) = (if from_left { x } else { x - 4 }, if from_top { y } else { y - 21 });
                rect(horizontal_x - 2, horizontal_y - 2, 26, 9, edge);
                rect(vertical_x - 2, vertical_y - 2, 9, 26, edge);
                rect(horizontal_x, horizontal_y, 22, 5, fill);
                rect(vertical_x, vertical_y, 5, 22, fill);
            }
            let (arrow_x, arrow_y) = (cx as f32, upper as f32 + 2.0);
            triangle((arrow_x - 12.0, arrow_y), (arrow_x + 12.0, arrow_y), (arrow_x, arrow_y + 15.0), edge);
            triangle((arrow_x - 8.0, arrow_y + 2.0), (arrow_x + 8.0, arrow_y + 2.0), (arrow_x, arrow_y + 11.0), fill);
        }
        let ids: Vec<u64> = self.actors.keys().copied().collect();
        for id in ids {
            let (Some(actor), Some(agent)) = (self.actors.get(&id), self.office.get(id)) else { continue };
            let hx = actor.x as i32 + FRAME_W / 2;
            let hy = actor.y as i32 - cam;
            let (seated, say, next_yawn) = (actor.seated(), actor.say.clone(), actor.next_yawn);
            let (state, unread, desk) = (agent.state, agent.unread, agent.desk);
            if let Some((words, until)) = say {
                if until > t {
                    self.speech(&words, hx, hy - 2);
                    continue;
                }
            }
            if !seated {
                continue;
            }
            let bob = ((t * 5.0).sin() * 1.5) as i32;
            let (bx, by) = (hx + 22, hy + 4);
            match state {
                State::Working => {
                    self.badge(bx, by, rgb(CREAM));
                    let dots = (t * 3.0) as usize % 4;
                    for i in 0..3 {
                        let c = if i < dots { rgb(0x4a3a44) } else { rgb(0xd6cabd) };
                        rect(bx - 7 + i as i32 * 5, by - 2, 3, 3, c);
                    }
                }
                State::Waiting => {
                    self.badge(bx, by + bob, rgb(0xffcf3f));
                    rect(bx - 1, by + bob - 7, 3, 8, rgb(0x4a3000));
                    rect(bx - 1, by + bob + 3, 3, 3, rgb(0x4a3000));
                    let ring = ((t * 1.5) % 1.0) as f32;
                    let (cx, top) = desk_center(desk.unwrap_or(0));
                    let grow = (ring * 6.0) as i32;
                    let a = ((1.0 - ring) * 180.0) as u8;
                    frame(cx - 52 - grow, top - 82 - cam - grow, 104 + 2 * grow, 132 + 2 * grow, rgba(0xffcf3f, a));
                }
                State::Done if unread => {
                    self.badge(bx, by, rgb(0x7fd98b));
                    for (dx, dy) in [(0, 2), (1, 3), (2, 4), (3, 3), (4, 2), (5, 1), (6, 0)] {
                        rect(bx - 7 + dx * 2, by - 5 + dy * 2, 2, 3, rgb(0x14361c));
                    }
                }
                State::Failed => {
                    let (cx, cy) = (bx as f32, (by - 2) as f32);
                    disc(cx - 7.0, cy, 5.0, rgb(0x8a8fa3));
                    disc(cx, cy - 3.0, 7.0, rgb(0x9aa0b5));
                    disc(cx + 7.0, cy, 5.0, rgb(0x8a8fa3));
                    for i in 0..3 {
                        let fall = ((t * 20.0) as i32 + i * 3) % 9;
                        rect(bx - 6 + i * 6, by + 4 + fall, 1, 3, rgb(0x6fb4ff));
                    }
                }
                State::Unknown => {
                    self.badge(bx, by, rgb(0xd8d2e0));
                    self.text.center("?", bx as f32, (by - 9) as f32, 15.0, Weight::Bold, rgb(0x4a3a44));
                }
                State::Idle if t > next_yawn - 30.0 => {
                    let z = ((t * 0.8) % 1.0) as f32;
                    let color = rgba(0xffffff, ((1.0 - z) * 255.0) as u8);
                    self.text.shadowed(
                        "z",
                        (bx - 6) as f32 + z * 6.0,
                        (by - 4) as f32 - z * 14.0,
                        15.0,
                        Weight::Bold,
                        color,
                    );
                }
                _ => {}
            }
        }
    }

    fn speech(&mut self, words: &str, x: i32, y: i32) {
        let w = self.text.width(words, 12.0, Weight::Bold).ceil() as i32 + 16;
        let left = (x - w / 2).clamp(4, W - w - 4);
        let top = (y - 26).max(BAR_H + 4);
        rounded(left - 1, top - 1, w + 2, 22, 8, rgba(0x2a1f2c, 230));
        triangle(
            ((x - 5) as f32, (top + 18) as f32),
            ((x + 5) as f32, (top + 18) as f32),
            (x as f32, (top + 26) as f32),
            rgba(0x2a1f2c, 230),
        );
        rounded(left, top, w, 20, 7, rgb(0xfffaf0));
        triangle(
            ((x - 4) as f32, (top + 18) as f32),
            ((x + 4) as f32, (top + 18) as f32),
            (x as f32, (top + 24) as f32),
            rgb(0xfffaf0),
        );
        self.text.draw(words, (left + 8) as f32, (top + 3) as f32, 12.0, Weight::Bold, rgb(INK));
    }

    /// Arrows to agents that need the user but are scrolled out of view.
    fn draw_offscreen(&mut self) {
        if self.panel != Panel::None {
            return;
        }
        let cam = self.cam();
        let (mut above, mut below) = (0, 0);
        for id in self.office.pending() {
            if let Some(desk) = self.office.get(id).and_then(|a| a.desk) {
                let ty = desk_center(desk).1 - cam;
                if ty - 70 < BAR_H {
                    above += 1;
                } else if ty + 20 > HINT_Y {
                    below += 1;
                }
            }
        }
        for (n, up) in [(above, true), (below, false)] {
            if n == 0 {
                continue;
            }
            let words = match self.lang {
                Lang::Zh => format!("还有 {n} 个要你看"),
                Lang::En => format!("{n} more need you"),
            };
            let w = self.text.width(&words, 12.0, Weight::Bold).ceil() as i32 + 34;
            let y = if up { BAR_H + 6 } else { HINT_Y - 26 };
            let x = W / 2 - w / 2;
            rounded(x, y, w, 20, 10, rgba(0xffcf3f, 240));
            let (ax, ay) = ((x + 13) as f32, (y + 10) as f32);
            if up {
                triangle((ax - 5.0, ay + 3.0), (ax + 5.0, ay + 3.0), (ax, ay - 4.0), rgb(0x4a3000));
            } else {
                triangle((ax - 5.0, ay - 3.0), (ax + 5.0, ay - 3.0), (ax, ay + 4.0), rgb(0x4a3000));
            }
            self.text.draw(&words, (x + 24) as f32, (y + 3) as f32, 12.0, Weight::Bold, rgb(0x4a3000));
        }
    }

    fn draw_bar(&mut self) {
        rect(0, 0, W, BAR_H, rgba(NIGHT, 228));
        let lang = self.lang;
        let title = lang.s("牛马办公室", "Bud Office");
        let mut x = 10.0 + self.text.draw(title, 10.0, 4.0, 15.0, Weight::Bold, rgb(0xffcf3f)) + 14.0;
        let chips = [
            (State::Working, "工作中", "Working"),
            (State::Waiting, "等你", "Need you"),
            (State::Done, "完成", "Done"),
            (State::Failed, "失败", "Failed"),
        ];
        for (state, zh, en) in chips {
            let n = if state == State::Done {
                self.office.agents.iter().filter(|a| a.state == State::Done && a.unread && a.leaving.is_none()).count()
            } else {
                self.office.count(state)
            };
            if n == 0 {
                continue;
            }
            let words = format!("{} {n}", lang.s(zh, en));
            let w = self.text.width(&words, 12.0, Weight::Bold) + 24.0;
            rounded(x as i32, 5, w as i32, 16, 8, fade(state_color(state), 0.25));
            disc(x + 9.0, 13.0, 3.5, state_color(state));
            self.text.draw(&words, x + 16.0, 6.0, 12.0, Weight::Bold, rgb(CREAM));
            x += w + 6.0;
        }
        let lobby = self.office.lobby();
        if lobby > 0 {
            let words = match lang {
                Lang::Zh => format!("+{lobby} 排队"),
                Lang::En => format!("+{lobby} queued"),
            };
            self.text.draw(&words, x, 6.0, 12.0, Weight::Bold, rgb(0xb9b2c4));
        }
        let hour = self.hour();
        let clock = format!("{:02}:{:02}", hour as u32, (hour.fract() * 60.0) as u32);
        let right = (W - 10) as f32;
        let cw = self.text.right(&clock, right, 4.0, 15.0, Weight::Bold, rgb(CREAM));
        let edge = right - cw - 10.0;
        if self.server_error.is_some() || self.address.hosts.is_empty() {
            let words = if self.server_error.is_some() {
                lang.s("服务未启动", "No server")
            } else {
                lang.s("未联网", "Offline")
            };
            self.text.right(words, edge, 6.0, 12.0, Weight::Bold, rgb(0xff6b6b));
        } else {
            disc(edge - 3.0, 13.0, 3.5, rgb(0x7fd98b));
        }
    }

    /// A button cap on the hint bar; returns its width.
    fn key(&mut self, label: &str, x: f32) -> f32 {
        let w = (self.text.width(label, 12.0, Weight::Bold) + 10.0).max(18.0);
        rounded(x as i32, HINT_Y + 4, w as i32, 16, 5, rgb(CREAM));
        self.text.center(label, x + w / 2.0, (HINT_Y + 5) as f32, 12.0, Weight::Bold, rgb(0x2a1f2c));
        w
    }

    fn draw_hints(&mut self) {
        rect(0, HINT_Y, W, H - HINT_Y, rgba(NIGHT, 228));
        let lang = self.lang;
        let pending = self.office.pending().len();
        let todo = if pending > 0 {
            format!("{} {pending}", lang.s("待处理", "To do"))
        } else {
            lang.s("待处理", "To do").to_string()
        };
        let items: Vec<(&str, String)> = match self.panel {
            Panel::None => vec![
                ("A", lang.s("详情", "Details").into()),
                ("X", todo),
                ("Y", lang.s("换场景", "Scene").into()),
                ("L/R", lang.s("换音乐", "Music").into()),
                ("START", lang.s("设置", "Menu").into()),
            ],
            Panel::Detail(_) => vec![("↕", lang.s("切换", "Next").into()), ("B", lang.s("返回", "Back").into())],
            Panel::Pending(_) => vec![("A", lang.s("查看", "Open").into()), ("B", lang.s("返回", "Back").into())],
            Panel::Menu(_) => vec![
                ("↔", lang.s("调整", "Change").into()),
                ("A", lang.s("确定", "OK").into()),
                ("B", lang.s("返回", "Back").into()),
            ],
            Panel::Pairing | Panel::About => vec![("B", lang.s("返回", "Back").into())],
        };
        let mut x = 10.0;
        for (key, words) in items {
            x += self.key(key, x) + 5.0;
            x += self.text.draw(&words, x, (HINT_Y + 4) as f32, 14.0, Weight::Regular, rgb(CREAM)) + 16.0;
        }
    }

    fn draw_toasts(&mut self) {
        let toasts = self.toasts.clone();
        for (i, (words, until)) in toasts.iter().enumerate() {
            let alpha = ((until - self.t) as f32 * 2.0).min(1.0);
            let w = self.text.width(words, 15.0, Weight::Bold).ceil() as i32 + 28;
            let y = BAR_H + 8 + i as i32 * 30;
            rounded(W / 2 - w / 2, y, w, 26, 13, rgba(0x2a1f2c, (235.0 * alpha) as u8));
            self.text.center(
                words,
                (W / 2) as f32,
                (y + 4) as f32,
                15.0,
                Weight::Bold,
                rgba(0xffcf3f, (255.0 * alpha) as u8),
            );
        }
    }

    /// A cream card over the dimmed office, with a title tab.
    fn card(&mut self, x: i32, y: i32, w: i32, h: i32, title: &str) {
        rect(0, BAR_H, W, HINT_Y - BAR_H, rgba(0x140c10, 140));
        rounded(x + 3, y + 5, w, h, 12, rgba(0x000000, 70));
        rounded(x - 3, y - 3, w + 6, h + 6, 14, rgb(FRAME_BROWN));
        rounded(x, y, w, h, 11, rgb(CARD));
        let tw = self.text.width(title, 15.0, Weight::Bold).ceil() as i32 + 28;
        rounded(x + 16, y - 13, tw, 26, 9, rgb(FRAME_BROWN));
        self.text.draw(title, (x + 30) as f32, (y - 9) as f32, 15.0, Weight::Bold, rgb(CREAM));
    }

    /// A soft coloured label; returns its width.
    fn chip(&mut self, words: &str, x: f32, y: f32, ink: Color) -> f32 {
        let w = self.text.width(words, 12.0, Weight::Bold) + 18.0;
        rounded(x as i32, y as i32, w as i32, 20, 10, fade(ink, 0.15));
        self.text.draw(words, x + 9.0, y + 3.0, 12.0, Weight::Bold, ink);
        w
    }

    fn state_words(&self, agent: &Agent) -> String {
        let lang = self.lang;
        let word = match agent.state {
            State::Idle => lang.s("空闲", "Idle"),
            State::Working => lang.s("工作中", "Working"),
            State::Waiting => lang.s("等你处理", "Needs you"),
            State::Done => lang.s("本轮完成", "Done"),
            State::Failed => lang.s("失败了", "Failed"),
            State::Unknown => lang.s("状态未知", "Status unknown"),
        };
        let minutes = ((self.t - agent.since) / 60.0) as u64;
        let since = match (lang, minutes) {
            (Lang::Zh, 0) => "刚刚".to_string(),
            (Lang::Zh, m) if m < 60 => format!("{m} 分钟"),
            (Lang::Zh, m) => format!("{} 小时", m / 60),
            (Lang::En, 0) => "just now".to_string(),
            (Lang::En, m) if m < 60 => format!("{m} min"),
            (Lang::En, m) => format!("{} h", m / 60),
        };
        format!("{word} · {since}")
    }

    fn draw_detail(&mut self, id: u64) {
        let Some(agent) = self.office.get(id).cloned() else { return };
        let (x, y, w, h) = (36, 54, 568, 388);
        let title = format!("{} · {}", agent.kind.label(), agent.computer_name);
        let title = self.text.fit(&title, 420.0, 15.0, Weight::Bold);
        self.card(x, y, w, h, &title);
        rounded(x + 18, y + 28, 124, 164, 12, fade(state_color(agent.state), 0.3));
        let anim = match agent.state {
            State::Working => Anim::FrontType,
            State::Done if agent.unread => Anim::Dance,
            State::Waiting => Anim::Alert,
            _ => Anim::FrontIdle,
        };
        let frame = (self.t * 5.0) as usize % 4;
        self.sprites.draw_scaled(agent.sprite, anim, frame, x + 18 + 62 - FRAME_W, y + 28 + 22, 2);
        let tx = (x + 160) as f32;
        let mut ty = (y + 30) as f32;
        let words = self.state_words(&agent);
        let cw = self.chip(&words, tx, ty, state_ink(agent.state));
        if !agent.project.is_empty() {
            let project = self.text.fit(&agent.project, 180.0, 12.0, Weight::Bold);
            self.chip(&project, tx + cw + 8.0, ty, rgb(MUTED));
        }
        ty += 30.0;
        let stats = match self.lang {
            Lang::Zh => format!("第 {} 轮 · 工具 {} 次 · 帮手 {}", agent.turns, agent.tools, agent.subagents),
            Lang::En => format!("Turn {} · {} tools · {} helpers", agent.turns, agent.tools, agent.subagents),
        };
        self.text.draw(&stats, tx, ty, 14.0, Weight::Regular, rgb(MUTED));
        ty += 22.0;
        let width = (x + w - 20) as f32 - tx;
        if let Some(activity) = &agent.activity {
            let label = self.lang.s("最近 ", "Now ");
            let lw = self.text.draw(label, tx, ty, 14.0, Weight::Bold, rgb(INK));
            let line = self.text.fit(activity, width - lw, 14.0, Weight::Regular);
            self.text.draw(&line, tx + lw, ty, 14.0, Weight::Regular, rgb(INK));
            ty += 22.0;
        }
        ty += 6.0;
        let lang = self.lang;
        let sections: Vec<(&str, Option<String>, Color, usize)> = vec![
            (lang.s("等你确认", "Waiting for you"), agent.waiting.clone(), state_ink(State::Waiting), 3),
            (lang.s("任务", "Task"), agent.prompt.clone(), rgb(INK), 3),
            (
                lang.s("出错", "Error"),
                if agent.state == State::Failed { agent.error.clone() } else { None },
                state_ink(State::Failed),
                3,
            ),
            (lang.s("回复", "Reply"), agent.reply.clone(), rgb(INK), 6),
        ];
        let bottom = (y + h - 14) as f32;
        let start = ty;
        for (label, body, color, lines) in sections {
            let Some(body) = body.filter(|b| !b.trim().is_empty()) else { continue };
            if ty > bottom - 40.0 {
                break;
            }
            rect(tx as i32, ty as i32 + 2, 3, 14, color);
            self.text.draw(label, tx + 9.0, ty, 14.0, Weight::Bold, rgb(INK));
            ty += 21.0;
            let room = ((bottom - ty) / 19.0).max(1.0) as usize;
            for line in self.text.wrap(&body, width, 14.0, Weight::Regular, lines.min(room)) {
                self.text.draw(&line, tx, ty, 14.0, Weight::Regular, color);
                ty += 19.0;
            }
            ty += 8.0;
        }
        if ty == start {
            let empty = if agent.turns > 0 {
                lang.s("当前会话没有可显示的任务内容。", "Task text is unavailable for this session.")
            } else {
                lang.s("还没有任务。", "No task yet.")
            };
            self.text.draw(empty, tx, ty, 14.0, Weight::Regular, rgb(MUTED));
        }
    }

    fn draw_pending(&mut self, sel: usize) {
        let (x, y, w, h) = (36, 54, 568, 388);
        let title = self.lang.s("等你处理", "Needs you").to_string();
        self.card(x, y, w, h, &title);
        let list = self.office.pending();
        if list.is_empty() {
            let words = self.lang.s("没有要你处理的事，喝杯咖啡吧。", "Nothing needs you. Have a coffee.");
            self.text.center(words, (W / 2) as f32, (y + 170) as f32, 17.0, Weight::Regular, rgb(MUTED));
            return;
        }
        let rows = 5usize;
        let first = sel.saturating_sub(rows - 1);
        for (i, id) in list.iter().enumerate().skip(first).take(rows) {
            let Some(agent) = self.office.get(*id).cloned() else { continue };
            let ry = y + 22 + (i - first) as i32 * 72;
            if i == sel {
                rounded(x + 10, ry, w - 20, 66, 10, rgb(0xf1e2c8));
                rounded(x + 10, ry + 10, 4, 46, 2, rgb(0xd9a23a));
            }
            rounded(x + 22, ry + 6, 44, 54, 8, fade(state_color(agent.state), 0.3));
            self.sprites.draw(agent.sprite, Anim::FrontIdle, 0, x + 27, ry + 2, rgb(0xffffff));
            let place = if agent.project.is_empty() { agent.computer_name.clone() } else { agent.project.clone() };
            let name = format!("{} · {}", agent.kind.short(), place);
            let name = self.text.fit(&name, 250.0, 15.0, Weight::Bold);
            self.text.draw(&name, (x + 80) as f32, (ry + 10) as f32, 15.0, Weight::Bold, rgb(INK));
            let words = self.state_words(&agent);
            let cw = self.text.width(&words, 12.0, Weight::Bold) + 18.0;
            self.chip(&words, (x + w - 22) as f32 - cw, (ry + 8) as f32, state_ink(agent.state));
            let gist = match agent.state {
                State::Waiting => agent.waiting.clone(),
                State::Failed => agent.error.clone(),
                _ => agent.reply.clone().or(agent.prompt.clone()),
            }
            .unwrap_or_default();
            let gist = self.text.fit(&gist.replace('\n', "  "), (w - 110) as f32, 14.0, Weight::Regular);
            self.text.draw(&gist, (x + 80) as f32, (ry + 36) as f32, 14.0, Weight::Regular, rgb(MUTED));
        }
    }

    fn draw_menu(&mut self, sel: usize) {
        let (x, y, w, h) = (150, 62, 340, 368);
        let title = self.lang.s("设置", "Settings").to_string();
        self.card(x, y, w, h, &title);
        let lang = self.lang;
        let s = self.settings.clone();
        let scene = &SCENES[catalog::scene_index(&s.scene)];
        let track = &MUSIC[catalog::track_index(&s.music)];
        let items: [(&str, String); MENU_ITEMS] = [
            (lang.s("场景", "Scene"), lang.s(scene.zh, scene.en).into()),
            (lang.s("音乐", "Music"), lang.s(track.zh, track.en).into()),
            (lang.s("音乐音量", "Music volume"), format!("{}%", s.music_volume)),
            (lang.s("音效音量", "Effects volume"), format!("{}%", s.sfx_volume)),
            (
                lang.s("提示语音", "Voice cues"),
                lang.s(if s.voice { "开" } else { "关" }, if s.voice { "On" } else { "Off" }).into(),
            ),
            (
                lang.s("多久算状态未知", "Unknown after"),
                match lang {
                    Lang::Zh => format!("{} 分钟", s.stale_minutes),
                    Lang::En => format!("{} min", s.stale_minutes),
                },
            ),
            (lang.s("连接电脑", "Connect computers"), String::new()),
            (lang.s("关于", "About"), String::new()),
        ];
        for (i, (label, value)) in items.iter().enumerate() {
            let ry = y + 24 + i as i32 * 37;
            if i == sel {
                rounded(x + 10, ry, w - 20, 32, 8, rgb(0xf1e2c8));
                rounded(x + 10, ry + 7, 4, 18, 2, rgb(0xd9a23a));
            }
            if i == 6 || i == 8 {
                rect(x + 22, ry - 3, w - 44, 1, rgb(0xe8dcc8));
            }
            self.text.draw(label, (x + 24) as f32, (ry + 7) as f32, 14.0, Weight::Regular, rgb(INK));
            let right = (x + w - 24) as f32;
            if i <= 5 {
                let value = self.text.fit(value, 150.0, 14.0, Weight::Bold);
                let color = if i == sel { rgb(0xb07a10) } else { rgb(MUTED) };
                if i == sel {
                    triangle(
                        (right - 6.0, (ry + 11) as f32),
                        (right - 6.0, (ry + 21) as f32),
                        (right, (ry + 16) as f32),
                        color,
                    );
                    let vw = self.text.right(&value, right - 12.0, (ry + 7) as f32, 14.0, Weight::Bold, color);
                    let lx = right - 18.0 - vw;
                    triangle((lx, (ry + 11) as f32), (lx, (ry + 21) as f32), (lx - 6.0, (ry + 16) as f32), color);
                } else {
                    self.text.right(&value, right, (ry + 7) as f32, 14.0, Weight::Bold, color);
                }
            } else if i < 8 {
                triangle(
                    (right - 6.0, (ry + 11) as f32),
                    (right - 6.0, (ry + 21) as f32),
                    (right, (ry + 16) as f32),
                    rgb(MUTED),
                );
            }
        }
    }

    fn draw_pairing(&mut self) {
        let (x, y, w, h) = (56, 54, 528, 388);
        let title = self.lang.s("连接电脑", "Connect computers").to_string();
        self.card(x, y, w, h, &title);
        let lang = self.lang;
        let (tx, width) = ((x + 28) as f32, (w - 56) as f32);
        let mut ty = (y + 32) as f32;
        if let Some(error) = self.server_error.clone() {
            for line in self.text.wrap(&error, width, 17.0, Weight::Regular, 5) {
                self.text.draw(&line, tx, ty, 17.0, Weight::Regular, state_ink(State::Failed));
                ty += 24.0;
            }
            return;
        }
        if self.address.hosts.is_empty() {
            let words = lang.s(
                "掌机还没有联网。先在启动器的「设置 → Wi-Fi」连上和电脑相同的网络，再回到这里。",
                "The handheld is offline. Join the same Wi-Fi as your computer in the Launcher's Settings → Wi-Fi, then come back.",
            );
            for line in self.text.wrap(words, width, 17.0, Weight::Regular, 5) {
                self.text.draw(&line, tx, ty, 17.0, Weight::Regular, rgb(INK));
                ty += 24.0;
            }
            return;
        }
        let step = |app: &mut App, n: &str, words: &str, ty: f32| {
            disc(tx + 10.0, ty + 10.0, 10.0, rgb(FRAME_BROWN));
            app.text.center(n, tx + 10.0, ty + 1.0, 15.0, Weight::Bold, rgb(CREAM));
            app.text.draw(words, tx + 30.0, ty + 1.0, 15.0, Weight::Bold, rgb(INK));
        };
        step(self, "1", lang.s("电脑和掌机连同一个网络", "Put the computer on the same network"), ty);
        ty += 38.0;
        step(self, "2", lang.s("在电脑浏览器打开", "On the computer, open this in a browser"), ty);
        ty += 28.0;
        let port = self.address.port;
        let urls: Vec<String> = self.address.hosts.iter().take(2).map(|h| format!("http://{h}:{port}")).collect();
        for (i, url) in urls.iter().enumerate() {
            let (size, weight, color) =
                if i == 0 { (20.0, Weight::Bold, rgb(0x2f6fb0)) } else { (14.0, Weight::Regular, rgb(MUTED)) };
            let line = self.text.fit(url, width - 30.0, size, weight);
            self.text.draw(&line, tx + 30.0, ty, size, weight, color);
            ty += if i == 0 { 28.0 } else { 22.0 };
        }
        ty += 12.0;
        step(self, "3", lang.s("输入配对码", "Enter the pairing code"), ty);
        ty += 32.0;
        let code = self.shared.lock().unwrap().code.clone();
        let spaced = format!("{}  {}", &code[..3], &code[3..]);
        rounded(x + w / 2 - 120, ty as i32, 240, 58, 12, rgb(0xf1e2c8));
        self.text.center(&spaced, (x + w / 2) as f32, ty + 9.0, 34.0, Weight::Bold, rgb(INK));
        let count = self.shared.lock().unwrap().config.computers.len();
        let status = match lang {
            Lang::Zh if count == 0 => "还没有连接电脑".to_string(),
            Lang::Zh => format!("已添加 {count} 台电脑"),
            Lang::En if count == 0 => "No computers yet".to_string(),
            Lang::En => format!("{count} computer(s) added"),
        };
        self.text.center(&status, (x + w / 2) as f32, (y + h - 30) as f32, 14.0, Weight::Regular, rgb(MUTED));
    }

    fn draw_about(&mut self) {
        let (x, y, w, h) = (56, 54, 528, 388);
        let version = option_env!("GIZLET_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        let title = format!("{} {version}", self.lang.s("牛马办公室", "Bud Office"));
        self.card(x, y, w, h, &title);
        let lang = self.lang;
        let lines = [
            lang.s(
                "人物、家具和房间：为本应用绘制的像素画（CC0）",
                "Characters, furniture and rooms: pixel art made for this app (CC0)",
            ),
            lang.s(
                "字体：Lato（OFL），Droid Sans Fallback（Apache 2.0）",
                "Fonts: Lato (OFL), Droid Sans Fallback (Apache 2.0)",
            ),
            lang.s(
                "音乐：Kimiko Ishizaka《开放哥德堡变奏曲》（CC0）",
                "Music: Kimiko Ishizaka, The Open Goldberg Variations (CC0)",
            ),
            lang.s(
                "音乐：OatCog、Yoiyami 和 FreePD 曲库（CC0）",
                "Music: OatCog, Yoiyami and the FreePD library (CC0)",
            ),
            lang.s(
                "音效：Kenney、Anonimski、alegemaate、OwlStorm、SkyRaeVoicing（CC0）",
                "Effects: Kenney, Anonimski, alegemaate, OwlStorm, SkyRaeVoicing (CC0)",
            ),
            "github.com/gizlet/bud-office",
        ];
        let mut ty = (y + 34) as f32;
        for line in lines {
            for part in self.text.wrap(line, (w - 56) as f32, 14.0, Weight::Regular, 2) {
                self.text.draw(&part, (x + 28) as f32, ty, 14.0, Weight::Regular, rgb(INK));
                ty += 20.0;
            }
            ty += 10.0;
        }
    }

    /// Plays the scripted demo office used for screenshots and trying the
    /// app without a paired computer.
    pub fn demo_step(&mut self, before: f64, after: f64) {
        let ev = |computer: &str, kind, session: &str, cwd: &str, turn: &str, action| Event {
            computer: computer.into(),
            agent: kind,
            session: session.into(),
            cwd: Some(cwd.into()),
            turn: Some(turn.into()),
            action,
        };
        let tool = |name: &str, summary: &str| Action::Tool {
            name: name.into(),
            summary: summary.into(),
            after: false,
            id: None,
        };
        let script: Vec<(f64, Event, &str)> = vec![
            (0.2, ev("m", AgentKind::Codex, "s1", "/Users/me/gizlet/os", "t1", Action::Prompt("修复 CI 里失败的启动测试".into())), "MacBook"),
            (0.9, ev("m", AgentKind::Claude, "s2", "/Users/me/web/landing", "t1", Action::Prompt("Write the release notes for 0.1.0".into())), "MacBook"),
            (1.6, ev("w", AgentKind::Codex, "s3", "C:\\code\\shop-app", "t1", Action::Prompt("给登录页加上暗色模式".into())), "Windows PC"),
            (2.3, ev("w", AgentKind::Claude, "s4", "C:\\code\\api", "t1", Action::Prompt("Refactor the payment service".into())), "Windows PC"),
            (3.0, ev("m", AgentKind::Codex, "s5", "/Users/me/gizlet/bud-office", "t1", Action::Prompt("把版本号改成 0.1.0 并更新 README".into())), "MacBook"),
            (3.7, ev("m", AgentKind::Claude, "s6", "/Users/me/notes", "t1", Action::Prompt("整理这周的会议纪要".into())), "MacBook"),
            (5.0, ev("m", AgentKind::Codex, "s1", "/Users/me/gizlet/os", "t1", tool("Bash", "bazel test //targets/sd_image/...")), "MacBook"),
            (6.0, ev("w", AgentKind::Codex, "s3", "C:\\code\\shop-app", "t1", tool("apply_patch", "src/theme.css")), "Windows PC"),
            (7.5, ev("m", AgentKind::Codex, "s5", "/Users/me/gizlet/bud-office", "t1", Action::SubagentStart), "MacBook"),
            (9.0, ev("w", AgentKind::Codex, "s3", "C:\\code\\shop-app", "t1", Action::NeedsYou { tool: Some("Bash".into()), call: "git push origin dark-mode".into(), id: None, text: "推送分支到远端\ngit push origin dark-mode".into() }), "Windows PC"),
            (10.0, ev("m", AgentKind::Claude, "s2", "/Users/me/web/landing", "t1", Action::Done(Some(concat!(
                "Release notes 已写入 CHANGELOG.md。\u{9e92}麟 café 场景、离线音乐和安装步骤已经验证。",
                " On a 640×480 handheld, the long mixed-language reply wraps while keeping the full path together where possible. ",
                "夜班交接还包括升级前的备份说明、下载校验和重启后的检查步骤。"
            ).into()))), "MacBook"),
            (11.0, ev("w", AgentKind::Claude, "s4", "C:\\code\\api", "t1", Action::Failed("API Error: Rate limit reached".into())), "Windows PC"),
            (12.0, ev("m", AgentKind::Codex, "s1", "/Users/me/gizlet/os", "t1", tool("Bash", "bazel test //targets/sd_image/gameconsole/r36s:boot_test")), "MacBook"),
        ];
        for (at, event, name) in script {
            if at > before && at <= after {
                self.apply(event, name);
            }
        }
    }
}
