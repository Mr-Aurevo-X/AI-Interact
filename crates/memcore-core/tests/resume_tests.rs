use memcore_core::facts::{Facts, Outcome, VerdictState};
use memcore_core::resume::*;
use serde_json::{json, Value};

const CWD: &str = "D:\\Code\\api";

fn hook(f: &mut Facts, at: i64, id: &str, event: &str, extra: Value) {
    let mut v = json!({"hook_event_name": event, "session_id": id, "cwd": CWD});
    v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    f.on_hook(&v, at);
}

fn edit(f: &mut Facts, at: i64, id: &str, file: &str) {
    hook(f, at, id, "PostToolUse", json!({"tool_name": "Edit", "file": format!("{CWD}\\{file}")}));
}

fn test_run(f: &mut Facts, at: i64, id: &str, event: &str) {
    let outcome = if event == "PostToolUse" { "done" } else { "failed" };
    hook(f, at, id, event, json!({"tool_name": "Bash", "tool_use_id": format!("t{at}"),
        "command": {"steps": [{"kind": "test", "outcome": outcome}], "outcome": outcome}}));
}

fn started(f: &mut Facts, id: &str) {
    hook(f, 1, id, "SessionStart", json!({"source": "startup"}));
    hook(f, 2, id, "UserPromptSubmit", json!({}));
}

#[test]
fn a_session_that_only_read_files_leaves_nothing() {
    let mut f = Facts::default();
    started(&mut f, "a");
    hook(&mut f, 3, "a", "PostToolUse", json!({"tool_name": "Read", "file": "D:\\Code\\api\\a.rs"}));
    hook(&mut f, 4, "a", "PostToolUse", json!({"tool_name": "Bash", "tool_use_id": "c",
        "command": {"steps": [{"kind": "other", "outcome": "done"}], "outcome": "done"}}));
    hook(&mut f, 5, "a", "Stop", json!({}));
    assert_eq!(record(&f, "a", CWD, 0), None);
    assert_eq!(record(&f, "nobody", CWD, 0), None);
}

#[test]
fn names_latest_first_without_drafts_and_what_was_checked() {
    let mut f = Facts::default();
    started(&mut f, "codex:x");
    edit(&mut f, 10, "codex:x", "src\\a.rs");
    edit(&mut f, 11, "codex:x", "README.md");
    hook(&mut f, 12, "codex:x", "PostToolUse", json!({"tool_name": "Write", "file": "C:\\Users\\u\\AppData\\Local\\Temp\\draft.py"}));
    test_run(&mut f, 13, "codex:x", "PostToolUse");
    edit(&mut f, 14, "codex:x", "src\\a.rs");
    hook(&mut f, 15, "codex:x", "Stop", json!({}));
    let r = record(&f, "codex:x", CWD, 0).unwrap();
    assert_eq!(r.files, ["a.rs", "README.md"]);
    assert_eq!((r.at_ms, r.changed_ms, r.more, r.partial), (15, 14, 0, false));
    assert_eq!(r.test, Some(Outcome::Unknown), "Codex does not say how a command ended");
    assert_eq!(r.build, None);
    assert_eq!(r.verdict.unwrap().state, VerdictState::NotVerified);
    assert_eq!(record(&f, "codex:x", "  ", 0), None, "no folder, nothing to resume");
}

#[test]
fn many_files_are_bounded_and_counted() {
    let mut f = Facts::default();
    edit(&mut f, 1, "a", "0.rs");
    for i in 1..(MAX_FILES + 7) {
        edit(&mut f, 1 + i as i64, "a", &format!("{i}.rs"));
    }
    let r = record(&f, "a", CWD, 0).unwrap();
    assert_eq!((r.files.len(), r.more, r.partial), (MAX_FILES, 7, true));
    assert_eq!(r.files[0], format!("{}.rs", MAX_FILES + 6));
}

#[test]
fn merging_keeps_what_was_seen_before_a_restart() {
    let mut before = Facts::default();
    started(&mut before, "a");
    edit(&mut before, 10, "a", "a.rs");
    test_run(&mut before, 11, "a", "PostToolUseFailure");
    hook(&mut before, 12, "a", "Stop", json!({}));
    let old = record(&before, "a", CWD, 0).unwrap();
    assert_eq!(old.test, Some(Outcome::Failed));

    // The app restarted: only a documentation change is seen.
    let mut after = Facts::default();
    edit(&mut after, 100, "a", "notes.md");
    hook(&mut after, 101, "a", "Stop", json!({}));
    let new = merge(Some(&old), record(&after, "a", CWD, 0).unwrap());
    assert_eq!(new.files, ["notes.md", "a.rs"]);
    assert_eq!(new.verdict, old.verdict, "no code changed since: the verdict stands");
    assert_eq!(new.test, Some(Outcome::Failed));
    assert!(new.partial);

    // Code changed and the turn never ended: the old verdict no longer says anything.
    let mut cut = Facts::default();
    edit(&mut cut, 200, "a", "b.rs");
    let new = merge(Some(&new), record(&cut, "a", CWD, 0).unwrap());
    assert_eq!(new.verdict, None);
    assert_eq!(new.files, ["b.rs", "notes.md", "a.rs"]);
}

#[test]
fn put_away_until_something_new_is_done() {
    let mut f = Facts::default();
    started(&mut f, "a");
    edit(&mut f, 10, "a", "a.rs");
    hook(&mut f, 11, "a", "Stop", json!({}));
    let mut old = record(&f, "a", CWD, 0).unwrap();
    old.done_ms = Some(20);

    hook(&mut f, 30, "a", "UserPromptSubmit", json!({}));
    hook(&mut f, 31, "a", "Stop", json!({}));
    assert_eq!(record(&f, "a", CWD, 20), None, "a question is not new work");

    hook(&mut f, 40, "a", "UserPromptSubmit", json!({}));
    edit(&mut f, 41, "a", "b.rs");
    hook(&mut f, 42, "a", "Stop", json!({}));
    let back = merge(Some(&old), record(&f, "a", CWD, 20).unwrap());
    assert_eq!(back.files, ["b.rs"]);
    assert!(!back.put_away());
    assert_eq!(back.done_ms, Some(20), "the next turns still start from there");

    hook(&mut f, 50, "a", "UserPromptSubmit", json!({}));
    edit(&mut f, 51, "a", "c.rs");
    hook(&mut f, 52, "a", "Stop", json!({}));
    let next = merge(Some(&back), record(&f, "a", CWD, back.done_ms.unwrap()).unwrap());
    assert_eq!(next.files, ["c.rs", "b.rs"]);
}

#[test]
fn bounds_of_age_number_and_one_per_session() {
    let now = 100 * 86_400_000;
    let r = |id: String, at_ms| Record { session: id, folder: CWD.into(), at_ms, ..Record::default() };
    let mut all: Vec<Record> = (0..MAX_RECORDS as i64 + 50).map(|i| r(format!("s{i}"), now - i)).collect();
    all.push(r("old".into(), now - MAX_AGE_MS - 1));
    all.push(r("s0".into(), now - 5));
    all.push(r(String::new(), now));
    prune(&mut all, now);
    assert_eq!(all.len(), MAX_RECORDS);
    assert_eq!(all[0].session, "s0");
    assert_eq!(all.iter().filter(|x| x.session == "s0").count(), 1);
    assert!(all.iter().all(|x| x.session != "old"));
}

#[test]
fn a_worktree_counts_with_its_project() {
    assert_eq!(project_folder("D:\\Code\\api\\.claude\\worktrees\\fix-1\\sub"), "D:\\Code\\api");
    assert_eq!(project_folder("/home/me/api/.Claude/worktrees/x"), "/home/me/api");
    assert_eq!(project_folder("D:\\Code\\api\\"), "D:\\Code\\api");
    assert_eq!(project_folder("D:\\été\\api"), "D:\\été\\api");
}
