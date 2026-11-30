//! Who is in the office and what each one is doing.
//!
//! Every agent session is one character at one desk. Hook events move it
//! between states, and each change produces a cue the screen turns into a
//! sound and an animation. Hook scripts run in the background, so events can
//! arrive slightly out of order; the rules here keep a late tool event from
//! undoing a finished turn or an approval request.

use crate::config::AgentKind;
use crate::hooks::{Action, Event};

pub const DESKS: usize = 24;
pub const SPRITES: usize = crate::sprites::COUNT;
/// Seconds a character takes to walk out before it is removed.
pub const LEAVE_SECONDS: f64 = 5.0;
/// Idle sessions leave after this long without events.
const IDLE_LEAVE_SECONDS: f64 = 3.0 * 3600.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// In the office, no turn running.
    Idle,
    Working,
    /// Waiting for the user to approve something.
    Waiting,
    Done,
    Failed,
    /// Was busy, but no events came for a while.
    Unknown,
}

impl State {
    /// Whether the agent is in the middle of a turn.
    pub fn busy(self) -> bool {
        matches!(self, State::Working | State::Waiting)
    }
}

/// A tool call waiting for approval: matched by its id once known, by its
/// tool and input otherwise.
#[derive(Clone, Debug)]
struct Asked {
    tool: String,
    call: String,
    id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: u64,
    pub computer: String,
    pub computer_name: String,
    pub kind: AgentKind,
    pub session: String,
    /// The last part of the working directory.
    pub project: String,
    pub sprite: usize,
    pub desk: Option<usize>,
    pub state: State,
    pub since: f64,
    pub last_event: f64,
    pub arrived: f64,
    pub prompt: Option<String>,
    pub activity: Option<String>,
    pub waiting: Option<String>,
    pub reply: Option<String>,
    pub error: Option<String>,
    pub turns: u32,
    pub tools: u32,
    pub subagents: u32,
    /// Finished, failed or waiting and not yet looked at.
    pub unread: bool,
    /// When the character started walking out.
    pub leaving: Option<f64>,
    /// The latest turn, when the agent names its turns, and whether its
    /// work began (its first event may overtake its prompt).
    current_turn: Option<String>,
    started_turn: Option<String>,
    /// Turns that a later one replaced: their late events change nothing.
    past_turns: Vec<String>,
    finished_turn: Option<String>,
    finished_at: f64,
    asked: Option<Asked>,
    asked_at: f64,
    /// Tool calls started and not yet reported back: id, tool, input.
    running: Vec<(Option<String>, String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Arrived(u64),
    Started(u64),
    Tool(u64),
    Spawned(u64),
    NeedsYou(u64),
    Done(u64),
    Failed(u64),
    Stopped(u64),
    Unknown(u64),
    Leaving(u64),
}

#[derive(Default)]
pub struct Office {
    pub agents: Vec<Agent>,
    next_id: u64,
}

fn project_of(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or(trimmed).to_string()
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

impl Office {
    pub fn get(&self, id: u64) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Agent> {
        self.agents.iter_mut().find(|a| a.id == id)
    }

    pub fn at_desk(&self, desk: usize) -> Option<&Agent> {
        self.agents.iter().find(|a| a.desk == Some(desk))
    }

    /// Agents without a desk, waiting in the lobby.
    pub fn lobby(&self) -> usize {
        self.agents.iter().filter(|a| a.desk.is_none() && a.leaving.is_none()).count()
    }

    fn free_desk(&self) -> Option<usize> {
        (0..DESKS).find(|d| self.at_desk(*d).is_none())
    }

    fn free_sprite(&self, session: &str) -> usize {
        let start = (hash(session) % SPRITES as u64) as usize;
        (0..SPRITES)
            .map(|i| (start + i) % SPRITES)
            .find(|s| !self.agents.iter().any(|a| a.sprite == *s && a.leaving.is_none()))
            .unwrap_or(start)
    }

    fn find(&self, event: &Event) -> Option<usize> {
        self.agents
            .iter()
            .position(|a| a.computer == event.computer && a.kind == event.agent && a.session == event.session)
    }

    /// Applies one event at time `now` (seconds).
    pub fn apply(&mut self, event: Event, computer_name: &str, now: f64) -> Vec<Cue> {
        let mut cues = Vec::new();
        let index = match self.find(&event) {
            Some(i) => i,
            None if event.action == Action::Leave => return cues,
            None => {
                self.next_id += 1;
                let agent = Agent {
                    id: self.next_id,
                    computer: event.computer.clone(),
                    computer_name: computer_name.to_string(),
                    kind: event.agent,
                    session: event.session.clone(),
                    project: String::new(),
                    sprite: self.free_sprite(&event.session),
                    desk: self.free_desk(),
                    state: State::Idle,
                    since: now,
                    last_event: now,
                    arrived: now,
                    prompt: None,
                    activity: None,
                    waiting: None,
                    reply: None,
                    error: None,
                    turns: 0,
                    tools: 0,
                    subagents: 0,
                    unread: false,
                    leaving: None,
                    current_turn: None,
                    started_turn: None,
                    past_turns: Vec::new(),
                    finished_turn: None,
                    finished_at: f64::NEG_INFINITY,
                    asked: None,
                    asked_at: f64::NEG_INFINITY,
                    running: Vec::new(),
                };
                cues.push(Cue::Arrived(agent.id));
                self.agents.push(agent);
                self.agents.len() - 1
            }
        };
        let agent = &mut self.agents[index];
        let id = agent.id;
        agent.computer_name = computer_name.to_string();
        agent.last_event = now;
        if let Some(cwd) = &event.cwd {
            agent.project = project_of(cwd);
        }
        if agent.leaving.is_some() {
            match event.action {
                // The session came back before its character left.
                Action::Arrive | Action::Prompt(_) => agent.leaving = None,
                // Hooks of the ended session that arrive late.
                _ => return cues,
            }
        }
        let set = |agent: &mut Agent, state: State| {
            if agent.state != state {
                agent.state = state;
                agent.since = now;
            }
        };
        let turn_event = matches!(
            event.action,
            Action::Prompt(_)
                | Action::Tool { .. }
                | Action::NeedsYou { .. }
                | Action::Done(_)
                | Action::Failed(_)
                | Action::Interrupted
        );
        if let Some(turn) = event.turn.as_ref().filter(|_| turn_event) {
            if agent.past_turns.contains(turn) {
                // A hook of an earlier turn that arrives after the next one began.
                return cues;
            }
            if agent.current_turn.as_ref() != Some(turn) {
                if let Some(old) = agent.current_turn.replace(turn.clone()) {
                    agent.past_turns.push(old);
                    if agent.past_turns.len() > 16 {
                        agent.past_turns.remove(0);
                    }
                }
            }
        }
        let begin = |agent: &mut Agent, cues: &mut Vec<Cue>| {
            agent.turns += 1;
            agent.prompt = None;
            agent.activity = None;
            agent.waiting = None;
            agent.reply = None;
            agent.error = None;
            agent.unread = false;
            agent.finished_turn = None;
            agent.finished_at = f64::NEG_INFINITY;
            agent.started_turn = event.turn.clone();
            agent.asked = None;
            agent.running.clear();
            set(agent, State::Working);
            cues.push(Cue::Started(id));
        };
        // The first event of a new turn may arrive before its prompt.
        if turn_event
            && !matches!(event.action, Action::Prompt(_))
            && event.turn.is_some()
            && agent.started_turn != event.turn
        {
            begin(agent, &mut cues);
        }
        let finished_this_turn = agent.finished_turn.is_some() && agent.finished_turn == event.turn;
        match event.action {
            Action::Arrive => {}
            Action::Prompt(prompt) => {
                // The prompt of a turn whose work already began only adds its text.
                if event.turn.is_none() || agent.started_turn != event.turn {
                    begin(agent, &mut cues);
                }
                if !prompt.is_empty() {
                    agent.prompt = Some(prompt);
                }
            }
            Action::Observe(activity) => agent.activity = Some(activity),
            Action::Active => {
                if agent.state == State::Unknown {
                    set(agent, State::Working);
                }
            }
            Action::Tool { name, summary, after, id: call_id } => {
                // A late tool event of a finished turn changes nothing.
                let late = finished_this_turn || (event.turn.is_none() && now - agent.finished_at < 2.0);
                // A tool that started before the turn failed may report
                // afterwards; only a new tool means the agent went on.
                if late || (agent.state == State::Failed && after) {
                    return cues;
                }
                let is_call = |(i, n, s): &(Option<String>, String, String)| match (i, &call_id) {
                    (Some(i), Some(id)) => i == id,
                    _ => *n == name && *s == summary,
                };
                if !after {
                    agent.tools += 1;
                    agent.running.push((call_id.clone(), name.clone(), summary.clone()));
                    if agent.running.len() > 32 {
                        agent.running.remove(0);
                    }
                } else if let Some(i) = agent.running.iter().position(is_call) {
                    agent.running.remove(i);
                }
                agent.activity = Some(if summary.is_empty() { name.clone() } else { format!("{name} · {summary}") });
                // Calls start just before or just after an approval request,
                // and other calls running alongside may finish meanwhile;
                // only the asked call reporting back means the user answered.
                let asked_call = agent.asked.as_mut().is_some_and(|asked| {
                    let this = match (&asked.id, &call_id) {
                        (Some(a), Some(b)) => a == b,
                        _ => asked.tool == name && asked.call == summary,
                    };
                    if this && asked.id.is_none() {
                        asked.id = call_id.clone();
                    }
                    this
                });
                let same_request =
                    agent.state == State::Waiting && if after { !asked_call } else { now - agent.asked_at < 1.5 };
                if !same_request {
                    if agent.state != State::Working {
                        agent.waiting = None;
                        set(agent, State::Working);
                    }
                    if !after {
                        cues.push(Cue::Tool(id));
                    }
                }
            }
            Action::NeedsYou { tool, call, id: call_id, text } => {
                // A request that arrives just after its turn ended (told by
                // its id, or by time when the agent does not name turns).
                if finished_this_turn || (event.turn.is_none() && now - agent.finished_at < 2.0) {
                    return cues;
                }
                agent.asked_at = now;
                if let Some(tool) = tool {
                    let id = call_id.or_else(|| {
                        agent
                            .running
                            .iter()
                            .rev()
                            .find(|(_, n, s)| *n == tool && *s == call)
                            .and_then(|(i, _, _)| i.clone())
                    });
                    agent.asked = Some(Asked { tool, call, id });
                }
                agent.waiting = Some(text);
                agent.unread = true;
                if agent.state != State::Waiting {
                    set(agent, State::Waiting);
                    cues.push(Cue::NeedsYou(id));
                }
            }
            Action::Done(reply) => {
                agent.finished_turn = event.turn.clone();
                agent.finished_at = now;
                if reply.is_some() {
                    agent.reply = reply;
                }
                agent.waiting = None;
                agent.unread = true;
                set(agent, State::Done);
                cues.push(Cue::Done(id));
            }
            Action::Failed(error) => {
                if finished_this_turn && agent.state == State::Done {
                    return cues;
                }
                agent.error = Some(error);
                agent.waiting = None;
                agent.unread = true;
                if agent.state != State::Failed {
                    set(agent, State::Failed);
                    cues.push(Cue::Failed(id));
                }
            }
            Action::Interrupted => {
                agent.finished_turn = event.turn.clone();
                agent.finished_at = now;
                agent.waiting = None;
                set(agent, State::Idle);
                cues.push(Cue::Stopped(id));
            }
            Action::SubagentStart => {
                agent.subagents += 1;
                cues.push(Cue::Spawned(id));
            }
            Action::SubagentStop => agent.subagents = agent.subagents.saturating_sub(1),
            Action::Leave => {
                if agent.leaving.is_none() {
                    agent.leaving = Some(now);
                    cues.push(Cue::Leaving(id));
                }
            }
        }
        cues
    }

    /// Time passing: busy agents without news become unknown, idle ones go
    /// home, and characters that walked out are removed.
    pub fn tick(&mut self, now: f64, stale_seconds: f64) -> Vec<Cue> {
        let mut cues = Vec::new();
        for agent in &mut self.agents {
            if agent.leaving.is_some() {
                continue;
            }
            let quiet = now - agent.last_event;
            if agent.state.busy() && quiet > stale_seconds {
                agent.state = State::Unknown;
                agent.since = now;
                cues.push(Cue::Unknown(agent.id));
            } else if !agent.state.busy() && quiet > IDLE_LEAVE_SECONDS {
                agent.leaving = Some(now);
                cues.push(Cue::Leaving(agent.id));
            }
        }
        let before = self.agents.len();
        self.agents.retain(|a| a.leaving.is_none_or(|t| now - t < LEAVE_SECONDS));
        if self.agents.len() != before {
            // Freed desks go to whoever waits in the lobby, earliest first.
            let mut waiting: Vec<usize> = (0..self.agents.len()).filter(|i| self.agents[*i].desk.is_none()).collect();
            waiting.sort_by(|a, b| self.agents[*a].arrived.total_cmp(&self.agents[*b].arrived));
            for i in waiting {
                if let Some(desk) = self.free_desk() {
                    self.agents[i].desk = Some(desk);
                }
            }
        }
        cues
    }

    /// Agents that need the user: waiting first, then failed, then finished
    /// and unread, newest first within each.
    pub fn pending(&self) -> Vec<u64> {
        let rank = |a: &Agent| match a.state {
            State::Waiting => Some(0),
            State::Failed if a.unread => Some(1),
            State::Done if a.unread => Some(2),
            _ => None,
        };
        let mut list: Vec<&Agent> = self.agents.iter().filter(|a| a.leaving.is_none() && rank(a).is_some()).collect();
        list.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b.since.total_cmp(&a.since)));
        list.into_iter().map(|a| a.id).collect()
    }

    pub fn count(&self, state: State) -> usize {
        self.agents.iter().filter(|a| a.leaving.is_none() && a.state == state).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(session: &str, turn: Option<&str>, action: Action) -> Event {
        Event {
            computer: "c1".into(),
            agent: AgentKind::Codex,
            session: session.into(),
            cwd: Some("/Users/me/Repos/os".into()),
            turn: turn.map(Into::into),
            action,
        }
    }

    fn ask(tool: &str, text: &str) -> Action {
        Action::NeedsYou { tool: Some(tool.into()), call: "x".into(), id: None, text: text.into() }
    }

    fn call(name: &str, input: &str, after: bool, id: &str) -> Action {
        Action::Tool { name: name.into(), summary: input.into(), after, id: Some(id.into()) }
    }

    fn tool(name: &str, after: bool) -> Action {
        Action::Tool { name: name.into(), summary: "x".into(), after, id: None }
    }

    #[test]
    fn follows_a_turn_from_prompt_to_done() {
        let mut office = Office::default();
        let cues = office.apply(event("s", None, Action::Arrive), "Mac", 0.0);
        let id = office.agents[0].id;
        assert_eq!(cues, vec![Cue::Arrived(id)]);
        assert_eq!(office.agents[0].project, "os");
        assert_eq!(office.agents[0].desk, Some(0));
        office.apply(event("s", Some("t"), Action::Prompt("fix it".into())), "Mac", 1.0);
        assert_eq!(office.agents[0].state, State::Working);
        office.apply(event("s", Some("t"), tool("Bash", false)), "Mac", 2.0);
        office.apply(event("s", Some("t"), ask("Bash", "Bash: git push")), "Mac", 2.1);
        assert_eq!(office.agents[0].state, State::Waiting);
        assert_eq!(office.pending(), vec![id]);
        office.apply(event("s", Some("t"), tool("Bash", true)), "Mac", 9.0);
        assert_eq!(office.agents[0].state, State::Working);
        let cues = office.apply(event("s", Some("t"), Action::Done(Some("ok".into()))), "Mac", 10.0);
        assert_eq!(cues, vec![Cue::Done(id)]);
        assert_eq!(office.pending(), vec![id]);
        // The last tool's event arrives after the turn ended.
        office.apply(event("s", Some("t"), tool("Bash", true)), "Mac", 10.2);
        assert_eq!(office.agents[0].state, State::Done);
        assert_eq!(office.agents[0].turns, 1);
        assert_eq!(office.agents[0].tools, 1);
    }

    #[test]
    fn a_late_stop_of_the_last_turn_leaves_the_next_one_working() {
        let mut office = Office::default();
        office.apply(event("s", Some("t1"), Action::Prompt("one".into())), "Mac", 0.0);
        office.apply(event("s", Some("t2"), Action::Prompt("two".into())), "Mac", 1.0);
        let cues = office.apply(event("s", Some("t1"), Action::Done(Some("one done".into()))), "Mac", 1.1);
        assert!(cues.is_empty());
        office.apply(event("s", Some("t1"), ask("Bash", "Bash: ls")), "Mac", 1.2);
        assert_eq!((office.agents[0].state, office.agents[0].reply.as_deref()), (State::Working, None));
        office.apply(event("s", Some("t2"), Action::Done(Some("two done".into()))), "Mac", 2.0);
        assert_eq!((office.agents[0].state, office.agents[0].reply.as_deref()), (State::Done, Some("two done")));
    }

    #[test]
    fn a_late_tool_event_of_the_last_turn_keeps_the_approval() {
        let mut office = Office::default();
        office.apply(event("s", Some("t1"), Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", Some("t2"), Action::Prompt(String::new())), "Mac", 1.0);
        office.apply(event("s", Some("t2"), ask("Bash", "Bash: git push")), "Mac", 2.0);
        office.apply(event("s", Some("t1"), tool("Read", true)), "Mac", 3.0);
        assert_eq!(office.agents[0].state, State::Waiting);
    }

    #[test]
    fn an_approval_with_a_description_still_matches_its_tool() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt(String::new())), "Mac", 0.0);
        let asked = Action::NeedsYou {
            tool: Some("Bash".into()),
            call: "x".into(),
            id: None,
            text: "Push the branch\ngit push".into(),
        };
        office.apply(event("s", Some("t"), asked), "Mac", 1.0);
        office.apply(event("s", Some("t"), tool("Bash", false)), "Mac", 1.2);
        assert_eq!(office.agents[0].state, State::Waiting);
    }

    #[test]
    fn a_late_tool_report_keeps_a_failure() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", Some("t"), tool("Bash", false)), "Mac", 1.0);
        office.apply(event("s", Some("t"), Action::Failed("rate limited".into())), "Mac", 2.0);
        office.apply(event("s", Some("t"), tool("Bash", true)), "Mac", 2.3);
        let id = office.agents[0].id;
        assert_eq!((office.agents[0].state, office.pending()), (State::Failed, vec![id]));
        office.apply(event("s", Some("t"), tool("Read", false)), "Mac", 8.0);
        assert_eq!(office.agents[0].state, State::Working);
    }

    #[test]
    fn events_of_a_new_turn_may_overtake_its_prompt() {
        let mut office = Office::default();
        office.apply(event("s", Some("t1"), Action::Prompt("one".into())), "Mac", 0.0);
        office.apply(event("s", Some("t1"), Action::Done(None)), "Mac", 1.0);
        let id = office.agents[0].id;
        let cues = office.apply(event("s", Some("t2"), ask("Bash", "Bash: git push")), "Mac", 2.0);
        assert_eq!(cues, vec![Cue::Started(id), Cue::NeedsYou(id)]);
        let cues = office.apply(event("s", Some("t2"), Action::Prompt("two".into())), "Mac", 2.1);
        assert!(cues.is_empty());
        let agent = &office.agents[0];
        assert_eq!((agent.state, agent.prompt.as_deref(), agent.turns), (State::Waiting, Some("two"), 2));
        office.apply(event("s", Some("t2"), Action::Done(None)), "Mac", 3.0);
        assert_eq!(office.agents[0].state, State::Done);
    }

    #[test]
    fn another_tool_finishing_keeps_the_approval() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", Some("t"), tool("Read", false)), "Mac", 0.5);
        office.apply(event("s", Some("t"), ask("Bash", "Bash: git push")), "Mac", 1.0);
        office.apply(event("s", Some("t"), tool("Read", true)), "Mac", 3.0);
        assert_eq!(office.agents[0].state, State::Waiting);
        office.apply(event("s", Some("t"), tool("Bash", true)), "Mac", 9.0);
        assert_eq!(office.agents[0].state, State::Working);
    }

    #[test]
    fn a_parallel_call_of_the_same_tool_keeps_the_approval() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", Some("t"), call("Bash", "cargo test", false, "a")), "Mac", 0.5);
        office.apply(event("s", Some("t"), call("Bash", "git push", false, "b")), "Mac", 0.6);
        let asked =
            Action::NeedsYou { tool: Some("Bash".into()), call: "git push".into(), id: None, text: "git push".into() };
        office.apply(event("s", Some("t"), asked), "Mac", 0.7);
        office.apply(event("s", Some("t"), call("Bash", "cargo test", true, "a")), "Mac", 5.0);
        assert_eq!(office.agents[0].state, State::Waiting);
        office.apply(event("s", Some("t"), call("Bash", "git push", true, "b")), "Mac", 9.0);
        assert_eq!(office.agents[0].state, State::Working);
    }

    #[test]
    fn a_quick_new_turn_without_ids_takes_its_tool_events() {
        let mut office = Office::default();
        office.apply(event("s", None, Action::Prompt("one".into())), "Mac", 0.0);
        office.apply(event("s", None, Action::Done(None)), "Mac", 1.0);
        office.apply(event("s", None, Action::Prompt("two".into())), "Mac", 1.5);
        office.apply(event("s", None, ask("Bash", "Bash: git push")), "Mac", 1.7);
        office.apply(event("s", None, tool("Bash", true)), "Mac", 2.5);
        assert_eq!(office.agents[0].state, State::Working);
    }

    #[test]
    fn late_events_after_the_session_ended_change_nothing() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", Some("t"), Action::Leave), "Mac", 1.0);
        office.apply(event("s", Some("t"), Action::Done(None)), "Mac", 1.2);
        office.apply(event("s", Some("t"), tool("Bash", true)), "Mac", 1.3);
        assert!(office.agents[0].leaving.is_some());
        office.apply(event("s", Some("t2"), Action::Prompt("again".into())), "Mac", 2.0);
        assert_eq!((office.agents[0].leaving, office.agents[0].state), (None, State::Working));
    }

    #[test]
    fn a_late_approval_without_ids_keeps_the_turn_done() {
        let mut office = Office::default();
        office.apply(event("s", None, Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", None, Action::Done(None)), "Mac", 1.0);
        let cues = office.apply(event("s", None, ask("Bash", "Bash: ls")), "Mac", 1.3);
        assert!(cues.is_empty());
        assert_eq!(office.agents[0].state, State::Done);
    }

    #[test]
    fn a_tool_event_racing_its_approval_request_keeps_waiting() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt(String::new())), "Mac", 0.0);
        office.apply(event("s", Some("t"), ask("Bash", "Bash: rm -rf build")), "Mac", 1.0);
        office.apply(event("s", Some("t"), tool("Bash", false)), "Mac", 1.1);
        assert_eq!(office.agents[0].state, State::Waiting);
        office.apply(event("s", Some("t"), tool("Read", false)), "Mac", 5.0);
        assert_eq!(office.agents[0].state, State::Working);
    }

    #[test]
    fn goes_unknown_when_quiet_and_leaves_after_session_end() {
        let mut office = Office::default();
        office.apply(event("s", Some("t"), Action::Prompt("x".into())), "Mac", 0.0);
        let id = office.agents[0].id;
        assert_eq!(office.tick(500.0, 600.0), vec![]);
        assert_eq!(office.tick(601.0, 600.0), vec![Cue::Unknown(id)]);
        office.apply(event("s", Some("t"), tool("Bash", false)), "Mac", 602.0);
        assert_eq!(office.agents[0].state, State::Working);
        assert_eq!(office.apply(event("s", None, Action::Leave), "Mac", 603.0), vec![Cue::Leaving(id)]);
        office.tick(603.0 + LEAVE_SECONDS - 0.1, 600.0);
        assert_eq!(office.agents.len(), 1);
        office.tick(603.0 + LEAVE_SECONDS, 600.0);
        assert!(office.agents.is_empty());
        // An end for a session never seen adds nobody.
        assert!(office.apply(event("x", None, Action::Leave), "Mac", 700.0).is_empty());
        assert!(office.agents.is_empty());
    }

    #[test]
    fn gives_each_session_its_own_desk_and_character_and_queues_the_rest() {
        let mut office = Office::default();
        for i in 0..DESKS + 2 {
            office.apply(event(&format!("s{i}"), None, Action::Arrive), "Mac", i as f64);
        }
        let desks: Vec<_> = office.agents.iter().filter_map(|a| a.desk).collect();
        assert_eq!(desks, (0..DESKS).collect::<Vec<_>>());
        assert_eq!(office.lobby(), 2);
        let mut sprites: Vec<_> = office.agents.iter().take(SPRITES).map(|a| a.sprite).collect();
        sprites.sort();
        sprites.dedup();
        assert_eq!(sprites.len(), SPRITES);
        office.apply(event("s3", None, Action::Leave), "Mac", 20.0);
        office.tick(20.0 + LEAVE_SECONDS, 1e9);
        assert_eq!(office.lobby(), 1);
        assert_eq!(office.agents.iter().find(|a| a.session == format!("s{DESKS}")).unwrap().desk, Some(3));
    }

    #[test]
    fn a_new_prompt_clears_the_last_turn() {
        let mut office = Office::default();
        office.apply(event("s", Some("t1"), Action::Prompt("a".into())), "Mac", 0.0);
        office.apply(event("s", Some("t1"), Action::Failed("boom".into())), "Mac", 1.0);
        assert_eq!(office.agents[0].state, State::Failed);
        office.apply(event("s", Some("t2"), Action::Prompt("b".into())), "Mac", 2.0);
        let agent = &office.agents[0];
        assert_eq!((agent.state, agent.error.as_deref(), agent.unread, agent.turns), (State::Working, None, false, 2));
    }

    #[test]
    fn project_names() {
        assert_eq!(project_of("/Users/me/Repos/gizlet/os/"), "os");
        assert_eq!(project_of("C:\\Users\\me\\code\\app"), "app");
        assert_eq!(project_of("/"), "");
    }
}
