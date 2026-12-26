//! "Undo what the AI did": what the relay keeps, and what it refuses to keep.

use memcore_hook::backup::*;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const S: &str = "session-1";

struct Bench {
    _dir: TempDir,
    work: PathBuf,
    store: Store,
    limits: Limits,
}

fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let root = locate(&dir.path().join("x").to_string_lossy(), "").unwrap().parent().unwrap().to_path_buf();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    let store = Store::at(&root.join("data"));
    store.set_on(true).unwrap();
    Bench { _dir: dir, work, store, limits: LIMITS }
}

fn event(kind: &str, tool: &str, session: &str, cwd: &Path, input: Value) -> Value {
    json!({"hook_event_name": kind, "tool_name": tool, "session_id": session, "cwd": cwd, "tool_input": input})
}

impl Bench {
    fn pre(&self, session: &str, path: &Path) {
        note(&self.store, &event("PreToolUse", "Write", session, &self.work, json!({"file_path": path})), None, &self.limits, None);
    }
    fn post(&self, session: &str, path: &Path) {
        note(&self.store, &event("PostToolUse", "Write", session, &self.work, json!({"file_path": path})), None, &self.limits, None);
    }
    /// A whole write by an AI.
    fn ai(&self, session: &str, path: &Path, text: &str) {
        self.pre(session, path);
        fs::write(path, text).unwrap();
        self.post(session, path);
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let p = self.work.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }
    fn kept(&self, session: &str, path: &Path) -> Option<(Record, Vec<u8>)> {
        read_record(&self.store.v0(&session_key(session), &file_key(path)))
    }
    fn why(&self, session: &str, path: &Path) -> String {
        match self.kept(session, path).expect("a record").0.before {
            Before::Skipped(why) => why,
            other => panic!("not skipped: {other:?}"),
        }
    }
    /// Every byte written below the data folder.
    fn all_bytes(&self) -> Vec<u8> {
        fn walk(d: &Path, out: &mut Vec<u8>) {
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() { walk(&e.path(), out) } else { out.extend(fs::read(e.path()).unwrap()) }
            }
        }
        let mut out = Vec::new();
        walk(&self.store.dir, &mut out);
        out
    }
}

fn holds(all: &[u8], text: &str) -> bool {
    all.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn keeps_the_version_from_before_the_first_write_only() {
    let b = bench();
    let p = b.file("a.txt", "one\ntwo\n");
    b.ai(S, &p, "by the AI");
    b.ai(S, &p, "by the AI, again");
    let (rec, data) = b.kept(S, &p).unwrap();
    assert_eq!(data, b"one\ntwo\n");
    assert_eq!(rec.path, p);
    let (key, file) = (session_key(S), file_key(&p));
    assert_eq!(b.store.after(&key, &file).unwrap().fingerprint, fingerprint(b"by the AI, again"));
    assert!(!b.store.is_mixed(&key, &file));
}

#[test]
fn a_new_file_is_recorded_as_created() {
    let b = bench();
    let p = b.work.join("new folder").join("new.txt");
    b.pre(S, &p);
    assert_eq!(b.kept(S, &p).unwrap().0.before, Before::Created);
}

#[test]
fn a_change_by_someone_else_between_two_writes_is_marked() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai(S, &p, "ai 1");
    fs::write(&p, "the user").unwrap();
    b.ai(S, &p, "ai 2");
    assert!(b.store.is_mixed(&session_key(S), &file_key(&p)));
    assert_eq!(b.kept(S, &p).unwrap().1, b"start");
}

#[test]
fn two_sessions_on_one_file_each_keep_their_own_start() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.ai("s1", &p, "one");
    b.ai("s2", &p, "two");
    assert_eq!(b.kept("s1", &p).unwrap().1, b"start");
    assert_eq!(b.kept("s2", &p).unwrap().1, b"one");
}

#[test]
fn relays_at_the_same_moment_leave_one_whole_copy() {
    let b = bench();
    let p = b.file("a.txt", &"x".repeat(300_000));
    std::thread::scope(|t| {
        for i in 0..12 {
            let (b, p) = (&b, &p);
            t.spawn(move || b.pre(if i % 2 == 0 { "s1" } else { "s2" }, p));
        }
    });
    for s in ["s1", "s2"] {
        assert_eq!(b.kept(s, &p).unwrap().1.len(), 300_000);
        let left: Vec<_> = fs::read_dir(b.store.sessions().join(session_key(s))).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 2, "session.json and one copy: {left:?}");
    }
}

#[test]
fn another_ai_has_its_own_sessions() {
    let b = bench();
    let p = b.file("a.txt", "start");
    note(&b.store, &event("PreToolUse", "Edit", S, &b.work, json!({"file_path": "a.txt"})), Some("codex"), &b.limits, None);
    assert!(b.kept(S, &p).is_none());
    assert_eq!(b.kept("codex:session-1", &p).unwrap().1, b"start");
}

#[test]
fn a_patch_names_its_files() {
    let b = bench();
    let (u, d, m) = (b.file("up.txt", "u"), b.file("sub/del.txt", "d"), b.file("old.txt", "m"));
    let patch = "*** Begin Patch\n*** Update File: up.txt\n@@\n-u\n+*** Add File: no.txt\n*** Delete File: sub/del.txt\n*** Update File: old.txt\n*** Move to: moved.txt\n*** Add File: add.txt\n+x\n*** End Patch";
    for input in [json!({"command": patch}), json!(patch)] {
        note(&b.store, &event("PreToolUse", "apply_patch", S, &b.work, input), Some("codex"), &b.limits, None);
    }
    let s = "codex:session-1";
    assert_eq!(b.kept(s, &u).unwrap().1, b"u");
    assert_eq!(b.kept(s, &d).unwrap().1, b"d");
    assert_eq!(b.kept(s, &m).unwrap().1, b"m");
    assert_eq!(b.kept(s, &b.work.join("moved.txt")).unwrap().0.before, Before::Created);
    assert_eq!(b.kept(s, &b.work.join("add.txt")).unwrap().0.before, Before::Created);
    assert!(b.kept(s, &b.work.join("no.txt")).is_none());
}

#[test]
fn reads_and_shell_commands_keep_nothing() {
    let b = bench();
    let p = b.file("a.txt", "start");
    for tool in ["Read", "Bash", "Grep"] {
        note(&b.store, &event("PreToolUse", tool, S, &b.work, json!({"file_path": p, "command": "rm a.txt"})), None, &b.limits, None);
    }
    assert!(!b.store.sessions().exists());
}

#[test]
fn secrets_are_named_but_never_copied() {
    let b = bench();
    for name in [".env", ".env.local", "prod.env", "server.pem", "my.key", "id_rsa", "id_ed25519.bak", "credentials.json", "Secrets.yaml",
        ".npmrc", "auth.json", ".ssh/config", ".aws/anything", "secrets/a.txt", "passwords.txt", "store.kdbx"] {
        let p = b.file(name, "TOP-SECRET-VALUE");
        b.ai(S, &p, "TOP-SECRET-VALUE 2");
        assert_eq!(b.why(S, &p), "secret", "{name}");
    }
    let pasted = b.file("notes.txt", "TOP-SECRET-VALUE\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc");
    b.pre(S, &pasted);
    assert_eq!(b.why(S, &pasted), "secret");
    assert!(!holds(&b.all_bytes(), "TOP-SECRET-VALUE"));
    for name in ["src/password-form.tsx", "environment.ts", "keyboard.rs", "tokenizer.py"] {
        let p = b.file(name, "code");
        b.pre(S, &p);
        assert_eq!(b.kept(S, &p).unwrap().1, b"code", "{name}");
    }
}

#[test]
fn network_device_and_reserved_places_are_refused() {
    let place = |p: &str| locate(p, r"C:\").map_err(|(_, w)| w);
    for p in [r"\\server\share\a.txt", "//server/share/a.txt", r"\\?\C:\a.txt", r"\\.\PhysicalDrive0", r"C:\a.txt:stream", "", "a\0b"] {
        assert_eq!(place(p), Err("place"), "{p:?}");
    }
    assert!(locate("a.txt", "relative").is_err());
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    if !home.is_empty() {
        for p in [r".claude\settings.json", r".CLAUDE\projects\x\memory\a.md", r".codex\config.toml"] {
            assert_eq!(place(&format!(r"{home}\{p}")), Err("ai_data"), "{p}");
        }
    }
    let b = bench();
    let p = b.file(".git/config", "x");
    b.pre(S, &p);
    assert_eq!(b.why(S, &p), "place");
}

#[cfg(windows)]
fn junction(link: &Path, to: &Path) {
    let out = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(to).output().unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[cfg(windows)]
#[test]
fn the_folders_of_a_path_are_resolved_and_judged_again() {
    let b = bench();
    let real = b.file("real/a.txt", "start");
    junction(&b.work.join("door"), &b.work.join("real"));
    b.ai(S, &b.work.join("door").join("a.txt"), "ai");
    assert_eq!(b.kept(S, &real).unwrap().1, b"start", "one record, under the real place");
    // An innocent name that leads to a folder of keys.
    b.file(".ssh/config", "TOP-SECRET-VALUE");
    junction(&b.work.join("innocent"), &b.work.join(".ssh"));
    let shown = b.work.join("innocent").join("config");
    b.pre(S, &shown);
    assert_eq!(b.why(S, &shown), "secret");
    assert!(!holds(&b.all_bytes(), "TOP-SECRET-VALUE"));
}

#[cfg(windows)]
#[test]
fn a_file_that_is_a_link_is_refused() {
    let b = bench();
    let real = b.file("real.txt", "elsewhere");
    let link = b.work.join("link.txt");
    if std::os::windows::fs::symlink_file(&real, &link).is_err() {
        eprintln!("NOT CHECKED: this account may not create symbolic links");
        return;
    }
    b.pre(S, &link);
    assert_eq!(b.why(S, &link), "link");
    assert_eq!(read_file(&link, LOOK_MAX, None), Err("link"));
    assert!(!holds(&b.all_bytes(), "elsewhere"));
}

#[test]
fn limits_on_one_file_and_on_the_number_of_files() {
    let mut b = bench();
    b.limits.file = 10;
    b.limits.files = 3;
    let big = b.file("big.txt", "01234567890");
    b.pre(S, &big);
    assert_eq!(b.why(S, &big), "too_big");
    for i in 0..4 {
        b.pre(S, &b.file(&format!("{i}.txt"), "x"));
    }
    let dir = b.store.sessions().join(session_key(S));
    assert_eq!(fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "v0")).count(), 3);
    assert!(dir.join("more").exists());
}

fn age(path: &Path, days: u64) {
    let t = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
    for e in fs::read_dir(path).unwrap().flatten() {
        fs::File::options().write(true).open(e.path()).unwrap().set_modified(t).unwrap();
    }
}

#[test]
fn space_is_made_from_old_sessions_never_from_recent_ones() {
    let mut b = bench();
    // Large next to the notes kept with each copy, whose size follows the length of the temp path.
    b.limits.total = 30_000;
    let text = "x".repeat(10_000);
    let p = b.file("a.txt", &text);
    b.pre("old", &p);
    b.pre("recent", &p);
    b.pre("refused", &p);
    assert_eq!(b.why("refused", &p), "full");
    age(&b.store.sessions().join(session_key("old")), 3);
    b.pre("welcome", &p);
    assert!(b.kept("old", &p).is_none(), "the oldest left");
    assert!(b.kept("recent", &p).is_some());
    assert_eq!(b.kept("welcome", &p).unwrap().1.len(), 10_000);
    assert!(b.store.bytes() <= 30_000, "{}", b.store.bytes());
}

#[test]
fn old_sessions_go_even_when_there_is_room() {
    let b = bench();
    let p = b.file("a.txt", "x");
    b.pre("old", &p);
    b.pre("new", &p);
    age(&b.store.sessions().join(session_key("old")), 15);
    b.store.sweep(&b.limits, 0, now_ms());
    assert!(b.kept("old", &p).is_none());
    assert!(b.kept("new", &p).is_some());
    assert!(!fs::read_dir(&b.store.dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("old-")));
}

#[test]
fn out_of_time_is_said_and_a_write_seen_too_late_too() {
    let b = bench();
    let p = b.file("a.txt", "x");
    note(&b.store, &event("PreToolUse", "Write", S, &b.work, json!({"file_path": p})), None, &b.limits, Some(Instant::now()));
    assert_eq!(b.why(S, &p), "late");
    let q = b.file("b.txt", "already written");
    b.post(S, &q);
    assert_eq!(b.why(S, &q), "late");
    // What came first is not replaced by a later, wrong "before".
    b.pre(S, &q);
    assert_eq!(b.why(S, &q), "late");
}

#[test]
fn a_damaged_copy_is_never_given_back() {
    let b = bench();
    let p = b.file("a.txt", "start");
    b.pre(S, &p);
    let v0 = b.store.v0(&session_key(S), &file_key(&p));
    let mut raw = fs::read(&v0).unwrap();
    *raw.last_mut().unwrap() ^= 1;
    fs::write(&v0, raw).unwrap();
    assert!(read_record(&v0).is_none());
}

#[test]
fn clear_removes_every_copy_and_keeps_the_switch() {
    let b = bench();
    b.pre(S, &b.file("a.txt", "start"));
    b.store.clear().unwrap();
    assert!(b.store.is_on());
    assert_eq!(b.store.bytes(), 0);
    assert!(!holds(&b.all_bytes(), "start"));
    b.store.set_on(false).unwrap();
    assert!(!b.store.is_on());
}
