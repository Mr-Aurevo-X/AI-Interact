//! "Careful!": what a session did that deserves a look. Pure: no I/O and no clock. It only tells; nothing is ever blocked.
//!
//! The facts come from `facts.rs`. What is told, and no more:
//! * a command that deletes. The relay only says whether it can take many things at once (`wide`): never what it removes;
//! * a command that sends something online (push, publish, deploy);
//! * files that set what an AI may do (its settings, hooks and connections), wherever they are;
//! * files written by the AI's editing tools outside the folder the session started in. Drafts in temporary folders and the
//!   AI's own folders are not told, and a file written by a shell command is not seen.
//!
//! A command is told as soon as it is on its way: it may still be waiting for a permission, so `Pending` must never read
//! as "done". Repeats are one alert per kind and turn. "Seen" silences what was shown; what comes after is told again.

use crate::clash::key_of;
use crate::facts::{Facts, CommandKind, Outcome, What, MAX_NAMES};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Alerts given at most per session, the newest first.
pub const MAX_ALERTS: usize = 8;
/// Keys of wide deletions kept per session.
const MAX_WIDE: usize = 500;
/// Folders that belong to an AI: its notes and memories are its ordinary business.
const AI_FOLDERS: [&str; 3] = [".claude", ".codex", "claude-data"];
/// What an AI is allowed to do is written in these files, directly in one of these folders…
const SETTINGS_FOLDERS: [&str; 4] = [".claude", ".codex", ".gemini", ".cursor"];
const SETTINGS_FILES: [&str; 5] = ["settings.json", "settings.local.json", "config.toml", "hooks.json", "mcp.json"];
/// …or in these, anywhere.
const SETTINGS_ANYWHERE: [&str; 2] = [".claude.json", ".mcp.json"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DangerKind {
    WideDelete,
    Delete,
    Push,
    Outside,
    AiSettings,
}

/// Which kinds are told. A single deleted file is ordinary work: off unless asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DangerAlerts {
    pub wide_delete: bool,
    pub delete: bool,
    pub push: bool,
    pub outside: bool,
    pub ai_settings: bool,
}

impl Default for DangerAlerts {
    fn default() -> Self {
        DangerAlerts { wide_delete: true, delete: false, push: true, outside: true, ai_settings: true }
    }
}

impl DangerAlerts {
    pub fn allows(&self, kind: DangerKind) -> bool {
        match kind {
            DangerKind::WideDelete => self.wide_delete,
            DangerKind::Delete => self.delete,
            DangerKind::Push => self.push,
            DangerKind::Outside => self.outside,
            DangerKind::AiSettings => self.ai_settings,
        }
    }

    /// False when there is no such kind.
    pub fn set(&mut self, kind: &str, on: bool) -> bool {
        let field = match kind {
            "wideDelete" => &mut self.wide_delete,
            "delete" => &mut self.delete,
            "push" => &mut self.push,
            "outside" => &mut self.outside,
            "aiSettings" => &mut self.ai_settings,
            _ => return false,
        };
        *field = on;
        true
    }
}

/// Ordered: of several commands in one alert, the highest is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DangerState {
    /// How it went is not known.
    Unknown,
    Failed,
    Done,
    /// On its way: it may not have run yet.
    Pending,
}

/// Times, counts and file names only: the words are the interface's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub kind: DangerKind,
    /// The turn it happened in: with `kind`, the identity of the alert.
    pub turn: u64,
    pub at_ms: i64,
    /// Latest fact it holds: what "Seen" hands back.
    pub upto: u64,
    /// Commands, or distinct files for `Outside` and `AiSettings`.
    pub count: usize,
    #[serde(default)]
    pub files: Vec<String>,
    pub state: DangerState,
}

#[derive(Debug, Default)]
struct Session {
    /// Folder the session started in, as a comparable key.
    root: String,
    wide: HashSet<String>,
    seen: Option<u64>,
}

/// What `facts.rs` does not keep: the project folder, which deletions are wide, and what the user has seen.
#[derive(Debug, Default)]
pub struct Watch {
    sessions: HashMap<String, Session>,
}

fn own_folder(path: &str) -> bool {
    path.split('/').any(|p| AI_FOLDERS.iter().any(|a| p.eq_ignore_ascii_case(a)))
}

fn ai_settings(path: &str) -> bool {
    let is = |list: &[&str], x: &str| list.iter().any(|a| x.eq_ignore_ascii_case(a));
    let mut parts = path.rsplit('/');
    let (name, parent) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    is(&SETTINGS_ANYWHERE, name) || (is(&SETTINGS_FILES, name) && is(&SETTINGS_FOLDERS, parent))
}

fn outside(path: &str, root: &str) -> bool {
    !root.is_empty() && path != root && !path.strip_prefix(root).is_some_and(|r| r.starts_with('/')) && !own_folder(path)
}

/// Alerts being put together: the files of each one, to count them once.
#[derive(Default)]
struct Found {
    alerts: Vec<(Alert, Vec<String>)>,
}

impl Found {
    fn add(&mut self, kind: DangerKind, turn: u64, seq: u64, at_ms: i64, state: DangerState, file: Option<(&str, &str)>) {
        let at = self.alerts.iter().position(|(a, _)| a.kind == kind && a.turn == turn).unwrap_or_else(|| {
            self.alerts.push((Alert { kind, turn, at_ms, upto: seq, count: 0, files: Vec::new(), state }, Vec::new()));
            self.alerts.len() - 1
        });
        let (alert, paths) = &mut self.alerts[at];
        // Told once, however many steps of one command line did it.
        if file.is_none() && alert.count > 0 && alert.upto == seq {
            alert.state = alert.state.max(state);
            return;
        }
        alert.upto = seq;
        alert.at_ms = at_ms;
        alert.state = alert.state.max(state);
        match file {
            None => alert.count += 1,
            Some((path, name)) => {
                if !paths.iter().any(|p| p == path) {
                    paths.push(path.to_string());
                    alert.count += 1;
                    if alert.files.len() < MAX_NAMES && !alert.files.iter().any(|f| f == name) {
                        alert.files.push(name.to_string());
                    }
                }
            }
        }
    }

    /// The turn is over: what never reported back will not be told as on its way.
    fn turn_ended(&mut self, turn: u64) {
        for (a, _) in self.alerts.iter_mut().filter(|(a, _)| a.turn == turn && a.state == DangerState::Pending) {
            a.state = DangerState::Unknown;
        }
    }
}

impl Watch {
    /// Notes what `facts.rs` does not keep of one relayed hook payload.
    pub fn on_hook(&mut self, v: &Value) {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let id = s("session_id");
        if id.is_empty() {
            return;
        }
        let event = s("hook_event_name");
        if event == "SessionEnd" {
            self.forget(id);
            return;
        }
        let session = self.sessions.entry(id.to_string()).or_default();
        let cwd = key_of(s("cwd"), "");
        if !cwd.is_empty() {
            // Started deeper than the project (app opened late, after a `cd`): a later prompt from above widens it.
            let above = matches!(event, "SessionStart" | "UserPromptSubmit") && session.root.strip_prefix(&cwd).is_some_and(|r| r.starts_with('/'));
            if session.root.is_empty() || above {
                session.root = cwd;
            }
        }
        for step in v["command"]["steps"].as_array().into_iter().flatten() {
            if step["wide"].as_bool() == Some(true) && session.wide.len() < MAX_WIDE {
                if let Some(key) = step["key"].as_str() {
                    session.wide.insert(key.to_string());
                }
            }
        }
    }

    pub fn forget(&mut self, id: &str) {
        self.sessions.remove(id);
    }

    /// The user has seen everything up to this fact. True when that is news.
    pub fn see(&mut self, id: &str, upto: u64) -> bool {
        let Some(session) = self.sessions.get_mut(id) else { return false };
        let news = session.seen.is_none_or(|s| upto > s);
        if news {
            session.seen = Some(upto);
        }
        news
    }

    /// What is left to show of a session, newest first. Every kind: the caller keeps those the user asked for.
    pub fn alerts(&self, facts: &Facts, id: &str) -> Vec<Alert> {
        let Some(session) = self.sessions.get(id) else { return Vec::new() };
        let mut found = Found::default();
        let mut turn = 0;
        for f in facts.facts(id) {
            let fresh = session.seen.is_none_or(|s| f.seq > s);
            match &f.what {
                What::Prompt => turn = f.seq,
                What::TurnEnded => found.turn_ended(turn),
                What::File { path, name, draft } if fresh && !draft && ai_settings(path) => {
                    found.add(DangerKind::AiSettings, turn, f.seq, f.at_ms, DangerState::Done, Some((path, name)));
                }
                What::File { path, name, draft } if fresh && !draft && outside(path, &session.root) => {
                    found.add(DangerKind::Outside, turn, f.seq, f.at_ms, DangerState::Done, Some((path, name)));
                }
                What::Command(c) if fresh => {
                    for step in &c.steps {
                        let kind = match step.kind {
                            CommandKind::Delete if step.key.as_ref().is_some_and(|k| session.wide.contains(k)) => DangerKind::WideDelete,
                            CommandKind::Delete => DangerKind::Delete,
                            CommandKind::Push => DangerKind::Push,
                            _ => continue,
                        };
                        let state = match step.outcome {
                            Outcome::NotRun => continue,
                            Outcome::Pending => DangerState::Pending,
                            Outcome::Ok => DangerState::Done,
                            Outcome::Failed => DangerState::Failed,
                            Outcome::Unknown => DangerState::Unknown,
                        };
                        found.add(kind, turn, f.seq, f.at_ms, state, None);
                    }
                }
                _ => {}
            }
        }
        let mut out: Vec<Alert> = found.alerts.into_iter().map(|(a, _)| a).collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.upto));
        out.truncate(MAX_ALERTS);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &str = "0123456789abcdef";

    #[derive(Default)]
    struct Rig {
        facts: Facts,
        watch: Watch,
        now: i64,
    }

    impl Rig {
        fn send(&mut self, mut v: Value) {
            self.now += 1000;
            if v.get("session_id").is_none() {
                v["session_id"] = "s".into();
            }
            if v.get("cwd").is_none() {
                v["cwd"] = "D:\\work\\app".into();
            }
            self.facts.on_hook(&v, self.now);
            self.watch.on_hook(&v);
        }
        fn prompt(&mut self) {
            self.send(json!({"hook_event_name": "UserPromptSubmit"}));
        }
        fn stop(&mut self) {
            self.send(json!({"hook_event_name": "Stop"}));
        }
        fn command(&mut self, event: &str, id: &str, kind: &str, outcome: &str, wide: bool) {
            let mut step = json!({"kind": kind, "outcome": outcome, "key": KEY});
            if wide {
                step["wide"] = true.into();
                step["key"] = "fedcba9876543210".into();
            }
            self.send(json!({"hook_event_name": event, "tool_name": "Bash", "tool_use_id": id, "command": {"steps": [step], "outcome": outcome}}));
        }
        fn ran(&mut self, id: &str, kind: &str, wide: bool) {
            self.command("PreToolUse", id, kind, "pending", wide);
            self.command("PostToolUse", id, kind, "done", wide);
        }
        fn write(&mut self, file: &str) {
            self.send(json!({"hook_event_name": "PostToolUse", "tool_name": "Write", "file": file}));
        }
        fn alerts(&self) -> Vec<Alert> {
            self.watch.alerts(&self.facts, "s")
        }
        fn kinds(&self) -> Vec<DangerKind> {
            self.alerts().iter().map(|a| a.kind).collect()
        }
    }

    #[test]
    fn a_command_is_told_while_it_is_on_its_way_then_how_it_went() {
        let mut r = Rig::default();
        r.prompt();
        r.command("PreToolUse", "1", "push", "pending", false);
        assert_eq!((r.kinds(), r.alerts()[0].state), (vec![DangerKind::Push], DangerState::Pending));
        r.command("PostToolUse", "1", "push", "done", false);
        assert_eq!(r.alerts()[0].state, DangerState::Done);
    }

    #[test]
    fn never_reported_back_reads_as_unknown_once_the_turn_has_ended() {
        let mut r = Rig::default();
        r.command("PreToolUse", "1", "delete", "pending", true);
        r.stop();
        assert_eq!(r.alerts()[0].state, DangerState::Unknown);
    }

    #[test]
    fn a_failure_and_a_program_that_was_not_found() {
        let mut r = Rig::default();
        r.command("PostToolUseFailure", "1", "push", "failed", false);
        assert_eq!(r.alerts()[0].state, DangerState::Failed);
        let mut r = Rig::default();
        r.command("PostToolUseFailure", "1", "push", "not_run", false);
        assert_eq!(r.alerts(), []);
    }

    #[test]
    fn repeats_are_one_alert_per_kind_and_turn() {
        let mut r = Rig::default();
        r.prompt();
        r.ran("1", "delete", true);
        r.ran("2", "delete", true);
        r.ran("3", "push", false);
        assert_eq!(r.kinds(), [DangerKind::Push, DangerKind::WideDelete]);
        assert_eq!(r.alerts()[1].count, 2);
        r.stop();
        r.prompt();
        r.ran("4", "delete", true);
        assert_eq!(r.kinds(), [DangerKind::WideDelete, DangerKind::Push, DangerKind::WideDelete]);
    }

    #[test]
    fn single_and_wide_deletions_are_two_kinds() {
        let mut r = Rig::default();
        r.ran("1", "delete", false);
        assert_eq!(r.kinds(), [DangerKind::Delete]);
        let told = DangerAlerts::default();
        assert!(!told.allows(DangerKind::Delete) && told.allows(DangerKind::WideDelete));
    }

    #[test]
    fn ordinary_work_gives_no_alert() {
        let mut r = Rig::default();
        r.prompt();
        for (i, kind) in ["test", "build", "lint", "install", "network", "other"].iter().enumerate() {
            r.ran(&i.to_string(), kind, false);
        }
        r.write("D:\\work\\app\\src\\main.rs");
        r.write("src/lib.rs");
        r.write("D:\\WORK\\APP\\README.md");
        r.write("C:\\Users\\me\\AppData\\Local\\Temp\\claude\\notes.txt");
        r.write("/tmp/scratch.py");
        r.write("C:\\Users\\me\\.claude\\projects\\x\\memory\\MEMORY.md");
        r.write("D:\\work\\app\\.vscode\\settings.json");
        r.write("D:\\work\\app\\config.toml");
        r.write("C:\\Users\\me\\AppData\\Local\\Claude-Data\\claude_x\\notes\\a.md");
        r.stop();
        assert_eq!(r.alerts(), []);
    }

    #[test]
    fn the_settings_of_an_ai_are_told_inside_and_outside_the_project() {
        let mut r = Rig::default();
        r.prompt();
        r.write("C:\\Users\\me\\.codex\\config.toml");
        r.write("C:\\Users\\me\\.claude\\Settings.json");
        r.write("D:\\work\\app\\.claude\\settings.local.json");
        r.write("D:\\work\\app\\.mcp.json");
        let a = r.alerts();
        assert_eq!((a.len(), a[0].kind, a[0].count), (1, DangerKind::AiSettings, 4));
    }

    #[test]
    fn files_outside_the_project_are_named_once_each() {
        let mut r = Rig::default();
        r.prompt();
        r.write("D:\\work\\other\\a.js");
        r.write("D:\\work\\other\\a.js");
        r.write("../app-old/b.js");
        let a = &r.alerts()[0];
        assert_eq!((a.kind, a.count, a.files.clone()), (DangerKind::Outside, 2, vec!["a.js".to_string(), "b.js".to_string()]));
    }

    #[test]
    fn a_later_prompt_from_above_widens_the_project() {
        let mut r = Rig::default();
        r.send(json!({"hook_event_name": "PreToolUse", "tool_name": "Read", "cwd": "D:\\work\\app\\src"}));
        r.prompt();
        r.write("D:\\work\\app\\Cargo.toml");
        assert_eq!(r.alerts(), []);
    }

    #[test]
    fn a_working_folder_that_moves_later_does_not_move_the_project() {
        let mut r = Rig::default();
        r.prompt();
        r.send(json!({"hook_event_name": "PostToolUse", "tool_name": "Write", "file": "D:\\else\\x.js", "cwd": "D:\\else"}));
        assert_eq!(r.kinds(), [DangerKind::Outside]);
    }

    #[test]
    fn seen_silences_what_was_shown_and_tells_what_comes_after() {
        let mut r = Rig::default();
        r.ran("1", "push", false);
        let upto = r.alerts()[0].upto;
        assert!(r.watch.see("s", upto) && !r.watch.see("s", upto));
        assert_eq!(r.alerts(), []);
        r.ran("2", "push", false);
        assert_eq!(r.alerts()[0].count, 1);
        assert!(!r.watch.see("nobody", 1));
    }

    #[test]
    fn an_ended_session_is_forgotten_and_alerts_are_bounded() {
        let mut r = Rig::default();
        for i in 0..20 {
            r.prompt();
            r.ran(&i.to_string(), "push", false);
            r.stop();
        }
        assert_eq!(r.alerts().len(), MAX_ALERTS);
        r.send(json!({"hook_event_name": "SessionEnd"}));
        assert_eq!(r.alerts(), []);
    }

    #[test]
    fn settings_names() {
        let mut s = DangerAlerts::default();
        assert!(s.set("delete", true) && s.delete && !s.set("everything", true));
        assert_eq!(serde_json::from_str::<DangerAlerts>(r#"{"push":false}"#).unwrap(), DangerAlerts { push: false, ..DangerAlerts::default() });
    }
}
