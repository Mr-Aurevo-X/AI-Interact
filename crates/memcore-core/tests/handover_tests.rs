//! What the hand-over gathers from a session's facts.
use memcore_core::facts::{Facts, Outcome};
use memcore_core::handover::{gather, MAX_FILES};
use serde_json::{json, Value};

const HEX: &str = "0123456789abcdef";

struct Play {
    facts: Facts,
    now: i64,
}

impl Play {
    fn new() -> Play {
        Play { facts: Facts::default(), now: 0 }
    }

    fn hook(&mut self, id: &str, event: &str, more: Value) {
        self.now += 1_000;
        let mut v = json!({"hook_event_name": event, "session_id": id, "cwd": "D:\\Work\\App"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.facts.on_hook(&v, self.now);
    }

    fn start(&mut self, id: &str) {
        self.hook(id, "SessionStart", json!({"source": "startup"}));
        self.hook(id, "UserPromptSubmit", json!({}));
    }

    fn edit(&mut self, id: &str, file: &str) {
        self.hook(id, "PostToolUse", json!({"tool_name": "Edit", "file": file}));
    }

    fn command(&mut self, id: &str, kind: &str, outcome: &str) {
        let command = json!({"steps": [{"kind": kind, "key": HEX, "outcome": outcome}], "key": HEX, "outcome": outcome});
        let call = format!("t{}", self.now);
        self.hook(id, "PostToolUse", json!({"tool_name": "Bash", "tool_use_id": call, "command": command}));
    }
}

#[test]
fn files_are_paths_inside_the_project_latest_first_each_once() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "D:\\Work\\App\\src\\Main.rs");
    p.edit("a", "README.md");
    p.edit("a", "D:\\Work\\App\\src\\Main.rs");
    p.edit("a", "D:\\Elsewhere\\Secret Client\\note.rs");
    p.edit("a", "C:\\Users\\x\\AppData\\Local\\Temp\\scratch.py");
    let h = gather(&p.facts, "a", "D:\\Work\\App");
    assert_eq!(h.files, ["src/Main.rs", "README.md"]);
    assert_eq!((h.more, h.outside), (0, 1), "the draft is not counted, the other project is not named");
    assert!(h.working && h.whole);
    assert_eq!(h.agent, "claude");
}

#[test]
fn the_list_is_bounded_and_the_rest_counted() {
    let mut p = Play::new();
    p.start("a");
    for i in 0..MAX_FILES + 4 {
        p.edit("a", &format!("f{i}.rs"));
    }
    let h = gather(&p.facts, "a", "D:\\Work\\App");
    assert_eq!((h.files.len(), h.more, h.files[0].as_str()), (MAX_FILES, 4, "f33.rs"));
}

#[test]
fn last_test_and_build_and_the_verdict_once_the_turn_has_ended() {
    let mut p = Play::new();
    p.start("a");
    assert_eq!(gather(&p.facts, "a", "D:\\Work\\App").test, None);
    p.edit("a", "lib.rs");
    p.command("a", "test", "failed");
    p.command("a", "test", "ok");
    p.command("a", "build", "failed");
    p.edit("a", "lib.rs");
    let h = gather(&p.facts, "a", "D:\\Work\\App");
    assert_eq!((h.test, h.build), (Some(Outcome::Ok), Some(Outcome::Failed)));
    assert!(h.verdict.is_none() && h.working);
    p.hook("a", "Stop", json!({}));
    let h = gather(&p.facts, "a", "D:\\Work\\App");
    assert!(!h.working);
    assert!(!h.verdict.unwrap().reasons.is_empty());
}

#[test]
fn a_session_seen_late_is_said_so_and_an_unread_command_may_be_a_test() {
    let mut p = Play::new();
    p.hook("codex:b", "PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "t"}));
    let h = gather(&p.facts, "codex:b", "D:\\Work\\App");
    assert!(!h.whole);
    assert_eq!((h.agent.as_str(), h.test, h.files.len()), ("codex", Some(Outcome::Unknown), 0));
    let none = gather(&p.facts, "nobody", "");
    assert!(!none.whole && !none.working && none.files.is_empty());
}

#[test]
fn without_a_project_folder_only_names_are_given() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "D:\\Elsewhere\\x\\Note.rs");
    assert_eq!(gather(&p.facts, "a", "").files, ["Note.rs"]);
}
