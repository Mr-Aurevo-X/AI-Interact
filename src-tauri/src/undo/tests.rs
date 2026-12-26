use super::*;
use memcore_hook::backup::{file_key, fingerprint, note, session_key};
use serde_json::json;
use std::cell::RefCell;
use tempfile::TempDir;

struct Bench {
    _dir: TempDir,
    work: PathBuf,
    store: Store,
    key: String,
    binned: RefCell<Vec<PathBuf>>,
}

fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let root = backup::locate(&dir.path().join("x").to_string_lossy(), "").unwrap().parent().unwrap().to_path_buf();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let store = Store::at(&root.join("data"));
    store.set_on(true).unwrap();
    Bench { _dir: dir, work, store, key: session_key("s1"), binned: RefCell::default() }
}

impl Bench {
    fn hook(&self, kind: &str, path: &Path) {
        let e = json!({"hook_event_name": kind, "tool_name": "Write", "session_id": "s1", "cwd": self.work, "tool_input": {"file_path": path}});
        note(&self.store, &e, None, &LIMITS, None);
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.work.join(name);
        fs::write(&p, text).unwrap();
        p
    }
    fn ai(&self, path: &Path, text: &str) {
        self.hook("PreToolUse", path);
        fs::write(path, text).unwrap();
        self.hook("PostToolUse", path);
    }
    fn see(&self, path: &Path) -> FileDto {
        files(&self.store, &self.key).into_iter().find(|f| f.id == file_key(path)).expect("listed")
    }
    fn pick(&self, path: &Path, force: bool) -> Pick {
        let f = self.see(path);
        Pick { id: f.id, seen: f.seen, force }
    }
    fn back(&self, p: &Pick) -> Result<(), &'static str> {
        put_back(&self.store, &self.key, p, &|p| self.bin(p))
    }
    fn revert(&self, path: &Path) -> Result<(), &'static str> {
        let f = self.see(path);
        revert(&self.store, &Pick { id: f.revert.expect("can be taken back"), seen: f.seen, force: false }, &|p| self.bin(p))
    }
    fn bin(&self, p: &Path) -> Result<(), &'static str> {
        self.binned.borrow_mut().push(p.into());
        fs::remove_file(p).map_err(|_| "in_use")
    }
    fn saved(&self) -> usize {
        fs::read_dir(self.store.restores()).map_or(0, |d| d.count())
    }
    /// Nothing of ours is left next to the files.
    fn tidy(&self) {
        assert!(!fs::read_dir(&self.work).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".tmp")));
    }
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

#[test]
fn put_back_then_take_it_back() {
    let b = bench();
    let p = b.file("a.txt", "one\ntwo\n");
    b.ai(&p, "by the AI");
    let f = b.see(&p);
    assert_eq!((f.state, f.doubt), ("changed", None));
    assert_eq!(f.before, Some(Side { bytes: 8, lines: Some(2) }));
    assert_eq!(f.now, Some(Side { bytes: 9, lines: Some(1) }));
    b.back(&b.pick(&p, false)).unwrap();
    assert_eq!(read(&p), "one\ntwo\n");
    assert_eq!(b.see(&p).state, "back");
    b.revert(&p).unwrap();
    assert_eq!(read(&p), "by the AI");
    assert_eq!((b.see(&p).state, b.see(&p).doubt), ("changed", None));
    b.back(&b.pick(&p, false)).unwrap();
    assert_eq!(read(&p), "one\ntwo\n");
    b.tidy();
}

#[test]
fn a_file_changed_since_asks_first_and_nothing_is_lost() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai");
    fs::write(&p, "ai + my own work").unwrap();
    assert_eq!(b.see(&p).doubt, Some("since"));
    assert_eq!(b.back(&b.pick(&p, false)), Err("confirm"));
    assert_eq!((read(&p).as_str(), b.saved()), ("ai + my own work", 0));
    b.back(&b.pick(&p, true)).unwrap();
    assert_eq!(read(&p), "start");
    b.revert(&p).unwrap();
    assert_eq!(read(&p), "ai + my own work");
    assert!(b.see(&p).doubt.is_some(), "the warning comes back with the content");
}

#[test]
fn doubts_between_two_writes_and_after_a_write_never_reported() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai");
    fs::write(&p, "mine").unwrap();
    b.ai(&p, "ai again");
    assert_eq!(b.see(&p).doubt, Some("between"));
    let q = b.file("b.txt", "start");
    b.hook("PreToolUse", &q);
    assert_eq!(b.see(&q).state, "same");
    fs::write(&q, "by whom?").unwrap();
    assert_eq!(b.see(&q).doubt, Some("unknown"));
    assert_eq!(b.back(&b.pick(&q, false)), Err("confirm"));
}

#[test]
fn a_file_that_changed_after_the_page_was_drawn_is_left_alone_even_confirmed() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai");
    let old = b.pick(&p, true);
    fs::write(&p, "newer").unwrap();
    assert_eq!(b.back(&old), Err("changed"));
    assert_eq!((read(&p).as_str(), b.saved()), ("newer", 0));
}

#[test]
fn a_created_file_goes_to_the_bin_and_can_come_back() {
    let b = bench();
    let p = b.work.join("new.txt");
    b.ai(&p, "made by the AI");
    assert_eq!((b.see(&p).state, b.see(&p).before), ("created", None));
    b.back(&b.pick(&p, false)).unwrap();
    assert_eq!(*b.binned.borrow(), [p.clone()]);
    assert_eq!(b.see(&p).state, "back");
    b.revert(&p).unwrap();
    assert_eq!(read(&p), "made by the AI");
}

#[test]
fn without_a_bin_a_created_file_stays() {
    let b = bench();
    let p = b.work.join("new.txt");
    b.ai(&p, "made by the AI");
    assert_eq!(put_back(&b.store, &b.key, &b.pick(&p, false), &|_| Err("no_bin")), Err("no_bin"));
    assert_eq!((read(&p).as_str(), b.saved()), ("made by the AI", 0));
}

#[test]
fn a_deleted_file_comes_back() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.hook("PreToolUse", &p);
    fs::remove_file(&p).unwrap();
    b.hook("PostToolUse", &p);
    assert_eq!((b.see(&p).state, b.see(&p).doubt), ("deleted", None));
    b.back(&b.pick(&p, false)).unwrap();
    assert_eq!(read(&p), "start");
}

#[test]
fn one_failure_does_not_stop_the_others_and_is_named() {
    let b = bench();
    let (p, q, r) = (b.file("a.txt", "a0"), b.file("b.txt", "b0"), b.file("c.txt", "c0"));
    for f in [&p, &q, &r] {
        b.ai(f, "ai");
    }
    let picks = [b.pick(&p, false), b.pick(&q, false), b.pick(&r, false)];
    let mut ro = fs::metadata(&q).unwrap().permissions();
    ro.set_readonly(true);
    fs::set_permissions(&q, ro.clone()).unwrap();
    let out = each(&picks, |x| b.back(x));
    #[allow(clippy::permissions_set_readonly_false)]
    ro.set_readonly(false);
    fs::set_permissions(&q, ro).unwrap();
    assert_eq!(out.iter().map(|o| o.error).collect::<Vec<_>>(), [None, Some("not_written"), None]);
    assert_eq!((read(&p), read(&q), read(&r)), ("a0".into(), "ai".into(), "c0".into()));
    assert_eq!(b.saved(), 2, "nothing is kept for the one that failed");
    b.tidy();
}

#[cfg(windows)]
#[test]
fn a_file_held_by_another_program_is_said() {
    use std::os::windows::fs::OpenOptionsExt;
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai");
    let pick = b.pick(&p, false);
    let held = OpenOptions::new().read(true).share_mode(1).open(&p).unwrap();   // others may read, not replace
    assert_eq!(b.back(&pick), Err("in_use"));
    drop(held);
    assert_eq!((read(&p).as_str(), b.saved()), ("ai", 0));
    b.tidy();
}

#[cfg(windows)]
#[test]
fn a_folder_turned_into_a_link_is_not_followed() {
    let b = bench();
    fs::create_dir(b.work.join("sub")).unwrap();
    let p = b.file("sub/a.txt", "start");
    b.ai(&p, "ai");
    let pick = b.pick(&p, true);
    fs::rename(b.work.join("sub"), b.work.join("moved")).unwrap();
    fs::create_dir(b.work.join("other")).unwrap();
    let other = b.file("other/a.txt", "ai");
    let out = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(b.work.join("sub")).arg(b.work.join("other")).output().unwrap();
    assert!(out.status.success());
    assert_eq!(files(&b.store, &b.key)[0].why.as_deref(), Some("link"));
    assert_eq!(b.back(&pick), Err("no_copy"));
    assert_eq!(read(&other), "ai");
}

#[test]
fn skipped_and_damaged_files_are_shown_and_never_written() {
    let b = bench();
    let env = b.file(".env", "KEY=1");
    b.ai(&env, "KEY=2");
    let f = b.see(&env);
    assert_eq!((f.state, f.why.as_deref(), f.now), ("none", Some("secret"), None));
    assert_eq!(b.back(&b.pick(&env, true)), Err("no_copy"));
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai");
    let v0 = b.store.v0(&b.key, &file_key(&p));
    let mut raw = fs::read(&v0).unwrap();
    raw.pop();
    fs::write(&v0, raw).unwrap();
    assert_eq!(b.see(&p).why.as_deref(), Some("damaged"));
    assert_eq!(b.back(&b.pick(&p, true)), Err("damaged"));
    assert_eq!((read(&p), read(&env)), ("ai".into(), "KEY=2".into()));
}

#[test]
fn only_identifiers_are_accepted() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai");
    let seen = fingerprint(b"ai");
    for id in ["", "..", r"..\..\x", "C:/a.txt", &"g".repeat(32), &"a".repeat(32)] {
        let pick = Pick { id: id.into(), seen: seen.clone(), force: true };
        assert_eq!(b.back(&pick), Err("unknown"), "{id}");
        assert_eq!(revert(&b.store, &pick, &|_| panic!()), Err("unknown"), "{id}");
        assert_eq!(put_back(&b.store, id, &b.pick(&p, true), &|_| panic!()), Err("unknown"), "{id}");
    }
    assert!(files(&b.store, "..").is_empty());
    assert_eq!(read(&p), "ai");
}

#[test]
fn a_restore_that_is_not_the_last_one_cannot_be_taken_back() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(&p, "ai 1");
    b.back(&b.pick(&p, false)).unwrap();
    let first = b.see(&p);
    b.ai(&p, "ai 2");
    assert_eq!((b.see(&p).state, b.see(&p).doubt), ("changed", None));
    b.back(&b.pick(&p, false)).unwrap();
    let old = Pick { id: first.revert.unwrap(), seen: first.seen, force: false };
    assert_eq!(revert(&b.store, &old, &|_| panic!()), Err("changed"));
    b.revert(&p).unwrap();
    assert_eq!(read(&p), "ai 2");
}

#[test]
fn the_state_lists_sessions_with_their_folder() {
    let b = bench();
    b.ai(&b.file("a.txt", "start"), "ai");
    let s = state(&b.store, &LIMITS);
    assert!(s.on && s.bytes > 0);
    assert_eq!((s.days, s.sessions.len()), (14, 1));
    assert_eq!((s.sessions[0].session.as_str(), s.sessions[0].files), ("s1", 1));
    assert_eq!(s.sessions[0].folder, b.work.to_string_lossy());
    assert!((now_ms() - s.sessions[0].last_ms).abs() < 60_000);
}

/// Uses the real Recycle Bin: `cargo test -p ai-interact -- --ignored real_recycle_bin`.
#[cfg(windows)]
#[test]
#[ignore]
fn real_recycle_bin() {
    let b = bench();
    let p = b.work.join("ai-interact-undo-trial.txt");
    b.ai(&p, "made by a test");
    put_back(&b.store, &b.key, &b.pick(&p, false), &recycle).unwrap();
    assert!(!p.exists());
    b.revert(&p).unwrap();
    assert_eq!(read(&p), "made by a test");
}
