//! Face state machine: one entry per live Claude Code session, fed with the relay's
//! filtered hook payloads. Pure: no I/O and no clock (time comes in as `now_ms`).
use crate::events::{READ_TOOLS, RUN_TOOLS, WRITE_TOOLS};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

pub const DONE_TO_IDLE_MS: i64 = 15_000;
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
}

#[derive(Debug, Clone)]
struct Entry {
    session: FaceSession,
    pending_tools: u32,
    /// Whether the last `tick` saw this session as asleep (to report the change).
    slept: bool,
}

#[derive(Debug, Default)]
pub struct Faces {
    sessions: HashMap<String, Entry>,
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
    /// Feeds one relayed hook payload. Returns true when the snapshot changed.
    pub fn on_hook(&mut self, v: &Value, now_ms: i64) -> bool {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let id = s("session_id");
        if id.is_empty() {
            return false;
        }
        let event = s("hook_event_name");
        if event == "SessionEnd" {
            return self.sessions.remove(id).is_some();
        }
        let created = !self.sessions.contains_key(id);
        let e = self.sessions.entry(id.to_string()).or_insert_with(|| Entry {
            session: FaceSession {
                id: id.to_string(),
                folder: s("cwd").to_string(),
                state: FaceState::Idle,
                detail: String::new(),
                subagents: 0,
                last_ms: now_ms,
                since_ms: now_ms,
            },
            pending_tools: 0,
            slept: false,
        });
        let before = e.session.clone();
        let tool = s("tool_name");
        match event {
            "SessionStart" => e.set(FaceState::Idle, "", now_ms),
            "UserPromptSubmit" => e.set(FaceState::Think, "", now_ms),
            "PreToolUse" => {
                e.pending_tools += 1;
                let file = file_name(s("file"));
                let named = if file.is_empty() { tool_label(tool) } else { file };
                if tool == "AskUserQuestion" || tool == "ExitPlanMode" {
                    e.set(FaceState::Wait, "Question for you", now_ms);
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
            "PermissionRequest" => e.set(FaceState::Wait, "Permission requested", now_ms),
            "Notification" => {
                let idle = s("notification_type") == "idle_prompt"
                    || s("message").to_lowercase().contains("waiting for your input");
                if idle {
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
        e.slept = false;
        created || e.session != before
    }

    /// Time-based fallbacks and forgetting. Returns true when the snapshot would differ.
    pub fn tick(&mut self, now_ms: i64) -> bool {
        let mut changed = false;
        let before = self.sessions.len();
        self.sessions.retain(|_, e| now_ms - e.session.last_ms < FORGET_AFTER_MS);
        changed |= self.sessions.len() != before;
        for e in self.sessions.values_mut() {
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
        changed
    }

    /// Sessions sorted by urgency then recency, with `Sleep` derived for long-idle ones.
    pub fn snapshot(&self, now_ms: i64) -> Vec<FaceSession> {
        let mut out: Vec<FaceSession> = self
            .sessions
            .values()
            .map(|e| {
                let mut s = e.session.clone();
                if is_asleep(&s, now_ms) {
                    s.state = FaceState::Sleep;
                }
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
