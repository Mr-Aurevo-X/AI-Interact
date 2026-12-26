//! Technical trace of the hooks, to learn what made a face appear or which tool name an agent sends.
//! Off by default: it only runs for 30 minutes after `<data>/diagnostic.on` is written, and stops by itself.
//! Each line of `<data>/diagnostic.jsonl` holds the time, a number standing for the session, the event, its
//! start source, the tool name and the visibility of the face before and after. Never an id, a folder, a file,
//! or any text of a prompt, a command, an answer or a notification.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

const RUNS_FOR: Duration = Duration::from_secs(30 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(1);
const MAX_LINES: usize = 5_000;

#[derive(Default)]
struct State {
    checked: Option<Instant>,
    on: bool,
    sessions: HashMap<String, usize>,
    lines: usize,
}

pub struct Diag {
    switch: PathBuf,
    out: PathBuf,
    state: Mutex<State>,
}

/// A technical name, or `?`: anything else could be free text.
fn word(v: &Value) -> Option<&str> {
    let s = v.as_str().filter(|s| !s.is_empty())?;
    let plain = s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-.:".contains(c));
    Some(if plain { s } else { "?" })
}

impl Diag {
    pub fn new(data: &Path) -> Diag {
        Diag { switch: data.join("diagnostic.on"), out: data.join("diagnostic.jsonl"), state: Mutex::default() }
    }

    /// Looks at the switch at most once a second.
    pub fn on(&self) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if st.checked.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
            st.checked = Some(Instant::now());
            let written = std::fs::metadata(&self.switch).and_then(|m| m.modified()).ok();
            let on = written.and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|age| age < RUNS_FOR);
            if on != st.on {
                *st = State { checked: st.checked, on, ..State::default() };
            }
        }
        st.on && st.lines < MAX_LINES
    }

    /// One hook, or one deadline that passed (`event` = `"deadline"`). `refused`: hooks refused since the app started.
    pub fn note(&self, v: &Value, at: i64, late_ms: i64, before: &str, after: &str, refused: u64) {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let id = v["session_id"].as_str().unwrap_or("");
        let next = st.sessions.len() + 1;
        let number = *st.sessions.entry(id.to_string()).or_insert(next);
        let agent = memcore_core::sessions::split_agent(id).0.unwrap_or("claude");
        let line = json!({"at": at, "late": late_ms, "session": format!("{agent}-{number}"), "event": word(&v["hook_event_name"]),
            "source": word(&v["source"]), "tool": word(&v["tool_name"]), "before": before, "after": after, "refused": refused});
        let written = std::fs::OpenOptions::new().create(true).append(true).open(&self.out)
            .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
        if written.is_ok() {
            st.lines += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_switched_on_less_than_30_minutes_ago() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!Diag::new(tmp.path()).on());
        let switch = std::fs::File::create(tmp.path().join("diagnostic.on")).unwrap();
        assert!(Diag::new(tmp.path()).on());
        switch.set_modified(SystemTime::now() - Duration::from_secs(31 * 60)).unwrap();
        assert!(!Diag::new(tmp.path()).on());
        switch.set_modified(SystemTime::now() + Duration::from_secs(3_600)).unwrap();
        assert!(!Diag::new(tmp.path()).on(), "a date in the future does not keep it on");
    }

    #[test]
    fn a_line_holds_technical_words_only() {
        let tmp = tempfile::tempdir().unwrap();
        let d = Diag::new(tmp.path());
        let hook = json!({"session_id": "codex:PRIVATE-MARK", "hook_event_name": "PreToolUse", "tool_name": "apply_patch",
            "source": "PRIVATE-MARK with spaces", "cwd": "C:/PRIVATE-MARK", "file": "PRIVATE-MARK", "message": "PRIVATE-MARK", "tool_use_id": "PRIVATE-MARK"});
        d.note(&hook, 7, 2, "hidden", "visible", 0);
        d.note(&json!({"session_id": "other", "hook_event_name": "Stop"}), 8, 0, "visible", "visible", 3);
        d.note(&hook, 9, 0, "visible", "visible", 3);
        let text = std::fs::read_to_string(tmp.path().join("diagnostic.jsonl")).unwrap();
        assert!(!text.contains("PRIVATE-MARK"), "{text}");
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0], json!({"at": 7, "late": 2, "session": "codex-1", "event": "PreToolUse", "source": "?",
            "tool": "apply_patch", "before": "hidden", "after": "visible", "refused": 0}));
        assert_eq!((lines[1]["session"].as_str(), lines[2]["session"].as_str()), (Some("claude-2"), Some("codex-1")));
    }
}
