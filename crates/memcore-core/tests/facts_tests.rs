//! Order, retries, sub-agents, two sessions, and what each AI lets us know.
use memcore_core::faces::{Faces, FORGET_AFTER_MS};
use memcore_core::facts::*;
use serde_json::{json, Value};

/// One session driven by short words. Times grow by one second per hook.
struct Play {
    faces: Faces,
    now: i64,
    calls: u32,
}

fn hex(s: &str) -> String {
    let n = s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{n:016x}")
}

impl Play {
    fn new() -> Play {
        Play { faces: Faces::default(), now: 0, calls: 0 }
    }

    fn hook(&mut self, id: &str, event: &str, more: Value) {
        self.now += 1_000;
        let mut v = json!({"hook_event_name": event, "session_id": id, "cwd": "D:\\p"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.faces.on_hook(&v, self.now);
    }

    fn start(&mut self, id: &str) {
        self.hook(id, "SessionStart", json!({"source": "startup"}));
        self.hook(id, "UserPromptSubmit", json!({}));
    }

    fn edit(&mut self, id: &str, file: &str) {
        self.hook(id, "PostToolUse", json!({"tool_name": "Edit", "file": file}));
    }

    /// A command that starts now; `steps`: kind, name (gives the key), outcome.
    fn begin(&mut self, id: &str, steps: &[(&str, &str)]) -> (String, Value) {
        self.calls += 1;
        let call = format!("t{}", self.calls);
        let steps: Vec<Value> = steps.iter().map(|(k, n)| json!({"kind": k, "key": hex(n), "outcome": "pending"})).collect();
        let command = json!({"steps": steps, "key": hex(&steps.iter().map(|s| s.to_string()).collect::<String>()), "outcome": "pending"});
        self.hook(id, "PreToolUse", json!({"tool_name": "Bash", "tool_use_id": call, "command": command}));
        (call, command)
    }

    fn finish(&mut self, id: &str, (call, mut command): (String, Value), line: &str, each: &[&str]) {
        command["outcome"] = line.into();
        for (i, o) in each.iter().enumerate() {
            command["steps"][i]["outcome"] = (*o).into();
        }
        let event = if line == "failed" { "PostToolUseFailure" } else { "PostToolUse" };
        self.hook(id, event, json!({"tool_name": "Bash", "tool_use_id": call, "command": command}));
    }

    fn run(&mut self, id: &str, kind: &str, name: &str, outcome: &str) {
        let c = self.begin(id, &[(kind, name)]);
        self.finish(id, c, outcome, &[outcome]);
    }

    fn stop(&mut self, id: &str) -> Option<Verdict> {
        self.hook(id, "Stop", json!({}));
        self.verdict(id)
    }

    fn verdict(&self, id: &str) -> Option<Verdict> {
        self.faces.snapshot(self.now).into_iter().find(|s| s.id == id).unwrap().verdict
    }
}

fn kinds(v: &Verdict) -> Vec<ReasonKind> {
    v.reasons.iter().map(|r| r.kind).collect()
}

use ReasonKind::*;
use VerdictState::*;

#[test]
fn a_test_that_passed_after_the_last_change_is_checked() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "src/one.rs");
    p.edit("a", "D:\\p\\src\\two.rs");
    p.edit("a", "./src/one.rs");
    p.edit("a", "README.md");
    p.run("a", "test", "npm test", "done");
    assert_eq!(p.verdict("a"), None, "nothing is said while the AI works");
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, v.files, v.docs, v.partial), (Checked, 2, 1, false));
    assert_eq!((v.test, v.build, v.lint), (Some(Outcome::Ok), None, None));
    assert!(v.reasons.is_empty());
}

#[test]
fn a_file_changed_after_or_during_the_tests_is_told() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    let c = p.begin("a", &[("test", "t")]);
    p.edit("a", "two.rs");
    p.finish("a", c, "done", &["done"]);
    p.edit("a", "three.rs");
    p.edit("a", "notes.md");
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v)), (ToCheck, vec![ChangedAfterTest]));
    assert_eq!((v.reasons[0].count, v.reasons[0].files.clone()), (2, vec!["three.rs".to_string(), "two.rs".into()]));
}

#[test]
fn without_any_test() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v)), (NotVerified, vec![TestsNotSeen]));
    // A build says something, not everything.
    p.hook("a", "UserPromptSubmit", json!({}));
    assert_eq!(p.verdict("a"), None, "a new request clears the last verdict");
    p.run("a", "build", "b", "done");
    p.edit("a", "two.rs");
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v)), (ToCheck, vec![ChangedAfterBuild, TestsNotSeen]));
    assert_eq!(v.reasons[0].files, ["two.rs"]);
}

#[test]
fn nothing_to_prove_says_nothing() {
    let mut p = Play::new();
    p.start("a");
    p.hook("a", "PreToolUse", json!({"tool_name": "Read", "file": "x.rs"}));
    p.run("a", "other", "ls", "done");
    p.run("a", "other", "ls nothing", "failed");
    p.run("a", "network", "curl", "failed");
    p.run("a", "delete", "rm x", "failed");
    p.run("a", "build", "b", "done");
    assert_eq!(p.stop("a"), None);
    p.hook("a", "UserPromptSubmit", json!({}));
    p.edit("a", "docs/guide.md");
    p.edit("a", "logo.png");
    p.edit("a", "C:\\Users\\x\\AppData\\Local\\Temp\\try.py");
    assert_eq!(p.stop("a"), None, "documentation and drafts ask for no test");
}

#[test]
fn a_project_may_live_in_a_temporary_folder() {
    let mut p = Play::new();
    p.hook("a", "SessionStart", json!({"source": "startup", "cwd": "D:\\temp\\app"}));
    p.hook("a", "UserPromptSubmit", json!({"cwd": "D:\\temp\\app"}));
    p.run("a", "test", "t", "done");
    p.edit("a", "D:\\temp\\app\\src\\a.rs");
    p.edit("a", "D:\\temp\\other.rs");
    let v = p.stop("a").unwrap();
    assert_eq!((v.files, kinds(&v)), (1, vec![ChangedAfterTest]));
    p.start("b");
    p.edit("b", "src/tmp/x.rs");
    assert_eq!(p.stop("b").unwrap().files, 1);
}

#[test]
fn without_a_key_nothing_answers_a_failure() {
    let mut p = Play::new();
    p.start("a");
    for (id, event, outcome) in [("1", "PostToolUseFailure", "failed"), ("2", "PostToolUse", "done")] {
        p.hook("a", event, json!({"tool_name": "Bash", "tool_use_id": id, "command": {"steps": [{"kind": "test", "outcome": outcome}], "outcome": outcome}}));
    }
    assert_eq!(kinds(&p.stop("a").unwrap()), [Failed]);
}

#[test]
fn a_failure_stays_until_the_same_command_passes() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    for _ in 0..3 {
        p.run("a", "test", "t", "failed");
    }
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v), v.test), (ToCheck, vec![Failed], Some(Outcome::Failed)));
    assert_eq!((v.reasons[0].count, v.reasons[0].kinds.clone()), (1, vec![CommandKind::Test]), "the same command counts once");
    // Next turn, nothing answered it.
    p.hook("a", "UserPromptSubmit", json!({}));
    p.edit("a", "one.rs");
    assert_eq!(kinds(&p.stop("a").unwrap()), [Failed]);
    p.hook("a", "UserPromptSubmit", json!({}));
    p.edit("a", "one.rs");
    p.run("a", "test", "other test", "done");
    p.run("a", "test", "t", "failed");
    p.run("a", "test", "t", "done");
    assert_eq!(p.stop("a").unwrap().state, Checked);
    // Another test passing is no answer.
    p.hook("a", "UserPromptSubmit", json!({}));
    p.run("a", "test", "t", "failed");
    p.run("a", "test", "other test", "done");
    assert_eq!(kinds(&p.stop("a").unwrap()), [Failed]);
}

#[test]
fn a_whole_run_answers_a_narrower_one() {
    let mut p = Play::new();
    p.start("a");
    let mut run = |name: &str, covers: &str, within: &str, outcome: &str| {
        let event = if outcome == "failed" { "PostToolUseFailure" } else { "PostToolUse" };
        let step = json!({"kind": "test", "key": hex(name), "covers": if covers.is_empty() { Value::Null } else { hex(covers).into() }, "within": [hex(within)], "outcome": outcome});
        p.hook("a", event, json!({"tool_name": "Bash", "tool_use_id": name, "command": {"steps": [step], "key": hex(name), "outcome": outcome}}));
    };
    run("npm test a", "", "npm test", "failed");
    run("npm test b", "", "npm test", "done");
    run("pytest", "pytest", "pytest", "done");
    assert_eq!(kinds(&p.stop("a").unwrap()), [Failed]);
    let step = json!({"kind": "test", "key": hex("npm test"), "covers": hex("npm test"), "within": [hex("npm test")], "outcome": "done"});
    p.hook("a", "PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "z", "command": {"steps": [step], "key": hex("z"), "outcome": "done"}}));
    assert_eq!(p.verdict("a").unwrap().state, Checked, "a late report completes the verdict");
}

#[test]
fn when_a_chain_fails_every_part_must_pass_later() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    let c = p.begin("a", &[("build", "b"), ("test", "t")]);
    p.finish("a", c, "failed", &["unknown", "unknown"]);
    p.run("a", "build", "b", "done");
    let v = p.stop("a").unwrap();
    assert_eq!((kinds(&v), v.reasons[0].kinds.clone()), (vec![Failed, TestsUnknown], vec![CommandKind::Test]));
    p.hook("a", "UserPromptSubmit", json!({}));
    let c = p.begin("a", &[("build", "b"), ("test", "t")]);
    p.finish("a", c, "failed", &["unknown", "unknown"]);
    p.run("a", "build", "b", "done");
    p.run("a", "test", "t", "done");
    assert_eq!(p.stop("a").unwrap().state, Checked);
}

#[test]
fn a_program_that_was_not_found_proves_and_reproaches_nothing() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.py");
    let c = p.begin("a", &[("test", "pytest")]);
    p.finish("a", c, "failed", &["not_run"]);
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v), v.test), (NotVerified, vec![TestsNotSeen], None));
}

#[test]
fn an_ai_that_does_not_give_results_stays_unknown() {
    for id in ["codex:a", "gemini:a"] {
        let mut p = Play::new();
        p.start(id);
        p.hook(id, "PostToolUse", json!({"tool_name": "apply_patch", "files": ["src/a.rs", "b.md"]}));
        p.run(id, "test", "t", "done");
        let v = p.stop(id).unwrap();
        assert_eq!((v.state, kinds(&v), v.test), (NotVerified, vec![TestsUnknown], Some(Outcome::Unknown)), "{id}");
        assert_eq!((v.files, v.docs), (1, 1));
        // An exit code settles it, whoever gives it.
        p.hook(id, "UserPromptSubmit", json!({}));
        p.run(id, "test", "t", "ok");
        assert_eq!(p.stop(id).unwrap().state, Checked, "{id}");
    }
}

#[test]
fn a_command_without_an_end_or_without_a_summary_is_not_a_missing_test() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    p.begin("a", &[("test", "t")]);
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v), v.test), (NotVerified, vec![TestsUnknown], Some(Outcome::Unknown)));
    // Older relay: a command, nobody knows which.
    p.start("b");
    p.edit("b", "one.rs");
    p.hook("b", "PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "x"}));
    assert_eq!(kinds(&p.stop("b").unwrap()), [TestsUnknown]);
}

#[test]
fn sub_agents_count_with_the_session_that_started_them() {
    let mut p = Play::new();
    p.start("a");
    p.hook("a", "SubagentStart", json!({}));
    p.hook("a", "SubagentStart", json!({}));
    p.edit("a", "one.rs");
    p.run("a", "test", "t", "done");
    p.hook("a", "SubagentStop", json!({}));
    let v = p.stop("a").unwrap();
    assert_eq!((v.state, kinds(&v), v.reasons[0].count), (ToCheck, vec![HelpersRunning], 1));
    p.hook("a", "SubagentStop", json!({}));
    assert_eq!(p.verdict("a").unwrap().state, Checked, "the last one has finished");
    assert_eq!(p.faces.facts().facts("a").filter(|f| matches!(f.what, What::Helper { .. })).count(), 4);
    assert_eq!(p.faces.facts().helpers("a"), 0);
}

#[test]
fn two_sessions_never_mix() {
    let mut p = Play::new();
    p.start("a");
    p.start("b");
    p.edit("a", "one.rs");
    p.edit("b", "one.rs");
    p.run("b", "test", "t", "done");
    assert_eq!(p.stop("a").unwrap().state, NotVerified);
    assert_eq!(p.stop("b").unwrap().state, Checked);
    p.hook("a", "SessionEnd", json!({}));
    p.edit("a", "late.rs");
    assert_eq!(p.faces.facts().facts("a").count(), 0, "a late hook does not bring it back");
    assert!(p.faces.facts().facts("b").count() > 0);
}

#[test]
fn a_message_sent_while_the_ai_works_belongs_to_the_same_turn() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    p.hook("a", "UserPromptSubmit", json!({}));
    assert_eq!(p.stop("a").unwrap().files, 1);
    // Woken up without a message: still the same request.
    p.hook("a", "PreToolUse", json!({"tool_name": "Read"}));
    assert_eq!(p.stop("a").unwrap().files, 1);
    p.hook("a", "UserPromptSubmit", json!({}));
    assert_eq!(p.faces.facts().turn("a").count(), 1);
    assert_eq!(p.stop("a"), None);
}

#[test]
fn an_error_of_the_service_gives_no_verdict() {
    let mut p = Play::new();
    p.start("a");
    p.edit("a", "one.rs");
    p.hook("a", "StopFailure", json!({}));
    assert_eq!(p.verdict("a"), None);
}

#[test]
fn facts_are_ordered_and_a_command_sits_where_it_started() {
    let mut p = Play::new();
    p.start("a");
    let c = p.begin("a", &[("test", "t")]);
    p.edit("a", "one.rs");
    p.finish("a", c.clone(), "done", &["done"]);
    let all: Vec<&Fact> = p.faces.facts().facts("a").collect();
    assert!(all.windows(2).all(|w| w[0].seq < w[1].seq));
    assert!(matches!(&all[1].what, What::Command(c) if c.outcome == Outcome::Ok && c.readable));
    assert!(matches!(&all[2].what, What::File { name, .. } if name == "one.rs"));
    // The start told after the end adds nothing.
    p.hook("a", "PreToolUse", json!({"tool_name": "Bash", "tool_use_id": c.0, "command": c.1}));
    assert_eq!(p.faces.facts().facts("a").count(), 3);
    assert!(p.faces.facts().whole("a"));
}

#[test]
fn memory_is_bounded_and_says_when_it_forgot() {
    let mut p = Play::new();
    p.start("a");
    for i in 0..MAX_FACTS + 10 {
        p.edit("a", &format!("f{i}.rs"));
    }
    assert_eq!(p.faces.facts().facts("a").count(), MAX_FACTS);
    let v = p.stop("a").unwrap();
    assert!(v.partial && !p.faces.facts().whole("a"));
    for i in 0..MAX_SESSIONS + 5 {
        p.start(&format!("s{i}"));
    }
    assert_eq!(p.faces.facts().facts("a").count(), 0, "the oldest session left first");
    p.faces.tick(p.now + FORGET_AFTER_MS);
    assert_eq!(p.faces.facts().facts("s60").count(), 0);
}

#[test]
fn a_session_joined_on_the_way_is_partial() {
    let mut p = Play::new();
    p.edit("a", "one.rs");
    assert!(p.stop("a").unwrap().partial);
    p.hook("b", "SessionStart", json!({"source": "resume"}));
    p.edit("b", "one.rs");
    assert!(p.stop("b").unwrap().partial);
}

#[test]
fn what_is_kept_is_only_what_the_relay_may_send() {
    let mut p = Play::new();
    p.start("a");
    let odd = json!({"steps": [{"kind": "PRIVATE-MARK", "key": "PRIVATE-MARK", "outcome": "PRIVATE-MARK"}], "key": "PRIVATE-MARK", "outcome": "PRIVATE-MARK", "text": "PRIVATE-MARK"});
    p.hook("a", "PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "t", "command": odd, "message": "PRIVATE-MARK"}));
    p.edit("a", "one.rs");
    p.stop("a");
    let all = format!("{:?}{:?}", p.faces.facts().facts("a").collect::<Vec<_>>(), p.verdict("a"));
    assert!(!all.contains("PRIVATE-MARK"), "{all}");
}

#[test]
fn documents_are_told_from_code() {
    for d in ["README.md", "LICENSE", "a.TXT", "logo.png", ".gitignore", "CHANGELOG"] {
        assert!(is_document(d), "{d}");
    }
    for c in ["main.rs", "requirements.txt", "CMakeLists.txt", "package.json", "Makefile", "Dockerfile", ".env", "a.html"] {
        assert!(!is_document(c), "{c}");
    }
}
