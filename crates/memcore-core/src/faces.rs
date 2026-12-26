//! Face state machine: one entry per live Claude Code session, fed with the relay's
//! filtered hook payloads. Pure: no I/O and no clock (time comes in as `now_ms`).
use crate::clash::{Clash, Edits};
use crate::danger::{Alert, Watch};
use crate::facts::{Facts, Verdict};
use crate::looping::Loop;
use crate::events::{READ_TOOLS, RUN_TOOLS, WRITE_TOOLS};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

pub const DONE_TO_IDLE_MS: i64 = 15_000;
pub const FORK_DELAY_MS: i64 = 15_000;
/// Hooks that run in parallel may arrive out of order: how long an unknown Codex session waits
/// for its `SessionStart`, which says whether it is a fork (the hooks time out after 2 s).
pub const START_WAIT_MS: i64 = 2_000;
/// How long after a `SessionEnd` any activity of that session is taken for a straggler.
pub const END_GRACE_MS: i64 = 5_000;
pub const SLEEP_AFTER_MS: i64 = 300_000;
pub const FORGET_AFTER_MS: i64 = 43_200_000;
pub const STALE_ACTIVE_MS: i64 = 180_000;
pub const STALE_RUN_MS: i64 = 1_800_000;
pub const STALE_WAIT_MS: i64 = 1_800_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FaceState {
    Idle,
    Think,
    Read,
    Write,
    Run,
    Error,
    Done,
    Wait,
    Sleep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceSession {
    pub id: String,
    pub folder: String,
    pub state: FaceState,
    pub detail: String,
    pub subagents: u32,
    pub last_ms: i64,
    pub since_ms: i64,
    /// Files another live session edited too, a short time apart.
    pub clashes: Vec<Clash>,
    /// What its last turn proves, once it has ended and there is something to prove.
    pub verdict: Option<Verdict>,
    /// Set while it goes in circles in its current turn.
    pub looping: Option<Loop>,
    /// Risky things not yet seen (`danger.rs`), of every kind.
    pub danger: Vec<Alert>,
}

/// A session tracked but not shown yet: a Codex fork, or a Codex session whose start is awaited.
#[derive(Debug, Clone)]
struct Pending {
    show_at: i64,
    saw_prompt: bool,
    awaits_start: bool,
}

/// What is kept of an ended session, so that late hooks do not bring it back.
#[derive(Debug, Clone)]
struct Ended {
    at: i64,
    /// Its `SessionStart` was received; otherwise one may still be on its way.
    started: bool,
}

#[derive(Debug, Clone)]
struct Entry {
    session: FaceSession,
    pending: Option<Pending>,
    started: bool,
    pending_tools: u32,
    /// Whether the last `tick` saw this session as asleep (to report the change).
    slept: bool,
}

#[derive(Debug, Default)]
pub struct Faces {
    sessions: HashMap<String, Entry>,
    ended: HashMap<String, Ended>,
    edits: Edits,
    /// Shared files of the visible sessions, as last computed.
    clashes: HashMap<String, Vec<Clash>>,
    facts: Facts,
    watch: Watch,
}

/// Claude Code's project folder name: every non-ASCII-alphanumeric char becomes `-`.
pub fn project_slug(folder: &str) -> String {
    folder
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn rank(s: FaceState) -> u8 {
    match s {
        FaceState::Wait => 0,
        FaceState::Error => 1,
        FaceState::Think | FaceState::Read | FaceState::Write | FaceState::Run => 2,
        FaceState::Done => 3,
        FaceState::Idle => 4,
        FaceState::Sleep => 5,
    }
}

fn is_asleep(s: &FaceSession, now_ms: i64) -> bool {
    matches!(s.state, FaceState::Idle | FaceState::Done) && now_ms - s.last_ms > SLEEP_AFTER_MS
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn tool_label(tool: &str) -> &str {
    if tool.starts_with("mcp__") {
        tool.rsplit("__").next().unwrap_or(tool)
    } else {
        tool
    }
}

/// What a permission request is about, in words: the kind of action and at most a file name, never the command.
fn wish(tool: &str, file: &str) -> String {
    let what = if file.is_empty() { "a file" } else { file };
    if tool.is_empty() {
        "Permission requested".into()
    } else if let Some(ask) = question(tool) {
        ask.into()
    } else if RUN_TOOLS.contains(&tool) {
        "Wants to run a command".into()
    } else if WRITE_TOOLS.contains(&tool) {
        format!("Wants to edit {what}")
    } else if READ_TOOLS.contains(&tool) {
        format!("Wants to read {what}")
    } else {
        format!("Wants to use {}", tool_label(tool))
    }
}

/// Tools that only exist to ask the user something.
fn question(tool: &str) -> Option<&'static str> {
    match tool {
        "AskUserQuestion" => Some("Question for you"),
        "ExitPlanMode" => Some("Plan to approve"),
        _ => None,
    }
}

impl Entry {
    fn set(&mut self, state: FaceState, detail: &str, now_ms: i64) {
        if self.session.state != state {
            self.session.state = state;
            self.session.since_ms = now_ms;
        }
        self.session.detail = detail.to_string();
        self.session.last_ms = now_ms;
    }
}

impl Faces {
    pub fn is_pending(&self, id: &str) -> bool {
        self.sessions.get(id).is_some_and(|e| e.pending.is_some())
    }

    /// The sessions tracked but not shown yet.
    pub fn pending_ids(&self) -> Vec<String> {
        self.sessions.iter().filter(|(_, e)| e.pending.is_some()).map(|(id, _)| id.clone()).collect()
    }

    /// Ended and not reopened since: its late hooks must be ignored.
    pub fn is_ended(&self, id: &str) -> bool {
        self.ended.contains_key(id)
    }

    /// What each session did, in order.
    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// The user has seen the alerts of a session up to this fact. True when the snapshot changed.
    pub fn see_danger(&mut self, id: &str, upto: u64) -> bool {
        let news = self.watch.see(id, upto);
        if let Some(e) = self.sessions.get_mut(id).filter(|_| news) {
            e.session.danger = self.watch.alerts(&self.facts, id);
        }
        news
    }

    pub fn is_visible(&self, id: &str) -> bool {
        self.sessions.get(id).is_some_and(|e| e.pending.is_none())
    }

    /// Computes the shared files again. Returns true when they changed.
    fn refresh_clashes(&mut self) -> bool {
        let next = self.edits.clashes(|id| self.sessions.get(id).is_some_and(|e| e.pending.is_none()));
        let changed = next != self.clashes;
        self.clashes = next;
        changed
    }

    /// Feeds one relayed hook payload. Returns true when the snapshot changed.
    pub fn on_hook(&mut self, v: &Value, now_ms: i64) -> bool {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let id = s("session_id");
        if id.is_empty() {
            return false;
        }
        let event = s("hook_event_name");
        if event == "SessionEnd" {
            let gone = self.sessions.remove(id);
            let started = gone.as_ref().is_some_and(|e| e.started);
            let end = self.ended.entry(id.to_string()).or_insert(Ended { at: now_ms, started });
            end.at = now_ms;
            end.started |= started;
            self.edits.forget(id);
            self.facts.forget(id);
            self.watch.forget(id);
            self.refresh_clashes();
            return gone.is_some_and(|e| e.pending.is_none());
        }
        if let Some(end) = self.ended.get(id) {
            let settled = now_ms - end.at >= END_GRACE_MS;
            let reopens = match event {
                // A first start this close to an end without a start was overtaken by it.
                "SessionStart" => settled || end.started || !matches!(s("source"), "" | "startup" | "fork"),
                "UserPromptSubmit" | "PreToolUse" | "PermissionRequest" => settled,
                _ => false,
            };
            if !reopens {
                return false;
            }
            self.ended.remove(id);
        }
        // Resuming loads the rules under a provisional id that never starts nor ends.
        if event == "InstructionsLoaded" && !self.sessions.contains_key(id) {
            return false;
        }
        let codex = id.starts_with("codex:");
        let fork = codex && event == "SessionStart" && s("source") == "fork";
        let reveals = matches!(event, "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PermissionRequest");
        let awaits_start = codex && event != "SessionStart" && !reveals;
        let created = !self.sessions.contains_key(id);
        let e = self.sessions.entry(id.to_string()).or_insert_with(|| Entry {
            session: FaceSession {
                id: id.to_string(),
                folder: String::new(),
                state: FaceState::Idle,
                detail: String::new(),
                subagents: 0,
                last_ms: now_ms,
                since_ms: now_ms,
                clashes: Vec::new(),
                verdict: None,
                looping: None,
                danger: Vec::new(),
            },
            pending_tools: 0,
            pending: (fork || awaits_start).then(|| Pending {
                show_at: now_ms.saturating_add(if fork { FORK_DELAY_MS } else { START_WAIT_MS }),
                saw_prompt: false,
                awaits_start,
            }),
            started: false,
            slept: false,
        });
        e.started |= event == "SessionStart";
        let was_pending = e.pending.is_some();
        if let Some(pending) = &mut e.pending {
            if fork && std::mem::take(&mut pending.awaits_start) {
                pending.show_at = now_ms.saturating_add(FORK_DELAY_MS);
            }
            let reveal = match event {
                "SessionStart" => !fork,
                "UserPromptSubmit" => std::mem::replace(&mut pending.saw_prompt, true),
                _ => reveals,
            };
            if reveal || now_ms >= pending.show_at {
                e.pending = None;
            }
        }
        let before = e.session.clone();
        // Tool hooks may come from a subagent in a different working directory.
        // Keep the first known folder as a fallback until the next session or prompt boundary.
        let cwd = s("cwd");
        let boundary = matches!(event, "SessionStart" | "UserPromptSubmit");
        let fallback = e.session.folder.is_empty()
            && e.session.subagents == 0
            && !matches!(event, "SubagentStart" | "SubagentStop");
        if (boundary || fallback) && !cwd.trim().is_empty() && e.session.folder != cwd {
            cwd.clone_into(&mut e.session.folder);
        }
        let tool = s("tool_name");
        match event {
            "SessionStart" => e.set(FaceState::Idle, "", now_ms),
            "UserPromptSubmit" => e.set(FaceState::Think, "", now_ms),
            "PreToolUse" => {
                e.pending_tools += 1;
                let file = file_name(s("file"));
                let named = if file.is_empty() { tool_label(tool) } else { file };
                if let Some(ask) = question(tool) {
                    e.set(FaceState::Wait, ask, now_ms);
                } else if READ_TOOLS.contains(&tool) {
                    e.set(FaceState::Read, named, now_ms);
                } else if WRITE_TOOLS.contains(&tool) {
                    e.set(FaceState::Write, named, now_ms);
                } else if RUN_TOOLS.contains(&tool) {
                    e.set(FaceState::Run, "Command", now_ms);
                } else {
                    e.set(FaceState::Think, tool_label(tool), now_ms);
                }
            }
            "PostToolUse" => {
                e.pending_tools = e.pending_tools.saturating_sub(1);
                if matches!(e.session.state, FaceState::Wait | FaceState::Error) {
                    e.set(FaceState::Think, "", now_ms);
                } else {
                    e.session.last_ms = now_ms;
                }
            }
            "PostToolUseFailure" => {
                e.pending_tools = e.pending_tools.saturating_sub(1);
                e.set(FaceState::Error, &format!("Failed: {}", tool_label(tool)), now_ms);
            }
            "PermissionRequest" => e.set(FaceState::Wait, &wish(tool, file_name(s("file"))), now_ms),
            "Notification" => {
                // The notification follows the request it is about, which said more.
                if s("notification_type") == "idle_prompt" || e.session.state == FaceState::Wait {
                    e.session.last_ms = now_ms;
                } else {
                    e.set(FaceState::Wait, "Waiting for you", now_ms);
                }
            }
            "Stop" => {
                e.session.subagents = 0;
                e.pending_tools = 0;
                e.set(FaceState::Done, "", now_ms);
            }
            "StopFailure" => e.set(FaceState::Error, "API error", now_ms),
            "SubagentStart" => {
                e.session.subagents += 1;
                e.session.last_ms = now_ms;
            }
            "SubagentStop" => {
                e.session.subagents = e.session.subagents.saturating_sub(1);
                e.session.last_ms = now_ms;
            }
            _ => e.session.last_ms = now_ms,
        }
        self.facts.on_hook(v, now_ms);
        e.session.verdict = self.facts.verdict(id);
        e.session.looping = crate::looping::alert(&self.facts, id);
        self.watch.on_hook(v);
        e.session.danger = self.watch.alerts(&self.facts, id);
        e.slept = false;
        let changed = e.pending.is_none() && (created || was_pending || e.session != before);
        if event == "PostToolUse" && WRITE_TOOLS.contains(&tool) && !s("file").is_empty() {
            self.edits.note(id, s("file"), cwd, now_ms);
            return self.refresh_clashes() || changed;
        }
        changed
    }

    /// Time-based fallbacks and forgetting. Returns true when the snapshot would differ.
    pub fn tick(&mut self, now_ms: i64) -> bool {
        let mut changed = false;
        let before = self.sessions.len();
        let (facts, watch) = (&mut self.facts, &mut self.watch);
        self.sessions.retain(|id, e| {
            let kept = now_ms - e.session.last_ms < FORGET_AFTER_MS;
            if !kept {
                facts.forget(id);
                watch.forget(id);
            }
            kept
        });
        changed |= self.sessions.len() != before;
        self.ended.retain(|_, end| now_ms - end.at < FORGET_AFTER_MS);
        for e in self.sessions.values_mut() {
            if let Some(pending) = &e.pending {
                if now_ms < pending.show_at {
                    continue;
                }
                e.pending = None;
                changed = true;
            }
            let idle_for = now_ms - e.session.last_ms;
            let limit = match e.session.state {
                FaceState::Done => DONE_TO_IDLE_MS,
                FaceState::Think | FaceState::Read | FaceState::Write | FaceState::Error => STALE_ACTIVE_MS,
                FaceState::Run if e.pending_tools > 0 => STALE_RUN_MS,
                FaceState::Run => STALE_ACTIVE_MS,
                FaceState::Wait => STALE_WAIT_MS,
                _ => i64::MAX,
            };
            if idle_for >= limit {
                e.session.state = FaceState::Idle;
                e.session.since_ms = now_ms;
                e.session.detail.clear();
                e.pending_tools = 0;
                changed = true;
            }
            let asleep = is_asleep(&e.session, now_ms);
            if asleep != e.slept {
                e.slept = asleep;
                changed = true;
            }
        }
        self.edits.expire(now_ms);
        changed |= self.refresh_clashes();
        changed
    }

    /// Sessions sorted by urgency then recency, with `Sleep` derived for long-idle ones.
    pub fn snapshot(&self, now_ms: i64) -> Vec<FaceSession> {
        let mut out: Vec<FaceSession> = self
            .sessions
            .values()
            .filter(|e| e.pending.is_none())
            .map(|e| {
                let mut s = e.session.clone();
                if is_asleep(&s, now_ms) {
                    s.state = FaceState::Sleep;
                }
                s.clashes = self.clashes.get(&s.id).cloned().unwrap_or_default();
                s
            })
            .collect();
        out.sort_by(|a, b| {
            rank(a.state)
                .cmp(&rank(b.state))
                .then(b.last_ms.cmp(&a.last_ms))
                .then(a.id.cmp(&b.id))
        });
        out
    }
}
