//! Realistic turns: the ones that must alert, and ordinary test-fix-test work that must not.
use memcore_core::faces::Faces;
use memcore_core::facts::CommandKind;
use memcore_core::looping::{Loop, LoopKind};
use serde_json::{json, Value};

struct Play {
    faces: Faces,
    id: String,
    now: i64,
    calls: u32,
}

fn hex(s: &str) -> String {
    let n = s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{n:016x}")
}

impl Play {
    fn new(id: &str) -> Play {
        let mut p = Play { faces: Faces::default(), id: id.into(), now: 0, calls: 0 };
        p.hook("SessionStart", json!({"source": "startup"}));
        p.hook("UserPromptSubmit", json!({}));
        p
    }

    fn claude() -> Play {
        Play::new("a")
    }

    fn hook(&mut self, event: &str, more: Value) {
        self.now += 1_000;
        let mut v = json!({"hook_event_name": event, "session_id": self.id, "cwd": "D:\\p"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.faces.on_hook(&v, self.now);
    }

    fn edit(&mut self, file: &str) -> &mut Self {
        self.hook("PostToolUse", json!({"tool_name": "Edit", "file": file}));
        self
    }

    /// A whole command. Steps: kind, name (gives the key), outcome.
    fn line(&mut self, outcome: &str, steps: &[(&str, &str, &str)]) -> &mut Self {
        self.calls += 1;
        let key = hex(&steps.iter().map(|s| s.1).collect::<String>());
        let steps: Vec<Value> = steps.iter().map(|(k, n, o)| json!({"kind": k, "key": hex(n), "outcome": o})).collect();
        let event = if outcome == "failed" { "PostToolUseFailure" } else { "PostToolUse" };
        let command = json!({"steps": steps, "key": key, "outcome": outcome});
        self.hook(event, json!({"tool_name": "Bash", "tool_use_id": format!("t{}", self.calls), "command": command}));
        self
    }

    fn run(&mut self, kind: &str, name: &str, outcome: &str) -> &mut Self {
        self.line(outcome, &[(kind, name, outcome)])
    }

    fn fail(&mut self) -> &mut Self {
        self.run("test", "cargo test", "failed")
    }

    fn pass(&mut self) -> &mut Self {
        self.run("test", "cargo test", "done")
    }

    fn alert(&self) -> Option<Loop> {
        self.faces.snapshot(self.now).into_iter().find(|s| s.id == self.id).unwrap().looping
    }
}

#[test]
fn the_same_fix_three_times_alerts_and_a_pass_ends_it() {
    let mut p = Play::claude();
    p.fail().edit("a.rs").fail().edit("a.rs");
    assert_eq!(p.alert(), None, "two failures are ordinary");
    let a = p.fail().alert().unwrap();
    assert_eq!((a.kind, a.count, a.command, a.changed), (LoopKind::Failing, 3, Some(CommandKind::Test), 1));
    assert_eq!(a.between, ["a.rs"]);
    assert_eq!(p.edit("a.rs").pass().alert(), None);
}

#[test]
fn retrying_without_changing_anything_alerts() {
    let mut p = Play::claude();
    let a = p.fail().fail().fail().alert().unwrap();
    assert_eq!((a.kind, a.count, a.changed), (LoopKind::Failing, 3, 0));
}

#[test]
fn test_driven_work_stays_quiet() {
    let mut p = Play::claude();
    for _ in 0..6 {
        p.edit("tests/x.rs").fail().edit("src/lib.rs").fail().edit("src/lib.rs").pass();
        assert_eq!(p.alert(), None);
    }
}

#[test]
fn fixing_one_file_after_another_stays_quiet() {
    let mut p = Play::claude();
    for i in 0..7 {
        p.edit(&format!("src/m{i}.rs")).run("build", "cargo build", "failed");
        assert_eq!(p.alert(), None, "try {i}");
    }
    // Still not one pass after eight: worth telling anyway.
    let a = p.edit("src/m7.rs").run("build", "cargo build", "failed").alert().unwrap();
    assert_eq!((a.kind, a.count, a.command), (LoopKind::Failing, 8, Some(CommandKind::Build)));
}

#[test]
fn coming_back_to_the_same_files_alerts_after_new_ground() {
    let mut p = Play::claude();
    p.fail().edit("a.rs").fail().edit("b.rs").fail();
    assert_eq!(p.alert(), None, "b.rs is new ground");
    p.edit("a.rs").fail();
    assert_eq!(p.alert(), None);
    let a = p.edit("b.rs").fail().alert().unwrap();
    assert_eq!((a.kind, a.count), (LoopKind::Failing, 5));
}

#[test]
fn notes_and_drafts_are_not_new_ground() {
    let mut p = Play::claude();
    p.fail().edit("a.rs").fail().edit("NOTES.md").edit("C:\\Users\\x\\AppData\\Local\\Temp\\try.py").fail();
    assert_eq!(p.alert().unwrap().count, 3);
}

#[test]
fn a_wider_run_that_passes_answers() {
    let mut p = Play::claude();
    for i in 0..3 {
        let step = json!({"kind": "test", "key": hex("one"), "covers": hex("one"), "within": [hex("all"), hex("one")], "outcome": "failed"});
        p.hook("PostToolUseFailure", json!({"tool_name": "Bash", "tool_use_id": format!("n{i}"), "command": {"steps": [step], "key": hex("one"), "outcome": "failed"}}));
    }
    assert!(p.alert().is_some());
    let step = json!({"kind": "test", "key": hex("all"), "covers": hex("all"), "within": [hex("all")], "outcome": "done"});
    p.hook("PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "w", "command": {"steps": [step], "key": hex("all"), "outcome": "done"}}));
    assert_eq!(p.alert(), None);
}

#[test]
fn searches_and_scripts_need_more_tries() {
    let mut p = Play::claude();
    for _ in 0..4 {
        p.run("other", "grep oldName", "failed");
    }
    assert_eq!(p.alert(), None, "a search that finds nothing is ordinary");
    let a = p.run("other", "grep oldName", "failed").alert().unwrap();
    assert_eq!((a.kind, a.command), (LoopKind::Failing, Some(CommandKind::Other)));
}

#[test]
fn the_same_file_rewritten_between_failures_alerts() {
    let mut p = Play::claude();
    for i in 0..4 {
        p.edit("src/a.rs").run("test", &format!("cargo test case{i}"), "failed");
        assert_eq!(p.alert(), None, "write {i}");
    }
    let a = p.edit("src/a.rs").alert().unwrap();
    assert_eq!((a.kind, a.count, a.file.as_deref(), a.command), (LoopKind::Churn, 5, Some("a.rs"), None));
    assert_eq!(p.run("test", "cargo test all", "done").alert(), None);
}

#[test]
fn many_edits_without_a_failure_stay_quiet() {
    let mut p = Play::claude();
    for _ in 0..12 {
        p.edit("src/a.rs");
    }
    p.run("other", "ls", "done").edit("src/a.rs").run("other", "grep x", "failed").edit("src/a.rs");
    assert_eq!(p.alert(), None);
}

#[test]
fn an_ai_that_says_nothing_only_repeats() {
    let mut p = Play::new("codex:a");
    for _ in 0..5 {
        p.edit("a.rs").run("test", "npm test", "done");
    }
    assert_eq!(p.alert(), None);
    let a = p.edit("a.rs").run("test", "npm test", "done").alert().unwrap();
    assert_eq!((a.kind, a.count, a.command), (LoopKind::Repeating, 6, Some(CommandKind::Test)));
    p.hook("Stop", json!({}));
    assert_eq!(p.alert(), None, "once it handed back, repeating is history");
}

#[test]
fn a_silent_ai_that_moves_on_stays_quiet() {
    let mut p = Play::new("codex:a");
    for i in 0..10 {
        p.edit(&format!("m{i}.rs")).run("test", "npm test", "done").run("other", "git status", "done");
        // git status is repeated too, but the files keep changing.
        assert_eq!(p.alert(), None, "try {i}");
    }
}

#[test]
fn a_piped_test_is_not_a_pass() {
    let mut p = Play::claude();
    let piped = [("test", "npm test", "unknown"), ("other", "tail", "done")];
    for _ in 0..5 {
        p.line("done", &piped);
    }
    assert_eq!(p.alert(), None);
    assert_eq!(p.line("done", &piped).alert().unwrap().kind, LoopKind::Repeating);
}

#[test]
fn the_end_of_the_turn_keeps_a_failure_and_a_new_request_clears_it() {
    let mut p = Play::claude();
    p.fail().fail().fail();
    let turn = p.alert().unwrap().turn;
    p.hook("Stop", json!({}));
    assert_eq!(p.alert().unwrap().turn, turn);
    p.hook("UserPromptSubmit", json!({}));
    assert_eq!(p.alert(), None);
    p.fail().fail().fail();
    assert_ne!(p.alert().unwrap().turn, turn);
}

#[test]
fn commands_nobody_can_read_are_left_alone() {
    let mut p = Play::claude();
    for i in 0..9 {
        p.hook("PostToolUseFailure", json!({"tool_name": "Bash", "tool_use_id": format!("o{i}")}));
    }
    assert_eq!(p.alert(), None);
}
