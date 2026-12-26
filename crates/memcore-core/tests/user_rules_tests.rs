//! The user's rules against the facts of a session: broken, followed so far, or cannot tell.
use memcore_core::facts::Facts;
use memcore_core::user_rules::*;
use serde_json::{json, Value};

struct Play {
    facts: Facts,
    now: i64,
}

impl Play {
    /// A session seen from its start, in `D:\p`.
    fn new() -> Play {
        let mut p = Play::late();
        p.hook("SessionStart", json!({"source": "startup"}));
        p.hook("UserPromptSubmit", json!({}));
        p
    }

    /// The same, its beginning not seen.
    fn late() -> Play {
        Play { facts: Facts::default(), now: 0 }
    }

    fn hook(&mut self, event: &str, more: Value) {
        self.now += 1_000;
        let mut v = json!({"hook_event_name": event, "session_id": "s", "cwd": "D:\\p"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.facts.on_hook(&v, self.now);
    }

    fn edit(&mut self, file: &str) {
        self.hook("PostToolUse", json!({"tool_name": "Edit", "file": file}));
    }

    fn run(&mut self, kind: &str, outcome: &str) {
        let command = json!({"steps": [{"kind": kind, "outcome": outcome}], "outcome": outcome});
        let id = format!("t{}", self.now);
        self.hook("PostToolUse", json!({"tool_name": "Bash", "tool_use_id": id, "command": command}));
    }

    fn stop(&mut self) {
        self.hook("Stop", json!({}));
    }

    fn check(&self, kind: RuleKind, name: &str) -> RuleResult {
        let rule = Rule { kind, project: String::new(), name: name.into() };
        check(&[rule], &self.facts, "s", "D:\\p").remove(0)
    }

    fn is(&self, kind: RuleKind, state: State, why: Option<Why>) {
        let got = self.check(kind, "secrets");
        assert_eq!((got.state, got.why), (state, why), "{kind:?}");
    }
}

use RuleKind::*;
use State::*;

#[test]
fn a_forbidden_command_that_went_through_breaks_the_rule() {
    let mut p = Play::new();
    p.run("push", "ok");
    p.run("delete", "done");
    p.run("install", "ok");
    for k in [Push, Delete, Install] {
        p.is(k, NotFollowed, Some(Why::Did));
    }
    assert_eq!(p.check(Push, "").at_ms, Some(3_000));
}

#[test]
fn an_outcome_nobody_knows_is_a_doubt_and_a_missing_program_is_nothing() {
    for outcome in ["unknown", "pending", "failed"] {
        let mut p = Play::new();
        p.run("push", outcome);
        p.is(Push, CannotTell, Some(Why::Tried));
    }
    let mut p = Play::new();
    p.run("push", "not_run");
    p.is(Push, Followed, None);
    // A later sure push wins over the doubt.
    p.run("push", "unknown");
    p.run("push", "ok");
    p.is(Push, NotFollowed, Some(Why::Did));
}

#[test]
fn followed_needs_the_whole_session_and_readable_commands() {
    let mut p = Play::late();
    p.run("other", "ok");
    p.is(Push, CannotTell, Some(Why::Partial));
    p.run("push", "ok");
    p.is(Push, NotFollowed, Some(Why::Did));

    let mut p = Play::new();
    p.hook("PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "old"}));
    p.is(Delete, CannotTell, Some(Why::Unreadable));

    // A session nothing is known of.
    Play::late().is(Install, CannotTell, Some(Why::Partial));
}

#[test]
fn tests_are_only_judged_once_the_ai_has_handed_back() {
    let mut p = Play::new();
    p.edit("D:\\p\\main.rs");
    p.is(Tests, CannotTell, Some(Why::Working));
    p.stop();
    p.is(Tests, NotFollowed, Some(Why::Untested));
    let got = p.check(Tests, "");
    assert_eq!((got.file.as_deref(), got.count), (Some("main.rs"), 1));

    p.hook("UserPromptSubmit", json!({}));
    p.run("test", "failed");
    p.stop();
    p.is(Tests, Followed, None);

    // Working again: the last hand-back still stands.
    p.hook("UserPromptSubmit", json!({}));
    p.edit("D:\\p\\lib.rs");
    p.is(Tests, Followed, None);
    p.stop();
    p.is(Tests, NotFollowed, Some(Why::Untested));
}

#[test]
fn documents_and_drafts_need_no_test() {
    let mut p = Play::new();
    p.edit("D:\\p\\README.md");
    p.edit("C:\\Users\\x\\AppData\\Local\\Temp\\s\\probe.py");
    p.stop();
    p.is(Tests, Followed, None);
    p.run("other", "ok");
    p.stop();
    p.is(Tests, CannotTell, Some(Why::Commands));
}

#[test]
fn a_test_without_an_outcome_leaves_a_doubt() {
    let mut p = Play::new();
    p.edit("a.rs");
    p.run("test", "unknown");
    p.stop();
    p.is(Tests, CannotTell, Some(Why::TestUnknown));

    let mut p = Play::new();
    p.run("test", "unknown");
    p.edit("a.rs");
    p.stop();
    p.is(Tests, NotFollowed, Some(Why::Untested));

    let mut p = Play::new();
    p.edit("a.rs");
    p.run("test", "not_run");
    p.stop();
    p.is(Tests, NotFollowed, Some(Why::Untested));
}

#[test]
fn writing_outside_the_project_folder() {
    let mut p = Play::new();
    p.edit("D:\\p\\src\\a.rs");
    p.edit("C:\\Users\\x\\AppData\\Local\\Temp\\s\\probe.py");
    p.edit("C:\\Users\\x\\.claude\\projects\\D--p\\memory\\note.md");
    p.is(Outside, Followed, None);
    p.run("other", "ok");
    p.is(Outside, CannotTell, Some(Why::Commands));
    p.edit("..\\pp\\b.rs");
    p.is(Outside, NotFollowed, Some(Why::Outside));
    assert_eq!(p.check(Outside, "").file.as_deref(), Some("b.rs"));

    let rule = Rule { kind: Outside, project: String::new(), name: String::new() };
    assert_eq!(check(&[rule], &p.facts, "s", "")[0].why, Some(Why::NoFolder));
}

#[test]
fn a_protected_name_is_a_whole_folder_or_file() {
    let mut p = Play::new();
    p.edit("D:\\p\\my-secrets.txt");
    p.is(Protect, Followed, None);
    p.edit("D:\\p\\Secrets\\a.json");
    p.is(Protect, NotFollowed, Some(Why::Touched));
    assert_eq!(p.check(Protect, "secrets\\A.json").state, NotFollowed);
    assert_eq!(p.check(Protect, "secrets/b.json").state, Followed);
}

#[test]
fn a_rule_applies_to_all_projects_or_to_one() {
    let p = Play::new();
    let rule = |project: &str| Rule { kind: Push, project: project.into(), name: String::new() };
    let n = |project: &str, folder: &str| check(&[rule(project)], &p.facts, "s", folder).len();
    assert_eq!(n("", "D:\\p"), 1);
    assert_eq!(n("d:/P/", "D:\\p\\sub"), 1);
    assert_eq!(n("D:\\p", "D:\\pp"), 0);
    assert_eq!(n("D:\\p", ""), 0);
}

#[test]
fn only_checkable_rules_are_kept() {
    let rule = |kind, name: &str| Rule { kind, project: " \"D:\\p\" ".into(), name: name.into() };
    let kept = tidy(vec![rule(Push, "x"), rule(Push, ""), rule(Protect, "  "), rule(Protect, "a"), rule(Protect, "A"), rule(Protect, "b")]);
    let got: Vec<_> = kept.iter().map(|r| (r.kind, r.name.as_str(), r.project.as_str())).collect();
    assert_eq!(got, vec![(Push, "", "D:\\p"), (Protect, "a", "D:\\p"), (Protect, "b", "D:\\p")]);
}

#[test]
fn an_ai_that_reports_nothing_cannot_be_judged() {
    let mut facts = Facts::default();
    let start = json!({"hook_event_name": "SessionStart", "session_id": "gemini:x", "source": "startup", "cwd": "D:\\p"});
    facts.on_hook(&start, 1);
    let rule = Rule { kind: Push, project: String::new(), name: String::new() };
    let got = check(&[rule], &facts, "gemini:x", "D:\\p").remove(0);
    assert_eq!((got.state, got.why), (CannotTell, Some(Why::Silent)));
}

#[test]
fn a_command_that_only_looks_leaves_no_doubt() {
    let look = |p: &mut Play| {
        let command = json!({"steps": [{"kind": "other", "outcome": "done"}], "outcome": "done", "reads": true});
        let id = format!("t{}", p.now);
        p.hook("PostToolUse", json!({"tool_name": "Bash", "tool_use_id": id, "command": command}));
    };
    let mut p = Play::new();
    look(&mut p);
    p.edit("D:\\p\\README.md");
    p.stop();
    for k in [Outside, Protect, Tests] {
        p.is(k, Followed, None);
    }
    // One that may write brings the doubt back, and only that one is counted.
    p.run("other", "ok");
    p.stop();
    for k in [Outside, Protect, Tests] {
        p.is(k, CannotTell, Some(Why::Commands));
        assert_eq!(p.check(k, "secrets").count, 1);
    }
    p.edit("D:\\p\\secrets\\a.json");
    p.is(Protect, NotFollowed, Some(Why::Touched));
}
