//! Coordination view, reader side: reads the coordination documents, crosses them with git and with the writes the
//! agents announced, and gives one snapshot to the interface. This file is read-only: nothing here writes to a document
//! or a repository (`coord_papers.rs` does, on the user's click only); the only files written are `<data>/coordination.json` (the user's settings) and `<data>/coordination-journal.json`
//! (which alerts were told or looked at, and the states noticed: no text of a document).
//! The pure logic (parsers, judge) is in `memcore_core::coord`. This module owns the disk, the clock and the thread.

use crate::live::{drive_is_local, log, now_ms, Live};
use memcore_core::codetree::is_link;
use memcore_core::coord::alerts::{self, Alert};
use memcore_core::coord::changes::{key, Change, ChangedFile, Engine, Near, Place, Round};
use memcore_core::coord::docs::{self, DocIn, DocsCfg};
use memcore_core::coord::folder;
use memcore_core::coord::journal::{Event, Journal};
use memcore_core::coord::locks::{self, Reservation};
use memcore_core::coord::privacy::Privacy;
use memcore_core::coord::{components, project_named, Mission, F, ProjectCfg, Settings};
use memcore_core::coord::{porcelain, words};
use memcore_core::sessions::split_agent;
use serde::Serialize;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, Metadata, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[path = "coord_folders.rs"]
pub mod folders;
#[path = "coord_papers.rs"]
pub mod papers;
use folders::{FolderDto, Folders, PlaceDto, Spots};

/// The documents read, in the folder of the coordination root (never anything else is opened there).
const DOCS: [&str; 8] = ["TASKS.md", "PROGRESS.md", "DECISIONS.md", "HANDOFF.md", "CODEX.md", "REVIEW.md", "DEPLOYMENT.md", "LOCKS.json"];
const MAX_DOC: u64 = 1 << 20;
const MAX_LOCKS: u64 = 64 << 10;
const MAX_FP: u64 = 1 << 20;
const MAX_GIT_OUT: usize = 256 << 10;
const GIT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PROJECTS_READ: usize = 6;
const MAX_PROJECTS: usize = 20;
const MAX_DENIED: usize = 50;
const MAX_TEXT: usize = 500;
const OPEN_FOR_MS: i64 = 25_000;
const DOCS_EVERY_MS: i64 = 2_000;
const GIT_EVERY_MS: i64 = 30_000;
const GIT_AFTER_WRITE_MS: i64 = 15_000;
const FRESH_MS: i64 = 10_000;
const KICK_MS: i64 = 5_000;
const CLOSED_EVERY_MS: u64 = 5_000;
/// Behind a closed view, when the user asked for alerts: how often the documents are looked at, and how long the windows have to open first.
const WATCH_EVERY_MS: i64 = 60_000;
const WATCH_AFTER_MS: i64 = 20_000;
const MAX_JOURNAL: u64 = 2 << 20;
/// How long new folders are read as a whole after git gave too much or took too long.
const COARSE_MS: i64 = 10 * 60_000;
const PANIC_WINDOW_MS: i64 = 10 * 60_000;
const IDLE_STATES: [&str; 4] = ["idle", "done", "wait", "sleep"];

// ---------------------------------------------------------------- snapshot

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocDto {
    pub name: String,
    /// ok | missing | too_big | unreadable | invalid | waiting
    pub state: &'static str,
    pub read_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDto {
    pub id: &'static str,
    pub state: String,
    pub last_ms: i64,
    pub sessions: usize,
    pub folders: Vec<String>,
    pub project: Option<String>,
    /// Every declared project where one of its sessions is open.
    pub projects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub id: String,
    pub label: String,
    pub private: bool,
    /// ok | missing | refused | not_a_repository | busy | error | too_many
    pub state: &'static str,
    pub branch: Option<String>,
    pub changed: usize,
    pub checked_ms: i64,
}

/// What a round produced (the part of the snapshot that is not bookkeeping).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    docs: Vec<DocDto>,
    skipped: usize,
    agents: Vec<AgentDto>,
    projects: Vec<ProjectDto>,
    missions: Vec<Mission>,
    reservations: Vec<Reservation>,
    changes: Vec<Change>,
    changes_total: usize,
    /// Announcements and activities of the last day that could not be kept: a change may be missed, or lack its author.
    lost: usize,
    /// Recent judgements that became final too early to be corrected by an announcement received late.
    settled_early: usize,
    /// Coordination folders found in the projects and in the root, and the places looked at.
    folders: Vec<FolderDto>,
    places: Vec<PlaceDto>,
    /// What needs a look, and the changes noticed between two looks.
    alerts: Vec<Alert>,
    history: Vec<Event>,
}

/// One alert for a notification. Of a private project, only that something happened.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct News {
    pub id: String,
    pub kind: &'static str,
    pub sure: bool,
    pub private: bool,
    pub mission: String,
    pub project: Option<String>,
    pub who: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: u64,
    pub at_ms: i64,
    pub fresh: bool,
    /// off | starting | ready | stopped
    pub status: &'static str,
    pub problem: Option<&'static str>,
    pub heartbeat_ms: i64,
    pub config: Settings,
    #[serde(flatten)]
    body: Body,
}

// ---------------------------------------------------------------- settings file

fn clip(s: &str) -> String {
    s.trim().chars().take(MAX_TEXT).collect()
}

/// A prefix as the interface sends it ("ATL") or as written in a document ("atl-"): upper case, no trailing dash.
fn norm_prefix(p: &str) -> Option<String> {
    let t = p.trim().trim_end_matches('-').to_ascii_uppercase();
    ((2..=6).contains(&t.len()) && t.chars().all(|c| c.is_ascii_uppercase())).then_some(t)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "project".into() } else { out.chars().take(40).collect() }
}

/// Limits and clean forms of settings, whoever wrote them. Ids kept when valid and unique, otherwise made from the label.
fn normalize(mut s: Settings) -> Settings {
    s.root = clip(&s.root);
    s.owner_name = clip(&s.owner_name).chars().take(80).collect();
    s.denied = s.denied.iter().map(|d| clip(d)).filter(|d| !d.is_empty()).take(MAX_DENIED).collect();
    s.projects.truncate(MAX_PROJECTS);
    s.alerts.days = s.alerts.days.clamp(1, 90);
    s.alerts.muted = alerts::GROUPS.iter().map(|(g, _)| g.to_string()).filter(|g| s.alerts.muted.contains(g)).collect();
    let mut used: HashSet<String> = HashSet::new();
    for p in &mut s.projects {
        p.path = clip(&p.path);
        p.label = clip(&p.label).chars().take(80).collect();
        if p.label.is_empty() {
            p.label = Path::new(&p.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
        p.prefixes = p.prefixes.iter().filter_map(|x| norm_prefix(x)).collect::<Vec<_>>();
        p.prefixes.dedup();
        // An id travels in the snapshot: the one of a private project never carries a name.
        let base = if p.private { if is_private_id(&p.id) { p.id.clone() } else { "private".into() } } else if p.id.trim().is_empty() { slug(&p.label) } else { slug(&p.id) };
        let mut id = base.clone();
        let mut n = 2;
        while !used.insert(id.clone()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        p.id = id;
    }
    s
}

/// `private` or `private-2`: an id given here, that says nothing.
fn is_private_id(id: &str) -> bool {
    id.strip_prefix("private").is_some_and(|n| n.is_empty() || n.strip_prefix('-').is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
}

/// The settings file: missing = defaults (off); unreadable or invalid = `None` (left alone, reported).
fn load_settings(path: &Path) -> Option<Settings> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Settings::default()),
        Err(_) => return None,
        Ok(m) if is_link(&m) || !m.is_file() || m.len() > 256 << 10 => return None,
        Ok(_) => {}
    }
    let text = fs::read_to_string(path).ok()?;
    let s: Settings = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    Some(normalize(s))
}

/// Atomic like `SettingsDto::save`: a temporary file, then a rename.
fn save_settings(path: &Path, s: &Settings) -> Result<(), String> {
    save_json(path, s)
}
fn save_json<T: Serialize>(path: &Path, s: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Applies the subset of `{enabled, root, ownerName, denied, projects, alerts}` that `change` carries; `None` when a value has the wrong shape.
fn apply_change(cur: &Settings, change: &Value) -> Option<Settings> {
    let o = change.as_object()?;
    let mut s = cur.clone();
    if let Some(v) = o.get("enabled") {
        s.enabled = v.as_bool()?;
    }
    if let Some(v) = o.get("root") {
        s.root = v.as_str()?.to_string();
    }
    if let Some(v) = o.get("ownerName") {
        s.owner_name = v.as_str()?.to_string();
    }
    if let Some(v) = o.get("denied") {
        s.denied = v.as_array()?.iter().map(|x| x.as_str().map(String::from)).collect::<Option<Vec<_>>>()?;
    }
    if let Some(v) = o.get("alerts") {
        s.alerts = serde_json::from_value(v.clone()).ok()?;
    }
    if let Some(v) = o.get("projects") {
        s.projects = v.as_array()?.iter().map(|x| serde_json::from_value::<ProjectCfg>(x.clone()).ok()).collect::<Option<Vec<_>>>()?;
    }
    Some(normalize(s))
}

/// The journal of the alerts: missing, too big, a link or unreadable = a new one (it only remembers what was already told).
fn load_journal(path: &Path) -> Journal {
    let plain = fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !is_link(&m) && m.len() <= MAX_JOURNAL);
    let text = if plain { fs::read_to_string(path).unwrap_or_default() } else { String::new() };
    serde_json::from_str::<Journal>(&text).unwrap_or_default().bounded()
}

// ---------------------------------------------------------------- folder checks

#[cfg(windows)]
fn strip_verbatim(p: PathBuf) -> Option<PathBuf> {
    let s = p.to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.starts_with("UNC\\") {
            return None;
        }
        return Some(PathBuf::from(rest));
    }
    Some(p)
}

#[cfg(not(windows))]
fn strip_verbatim(p: PathBuf) -> Option<PathBuf> {
    Some(p)
}

#[derive(Debug, PartialEq, Eq)]
enum DirErr {
    Missing,
    Refused,
}

/// An absolute folder on a local drive, links resolved, not a network path.
fn resolve_dir(raw: &str) -> Result<PathBuf, DirErr> {
    let t = raw.trim();
    let b = t.as_bytes();
    let drive_ok = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    if !drive_ok || !drive_is_local(b[0] as char) {
        return Err(DirErr::Refused);
    }
    let canon = fs::canonicalize(t).map_err(|_| DirErr::Missing)?;
    let canon = strip_verbatim(canon).ok_or(DirErr::Refused)?;
    let s = canon.to_string_lossy().into_owned();
    let cb = s.as_bytes();
    if cb.len() < 3 || !cb[0].is_ascii_alphabetic() || cb[1] != b':' || !drive_is_local(cb[0] as char) {
        return Err(DirErr::Refused);
    }
    if !canon.is_dir() {
        return Err(DirErr::Missing);
    }
    Ok(canon)
}

fn is_full_path(p: &str) -> bool {
    let b = p.trim().as_bytes();
    b.starts_with(b"\\\\") || b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// `file` sits in `base` once the links of its folder are resolved (`base` is already resolved).
fn stays_inside(base: &Path, file: &Path, seen: &mut HashMap<PathBuf, bool>) -> bool {
    let Some(dir) = file.parent() else { return false };
    if let Some(ok) = seen.get(dir) {
        return *ok;
    }
    let ok = fs::canonicalize(dir).ok().and_then(strip_verbatim).is_some_and(|d| comps(&d).starts_with(&comps(base)));
    seen.insert(dir.to_path_buf(), ok);
    ok
}

fn comps(p: &Path) -> Vec<String> {
    components(&p.to_string_lossy())
}

/// The folder is a denied one, inside one, or contains one (by component, case-insensitive).
fn hits_denied(p: &Path, denied: &[Vec<String>]) -> bool {
    let c = comps(p);
    denied.iter().any(|d| !d.is_empty() && (c.starts_with(d) || d.starts_with(&c)))
}

fn in_denied(folder: &[String], denied: &[Vec<String>]) -> bool {
    denied.iter().any(|d| !d.is_empty() && folder.starts_with(d))
}

/// Files known by name whatever git lists: changed before, reserved, or announced (lower case -> as written).
fn named_files(id: &str, before: &HashSet<String>, res: &[Reservation], ann: &HashSet<String>) -> BTreeMap<String, String> {
    let own = key(Some(id), "");
    let announced = ann.iter().filter_map(|k| k.strip_prefix(&own)).map(String::from);
    let reserved = res.iter().filter(|r| r.state == "ok" && r.project.as_deref() == Some(id)).flat_map(|r| r.include.iter().cloned());
    announced.chain(reserved).chain(before.iter().cloned()).map(|p| (p.to_lowercase(), p)).collect()
}

/// Components of the denied folders, links resolved when the folder exists.
fn denied_comps(denied: &[String]) -> Vec<Vec<String>> {
    denied
        .iter()
        .map(|d| match fs::canonicalize(d).ok().and_then(strip_verbatim) {
            Some(p) => comps(&p),
            None => components(d),
        })
        .filter(|c| !c.is_empty())
        .collect()
}

/// Words that never leave the module: last component of every denied folder, labels and folder names of private projects.
fn private_words(s: &Settings) -> Vec<String> {
    let last = |p: &str| p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let mut w: Vec<String> = s.denied.iter().map(|d| last(d)).collect();
    for p in s.projects.iter().filter(|p| p.private) {
        w.push(p.label.clone());
        w.push(last(&p.path));
    }
    w.retain(|x| x.chars().count() >= 3);
    w
}

struct Checked {
    root: PathBuf,
    denied: Vec<Vec<String>>,
}

fn check_config(s: &Settings) -> Result<Checked, &'static str> {
    if s.root.trim().is_empty() {
        return Err("not_configured");
    }
    // A forbidden folder that is not a full path would protect nothing: refuse to read rather than ignore it.
    if s.denied.iter().any(|d| !is_full_path(d)) {
        return Err("denied_missing");
    }
    let denied = denied_comps(&s.denied);
    if denied.is_empty() {
        return Err("denied_missing");
    }
    let root = resolve_dir(&s.root).map_err(|e| if e == DirErr::Missing { "root_missing" } else { "root_refused" })?;
    if hits_denied(&root, &denied) {
        return Err("root_refused");
    }
    Ok(Checked { root, denied })
}

// ---------------------------------------------------------------- reading files

fn mtime_ms(m: &Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Opened without following a link and with full sharing, so a writer is never blocked by this reader.
fn open_safe(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | WRITE | DELETE, and FILE_FLAG_OPEN_REPARSE_POINT (a link is opened, not followed).
        o.share_mode(7).custom_flags(0x0020_0000);
    }
    o.open(path)
}

#[derive(Debug, PartialEq, Eq)]
enum DocErr {
    Missing,
    TooBig,
    Unreadable,
    /// A link, or not a regular file.
    Invalid,
    /// Size or date moved while reading: a writer is at work.
    Waiting,
}

struct Got {
    bytes: Vec<u8>,
    size: u64,
    mtime: i64,
}

fn read_limited(path: &Path, cap: u64) -> Result<Got, DocErr> {
    // A link or a folder is told before any open (opening a junction as a file fails with another error).
    if let Ok(m) = fs::symlink_metadata(path) {
        if is_link(&m) || !m.is_file() {
            return Err(DocErr::Invalid);
        }
    }
    let f = open_safe(path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { DocErr::Missing } else { DocErr::Unreadable })?;
    let before = f.metadata().map_err(|_| DocErr::Unreadable)?;
    if is_link(&before) || !before.is_file() {
        return Err(DocErr::Invalid);
    }
    if before.len() > cap {
        return Err(DocErr::TooBig);
    }
    let mut bytes = Vec::new();
    f.take(cap + 1).read_to_end(&mut bytes).map_err(|_| DocErr::Unreadable)?;
    if bytes.len() as u64 > cap {
        return Err(DocErr::TooBig);
    }
    let after = open_safe(path).and_then(|g| g.metadata()).unwrap_or(before.clone());
    let f2 = (before.len(), mtime_ms(&before));
    if bytes.len() as u64 != before.len() || (after.len(), mtime_ms(&after)) != f2 {
        return Err(DocErr::Waiting);
    }
    Ok(Got { bytes, size: before.len(), mtime: f2.1 })
}

fn stat_file(p: &Path) -> Option<(u64, i64)> {
    let m = fs::symlink_metadata(p).ok()?;
    (!is_link(&m) && m.is_file()).then(|| (m.len(), mtime_ms(&m)))
}

fn hash_of(size: u64, bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    size.hash(&mut h);
    bytes.hash(&mut h);
    h.finish()
}

/// Size, date and content fingerprint of the files looked at.
type FpCache = HashMap<PathBuf, (u64, i64, u64)>;

/// Size and date first; the content (up to 1 MiB) only when the date or size changed since the last look.
fn fingerprint(path: &Path, before: &FpCache, cache: &mut FpCache) -> Option<(u64, i64)> {
    let (size, mtime) = stat_file(path)?;
    if let Some(&(s, t, fp)) = before.get(path).filter(|(s, t, _)| (*s, *t) == (size, mtime)) {
        cache.insert(path.to_path_buf(), (s, t, fp));
        return Some((fp, mtime));
    }
    let fp = match open_safe(path).and_then(|f| {
        let mut b = Vec::new();
        f.take(MAX_FP).read_to_end(&mut b).map(|_| b)
    }) {
        Ok(b) => hash_of(size, &b),
        Err(_) => hash_of(size, &mtime.to_le_bytes()),
    };
    cache.insert(path.to_path_buf(), (size, mtime, fp));
    Some((fp, mtime))
}

// ---------------------------------------------------------------- git

#[derive(Debug, PartialEq, Eq)]
enum RunErr {
    Busy,
    Failed,
    Stopped,
    /// More output than is read.
    TooMuch,
}

/// Runs a command to its end, at most `limit`, output read up to `MAX_GIT_OUT`; killed when `stop` says so.
fn run_limited(mut cmd: Command, limit: Duration, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunErr> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|_| RunErr::Failed)?;
    let mut out = child.stdout.take().ok_or(RunErr::Failed)?;
    let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let over2 = over.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match out.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if buf.len() + n > MAX_GIT_OUT {
                        over2.store(true, Ordering::SeqCst);
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
            }
        }
        let _ = tx.send(buf);
    });
    let started = Instant::now();
    let verdict = loop {
        match child.try_wait() {
            Ok(Some(st)) => break if st.success() { Ok(()) } else { Err(RunErr::Failed) },
            Ok(None) => {}
            Err(_) => break Err(RunErr::Failed),
        }
        let err = if stop() {
            Some(RunErr::Stopped)
        } else if started.elapsed() >= limit {
            Some(RunErr::Busy)
        } else if over.load(Ordering::SeqCst) {
            Some(RunErr::TooMuch)
        } else {
            None
        };
        if let Some(e) = err {
            let _ = child.kill();
            let _ = child.wait();
            break Err(e);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if verdict.is_err() && over.load(Ordering::SeqCst) {
        return Err(RunErr::TooMuch); // git may end by itself on the closed pipe
    }
    verdict?;
    // A process left behind by the command may keep the pipe open: the output is waited for, but not for ever.
    let buf = rx.recv_timeout(Duration::from_secs(1)).map_err(|_| RunErr::Failed)?;
    if over.load(Ordering::SeqCst) {
        return Err(RunErr::TooMuch);
    }
    Ok(buf)
}

/// `each`: every new file by name, not only the new folder that holds it (a reservation may be on one of them).
fn git_status(dir: &Path, each: bool, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunErr> {
    let mut cmd = Command::new("git");
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "status", "--porcelain=v2", "--branch", "-z", if each { "--untracked-files=all" } else { "--untracked-files=normal" }]).current_dir(dir);
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        cmd.env_remove(k);
    }
    run_limited(cmd, GIT_TIMEOUT, stop)
}

// ---------------------------------------------------------------- shared state

struct St {
    settings: Settings,
    /// The settings file exists and cannot be read: left alone.
    invalid: bool,
    running: bool,
    status: &'static str,
    problem: Option<&'static str>,
    open_until: i64,
    force_full: bool,
    last_full: i64,
    heartbeat: i64,
    body: Body,
    spots: Spots,
    hash: u64,
    revision: u64,
    emit_pending: bool,
    last_emit: i64,
}

struct Shared {
    live: Live,
    data: PathBuf,
    st: Mutex<St>,
    cv: Condvar,
    /// Bumped to stop the running thread (and its git) at once.
    gen: AtomicU64,
    /// One `set` at a time (file write outside the state lock).
    set_lock: Mutex<()>,
    /// Written by the worker and by the page's click, one at a time.
    journal: Mutex<Journal>,
    #[cfg(test)]
    probe: Mutex<Option<Probe>>,
}

/// Called at named points of a round: a test acts right there, without waiting for a lucky moment.
#[cfg(test)]
type Probe = Arc<dyn Fn(&'static str) + Send + Sync>;

#[derive(Clone)]
pub struct Coord(Arc<Shared>);

impl Shared {
    #[cfg(not(test))]
    #[inline]
    fn at(&self, _point: &'static str) {}
    #[cfg(test)]
    fn at(&self, point: &'static str) {
        let probe = self.probe.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if let Some(f) = probe {
            f(point);
        }
    }
    fn st(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn file(&self) -> PathBuf {
        self.data.join("coordination.json")
    }
    fn journal_file(&self) -> PathBuf {
        self.data.join("coordination-journal.json")
    }
    fn journal(&self) -> MutexGuard<'_, Journal> {
        self.journal.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Kept in memory when it cannot be written: the alerts are still right, some may be told again after a restart.
    fn save_journal(&self, j: &Journal) {
        if let Err(e) = save_json(&self.journal_file(), j) {
            log(&format!("coordination: journal not saved: {e}"));
        }
    }
    fn snapshot(&self, st: &St, now: i64) -> Snapshot {
        Snapshot {
            revision: st.revision,
            at_ms: now,
            fresh: st.status == "ready" && st.last_full > 0 && now - st.last_full < FRESH_MS,
            status: st.status,
            problem: st.problem,
            heartbeat_ms: st.heartbeat,
            config: st.settings.clone(),
            body: st.body.clone(),
        }
    }
}

/// Hash of what the page shows: clock-only fields are left out, so a quiet round does not count as a change.
fn content_hash(body: &Body, status: &str, problem: Option<&str>, settings: &Settings) -> u64 {
    let mut v = serde_json::to_value(body).unwrap_or(Value::Null);
    if let Some(a) = v.get_mut("docs").and_then(Value::as_array_mut) {
        a.iter_mut().for_each(|d| {
            d.as_object_mut().map(|o| o.remove("readMs"));
        });
    }
    if let Some(a) = v.get_mut("projects").and_then(Value::as_array_mut) {
        a.iter_mut().for_each(|d| {
            d.as_object_mut().map(|o| o.remove("checkedMs"));
        });
    }
    if let Some(a) = v.get_mut("agents").and_then(Value::as_array_mut) {
        a.iter_mut().for_each(|d| {
            d.as_object_mut().map(|o| o.remove("lastMs"));
        });
    }
    let mut h = DefaultHasher::new();
    v.to_string().hash(&mut h);
    status.hash(&mut h);
    problem.hash(&mut h);
    serde_json::to_string(settings).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Notes a panic at `now`; true at the third within ten minutes.
fn too_many_panics(panics: &mut Vec<i64>, now: i64) -> bool {
    panics.retain(|t| now - t < PANIC_WINDOW_MS);
    panics.push(now);
    panics.len() >= 3
}

impl Coord {
    pub fn new(live: Live) -> Coord {
        let data = live.lock().paths.data.clone();
        let (settings, invalid) = match load_settings(&data.join("coordination.json")) {
            Some(s) => (s, false),
            None => (Settings::default(), true),
        };
        let enabled = settings.enabled && !invalid;
        let journal = Mutex::new(load_journal(&data.join("coordination-journal.json")));
        let sh = Arc::new(Shared {
            live,
            data,
            st: Mutex::new(St {
                settings,
                invalid,
                running: false,
                status: "off",
                problem: invalid.then_some("settings_invalid"),
                open_until: 0,
                force_full: true,
                last_full: 0,
                heartbeat: 0,
                body: Body::default(),
                spots: Spots::new(),
                hash: 0,
                revision: 0,
                emit_pending: false,
                last_emit: 0,
            }),
            cv: Condvar::new(),
            gen: AtomicU64::new(0),
            set_lock: Mutex::new(()),
            journal,
            #[cfg(test)]
            probe: Mutex::new(None),
        });
        let c = Coord(sh);
        if enabled {
            c.start();
        }
        c
    }

    /// Starts the thread when the module is on and none runs.
    fn start(&self) {
        let sh = &self.0;
        let gen = {
            let mut st = sh.st();
            if st.running || !st.settings.enabled || st.invalid {
                return;
            }
            st.running = true;
            st.status = "starting";
            st.problem = None;
            st.force_full = true;
            sh.gen.load(Ordering::SeqCst)
        };
        sh.at("start");
        sh.live.tools.open_journal(gen);
        let me = self.clone();
        if let Err(e) = std::thread::Builder::new().name("coordination".into()).spawn(move || me.run(gen)) {
            log(&format!("coordination: thread not started: {e}"));
            self.finish(gen, "panics");
        }
    }

    /// Ends the thread of generation `gen` (when it is still the current one) with a problem.
    fn finish(&self, gen: u64, problem: &'static str) {
        let sh = &self.0;
        let mut st = sh.st();
        if sh.gen.load(Ordering::SeqCst) != gen {
            return;
        }
        st.running = false;
        st.status = "stopped";
        st.problem = Some(problem);
        st.body = Body::default();
        st.revision += 1;
        st.emit_pending = true;
        drop(st);
        sh.at("finish");
        sh.live.tools.close_journal(gen);
        self.flush_emit(now_ms());
    }

    /// Sends `mem://coordination` when something changed and the last one is more than a second old.
    fn flush_emit(&self, now: i64) {
        let rev = {
            let mut st = self.0.st();
            if !st.emit_pending || now - st.last_emit < 1000 {
                return;
            }
            st.emit_pending = false;
            st.last_emit = now;
            st.revision
        };
        self.0.live.emit_coordination(rev);
    }

    fn run(&self, gen: u64) {
        let sh = &self.0;
        let mut w = Worker::new(sh.clone());
        let mut panics: Vec<i64> = Vec::new();
        loop {
            {
                let mut st = sh.st();
                if sh.gen.load(Ordering::SeqCst) != gen {
                    return;
                }
                if !st.force_full {
                    let ms = if st.emit_pending {
                        1000
                    } else if now_ms() < st.open_until {
                        DOCS_EVERY_MS as u64
                    } else {
                        CLOSED_EVERY_MS
                    };
                    st = sh.cv.wait_timeout(st, Duration::from_millis(ms)).unwrap_or_else(|p| p.into_inner()).0;
                }
                if sh.gen.load(Ordering::SeqCst) != gen {
                    return;
                }
            }
            let now = now_ms();
            match catch_unwind(AssertUnwindSafe(|| w.step(gen, now))) {
                Ok(Flow::Go) => self.flush_emit(now),
                Ok(Flow::Stop(p)) => return self.finish(gen, p),
                Ok(Flow::Quit) => return,
                Err(_) => {
                    log("coordination: a round panicked");
                    if too_many_panics(&mut panics, now) {
                        return self.finish(gen, "panics");
                    }
                    w = Worker::new(sh.clone());
                }
            }
        }
    }

    /// The snapshot for the interface. `open`: the view is on screen (it counts as open for 25 s).
    pub fn get(&self, open: bool) -> Snapshot {
        let sh = &self.0;
        let now = now_ms();
        let mut wake = false;
        let snap = {
            let mut st = sh.st();
            if open {
                let was = now < st.open_until;
                st.open_until = now + OPEN_FOR_MS;
                if !was {
                    st.force_full = true;
                }
                wake = !was || now - st.last_full > KICK_MS;
            } else {
                st.open_until = 0;
            }
            sh.snapshot(&st, now)
        };
        if wake {
            sh.cv.notify_all();
        }
        snap
    }

    /// The user looked at these alerts, or takes it back.
    pub fn mark(&self, ids: &[String], seen: bool) -> Snapshot {
        let sh = &self.0;
        let now = now_ms();
        let snap = {
            let mut j = sh.journal();
            let changed = j.mark(&ids[..ids.len().min(alerts::MAX_ALERTS)], seen);
            if changed {
                sh.save_journal(&j);
            }
            let mut st = sh.st();
            for a in &mut st.body.alerts {
                a.seen = j.seen.contains(&a.id);
            }
            if changed {
                st.revision += 1;
                st.emit_pending = true;
                let problem = st.problem;
                st.hash = content_hash(&st.body, st.status, problem, &st.settings);
            }
            sh.snapshot(&st, now)
        };
        self.flush_emit(now);
        snap
    }

    /// Changes the settings and gives the new snapshot; the error is a `problem` code.
    pub fn set(&self, change: Value) -> Result<Snapshot, String> {
        let sh = &self.0;
        let _one = sh.set_lock.lock().unwrap_or_else(|p| p.into_inner());
        let cur = {
            let st = sh.st();
            if st.invalid {
                // Repaired or removed by its owner meanwhile? The state itself moves once the change is accepted.
                load_settings(&sh.file()).ok_or("settings_invalid")?
            } else {
                st.settings.clone()
            }
        };
        let next = apply_change(&cur, &change).ok_or_else(|| "settings_invalid".to_string())?;
        if next.enabled {
            check_config(&next).map_err(String::from)?; // told at once and not saved, rather than found out later
        }
        if next != cur {
            save_settings(&sh.file(), &next).map_err(|e| {
                log(&format!("coordination: settings not saved: {e}"));
                "settings_invalid".to_string()
            })?;
        }
        let now_on = next.enabled;
        {
            let mut st = sh.st();
            // Any change starts afresh: what was read under the old settings is no longer shown, and a round still at
            // work cannot publish it (see `publish`).
            if !now_on || next != st.settings || !st.running {
                sh.gen.fetch_add(1, Ordering::SeqCst); // the thread and its git stop within a second
                st.running = false;
                st.status = "off";
                st.problem = None;
                st.body = Body::default();
                st.last_full = 0;
            }
            st.invalid = false;
            st.settings = next;
            st.force_full = true;
            st.hash = 0;
        }
        sh.cv.notify_all();
        if !now_on {
            sh.live.tools.close_journal(sh.gen.load(Ordering::SeqCst));
        } else {
            self.start();
        }
        let now = now_ms();
        let snap = {
            let mut st = sh.st();
            st.revision += 1;
            st.emit_pending = true;
            sh.snapshot(&st, now)
        };
        self.flush_emit(now);
        Ok(snap)
    }
}

// ---------------------------------------------------------------- the worker

enum Flow {
    Go,
    Stop(&'static str),
    Quit,
}

struct Cached {
    text: Option<String>,
    state: &'static str,
    read_ms: i64,
    size: u64,
    mtime: i64,
    shrink_waited: bool,
}

struct GitSeen {
    branch: Option<String>,
    oid: Option<String>,
}

struct Worker {
    sh: Arc<Shared>,
    cfg_key: String,
    engine: Engine,
    docs: HashMap<&'static str, Cached>,
    fp_cache: FpCache,
    fed: HashSet<u64>,
    /// Files each project had changed at the last look, reserved or not.
    dirty: HashMap<String, HashSet<String>>,
    /// Projects whose new files are not listed one by one (too many, or git too slow), and until when.
    coarse: HashMap<String, i64>,
    /// The lines of LOCKS.json, as read.
    lock_entries: Vec<locks::Entry>,
    /// Time of the current step, and of the clock when it began: a long step still tells the time it has reached, by the
    /// clock that dates the announcements.
    began: (i64, i64),
    ann_since_git: bool,
    git_prev: HashMap<String, GitSeen>,
    last_docs: i64,
    last_git: i64,
    /// When this worker made its first round.
    first: i64,
    alerts: Vec<Alert>,
    missions: Vec<Mission>,
    reservations: Vec<Reservation>,
    doc_skipped: usize,
    lock_skipped: usize,
    projects: Vec<ProjectDto>,
    folders: Folders,
    changed_ok: bool,
    done_full: bool,
}

fn hash3<T: Hash>(a: i64, b: &str, c: &T) -> u64 {
    let mut h = DefaultHasher::new();
    a.hash(&mut h);
    b.hash(&mut h);
    c.hash(&mut h);
    h.finish()
}

/// `path` relative to `base` as a `/` path, when it is inside (case-insensitive, by component).
fn relative_in(base: &Path, path: &Path) -> Option<String> {
    let (b, p) = (comps(base), comps(path));
    if b.is_empty() || p.len() <= b.len() || !p.starts_with(&b) {
        return None;
    }
    // The spelling is kept for display; matching is by lowercase everywhere.
    let raw: Vec<String> = path
        .to_string_lossy()
        .split(['/', '\\'])
        .filter(|c| !c.is_empty() && *c != ".")
        .map(String::from)
        .collect();
    Some(raw[b.len()..].join("/"))
}

/// The places watched: the coordination folder (`None`) and the projects that can be read.
struct Places(Vec<(Place, PathBuf, Vec<String>)>);

impl Places {
    fn new(c: &Checked, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)]) -> Places {
        let dirs = projects.iter().filter_map(|(p, r)| Some((Some(p.id.clone()), r.as_ref().ok()?.clone())));
        Places(dirs.chain([(None, c.root.clone())]).map(|(p, d)| (p, d.clone(), comps(&d))).filter(|x| !x.2.is_empty()).collect())
    }

    /// The innermost place that contains this folder: a project kept inside another one is a place of its own.
    fn home(&self, folder: &[String]) -> Option<&(Place, PathBuf, Vec<String>)> {
        self.0.iter().rev().filter(|x| folder.starts_with(&x.2)).max_by_key(|x| x.2.len())
    }

    /// Where a session opened in `folder` is at work: in the innermost place that contains it, and perhaps in those above or
    /// inside it.
    fn near(&self, folder: &str) -> Vec<(Place, Near)> {
        let f = components(folder);
        if f.is_empty() {
            return Vec::new();
        }
        let home = self.home(&f).map(|x| &x.0);
        let close = self.0.iter().filter(|x| f.starts_with(&x.2) || x.2.starts_with(&f));
        close.map(|x| (x.0.clone(), if home == Some(&x.0) { Near::Here } else { Near::Around })).collect()
    }

    /// Where a command started in `folder` may write: the coordination documents are common to all the projects, so one run
    /// in a project may write there, and one run there may write in any project. That is all it says of them.
    fn reach(&self, folder: &str) -> Vec<(Place, Near)> {
        let mut v = self.near(folder);
        let everywhere = v.contains(&(None, Near::Here));
        for x in &self.0 {
            if (everywhere || x.0.is_none() && !v.is_empty()) && !v.iter().any(|(p, _)| *p == x.0) {
                v.push((x.0.clone(), Near::Around));
            }
        }
        v
    }

    /// The place a file belongs to, and its path there.
    fn file(&self, path: &Path) -> Option<(Place, String)> {
        let (place, dir, _) = self.home(&comps(path))?;
        Some((place.clone(), relative_in(dir, path)?))
    }
}

impl Worker {
    fn new(sh: Arc<Shared>) -> Worker {
        Worker {
            sh,
            cfg_key: String::new(),
            engine: Engine::new(),
            docs: HashMap::new(),
            fp_cache: HashMap::new(),
            fed: HashSet::new(),
            dirty: HashMap::new(),
            coarse: HashMap::new(),
            lock_entries: Vec::new(),
            began: (0, 0),
            ann_since_git: false,
            git_prev: HashMap::new(),
            last_docs: 0,
            last_git: 0,
            first: 0,
            alerts: Vec::new(),
            missions: Vec::new(),
            reservations: Vec::new(),
            doc_skipped: 0,
            lock_skipped: 0,
            projects: Vec::new(),
            folders: Folders::default(),
            changed_ok: false,
            done_full: false,
        }
    }

    fn stopped(&self, gen: u64) -> bool {
        self.sh.gen.load(Ordering::SeqCst) != gen
    }

    fn time(&self) -> i64 {
        self.began.0 + (now_ms() - self.began.1).max(0)
    }

    /// Says the thread is alive during a long round (several git calls of a few seconds each).
    fn beat(&self, gen: u64) {
        let mut st = self.sh.st();
        if !self.stopped(gen) {
            st.heartbeat = st.heartbeat.max(self.time());
        }
    }

    /// One pass of the thread at time `now`. Holds no lock while it reads a file or runs git.
    fn step(&mut self, gen: u64, now: i64) -> Flow {
        // Taken at once: a clock started later would date what is read before the announcement that came just ahead of it.
        let entered = now_ms();
        let sh = self.sh.clone();
        if sh.data.join("coordination.off").exists() {
            return Flow::Stop("killed");
        }
        let (settings, open, force) = {
            let mut st = sh.st();
            if !st.settings.enabled || self.stopped(gen) {
                return Flow::Quit;
            }
            st.heartbeat = now;
            let f = std::mem::take(&mut st.force_full);
            (st.settings.clone(), now < st.open_until, f)
        };
        let key = serde_json::to_string(&(&settings.root, &settings.owner_name, &settings.denied, &settings.projects)).unwrap_or_default();
        let mut force = force;
        if key != self.cfg_key {
            *self = Worker { cfg_key: key, ..Worker::new(sh.clone()) };
            force = true;
        }
        self.began = (now, entered);
        if self.first == 0 {
            self.first = now;
        }
        let privacy = Privacy::new(&private_words(&settings));
        let checked = match check_config(&settings) {
            Ok(c) => c,
            Err(p) => {
                self.publish(gen, Body::default(), Some(p), false);
                return Flow::Go;
            }
        };
        // Always: who works (faces), then what was announced (journal), in memory only. One lock at a time.
        let projects = self.project_paths(&settings, &checked);
        sh.at("begin");
        let places = Places::new(&checked, &projects);
        let agents = self.feed(now, &privacy, &checked, &places, &projects);
        self.hear(gen, &places);
        sh.at("fed");
        let do_docs = open && (force || now - self.last_docs >= DOCS_EVERY_MS);
        let do_git = open && (force || now - self.last_git >= GIT_EVERY_MS || (self.ann_since_git && now - self.last_git >= GIT_AFTER_WRITE_MS));
        // Behind a closed view, only when the user asked to be told; git only when a write was announced since.
        let watch = !open && settings.alerts.enabled && now - self.first >= WATCH_AFTER_MS && now - self.last_docs >= WATCH_EVERY_MS;
        let (do_docs, do_git) = (do_docs || watch, do_git || watch && self.ann_since_git && now - self.last_git >= WATCH_EVERY_MS);
        let mut full = false;
        if do_docs || !self.done_full && open {
            self.read_docs(now, &settings, &checked, &privacy, do_git || force, &projects);
            let sh = self.sh.clone();
            let mut folders = std::mem::take(&mut self.folders);
            folders.scan(now, &settings, &checked, &privacy, &projects, open, &|| sh.gen.load(Ordering::SeqCst) != gen, &|| self.beat(gen));
            self.folders = folders;
            self.last_docs = now;
            full = true;
        }
        if do_git || (!self.done_full && open) {
            if self.stopped(gen) {
                return Flow::Quit;
            }
            self.ann_since_git = false; // one announced from now on asks for another look
            self.read_git(gen, now, &privacy, &checked, &projects);
            if self.stopped(gen) {
                return Flow::Quit;
            }
            self.last_git = now;
            full = true;
        }
        let read = full;
        full &= open; // a look behind a closed view is not the whole picture: the page still waits for a round of its own
        if full {
            self.done_full = true;
        }
        let (changes, total) = self.engine.changes();
        if read {
            self.alert(gen, now, &settings, &privacy, &places, &changes);
            if self.stopped(gen) {
                return Flow::Quit;
            }
        }
        let body = Body {
            docs: DOCS
                .iter()
                .map(|n| {
                    let c = self.docs.get(n);
                    DocDto { name: n.to_string(), state: c.map(|c| c.state).unwrap_or("waiting"), read_ms: c.map(|c| c.read_ms).unwrap_or(0) }
                })
                .collect(),
            skipped: self.doc_skipped + self.lock_skipped,
            agents,
            projects: self.projects.clone(),
            missions: self.missions.clone(),
            reservations: self.reservations.iter().map(|r| r.shown(&privacy)).collect(),
            changes: changes
                .into_iter()
                .map(|mut c| {
                    c.path = privacy.clean_path(&c.path);
                    c.id = format!("{:016x}", hash_of(0, c.id.as_bytes())); // two hidden names must not look like one file
                    c
                })
                .collect(),
            changes_total: total,
            lost: self.engine.lost(now),
            settled_early: self.engine.settled_early(now),
            folders: self.folders.list.clone(),
            places: self.folders.places.clone(),
            alerts: self.alerts.clone(),
            history: sh.journal().events.clone(),
        };
        self.publish(gen, body, None, full);
        Flow::Go
    }

    /// What needs a look now, compared with what is already known; tells the windows what is new.
    fn alert(&mut self, gen: u64, now: i64, s: &Settings, pr: &Privacy, places: &Places, changes: &[Change]) {
        let cards: Vec<alerts::Card> = self.folders.list.iter().map(|f| alerts::Card { key: &f.key, project: f.project.as_deref(), in_project: f.project.is_some(), files_ms: f.files.iter().map(|x| x.ms).filter(|t| *t <= now).max(), tidy: memcore_core::coord::papers::has_useless(&f.files.iter().filter(|x| x.size > 0).map(|x| x.name.as_str()).collect::<Vec<_>>(), f.info.level), info: &f.info }).collect();
        let value = |f: &Option<F<String>>| f.as_ref().map(|f| f.value.clone());
        let lines = self.missions.iter().map(|m| {
            let state = folder::state_of(&m.status.value, "");
            let owner_next = value(&m.next).is_some_and(|n| { let n = n.trim().to_lowercase(); n == "owner" || (!s.owner_name.trim().is_empty() && n == s.owner_name.trim().to_lowercase()) });
            alerts::Line {
                id: m.id.clone(),
                project: value(&m.project).and_then(|n| project_named(&s.projects, &n).map(|p| p.id.clone())),
                state: if owner_next && !matches!(state, "closed" | "cancelled") { "decision" } else { state },
                owner: value(&m.owner),
                updated_ms: value(&m.updated).and_then(|u| docs::parse_instant(&u)).map(|(t, _)| t),
                disagrees: !m.disagreements.is_empty(),
            }
        }).collect();
        let place = |p: &str| places.file(Path::new(p)).and_then(|(id, rel)| Some((id?, rel)));
        let mut found = alerts::find(&alerts::Input { cards, lines, reservations: &self.reservations, changes, now, days: s.alerts.days, pr, place: &place });
        let cards: Vec<alerts::Card> = self.folders.list.iter().map(|f| alerts::Card { key: &f.key, project: f.project.as_deref(), in_project: f.project.is_some(), files_ms: None, tidy: false, info: &f.info }).collect();
        let news = {
            let mut j = self.sh.journal();
            if self.stopped(gen) {
                return;
            }
            let (news, a) = j.alerts(&mut found, s.alerts.enabled, now);
            let b = j.observe(&cards, now);
            if a || b {
                self.sh.save_journal(&j);
            }
            news
        };
        self.alerts = found;
        let private = |id: &Option<String>| id.as_ref().is_some_and(|id| s.projects.iter().any(|p| p.id == *id && p.private));
        let news: Vec<News> = news
            .into_iter()
            .filter(|a| !s.alerts.muted.iter().any(|m| m == alerts::group_of(a.kind)))
            .map(|a| {
                let private = private(&a.project);
                let label = a.project.as_ref().and_then(|id| s.projects.iter().find(|p| p.id == *id)).map(|p| p.label.clone());
                News { id: a.id, kind: a.kind, sure: a.sure, private, mission: if private { String::new() } else { a.mission }, project: label.filter(|_| !private), who: if private { vec![] } else { a.who } }
            })
            .collect();
        if !news.is_empty() {
            self.sh.live.emit_coordination_news(&news);
        }
    }

    /// Project paths that passed the folder checks, with the state of those that did not.
    fn project_paths(&mut self, s: &Settings, c: &Checked) -> Vec<(ProjectCfg, Result<PathBuf, &'static str>)> {
        s.projects
            .iter()
            .map(|p| {
                let r = match resolve_dir(&p.path) {
                    Ok(d) if hits_denied(&d, &c.denied) => Err("refused"),
                    Ok(d) => Ok(d),
                    Err(DirErr::Missing) => Err("missing"),
                    Err(DirErr::Refused) => Err("refused"),
                };
                (p.clone(), r)
            })
            .collect()
    }

    /// Faces into the judge and the agent list.
    fn feed(&mut self, now: i64, pr: &Privacy, c: &Checked, places: &Places, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)]) -> Vec<AgentDto> {
        let faces = self.sh.live.faces();
        let mut working: Vec<(String, Place, Near)> = Vec::new();
        let mut agents = Vec::new();
        // Any other AI is listed under `other`, only while it has a session, and never counted as one of the two.
        let name_of = |id: &str| split_agent(id).0.unwrap_or("claude").to_string();
        for id in ["claude", "codex", "other"] {
            let mine: Vec<_> = faces.sessions.iter().filter(|f| match name_of(&f.id).as_str() {
                n @ ("claude" | "codex") => n == id,
                _ => id == "other",
            }).collect();
            if id == "other" && mine.is_empty() {
                continue;
            }
            let newest = mine.iter().max_by_key(|f| f.last_ms);
            for f in mine.iter().filter(|f| !IDLE_STATES.contains(&f.state.as_str())) {
                for (p, near) in if f.state == "run" { places.reach(&f.folder) } else { places.near(&f.folder) } {
                    let w = (name_of(&f.id), p, near);
                    if !working.contains(&w) {
                        working.push(w);
                    }
                }
            }
            // Inside the project only: a session opened above it may work anywhere.
            let proj_of = |folder: &str| {
                let id = places.home(&components(folder))?.0.as_deref()?;
                projects.iter().find(|(p, _)| p.id == id).map(|(p, _)| p.clone())
            };
            let mut folders: Vec<String> = Vec::new();
            for f in &mine {
                if in_denied(&components(&f.folder), &c.denied) {
                    continue; // counted, but no name from a forbidden folder is shown
                }
                let label = match proj_of(&f.folder) {
                    Some(p) => p.label,
                    None => f.folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string(),
                };
                let label = pr.clean(&label);
                if !label.is_empty() && !folders.contains(&label) && folders.len() < 5 {
                    folders.push(label);
                }
            }
            agents.push(AgentDto {
                id,
                state: newest.map(|f| f.state.clone()).unwrap_or_else(|| "offline".into()),
                last_ms: newest.map(|f| f.last_ms).unwrap_or(0),
                sessions: mine.len(),
                folders,
                project: newest.and_then(|f| proj_of(&f.folder)).map(|p| p.id),
                projects: mine.iter().filter_map(|f| proj_of(&f.folder)).map(|p| p.id).collect::<std::collections::BTreeSet<_>>().into_iter().collect(),
            });
        }
        self.engine.activity(now, &working);
        agents
    }

    /// The journal into the judge, which corrects its last verdicts when something about them arrives late.
    fn hear(&mut self, gen: u64, places: &Places) {
        let now = self.time();
        let heard = self.sh.live.tools.heard(gen, now);
        self.engine.forget(heard.lost, now);
        for x in &heard.commands {
            for (p, near) in places.reach(&x.folder) {
                self.engine.add_activity(&x.agent, &p, near, x.at_ms, x.at_ms);
            }
        }
        let mut seen = HashSet::new();
        for a in &heard.writes {
            let path = a.path.as_ref().map(|p| p.to_string_lossy()).unwrap_or_default();
            let h = hash3(a.at_ms, &a.agent, &(path, a.done_ms));
            seen.insert(h);
            if self.fed.contains(&h) {
                continue;
            }
            let mut at = places.near(&a.folder);
            let file = a.path.as_ref().and_then(|p| places.file(p));
            if let Some((place, rel)) = file {
                // At work where the file is, wherever its session was opened.
                at.retain(|(p, _)| *p != place);
                let k = key(place.as_deref(), &rel);
                at.push((place, Near::Here));
                self.ann_since_git = true;
                self.engine.announce(a.at_ms, a.done_ms, &a.agent, Some(k), &at);
            } else if a.path.is_none() {
                self.engine.announce(a.at_ms, a.done_ms, &a.agent, None, &at);
            } else {
                // A write somewhere else: the agent was active where its session is, nothing more is known.
                at.iter().for_each(|(p, near)| self.engine.add_activity(&a.agent, p, *near, a.at_ms, a.done_ms.unwrap_or(a.at_ms)));
            }
        }
        self.fed = seen; // never more than the journal keeps
        self.engine.review(now);
    }

    fn read_docs(&mut self, now: i64, s: &Settings, c: &Checked, pr: &Privacy, resolve_locks: bool, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)]) {
        let mut changed = false;
        for name in DOCS {
            let path = c.root.join(name);
            let cap = if name == "LOCKS.json" { MAX_LOCKS } else { MAX_DOC };
            let entry = self.docs.entry(name).or_insert(Cached { text: None, state: "waiting", read_ms: 0, size: 0, mtime: 0, shrink_waited: false });
            // Unchanged size and date: nothing to read.
            if entry.state == "ok" {
                if let Some((sz, mt)) = stat_file(&path) {
                    if (sz, mt) == (entry.size, entry.mtime) {
                        entry.read_ms = now; // looked at again: still what is shown
                        continue;
                    }
                }
            }
            match read_limited(&path, cap) {
                Ok(r) => {
                    let text = String::from_utf8_lossy(&r.bytes).trim_start_matches('\u{feff}').to_string();
                    let shrunk = entry.text.as_ref().is_some_and(|t| (r.bytes.len() as u64) < t.len() as u64 / 2);
                    if shrunk && !entry.shrink_waited {
                        entry.shrink_waited = true;
                        entry.state = "waiting";
                    } else if name == "LOCKS.json" && serde_json::from_str::<Value>(&text).is_err() {
                        entry.state = "invalid";
                    } else {
                        entry.shrink_waited = false;
                        entry.state = "ok";
                        entry.text = Some(text);
                        entry.size = r.size;
                        entry.mtime = r.mtime;
                        entry.read_ms = now;
                        changed = true;
                    }
                }
                Err(e) => {
                    entry.state = match e {
                        DocErr::Missing => {
                            changed |= entry.text.take().is_some();
                            "missing"
                        }
                        DocErr::TooBig => "too_big",
                        DocErr::Unreadable => "unreadable",
                        DocErr::Invalid => "invalid",
                        DocErr::Waiting => "waiting",
                    };
                }
            }
        }
        if !(changed || resolve_locks || self.reservations.is_empty() && self.missions.is_empty()) {
            return;
        }
        let backups = backup_names(&c.root);
        let mut cfg = DocsCfg::new(&s.owner_name, now);
        cfg.backups = backups;
        cfg.privacy = pr.clone();
        cfg.projects = s.projects.clone();
        let ins: Vec<DocIn> = DOCS
            .iter()
            .filter(|n| **n != "LOCKS.json")
            .filter_map(|n| self.docs.get(n).and_then(|d| d.text.as_deref().map(|t| DocIn { name: n, text: t })))
            .collect();
        let parsed = docs::parse(&ins, &cfg);
        self.doc_skipped = parsed.skipped;
        self.missions = parsed.missions;
        match self.docs.get("LOCKS.json").and_then(|d| d.text.as_deref()) {
            Some(t) => {
                let lp = locks::parse(t, &s.owner_name, pr);
                self.lock_skipped = lp.skipped;
                let mut entries = lp.entries;
                for e in &mut entries {
                    // A document may name a project by its label.
                    if let Some(p) = e.project.as_deref().and_then(|n| project_named(&s.projects, n)) {
                        e.project = Some(p.id.clone());
                    }
                }
                self.lock_entries = entries;
                self.resolve_locks(c, projects);
            }
            None => {
                self.lock_skipped = 0;
                self.reservations.clear();
            }
        }
    }

    /// Which project or folder each reservation is about, looked up on the disk.
    fn resolve_locks(&mut self, c: &Checked, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)]) {
        let ids: Vec<String> = projects.iter().map(|(p, _)| p.id.clone()).collect();
        // Only the folders that passed the checks: nothing is looked up in a forbidden one.
        let paths: HashMap<&str, &PathBuf> = projects.iter().filter_map(|(p, r)| r.as_ref().ok().map(|d| (p.id.as_str(), d))).collect();
        let inside = std::cell::RefCell::new(HashMap::new());
        let exists = |base: Option<&str>, rel: &str| {
            let dir = match base {
                None => c.root.clone(),
                Some(id) => match paths.get(id) {
                    Some(p) => p.to_path_buf(),
                    None => return false,
                },
            };
            let p = dir.join(rel.trim_end_matches('/'));
            if stays_inside(&dir, &p, &mut inside.borrow_mut()) && fs::symlink_metadata(&p).is_ok() {
                return true;
            }
            // Deleted, and git still says so: the reservation is about that file until the deletion is committed.
            let rel = rel.trim_end_matches('/').to_lowercase();
            let gone = |x: &String| x.to_lowercase().strip_prefix(rel.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
            base.and_then(|id| self.dirty.get(id)).is_some_and(|d| d.iter().any(gone))
        };
        let found = locks::resolve(self.lock_entries.clone(), &ids, &exists);
        self.reservations = found;
    }

    /// Git in the declared projects, one at a time, then the judge. Reserved files of the coordination folder (outside git) too.
    fn read_git(&mut self, gen: u64, now: i64, pr: &Privacy, c: &Checked, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)]) {
        let mut files: Vec<ChangedFile> = Vec::new();
        let mut ok: Vec<Option<String>> = vec![None];
        let mut dtos: Vec<ProjectDto> = Vec::new();
        let sh = self.sh.clone();
        let stop = || sh.gen.load(Ordering::SeqCst) != gen;
        let mut inside: HashMap<PathBuf, bool> = HashMap::new();
        // Only what this round looks at is remembered for the next one.
        let fp_before = std::mem::take(&mut self.fp_cache);
        let announced = self.engine.announced();
        for (i, (p, r)) in projects.iter().enumerate() {
            let mut d = ProjectDto { id: p.id.clone(), label: pr.clean(&p.label), private: p.private, state: "ok", branch: None, changed: 0, checked_ms: now };
            match r {
                Err(e) => d.state = if *e == "missing" { "missing" } else { "refused" },
                Ok(_) if i >= MAX_PROJECTS_READ => d.state = "too_many",
                Ok(dir) => {
                    if fs::symlink_metadata(dir.join(".git")).is_err() {
                        d.state = "not_a_repository";
                    } else {
                        let until = self.coarse.get(&p.id).copied();
                        let mut each = until.map_or(true, |t| now >= t);
                        let mut got = git_status(dir, each, &stop);
                        if each {
                            match got {
                                Err(RunErr::TooMuch) => {
                                    // Too many new files to name them one by one: folders only for a while.
                                    self.coarse.insert(p.id.clone(), now + COARSE_MS);
                                    self.beat(gen);
                                    each = false;
                                    got = git_status(dir, false, &stop);
                                }
                                // Said as it is; the next look asks for less.
                                Err(RunErr::Busy) => drop(self.coarse.insert(p.id.clone(), now + COARSE_MS)),
                                Ok(_) => drop(self.coarse.remove(&p.id)),
                                _ => {}
                            }
                        }
                        // Listed one by one again: what shows up now may be old.
                        let widened = each && until.is_some();
                        match got {
                            Err(RunErr::Busy) => d.state = "busy",
                            Err(RunErr::Stopped) => return,
                            Err(RunErr::Failed | RunErr::TooMuch) => d.state = "error",
                            Ok(bytes) => {
                                sh.at("git");
                                let st = porcelain::parse(&bytes);
                                d.branch = st.branch.as_deref().map(|b| pr.clean_path(b));
                                d.changed = st.entries.len();
                                let moved = self.git_prev.get(&p.id).is_some_and(|g| g.branch != st.branch || g.oid != st.oid);
                                self.git_prev.insert(p.id.clone(), GitSeen { branch: st.branch.clone(), oid: st.oid.clone() });
                                ok.push(Some(p.id.clone()));
                                let before = self.dirty.remove(&p.id).unwrap_or_default();
                                let named = if each { BTreeMap::new() } else { named_files(&p.id, &before, &self.reservations, &announced) };
                                // Path, conflict, and whether it may have been there before without being seen.
                                let mut listed: Vec<(String, bool, bool)> = Vec::new();
                                for e in &st.entries {
                                    if each || !e.path.ends_with('/') {
                                        listed.push((e.path.clone(), e.kind == porcelain::Kind::Unmerged, widened));
                                        continue;
                                    }
                                    // A new folder given as a whole: only the files known by name can be looked at. The folder
                                    // itself is not judged, nothing is known of its content.
                                    let low = e.path.to_lowercase();
                                    let mut unseen = locks::holder(&self.reservations, Some(&p.id), &e.path).is_some();
                                    for path in named.range(low.clone()..).take_while(|(k, _)| k.starts_with(&low)).map(|(_, v)| v) {
                                        let full = dir.join(path.trim_end_matches('/'));
                                        if !stays_inside(dir, &full, &mut inside) {
                                            continue;
                                        }
                                        if stat_file(&full).is_some() {
                                            listed.push((path.clone(), false, true));
                                        } else if fs::symlink_metadata(&full).is_ok_and(|m| m.is_dir()) {
                                            unseen = true; // a reserved folder inside the new one
                                        }
                                    }
                                    if unseen {
                                        d.state = "partial";
                                    }
                                }
                                // A file renamed is also a file gone from its old place.
                                listed.extend(st.entries.iter().filter(|e| e.xy.contains('R')).filter_map(|e| e.from.clone()).map(|o| (o, false, widened)));
                                self.dirty.insert(p.id.clone(), listed.iter().map(|x| x.0.clone()).collect());
                                if self.reservations.iter().any(|r| r.state == "not_found") {
                                    self.resolve_locks(c, projects); // one of them may have just been deleted
                                }
                                for (n, (path, conflict, unsure)) in listed.into_iter().enumerate() {
                                    if n % 200 == 199 {
                                        self.beat(gen); // many files to read for the first time
                                        if stop() {
                                            return;
                                        }
                                    }
                                    let holder = locks::holder(&self.reservations, Some(&p.id), &path).map(|r| r.owner.clone());
                                    if !(conflict || holder.is_some() || announced.contains(&key(Some(&p.id), &path))) {
                                        continue;
                                    }
                                    let full = dir.join(&path);
                                    // A folder replaced by a link may lead elsewhere: its files are not opened.
                                    let look = stays_inside(dir, &full, &mut inside).then(|| fingerprint(&full, &fp_before, &mut self.fp_cache)).flatten();
                                    let (fp, date) = match look {
                                        Some((fp, d)) => (fp, Some(d)),
                                        None => (hash_of(0, b"absent"), None),
                                    };
                                    let was_dirty = unsure || before.contains(&path);
                                    files.push(ChangedFile { project: Some(p.id.clone()), path, fp, date_ms: date, holder, conflict, git_moved: moved, was_dirty, seen_ms: self.time() });
                                }
                            }
                        }
                    }
                }
            }
            dtos.push(d);
            self.beat(gen);
        }
        // Reserved files of the coordination folder: size and date, content only when the date moved. Folders are not walked.
        // All of them each time: the judge knows what they were and shows only what happened.
        let mut absent: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for inc in self.reservations.iter().filter(|r| r.state == "ok" && r.project.is_none()).flat_map(|r| &r.include).filter(|x| !x.ends_with('/')) {
            let k = key(None, inc);
            if !seen.insert(k.clone()) {
                continue;
            }
            let Some(holder) = locks::holder(&self.reservations, None, inc) else { continue };
            let full = c.root.join(inc);
            if !stays_inside(&c.root, &full, &mut inside) {
                continue;
            }
            match fingerprint(&full, &fp_before, &mut self.fp_cache) {
                Some((fp, date)) => files.push(ChangedFile { project: None, path: inc.clone(), fp, date_ms: Some(date), holder: Some(holder.owner.clone()), conflict: false, git_moved: false, was_dirty: true, seen_ms: self.time() }),
                None => absent.push(k),
            }
        }
        // A reserved document that is away for a moment: its reservation is not found either.
        absent.extend(self.reservations.iter().filter(|r| r.state == "not_found").flat_map(|r| &r.include).map(|x| key(None, x)));
        self.projects = dtos;
        sh.at("seen");
        // Reading took a while: what was announced meanwhile is known before anything is judged.
        self.hear(gen, &Places::new(c, projects));
        self.engine.round(Round { now, files, projects_ok: ok, absent });
        self.changed_ok = true;
        sh.at("judged");
    }

    fn publish(&mut self, gen: u64, body: Body, problem: Option<&'static str>, full: bool) {
        let mut st = self.sh.st();
        if self.stopped(gen) {
            return; // switched off or set up again meanwhile: this round belongs to the past
        }
        let status = if self.done_full || problem.is_some() { "ready" } else { "starting" };
        let hash = content_hash(&body, status, problem, &st.settings);
        if full || problem.is_some() {
            st.last_full = self.time(); // with a problem there is nothing to read: the answer is as fresh as it gets
        }
        st.heartbeat = st.heartbeat.max(self.time());
        st.status = status;
        st.problem = problem;
        st.body = body;
        st.spots = self.folders.spots.clone();
        if hash != st.hash {
            st.hash = hash;
            st.revision += 1;
            st.emit_pending = true;
        }
    }
}

/// Missions that have a backup folder `deploy/<id>/backup/avant-maj-*` (two levels of names only, 100 at most).
fn backup_names(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let plain = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !is_link(&m));
    let deploy = root.join("deploy");
    if !plain(&deploy) {
        return out; // missing, or a link that may lead elsewhere
    }
    let Ok(rd) = fs::read_dir(deploy) else { return out };
    for e in rd.flatten().take(100) {
        let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
        if is_link(&m) || !m.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_uppercase();
        if words::id_at_start(&name).map(|x| x == name).unwrap_or(false) {
            let b = e.path().join("backup");
            let has = plain(&b)
                && fs::read_dir(&b)
                .map(|r| r.flatten().take(100).any(|x| x.file_name().to_string_lossy().to_lowercase().starts_with("avant-maj-")))
                .unwrap_or(false);
            if has {
                out.push(name);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[path = "../../coord_folders_tests.rs"]
    mod folders_tests;
    #[path = "../../coord_alerts_tests.rs"]
    mod alerts_tests;
    #[path = "../../coord_papers_tests.rs"]
    mod papers_tests;
    const DAY_MS: i64 = 24 * 3_600_000;
    use crate::live::{Core, Emit, Paths};
    use std::sync::atomic::AtomicUsize;

    struct Count(AtomicUsize, Mutex<Vec<News>>);
    impl Emit for Count {
        fn graph(&self, _: &crate::commands::GraphDto) {}
        fn event(&self, _: &memcore_core::events::MemEvent) {}
        fn brain(&self, _: bool) {}
        fn health(&self, _: &crate::commands::HealthDto) {}
        fn tree(&self, _: &crate::commands::TreeDto) {}
        fn tree_diff(&self, _: &crate::commands::TreeDiffDto) {}
        fn code(&self, _: &crate::commands::CodeEventDto) {}
        fn coordination(&self, _: u64) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn coordination_news(&self, n: &[News]) {
            self.1.lock().unwrap().extend(n.iter().cloned());
        }
    }

    struct Env {
        tmp: tempfile::TempDir,
        root: PathBuf,
        live: Live,
        count: Arc<Count>,
    }

    fn env() -> Env {
        // Long-name form of the temp folder: on CI runners it has a short 8.3 name (`RUNNER~1`), and the view compares and
        // shows real paths.
        let long = fs::canonicalize(std::env::temp_dir()).unwrap();
        let tmp = tempfile::tempdir_in(long.to_string_lossy().trim_start_matches(r"\\?\")).unwrap();
        let projects = tmp.path().join(".claude").join("projects");
        fs::create_dir_all(&projects).unwrap();
        let paths = Paths {
            projects,
            settings: tmp.path().join("settings.json"),
            data: tmp.path().join("data"),
            hook_exe: tmp.path().join("ai-interact-hook.exe"),
            port: 0,
            import_from: None,
        };
        let (core, _) = Core::open(paths).unwrap();
        let count = Arc::new(Count(AtomicUsize::new(0), Mutex::default()));
        let live = Live::new(core, count.clone());
        let root = tmp.path().join("coord");
        fs::create_dir_all(&root).unwrap();
        Env { tmp, root, live, count }
    }

    fn hear_and_feed(w: &mut Worker, now: i64, c: &Checked, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)]) -> Vec<AgentDto> {
        let places = Places::new(c, projects);
        w.began = (now, now_ms());
        let a = w.feed(now, &Privacy::default(), c, &places, projects);
        w.hear(0, &places);
        a
    }

    fn denied_dir(e: &Env) -> PathBuf {
        let d = e.tmp.path().join("Secretplace");
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn settings(e: &Env) -> Value {
        serde_json::json!({ "enabled": true, "root": e.root.to_string_lossy(), "ownerName": "Aurore", "denied": [denied_dir(e).to_string_lossy()], "projects": [] })
    }

    /// A coordinator that is configured but not started (tests drive `step` themselves).
    fn coord(e: &Env, change: Value) -> Coord {
        let c = Coord::new(e.live.clone());
        let sh = &c.0;
        let mut st = sh.st();
        st.settings = apply_change(&st.settings, &change).unwrap();
        drop(st);
        e.live.tools.open_journal(0);
        c
    }

    fn step(c: &Coord, now: i64) -> Snapshot {
        let mut w = Worker::new(c.0.clone());
        w.step(0, now);
        let st = c.0.st();
        c.0.snapshot(&st, now)
    }

    fn hashes(dir: &Path) -> Vec<(String, u64, i64)> {
        let mut v: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| {
                let m = e.metadata().unwrap();
                (e.file_name().to_string_lossy().into_owned(), hash_of(m.len(), &fs::read(e.path()).unwrap()), mtime_ms(&m))
            })
            .collect();
        v.sort();
        v
    }

    fn git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .args(["-c", "user.name=Tester", "-c", "user.email=tester@unit.example", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    }

    #[test]
    fn it_is_off_by_default_and_reads_nothing() {
        let e = env();
        let c = Coord::new(e.live.clone());
        let s = c.get(true);
        assert_eq!(s.status, "off");
        assert!(s.problem.is_none() && !s.config.enabled && s.body.docs.is_empty());
        assert!(!c.0.data.join("coordination.json").exists());
    }

    #[test]
    fn an_invalid_settings_file_is_left_alone_and_reported() {
        let e = env();
        fs::create_dir_all(e.tmp.path().join("data")).unwrap();
        let f = e.tmp.path().join("data").join("coordination.json");
        fs::write(&f, "{ not json").unwrap();
        let c = Coord::new(e.live.clone());
        assert_eq!(c.get(true).problem, Some("settings_invalid"));
        assert_eq!(c.set(serde_json::json!({ "enabled": true })).unwrap_err(), "settings_invalid");
        assert_eq!(fs::read_to_string(&f).unwrap(), "{ not json");
    }

    #[test]
    fn settings_are_saved_atomically_with_stable_ids_and_clean_prefixes() {
        let e = env();
        let c = Coord::new(e.live.clone());
        let s = c
            .set(serde_json::json!({ "root": "C:\\x", "projects": [
                { "label": "Atlas App", "path": "C:\\a", "prefixes": ["ATL", "atl-", "bad prefix", "X"], "private": false },
                { "label": "Atlas App", "path": "C:\\b", "prefixes": [], "private": true },
                { "id": "keep", "label": "Boussole", "path": "C:\\c", "prefixes": ["BOU"], "private": false } ] }))
            .unwrap();
        let ids: Vec<_> = s.config.projects.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["atlas-app", "private", "keep"]);
        assert_eq!(s.config.projects[0].prefixes, ["ATL"]);
        assert!(c.0.data.join("coordination.json").exists());
        assert!(!c.0.data.join("coordination.json.tmp").exists());
        let again = load_settings(&c.0.file()).unwrap();
        assert_eq!(again.projects[2].id, "keep");
        assert_eq!(c.set(serde_json::json!({ "denied": [5] })).unwrap_err(), "settings_invalid");
        assert_eq!(c.set(serde_json::json!("x")).unwrap_err(), "settings_invalid");
    }

    #[test]
    fn problems_are_told_and_nothing_is_read() {
        let e = env();
        let c = coord(&e, serde_json::json!({ "enabled": true }));
        assert_eq!(step(&c, 1000).problem, Some("not_configured"));
        let c = coord(&e, serde_json::json!({ "enabled": true, "root": e.root.to_string_lossy() }));
        let s = step(&c, 1000);
        assert_eq!(s.problem, Some("denied_missing"));
        assert!(s.body.docs.is_empty() && s.body.missions.is_empty());
        let c = coord(&e, serde_json::json!({ "enabled": true, "root": e.tmp.path().join("nowhere").to_string_lossy(), "denied": [denied_dir(&e).to_string_lossy()] }));
        assert_eq!(step(&c, 1000).problem, Some("root_missing"));
        let c = coord(&e, serde_json::json!({ "enabled": true, "root": "\\\\host\\share\\x", "denied": [denied_dir(&e).to_string_lossy()] }));
        assert_eq!(step(&c, 1000).problem, Some("root_refused"));
        let c = coord(&e, serde_json::json!({ "enabled": true, "root": "relative\\dir", "denied": [denied_dir(&e).to_string_lossy()] }));
        assert_eq!(step(&c, 1000).problem, Some("root_refused"));
    }

    #[test]
    fn a_root_that_is_denied_inside_one_or_around_one_is_refused() {
        let e = env();
        let d = denied_dir(&e);
        let child = d.join("sub");
        fs::create_dir_all(&child).unwrap();
        for root in [d.clone(), child, e.tmp.path().to_path_buf(), PathBuf::from(d.to_string_lossy().to_uppercase())] {
            let c = coord(&e, serde_json::json!({ "enabled": true, "root": root.to_string_lossy(), "denied": [d.to_string_lossy()] }));
            assert_eq!(step(&c, 1000).problem, Some("root_refused"), "{root:?}");
        }
        // A custom list works the same way.
        let other = e.tmp.path().join("Other");
        fs::create_dir_all(&other).unwrap();
        let c = coord(&e, serde_json::json!({ "enabled": true, "root": e.root.to_string_lossy(), "denied": [other.to_string_lossy()] }));
        assert_eq!(step(&c, 1000).problem, None);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_to_a_denied_folder_is_refused() {
        let e = env();
        let d = denied_dir(&e);
        let j = e.tmp.path().join("innocent");
        let st = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&j).arg(&d).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
        assert!(st.success());
        let c = coord(&e, serde_json::json!({ "enabled": true, "root": j.to_string_lossy(), "denied": [d.to_string_lossy()] }));
        assert_eq!(step(&c, 1000).problem, Some("root_refused"));
        let _ = fs::remove_dir(&j);
    }

    const TASKS: &str = "# Missions\n<!-- mission id=\"ATL-1\" status=\"in_progress\" owner=\"claude\" updated=\"2027-01-10T09:00+01:00\" title=\"Import\" -->\n- ATL-2 Codex | prêt, non installé.\n";

    fn write_docs(e: &Env) {
        fs::write(e.root.join("TASKS.md"), TASKS).unwrap();
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":["TASKS.md"],"Codex":["CODEX.md"]}"#).unwrap();
        fs::write(e.root.join("CODEX.md"), "# ATL-2 report\n").unwrap();
    }

    #[test]
    fn documents_are_read_once_and_never_touched() {
        let e = env();
        write_docs(&e);
        let before = hashes(&e.root);
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut last = None;
        for i in 0..20 {
            let s = step(&c, 1_800_000_000_000 + i * 2000);
            assert_eq!(s.problem, None);
            last = Some(s);
        }
        let s = last.unwrap();
        assert_eq!(hashes(&e.root), before, "same bytes and same dates after many rounds");
        assert!(s.body.missions.iter().any(|m| m.id == "ATL-1" && m.status.value == "in_progress"));
        assert!(s.body.missions.iter().any(|m| m.id == "ATL-2"));
        assert_eq!(s.body.docs.iter().find(|d| d.name == "TASKS.md").unwrap().state, "ok");
        assert_eq!(s.body.docs.iter().find(|d| d.name == "REVIEW.md").unwrap().state, "missing");
        assert!(s.body.reservations.iter().any(|r| r.owner == "claude" && r.state == "ok"));
        let u = s.body.missions.iter().find(|m| m.id == "ATL-1").unwrap().updated.as_ref().unwrap();
        assert_eq!(u.value, "2027-01-10T08:00:00Z");
    }

    #[test]
    fn nothing_is_read_while_the_view_is_closed() {
        let e = env();
        write_docs(&e);
        let c = coord(&e, settings(&e));
        let s = step(&c, 1_800_000_000_000);
        assert!(s.body.missions.is_empty());
        assert_eq!(s.status, "starting");
    }

    #[test]
    fn a_bad_document_keeps_the_last_good_version() {
        let e = env();
        write_docs(&e);
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        w.step(0, 1_800_000_000_000);
        // Too big (5 MB): refused, the old text stays.
        fs::write(e.root.join("TASKS.md"), vec![b'x'; 5 << 20]).unwrap();
        w.step(0, 1_800_000_002_000);
        let t = w.docs.get("TASKS.md").unwrap();
        assert_eq!(t.state, "too_big");
        assert!(t.text.as_deref().unwrap().contains("ATL-1"));
        assert!(w.missions.iter().any(|m| m.id == "ATL-1"));
        // Invalid JSON in LOCKS.json keeps the old reservations.
        fs::write(e.root.join("LOCKS.json"), "{ nope").unwrap();
        w.step(0, 1_800_000_004_000);
        w.step(0, 1_800_000_006_000); // a document that shrinks by more than half waits one round
        assert_eq!(w.docs.get("LOCKS.json").unwrap().state, "invalid");
        assert!(!w.reservations.is_empty());
    }

    #[test]
    fn a_document_that_loses_half_its_size_waits_one_more_round() {
        let e = env();
        fs::write(e.root.join("TASKS.md"), format!("{TASKS}{}", "<!-- note -->\n".repeat(200))).unwrap();
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        w.step(0, 1_800_000_000_000);
        fs::write(e.root.join("TASKS.md"), "# short\n").unwrap();
        w.step(0, 1_800_000_002_000);
        assert_eq!(w.docs.get("TASKS.md").unwrap().state, "waiting");
        assert!(w.missions.iter().any(|m| m.id == "ATL-1"));
        w.step(0, 1_800_000_004_000);
        assert_eq!(w.docs.get("TASKS.md").unwrap().state, "ok");
        assert!(w.missions.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_document_replaced_by_a_junction_or_link_is_not_followed() {
        let e = env();
        write_docs(&e);
        let secret = e.tmp.path().join("elsewhere");
        fs::create_dir_all(&secret).unwrap();
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        fs::remove_file(e.root.join("CODEX.md")).unwrap();
        let st = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(e.root.join("CODEX.md")).arg(&secret).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
        assert!(st.success());
        let s = step(&c, 1_800_000_000_000);
        assert_eq!(s.body.docs.iter().find(|d| d.name == "CODEX.md").unwrap().state, "invalid");
        let _ = fs::remove_dir(e.root.join("CODEX.md"));
    }

    #[test]
    fn a_file_being_written_is_waited_for() {
        let e = env();
        write_docs(&e);
        let p = e.root.join("TASKS.md");
        // The same reader seen mid-write: size moved between the two looks.
        let f = open_safe(&p).unwrap();
        let m = f.metadata().unwrap();
        assert_eq!(m.len(), fs::metadata(&p).unwrap().len());
        // Held open for reading with full sharing: a writer is never blocked by the reader.
        let mut w = OpenOptions::new().append(true).open(&p).unwrap();
        use std::io::Write;
        w.write_all(b"more\n").unwrap();
        assert!(read_limited(&p, MAX_DOC).is_ok());
    }

    #[test]
    fn a_one_megabyte_line_and_ten_thousand_keys_stay_bounded() {
        let e = env();
        fs::write(e.root.join("TASKS.md"), format!("- ATL-1 | {}\n", "installé ".repeat(120_000))).unwrap();
        let mut o = serde_json::Map::new();
        for i in 0..2_000 {
            o.insert(format!("k{i}"), serde_json::json!(["a"]));
        }
        fs::write(e.root.join("LOCKS.json"), serde_json::Value::Object(o).to_string()).unwrap();
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let t = Instant::now();
        let s = step(&c, 1_800_000_000_000);
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        assert!(s.body.reservations.len() <= 200);
        assert!(s.body.docs.iter().find(|d| d.name == "LOCKS.json").unwrap().state == "too_big" || s.body.skipped > 0);
    }

    #[test]
    fn coordination_off_stops_the_module_with_killed() {
        let e = env();
        write_docs(&e);
        fs::create_dir_all(e.tmp.path().join("data")).unwrap();
        fs::write(e.tmp.path().join("data").join("coordination.off"), "").unwrap();
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        assert!(matches!(w.step(0, 1_800_000_000_000), Flow::Stop("killed")));
    }

    #[test]
    fn switching_off_stops_the_thread_within_a_second_and_the_journal_goes_idle() {
        let e = env();
        write_docs(&e);
        let c = Coord::new(e.live.clone());
        let s = c.set(settings(&e)).unwrap();
        assert!(s.config.enabled);
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        std::thread::sleep(Duration::from_millis(300));
        assert!(c.0.st().running);
        e.live.tools.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Write","session_id":"s1","cwd":"C:\\x","tool_input":{"file_path":"C:\\x\\a.txt"}}), 1000);
        let gen = c.0.gen.load(Ordering::SeqCst);
        assert_eq!(e.live.tools.heard(gen, 0).writes.len(), 1);
        let t = Instant::now();
        let s = c.set(serde_json::json!({ "enabled": false })).unwrap();
        assert_eq!(s.status, "off");
        while c.0.st().running && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!c.0.st().running && t.elapsed() < Duration::from_secs(1));
        e.live.tools.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Write","session_id":"s1","cwd":"C:\\x","tool_input":{"file_path":"C:\\x\\a.txt"}}), 2000);
        assert!(kept(&e).is_empty(), "emptied, and idle while off");
    }

    /// What the journal holds, whoever it belongs to (it is taken over by a generation of the far future).
    fn kept(e: &Env) -> Vec<crate::tools::Announce> {
        e.live.tools.open_journal(1_000_000);
        e.live.tools.heard(1_000_000, 0).writes
    }

    #[test]
    fn a_slow_command_is_killed_when_asked_to_stop() {
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let f2 = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            f2.store(true, Ordering::SeqCst);
        });
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"]);
        let t = Instant::now();
        let r = run_limited(cmd, Duration::from_secs(30), &|| flag.load(Ordering::SeqCst));
        assert_eq!(r, Err(RunErr::Stopped));
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[test]
    fn a_command_over_its_time_is_busy() {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"]);
        assert_eq!(run_limited(cmd, Duration::from_millis(300), &|| false), Err(RunErr::Busy));
    }

    fn repo(e: &Env, name: &str) -> PathBuf {
        let d = e.tmp.path().join(name);
        fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q", "-b", "main"]);
        git(&d, &["config", "core.quotepath", "off"]);
        fs::write(d.join("a.txt"), "one\n").unwrap();
        fs::write(d.join("old name.txt"), "rename me\nsecond line\nthird line\n").unwrap();
        git(&d, &["add", "."]);
        git(&d, &["commit", "-q", "-m", "first"]);
        d
    }

    fn with_project(e: &Env, d: &Path, private: bool) -> Value {
        let mut s = settings(e);
        s["projects"] = serde_json::json!([{ "id": "atlas", "label": "Atlas", "path": d.to_string_lossy(), "prefixes": ["ATL"], "private": private }]);
        s
    }

    #[test]
    fn git_gives_branch_changes_renames_unmerged_and_non_ascii_names() {
        let e = env();
        let d = repo(&e, "atlas");
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":[{"base":"project","project":"atlas","include":["a.txt","old name.txt","new name.txt","été.txt","clash.txt"]}]}"#).unwrap();
        git(&d, &["checkout", "-q", "-b", "side"]);
        fs::write(d.join("clash.txt"), "side\n").unwrap();
        git(&d, &["add", "."]);
        git(&d, &["commit", "-q", "-m", "side"]);
        git(&d, &["checkout", "-q", "main"]);
        fs::write(d.join("clash.txt"), "main\n").unwrap();
        git(&d, &["add", "."]);
        git(&d, &["commit", "-q", "-m", "main"]);
        let _ = Command::new("git").args(["-c", "user.name=Tester", "-c", "user.email=tester@unit.example", "merge", "side"]).current_dir(&d).stdout(Stdio::null()).stderr(Stdio::null()).status();
        git(&d, &["mv", "old name.txt", "new name.txt"]);
        fs::write(d.join("été.txt"), "x").unwrap();
        fs::write(d.join("a.txt"), "two\n").unwrap();
        let c = coord(&e, with_project(&e, &d, false));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        w.step(0, 1_800_000_000_000);
        let (ch, total) = w.engine.changes();
        let paths: Vec<_> = ch.iter().map(|c| c.path.as_str()).collect();
        assert!(paths.contains(&"clash.txt") && paths.contains(&"a.txt") && paths.contains(&"new name.txt") && paths.contains(&"été.txt"), "{paths:?}");
        assert_eq!(ch.iter().find(|c| c.path == "clash.txt").unwrap().kind, "conflict");
        assert_eq!(total, ch.len());
        let p = &w.projects[0];
        assert_eq!((p.state, p.branch.as_deref(), p.changed > 0), ("ok", Some("main"), true));
    }

    #[test]
    fn a_folder_that_is_not_a_repository_and_a_missing_one_are_told() {
        let e = env();
        let plain = e.tmp.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let mut s = settings(&e);
        s["projects"] = serde_json::json!([
            { "label": "Plain", "path": plain.to_string_lossy(), "prefixes": [], "private": false },
            { "label": "Gone", "path": e.tmp.path().join("gone").to_string_lossy(), "prefixes": [], "private": false },
            { "label": "Forbidden", "path": denied_dir(&e).to_string_lossy(), "prefixes": [], "private": false } ]);
        let c = coord(&e, s);
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let snap = step(&c, 1_800_000_000_000);
        let st: Vec<_> = snap.body.projects.iter().map(|p| p.state).collect();
        assert_eq!(st, ["not_a_repository", "missing", "refused"]);
    }

    #[test]
    fn announced_writes_are_judged_with_the_holder() {
        let e = env();
        let d = repo(&e, "atlas");
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":[{"base":"project","project":"atlas","include":["a.txt"]}]}"#).unwrap();
        let c = coord(&e, with_project(&e, &d, false));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        let t0 = now_ms();
        w.step(0, t0);
        // Codex writes a file reserved by Claude, and says so.
        fs::write(d.join("a.txt"), "changed by codex\n").unwrap();
        e.live.tools.announce(
            &serde_json::json!({"hook_event_name":"PostToolUse","tool_name":"apply_patch","session_id":"codex:abc","cwd": d.to_string_lossy(), "file": "a.txt"}),
            t0 + 1000,
        );
        c.0.st().force_full = true;
        w.step(0, t0 + 2000);
        let (ch, _) = w.engine.changes();
        let a = ch.iter().find(|c| c.path == "a.txt").unwrap();
        assert_eq!((a.kind.as_str(), a.alert, a.by.clone()), ("other_announced", true, vec!["codex".to_string()]));
    }

    #[test]
    fn the_alert_time_does_not_move_between_quiet_rounds() {
        let e = env();
        let d = repo(&e, "atlas");
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":[{"base":"project","project":"atlas","include":["a.txt"]}]}"#).unwrap();
        let c = coord(&e, with_project(&e, &d, false));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        w.step(0, 1_800_000_000_000);
        fs::write(d.join("a.txt"), "unexplained\n").unwrap();
        c.0.st().force_full = true;
        w.step(0, 1_800_000_040_000);
        let first = w.engine.changes().0;
        for i in 0..3 {
            c.0.st().force_full = true;
            w.step(0, 1_800_000_080_000 + i * 40_000);
        }
        let again = w.engine.changes().0;
        assert_eq!(first, again, "same verdict, same atMs and alertMs");
        assert_eq!(first[0].kind, "unexplained");
    }

    #[test]
    fn a_private_word_is_absent_from_the_whole_snapshot_but_the_config() {
        let e = env();
        fs::write(e.root.join("TASKS.md"), "# Missions\n<!-- mission id=\"ATL-1\" status=\"ready\" updated=\"2027-01-10\" title=\"Visit Secretplace and Hushlab today\" -->\n").unwrap();
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":["Secretplace/ except Secretplace/x/"]}"#).unwrap();
        let d = repo(&e, "Hushlab");
        let c = coord(&e, with_project(&e, &d, true));
        let mut s = c.0.st().settings.clone();
        s.projects[0].label = "Hushlab".into();
        c.0.st().settings = s;
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let snap = step(&c, 1_800_000_000_000);
        let mut v = serde_json::to_value(&snap).unwrap();
        v.as_object_mut().unwrap().remove("config");
        let text = v.to_string().to_lowercase();
        assert!(!text.contains("secretplace") && !text.contains("hushlab"), "{text}");
        assert!(snap.body.missions.iter().any(|m| m.id == "ATL-1"));
    }

    #[test]
    fn the_revision_moves_only_when_the_page_would_change() {
        let e = env();
        write_docs(&e);
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        w.step(0, 1_800_000_000_000);
        let r1 = c.0.st().revision;
        assert!(r1 > 0);
        for i in 1..4 {
            w.step(0, 1_800_000_000_000 + i * 2000);
        }
        assert_eq!(c.0.st().revision, r1, "clock-only differences do not count");
        fs::write(e.root.join("TASKS.md"), format!("{TASKS}- ATL-3 | lancé.\n")).unwrap();
        w.step(0, 1_800_000_010_000);
        assert!(c.0.st().revision > r1);
    }

    #[test]
    fn emissions_are_at_most_one_per_second_and_only_on_change() {
        let e = env();
        write_docs(&e);
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX; // the view counts as open whatever the test clock says
        let mut w = Worker::new(c.0.clone());
        w.step(0, 1_800_000_000_000);
        c.flush_emit(1_800_000_000_000);
        c.flush_emit(1_800_000_000_100);
        assert_eq!(e.count.0.load(Ordering::SeqCst), 1);
        c.flush_emit(1_800_000_005_000);
        assert_eq!(e.count.0.load(Ordering::SeqCst), 1, "nothing changed since");
    }

    #[test]
    fn three_panics_in_ten_minutes_stop_the_module() {
        let mut p = Vec::new();
        assert!(!too_many_panics(&mut p, 0) && !too_many_panics(&mut p, 1000) && too_many_panics(&mut p, 2000));
        let mut far = Vec::new();
        assert!(!too_many_panics(&mut far, 0) && !too_many_panics(&mut far, 1000) && !too_many_panics(&mut far, PANIC_WINDOW_MS + 5_000));
    }

    /// A coordinator with one project whose `a.txt` is reserved by Claude, already looked at once.
    fn watched(e: &Env, locks: &str) -> (Coord, Worker, PathBuf) {
        let d = repo(e, "atlas");
        fs::write(e.root.join("LOCKS.json"), locks).unwrap();
        let c = coord(e, with_project(e, &d, false));
        c.0.st().open_until = i64::MAX;
        let w = Worker::new(c.0.clone());
        (c, w, d)
    }
    const A_RESERVED: &str = r#"{"Claude":[{"base":"project","project":"Atlas","include":["a.txt"]}]}"#;

    #[test]
    fn a_bad_configuration_is_refused_at_once_and_not_saved() {
        let e = env();
        let c = Coord::new(e.live.clone());
        let with = |k: &str, v: Value| {
            let mut s = settings(&e);
            s[k] = v;
            c.set(s).err()
        };
        assert_eq!(with("denied", serde_json::json!([])).as_deref(), Some("denied_missing"));
        assert_eq!(with("root", serde_json::json!("")).as_deref(), Some("not_configured"));
        assert_eq!(with("root", serde_json::json!(e.tmp.path().to_string_lossy())).as_deref(), Some("root_refused"));
        assert_eq!(with("root", serde_json::json!(e.tmp.path().join("nowhere").to_string_lossy())).as_deref(), Some("root_missing"));
        assert!(!c.0.file().exists() && c.get(false).status == "off");
    }

    #[test]
    fn a_round_that_ends_after_switching_off_publishes_nothing() {
        let e = env();
        write_docs(&e);
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX;
        let mut w = Worker::new(c.0.clone());
        c.set(serde_json::json!({ "enabled": false })).unwrap();
        // The old round was past its first check: it comes to its end with the data it has read.
        w.publish(0, Body { skipped: 7, ..Body::default() }, None, true);
        let s = c.get(true);
        assert_eq!((s.status, s.body.skipped, s.fresh), ("off", 0, false));
        assert!(matches!(w.step(0, 1_800_000_000_000), Flow::Quit));
    }

    #[test]
    fn changing_the_settings_forgets_what_was_read_under_the_old_ones() {
        let e = env();
        write_docs(&e);
        let c = Coord::new(e.live.clone());
        c.get(true);
        c.set(settings(&e)).unwrap();
        let t = Instant::now();
        while c.get(true).body.missions.is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!c.get(true).body.missions.is_empty(), "{:?}", c.get(true).problem);
        let s = c.set(serde_json::json!({ "ownerName": "Lou" })).unwrap();
        assert!(s.body.missions.is_empty() && s.status == "starting", "{}", s.status);
        c.set(serde_json::json!({ "enabled": false })).unwrap();
    }

    #[test]
    fn a_file_reserved_after_it_changed_is_no_alert() {
        let e = env();
        let (c, mut w, d) = watched(&e, "{}");
        fs::write(d.join("a.txt"), "changed before any reservation\n").unwrap();
        let t0 = now_ms() + 60_000;
        w.step(0, t0);
        fs::write(e.root.join("LOCKS.json"), A_RESERVED).unwrap();
        c.0.st().force_full = true;
        w.step(0, t0 + 60_000);
        let (ch, _) = w.engine.changes();
        assert_eq!((ch[0].kind.as_str(), ch[0].alert), ("known_before", false));
    }

    #[test]
    fn a_file_reserved_before_it_exists_is_watched_as_soon_as_it_is_created() {
        for include in [r#"["new.txt","a.txt"]"#, r#"["a.txt","new.txt"]"#, r#"["new.txt"]"#] {
            let e = env();
            let (c, mut w, d) = watched(&e, &format!(r#"{{"Claude":[{{"project":"Atlas","include":{include}}}]}}"#));
            let t0 = now_ms();
            w.step(0, t0);
            assert_eq!((w.reservations[0].state.as_str(), &w.reservations[0].unseen[..]), ("ok", &["new.txt".to_string()][..]), "{include}");
            fs::write(d.join("new.txt"), "from someone\n").unwrap();
            c.0.st().force_full = true;
            w.step(0, t0 + 60_000);
            let (ch, _) = w.engine.changes();
            assert_eq!((ch.len(), ch[0].path.as_str(), ch[0].holder.as_deref(), ch[0].alert), (1, "new.txt", Some("claude"), true), "{include}");
            assert!(w.reservations[0].unseen.is_empty(), "found now");
        }
    }

    #[test]
    fn a_folder_replaced_by_a_link_is_not_followed_for_a_reserved_file() {
        let e = env();
        let d = denied_dir(&e);
        fs::write(d.join("private.txt"), "x").unwrap();
        let link = e.root.join("notes");
        assert!(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&d).stdout(Stdio::null()).status().unwrap().success());
        let mut seen = HashMap::new();
        let root = resolve_dir(&e.root.to_string_lossy()).unwrap();
        assert!(!stays_inside(&root, &root.join("notes").join("private.txt"), &mut seen));
        assert!(stays_inside(&root, &root.join("TASKS.md"), &mut seen));
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":["notes/private.txt"]}"#).unwrap();
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX;
        let mut w = Worker::new(c.0.clone());
        w.step(0, now_ms());
        assert!(w.engine.changes().0.is_empty() && w.fp_cache.is_empty());
    }

    #[test]
    fn a_new_folder_is_read_file_by_file_until_there_are_too_many() {
        let e = env();
        let (c, mut w, d) = watched(&e, r#"{"Claude":[{"base":"project","project":"atlas","include":["new/format.txt"]}]}"#);
        let t0 = now_ms();
        fs::create_dir_all(d.join("new")).unwrap();
        fs::write(d.join("new").join("format.txt"), "one").unwrap();
        w.step(0, t0);
        fs::write(d.join("new").join("format.txt"), "changed").unwrap();
        c.0.st().force_full = true;
        w.step(0, t0 + 40_000);
        let ch = w.engine.changes().0;
        assert_eq!((ch[0].path.as_str(), ch[0].kind.as_str()), ("new/format.txt", "unexplained"));
        // Beyond the output limit: folders only, and the project is still read.
        for i in 0..1_600 {
            fs::write(d.join("new").join(format!("{:0>200}.txt", i)), "").unwrap();
        }
        c.0.st().force_full = true;
        w.step(0, t0 + 80_000);
        assert_eq!((w.projects[0].state, w.coarse.len()), ("ok", 1), "the only reserved file is still looked at");
        fs::write(d.join("new").join("format.txt"), "changed again").unwrap();
        c.0.st().force_full = true;
        w.step(0, t0 + 120_000);
        let ch = w.engine.changes().0;
        assert_eq!((ch.len(), ch[0].path.as_str(), ch[0].at_ms >= t0 + 120_000), (1, "new/format.txt", true));
    }

    #[test]
    fn too_many_new_files_raise_no_alert_and_are_told() {
        let e = env();
        let (c, mut w, d) = watched(&e, r#"{"Claude":[{"base":"project","project":"atlas","include":["new/"]}]}"#);
        let t0 = now_ms();
        fs::create_dir_all(d.join("new")).unwrap();
        fs::write(d.join("new").join("a.txt"), "one").unwrap();
        let look = |w: &mut Worker, at: i64| {
            c.0.st().force_full = true;
            w.step(0, at);
            (w.projects[0].state, w.engine.changes().0.into_iter().filter(|x| x.alert).map(|x| x.path).collect::<Vec<_>>())
        };
        assert_eq!(look(&mut w, t0), ("ok", vec![]));
        let many: Vec<PathBuf> = (0..1_600).map(|i| d.join("new").join(format!("{:0>200}.txt", i))).collect();
        many.iter().for_each(|p| fs::write(p, "").unwrap());
        // The folder now stands for its files: nothing was written by anyone for that, but the reader is told.
        assert_eq!(look(&mut w, t0 + 40_000), ("partial", vec![]));
        assert_eq!(w.engine.changes().0[0].path, "new/a.txt", "a file already known keeps its verdict");
        fs::write(d.join("new").join("a.txt"), "two").unwrap();
        assert_eq!(look(&mut w, t0 + 80_000), ("partial", vec!["new/a.txt".to_string()]));
        // Later the files are few again: listed one by one, and those written meanwhile are no news.
        many.iter().skip(1).for_each(|p| fs::remove_file(p).unwrap());
        assert_eq!(look(&mut w, t0 + 120_000).0, "partial", "not asked again at every look");
        assert_eq!(look(&mut w, t0 + 40_000 + COARSE_MS), ("ok", vec!["new/a.txt".to_string()]));
        assert!(w.coarse.is_empty());
        assert_eq!(w.engine.changes().1, 2);
    }

    #[test]
    fn a_reserved_file_that_is_deleted_raises_an_alert_until_it_is_committed() {
        for lock in ["src/a.rs", "src/"] {
            let e = env();
            let d = repo(&e, "atlas");
            fs::create_dir_all(d.join("src")).unwrap();
            fs::write(d.join("src").join("a.rs"), "one").unwrap();
            git(&d, &["add", "-A"]);
            git(&d, &["commit", "-q", "-m", "file"]);
            fs::write(e.root.join("LOCKS.json"), serde_json::json!({ "Claude": [lock] }).to_string()).unwrap();
            let c = coord(&e, with_project(&e, &d, false));
            c.0.st().open_until = i64::MAX;
            let mut w = Worker::new(c.0.clone());
            let t0 = now_ms();
            let look = |w: &mut Worker, at: i64| {
                c.0.st().force_full = true;
                w.step(0, at);
                (w.reservations[0].state.clone(), w.engine.changes().0.into_iter().map(|x| (x.path, x.kind)).collect::<Vec<_>>())
            };
            let gone = ("ok".to_string(), vec![("src/a.rs".to_string(), "unexplained".to_string())]);
            assert_eq!(look(&mut w, t0), ("ok".to_string(), vec![]));
            fs::remove_dir_all(d.join("src")).unwrap();
            assert_eq!(look(&mut w, t0 + 40_000), gone, "{lock}");
            assert_eq!(look(&mut w, t0 + 80_000), gone, "{lock}");
            git(&d, &["add", "-A"]);
            git(&d, &["commit", "-q", "-m", "gone"]);
            look(&mut w, t0 + 120_000);
            assert_eq!(look(&mut w, t0 + 160_000), ("not_found".to_string(), vec![]), "{lock}");
        }
        // Renamed with git: gone from its place too.
        let e = env();
        let (c, mut w, d) = watched(&e, r#"{"Claude":["old name.txt"]}"#);
        w.step(0, now_ms());
        git(&d, &["mv", "old name.txt", "new name.txt"]);
        c.0.st().force_full = true;
        w.step(0, now_ms() + 40_000);
        let ch = w.engine.changes().0;
        assert_eq!((ch.len(), ch[0].path.as_str(), ch[0].kind.as_str()), (1, "old name.txt", "unexplained"));
    }

    #[test]
    fn an_alert_on_a_document_outlives_the_day_and_an_old_copy_put_back_is_seen() {
        let e = env();
        let (c, mut w, _d) = watched(&e, r#"{"Claude":["TASKS.md","REVIEW.md"]}"#);
        let put = |name: &str, text: &str, at: i64| {
            let p = e.root.join(name);
            fs::write(&p, text).unwrap();
            fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_millis(at as u64)).unwrap();
        };
        let t0 = 1_800_000_000_000;
        put("TASKS.md", "one", t0 - 60_000);
        put("REVIEW.md", "one", t0 - 60_000);
        let look = |w: &mut Worker, at: i64| {
            c.0.st().force_full = true;
            w.step(0, at);
            let mut v: Vec<_> = w.engine.changes().0.into_iter().map(|x| (x.path, x.kind)).collect();
            v.sort();
            v
        };
        let row = |p: &str, k: &str| (p.to_string(), k.to_string());
        assert_eq!(look(&mut w, t0), [row("REVIEW.md", "known_before"), row("TASKS.md", "known_before")]);
        put("TASKS.md", "two", t0 + 600_000);
        assert_eq!(look(&mut w, t0 + 1_200_000)[1], row("TASKS.md", "unexplained"));
        assert_eq!(look(&mut w, t0 + 2 * DAY_MS), [row("TASKS.md", "unexplained")], "nobody checked it");
        put("REVIEW.md", "one", t0 + 2 * DAY_MS + 10_000);
        assert_eq!(look(&mut w, t0 + 2 * DAY_MS + 20_000), [row("TASKS.md", "unexplained")], "saved again as it was: no change");
        fs::rename(e.root.join("TASKS.md"), e.root.join("away")).unwrap();
        assert_eq!(look(&mut w, t0 + 2 * DAY_MS + 30_000), [row("TASKS.md", "unexplained")], "being replaced");
        fs::rename(e.root.join("away"), e.root.join("TASKS.md")).unwrap();
        assert_eq!(look(&mut w, t0 + 2 * DAY_MS + 40_000), [row("TASKS.md", "unexplained")], "back: still nobody checked it");
        put("REVIEW.md", "older", t0 - 90 * DAY_MS);
        assert_eq!(look(&mut w, t0 + 2 * DAY_MS + 60_000), [row("REVIEW.md", "unexplained"), row("TASKS.md", "unexplained")]);
        assert_eq!(w.fp_cache.len(), 2, "only what was looked at is remembered");
    }

    #[test]
    fn a_long_round_still_beats() {
        let e = env();
        let (c, mut w, _d) = watched(&e, "{}");
        w.step(0, 1_800_000_000_000);
        w.began = (1_800_000_000_000, now_ms() - 12_000);
        w.beat(0);
        assert!(c.0.st().heartbeat >= 1_800_000_012_000);
        c.0.gen.fetch_add(1, Ordering::SeqCst);
        w.began = (1_900_000_000_000, now_ms());
        w.beat(0);
        assert!(c.0.st().heartbeat < 1_900_000_000_000, "an old thread no longer speaks");
    }

    #[test]
    fn a_session_inside_a_forbidden_folder_is_counted_but_not_named() {
        let e = env();
        let (c, mut w, _d) = watched(&e, "{}");
        let checked = check_config(&c.0.st().settings.clone()).unwrap();
        let inner = denied_dir(&e).join("Inner-Tool");
        e.live.on_hook_faces(&serde_json::json!({"hook_event_name":"SessionStart","session_id":"s1","cwd":inner.to_string_lossy()}), now_ms());
        let a = hear_and_feed(&mut w, now_ms(), &checked, &[]);
        assert_eq!((a[0].sessions, a[0].folders.len()), (1, 0), "{:?}", a[0].folders);
    }

    #[test]
    fn links_are_followed_neither_by_the_reservations_nor_by_the_backups() {
        let e = env();
        let d = denied_dir(&e);
        fs::write(d.join("private.txt"), "x").unwrap();
        fs::create_dir_all(d.join("ATL-9").join("backup").join("avant-maj-1")).unwrap();
        for name in ["junc", "deploy"] {
            assert!(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(e.root.join(name)).arg(&d).stdout(Stdio::null()).status().unwrap().success());
        }
        assert!(backup_names(&e.root).is_empty());
        fs::write(e.root.join("LOCKS.json"), r#"{"Claude":["junc/private.txt"]}"#).unwrap();
        let c = coord(&e, settings(&e));
        c.0.st().open_until = i64::MAX;
        let mut w = Worker::new(c.0.clone());
        w.step(0, now_ms());
        assert_eq!(w.reservations[0].state, "not_found");
    }

    #[test]
    fn an_invalid_settings_file_can_be_removed_without_a_restart() {
        let e = env();
        let f = e.tmp.path().join("data").join("coordination.json");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, "{ broken").unwrap();
        let c = Coord::new(e.live.clone());
        assert_eq!(c.set(settings(&e)).err().as_deref(), Some("settings_invalid"));
        assert_eq!(fs::read_to_string(&f).unwrap(), "{ broken", "left alone");
        // Repaired, but the change itself is refused: nothing moves, and the reason is still told.
        fs::write(&f, r#"{"enabled":true}"#).unwrap();
        assert!(c.set(serde_json::json!({ "root": "C:\\no such folder here" })).is_err());
        let st = c.0.st();
        assert_eq!((st.invalid, st.problem, st.settings.enabled), (true, Some("settings_invalid"), false));
        drop(st);
        fs::remove_file(&f).unwrap();
        assert!(c.set(settings(&e)).unwrap().config.enabled);
        c.set(serde_json::json!({ "enabled": false })).unwrap();
    }

    #[test]
    fn a_long_file_name_is_still_reserved_and_shown() {
        let e = env();
        let (c, mut w, d) = watched(&e, r#"{"Claude":[{"base":"project","project":"atlas","include":["2027-01-12-a-very-long-design-note-name.md"]}]}"#);
        fs::write(d.join("2027-01-12-a-very-long-design-note-name.md"), "x").unwrap();
        w.step(0, now_ms());
        let st = c.0.st();
        let s = c.0.snapshot(&st, now_ms());
        assert_eq!(s.body.changes[0].path, "2027-01-12-a-very-long-design-note-name.md");
        assert_eq!(s.body.reservations[0].include, ["2027-01-12-a-very-long-design-note-name.md"]);
    }

    #[test]
    fn a_forbidden_folder_that_is_not_a_full_path_blocks_the_reading() {
        let e = env();
        let mut s = settings(&e);
        s["denied"] = serde_json::json!([denied_dir(&e).to_string_lossy(), "Secretplace"]);
        let c = coord(&e, s);
        assert_eq!(check_config(&c.0.st().settings.clone()).err(), Some("denied_missing"));
        assert!(is_full_path("D:\\x") && is_full_path("d:/x") && is_full_path("\\\\srv\\x") && !is_full_path("D:x") && !is_full_path("x"));
    }

    #[test]
    fn the_id_of_a_private_project_does_not_carry_its_name() {
        let mk = |id: &str, private| ProjectCfg { id: id.into(), label: "Hush Lab".into(), path: "C:\\x".into(), prefixes: vec![], private };
        let s = normalize(Settings { projects: vec![mk("", true), mk("hush-lab", true), mk("", false), mk("kept", true), mk("private-hush-lab", true), mk("private-7", true)], ..Settings::default() });
        let ids: Vec<_> = s.projects.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["private", "private-2", "hush-lab", "private-3", "private-4", "private-7"]);
        assert_eq!(normalize(s.clone()), s, "stable");
    }

    #[test]
    fn a_session_opened_above_a_project_is_not_said_to_be_in_it() {
        let e = env();
        let (c, mut w, d) = watched(&e, "{}");
        let s = c.0.st().settings.clone();
        let checked = check_config(&s).unwrap();
        let projects = w.project_paths(&s, &checked);
        let hook = |id: &str, cwd: &Path| { e.live.on_hook_faces(&serde_json::json!({"hook_event_name":"SessionStart","session_id":id,"cwd":cwd.to_string_lossy()}), now_ms()); };
        hook("s1", d.parent().unwrap());
        let a = hear_and_feed(&mut w, now_ms(), &checked, &projects);
        assert_eq!((a[0].sessions, a[0].project.clone()), (1, None));
        hook("s2", &d);
        let a = hear_and_feed(&mut w, now_ms() + 10, &checked, &projects);
        assert!(a[0].folders.contains(&"Atlas".to_string()));
    }

    #[test]
    fn a_mission_gets_its_project_from_its_prefix() {
        let e = env();
        fs::write(e.root.join("TASKS.md"), "- ATL-7 Claude | en cours.\n- BOU-1 | en cours.\n").unwrap();
        let (_c, mut w, _d) = watched(&e, "{}");
        w.step(0, now_ms());
        let p = |id: &str| w.missions.iter().find(|m| m.id == id).unwrap().project.clone();
        assert_eq!(p("ATL-7").map(|f| (f.value, f.origin)), Some(("atlas".into(), memcore_core::coord::Origin::Deduced)));
        assert!(p("BOU-1").is_none());
    }

    #[test]
    fn a_process_left_behind_does_not_hold_the_reader() {
        // The command ends at once and leaves a child that keeps the output open for 20 s.
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "/B", "powershell", "-NoProfile", "-Command", "Start-Sleep -Seconds 8"]);
        let t = Instant::now();
        let r = run_limited(cmd, Duration::from_secs(10), &|| false);
        assert!(t.elapsed() < Duration::from_secs(5), "{:?} {r:?}", t.elapsed());
    }

    #[test]
    fn denied_and_private_words_come_from_the_settings() {
        let s = Settings {
            denied: vec!["C:\\Work\\Hidden Stuff\\".into(), "D:\\ab".into()],
            projects: vec![ProjectCfg { id: "p".into(), label: "Labo".into(), path: "C:\\x\\Vault".into(), prefixes: vec![], private: true }],
            ..Settings::default()
        };
        let w = private_words(&s);
        assert!(w.contains(&"Hidden Stuff".to_string()) && w.contains(&"Labo".to_string()) && w.contains(&"Vault".to_string()));
        assert!(!w.contains(&"ab".to_string()), "two letters would hide too much");
    }

    #[test]
    fn the_journal_keeps_named_and_unnamed_writes_and_joins_relative_paths() {
        let e = env();
        e.live.tools.open_journal(0);
        let t = &e.live.tools;
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Edit","session_id":"s","cwd":"C:\\p","tool_input":{"file_path":"src\\a.rs"}}), 1000);
        t.announce(&serde_json::json!({"hook_event_name":"PostToolUse","tool_name":"Edit","session_id":"s","cwd":"C:\\p","tool_input":{"file_path":"src\\a.rs"}}), 1500);
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"apply_patch","session_id":"codex:z","cwd":"C:\\p"}), 9000);
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Read","session_id":"s","cwd":"C:\\p"}), 9500);
        t.announce(&serde_json::json!({"hook_event_name":"SessionEnd","tool_name":"Write","session_id":"s","cwd":"C:\\p"}), 9600);
        let a = t.heard(0, 0).writes;
        assert_eq!(a.len(), 2, "{a:?}");
        assert_eq!(a[0].agent, "claude");
        assert!(a[0].path.as_ref().unwrap().ends_with("src\\a.rs") && a[0].path.as_ref().unwrap().starts_with("C:\\p"));
        assert_eq!((a[1].agent.as_str(), a[1].path.is_none()), ("codex", true));
        for i in 0..700 {
            t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Write","session_id":"s","cwd":"C:\\p","file":format!("f{i}")}), 100_000 + i * 10_000);
        }
        assert_eq!(t.heard(0, 0).writes.len(), 500);
    }

    /// One look before, one after `write`; the kinds of the changes, by path.
    fn judged(e: &Env, w: &mut Worker, c: &Coord, write: &dyn Fn(i64)) -> Vec<(String, String, bool)> {
        let t0 = now_ms();
        c.0.st().force_full = true;
        w.step(0, t0);
        std::thread::sleep(Duration::from_millis(30));
        write(now_ms());
        c.0.st().force_full = true;
        w.step(0, now_ms() + 20);
        let _ = e;
        w.engine.changes().0.into_iter().filter(|x| x.kind != "known_before").map(|x| (x.path, x.kind, x.alert)).collect()
    }
    fn hook(e: &Env, event: &str, tool: &str, session: &str, cwd: &Path, at: i64) {
        e.live.on_hook_faces(&serde_json::json!({"hook_event_name":event,"tool_name":tool,"session_id":session,"cwd":cwd.to_string_lossy()}), at);
    }
    const BOTH: &str = r#"{"Claude":["TASKS.md",{"base":"project","project":"Atlas","include":["a.txt"]}]}"#;

    #[test]
    fn a_command_run_in_a_project_may_explain_a_document_of_its_holder() {
        // Seen for real: the session was opened in the project, a command there wrote TASKS.md, and an alert came up.
        for (event, session, kind) in [("PreToolUse", "s1", "holder_indirect"), ("PostToolUseFailure", "s1", "holder_indirect"), ("PreToolUse", "codex:z", "unexplained")] {
            let e = env();
            let (c, mut w, d) = watched(&e, BOTH);
            fs::write(e.root.join("TASKS.md"), "one").unwrap();
            hook(&e, "UserPromptSubmit", "", session, &d, now_ms());
            let got = judged(&e, &mut w, &c, &|at| {
                hook(&e, event, "Bash", session, &d, at);
                hook(&e, "Stop", "", session, &d, at);
                fs::write(e.root.join("TASKS.md"), "two").unwrap();
            });
            assert_eq!(got, [("TASKS.md".to_string(), kind.to_string(), kind == "unexplained")], "{event} {session}");
        }
    }

    #[test]
    fn a_command_run_in_the_coordination_folder_may_explain_a_project_file_of_its_holder() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let got = judged(&e, &mut w, &c, &|at| {
            hook(&e, "PreToolUse", "PowerShell", "s1", &e.root, at);
            hook(&e, "Stop", "", "s1", &e.root, at);
            fs::write(d.join("a.txt"), "two").unwrap();
        });
        assert_eq!(got, [("a.txt".to_string(), "holder_indirect".to_string(), false)]);
    }

    #[test]
    fn a_long_command_may_explain_what_it_writes_until_it_ends() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        fs::write(e.root.join("TASKS.md"), "one").unwrap();
        // Started ten minutes ago, still running.
        hook(&e, "UserPromptSubmit", "", "s1", &d, now_ms() - 600_000);
        hook(&e, "PreToolUse", "Bash", "s1", &d, now_ms() - 600_000);
        let got = judged(&e, &mut w, &c, &|_| fs::write(e.root.join("TASKS.md"), "two").unwrap());
        assert_eq!(got, [("TASKS.md".to_string(), "holder_indirect".to_string(), false)]);
    }

    #[test]
    fn work_that_is_not_a_command_there_explains_nothing() {
        // Thinking or reading in the project does not write a document; a command in a folder nobody listed neither.
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        fs::write(e.root.join("TASKS.md"), "one").unwrap();
        let away = e.tmp.path().join("elsewhere");
        fs::create_dir_all(&away).unwrap();
        // At work before the first look already, so that both looks see it.
        hook(&e, "UserPromptSubmit", "", "s1", &d, now_ms());
        hook(&e, "PreToolUse", "Read", "s1", &d, now_ms());
        let got = judged(&e, &mut w, &c, &|at| {
            hook(&e, "PreToolUse", "Bash", "s2", &away, at);
            fs::write(e.root.join("TASKS.md"), "two").unwrap();
        });
        assert_eq!(got, [("TASKS.md".to_string(), "unexplained".to_string(), true)]);
    }

    #[test]
    fn a_command_in_one_project_does_not_explain_another_project() {
        // The projects may also be kept inside the coordination folder.
        for nested in [false, true] {
            let e = env();
            let base = if nested { format!("{}/", e.root.file_name().unwrap().to_string_lossy()) } else { String::new() };
            let (a, b) = (repo(&e, &format!("{base}atlas")), repo(&e, &format!("{base}boussole")));
            fs::write(e.root.join("LOCKS.json"), BOTH).unwrap();
            let mut s = with_project(&e, &a, false);
            let mut other = s["projects"][0].clone();
            other["id"] = "boussole".into();
            other["label"] = "Boussole".into();
            other["path"] = serde_json::json!(b.to_string_lossy());
            other["prefixes"] = serde_json::json!(["BOU"]);
            s["projects"].as_array_mut().unwrap().push(other);
            let c = coord(&e, s);
            c.0.st().open_until = i64::MAX;
            let mut w = Worker::new(c.0.clone());
            let got = judged(&e, &mut w, &c, &|at| {
                hook(&e, "UserPromptSubmit", "", "s1", &b, at);
                hook(&e, "PreToolUse", "Bash", "s1", &b, at);
                fs::write(a.join("a.txt"), "two").unwrap();
            });
            assert_eq!(got, [("a.txt".to_string(), "unexplained".to_string(), true)], "nested: {nested}");
        }
    }

    // ---- where the activity was

    /// Two projects, `a.txt` of the first one and TASKS.md reserved by Claude.
    fn two_projects(e: &Env, a: &Path, b: &Path) -> (Coord, Worker) {
        fs::write(e.root.join("LOCKS.json"), BOTH).unwrap();
        fs::write(e.root.join("TASKS.md"), "one").unwrap();
        let mut s = with_project(e, a, false);
        let mut other = s["projects"][0].clone();
        other["id"] = "boussole".into();
        other["label"] = "Boussole".into();
        other["path"] = serde_json::json!(b.to_string_lossy());
        other["prefixes"] = serde_json::json!(["BOU"]);
        s["projects"].as_array_mut().unwrap().push(other);
        let c = coord(e, s);
        c.0.st().open_until = i64::MAX;
        let w = Worker::new(c.0.clone());
        (c, w)
    }

    #[test]
    fn a_distant_command_of_the_holder_does_not_hide_the_other_agent_at_work_there() {
        // Claude only reads something in the coordination folder; a minute later Codex writes a file of Claude, by a command.
        for event in ["PostToolUse", "PostToolUseFailure"] {
            let e = env();
            let (c, mut w, d) = watched(&e, BOTH);
            let got = judged(&e, &mut w, &c, &|at| {
                hook(&e, event, "Bash", "s1", &e.root, at - 60_000);
                hook(&e, "PreToolUse", "Bash", "codex:z", &d, at);
                fs::write(d.join("a.txt"), "two").unwrap();
            });
            assert_eq!(got, [("a.txt".to_string(), "unexplained".to_string(), true)], "{event}");
            assert_eq!(w.engine.changes().0[0].active, ["codex"], "who was at work there, never said to be the author");
        }
        // The holder at work in that very project: as decided for the first version, no alert.
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let got = judged(&e, &mut w, &c, &|at| {
            hook(&e, "PreToolUse", "Bash", "s1", &d, at);
            hook(&e, "PreToolUse", "Bash", "codex:z", &d, at);
            fs::write(d.join("a.txt"), "two").unwrap();
        });
        assert_eq!(got, [("a.txt".to_string(), "holder_active".to_string(), false)]);
    }

    #[test]
    fn another_ai_keeps_its_own_name_and_is_never_taken_for_claude() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let got = judged(&e, &mut w, &c, &|at| {
            hook(&e, "PreToolUse", "Bash", "gemini:z", &d, at);
            fs::write(d.join("a.txt"), "two").unwrap();
        });
        assert_eq!(got, [("a.txt".to_string(), "unexplained".to_string(), true)]);
        assert_eq!(w.engine.changes().0[0].active, ["gemini"]);
        let t = &e.live.tools;
        t.open_journal(0);
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"apply_patch","session_id":"gemini:z","cwd":"C:\\p"}), 9000);
        assert_eq!(t.heard(0, 0).writes.last().unwrap().agent, "gemini");
    }

    #[test]
    fn both_agents_at_a_distance_stay_visible_without_an_alert() {
        // Claude in its project, Codex in a folder above everything: a document of Claude changes. Nobody can tell.
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        fs::write(e.root.join("TASKS.md"), "one").unwrap();
        let got = judged(&e, &mut w, &c, &|at| {
            hook(&e, "PreToolUse", "Bash", "s1", &d, at);
            hook(&e, "PreToolUse", "Bash", "codex:z", e.tmp.path(), at);
            fs::write(e.root.join("TASKS.md"), "two").unwrap();
        });
        assert_eq!(got, [("TASKS.md".to_string(), "holder_indirect".to_string(), false)]);
    }

    #[test]
    fn a_folder_above_several_places_tells_little_about_each() {
        // (folder of Claude, folder of Codex, expected verdict on a.txt of the first project)
        let run = |claude: &dyn Fn(&Env) -> PathBuf, codex: Option<&dyn Fn(&Env) -> PathBuf>| {
            let e = env();
            let (a, b) = (repo(&e, "atlas"), repo(&e, "boussole"));
            let (c, mut w) = two_projects(&e, &a, &b);
            let got = judged(&e, &mut w, &c, &|at| {
                hook(&e, "PreToolUse", "Bash", "s1", &claude(&e), at);
                if let Some(f) = codex {
                    hook(&e, "PreToolUse", "Bash", "codex:z", &f(&e), at);
                }
                fs::write(a.join("a.txt"), "two").unwrap();
            });
            (got[0].1.clone(), got[0].2)
        };
        let above = |e: &Env| e.tmp.path().to_path_buf();
        let atlas = |e: &Env| e.tmp.path().join("atlas");
        let deep = |e: &Env| e.tmp.path().join("atlas").join("src").join("deep");
        assert_eq!(run(&above, None), ("holder_indirect".into(), false));
        assert_eq!(run(&above, Some(&atlas)), ("unexplained".into(), true));
        assert_eq!(run(&atlas, Some(&above)), ("holder_active".into(), false));
        assert_eq!(run(&deep, None), ("holder_active".into(), false), "inside the project");
    }

    #[test]
    fn a_project_inside_another_place_is_a_place_of_its_own() {
        // Boussole is kept inside Atlas: a command there says little about Atlas, and nothing is hidden.
        let e = env();
        let a = repo(&e, "atlas");
        let b = repo(&e, "atlas/inner");
        let (c, mut w) = two_projects(&e, &a, &b);
        let got = judged(&e, &mut w, &c, &|at| {
            hook(&e, "PreToolUse", "Bash", "s1", &b, at);
            hook(&e, "PreToolUse", "Bash", "codex:z", &a, at);
            fs::write(a.join("a.txt"), "two").unwrap();
        });
        assert_eq!(got, [("a.txt".to_string(), "unexplained".to_string(), true)]);
    }

    #[test]
    fn a_project_kept_inside_the_coordination_folder_or_around_it_is_told_apart_from_it() {
        let run = |atlas: &dyn Fn(&Env) -> PathBuf, root: &dyn Fn(&Env) -> PathBuf, claude: &dyn Fn(&Env) -> PathBuf| {
            let mut e = env();
            e.root = root(&e);
            fs::create_dir_all(&e.root).unwrap();
            let d = atlas(&e);
            assert!(d.starts_with(&e.root) || e.root.starts_with(&d));
            let places = Places(vec![(Some("atlas".into()), d.clone(), comps(&d)), (None, e.root.clone(), comps(&e.root))]);
            let mut v = places.reach(&claude(&e).to_string_lossy());
            v.sort();
            let f = |p: PathBuf| places.file(&p).map(|x| x.0);
            (v, f(d.join("a.txt")), f(e.root.join("TASKS.md")))
        };
        let (atlas, none) = (Some("atlas".to_string()), None::<String>);
        let (inside, root) = (|e: &Env| e.root.join("atlas"), |e: &Env| e.root.clone());
        let all = |a: Near, c: Near| vec![(none.clone(), c), (atlas.clone(), a)];
        assert_eq!(run(&inside, &root, &inside), (all(Near::Here, Near::Around), Some(atlas.clone()), Some(none.clone())));
        assert_eq!(run(&inside, &root, &root), (all(Near::Around, Near::Here), Some(atlas.clone()), Some(none.clone())));
        // The coordination folder kept inside a project.
        let (outer, within) = (|e: &Env| e.tmp.path().join("atlas"), |e: &Env| e.tmp.path().join("atlas").join("coord"));
        assert_eq!(run(&outer, &within, &outer), (all(Near::Here, Near::Around), Some(atlas.clone()), Some(none.clone())));
        assert_eq!(run(&outer, &within, &within), (all(Near::Around, Near::Here), Some(atlas.clone()), Some(none.clone())));
    }

    #[test]
    fn a_folder_outside_everything_says_nothing_of_any_place() {
        let e = env();
        let places = Places(vec![(None, e.root.clone(), comps(&e.root))]);
        for f in ["", "C:\\elsewhere", "relative"] {
            assert!(places.near(f).is_empty() && places.reach(f).is_empty(), "{f}");
        }
        let twin = format!("{}-two", e.root.to_string_lossy());
        assert!(places.near(&twin).is_empty(), "a name that only begins the same");
    }

    #[test]
    fn a_command_without_a_usable_folder_explains_nothing_and_is_not_kept() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let got = judged(&e, &mut w, &c, &|at| {
            for cwd in [String::new(), "relative".into(), format!("C:\\{}", "x".repeat(100_000))] {
                e.live.tools.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Bash","session_id":"s1","cwd":cwd}), at);
            }
            fs::write(d.join("a.txt"), "two").unwrap();
        });
        assert_eq!(got, [("a.txt".to_string(), "unexplained".to_string(), true)]);
        e.live.tools.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Bash","session_id":"s1"}), 5);
        assert!(e.live.tools.heard(0, 0).commands.is_empty());
    }

    // ---- a write in the middle of a look

    /// Runs `act` once, the first time the round reaches `point`.
    fn once_at(c: &Coord, point: &'static str, act: impl FnOnce() + Send + 'static) {
        let act = Mutex::new(Some(act));
        *c.0.probe.lock().unwrap() = Some(Arc::new(move |p| {
            if p == point {
                let f = act.lock().unwrap().take();
                if let Some(f) = f {
                    f();
                }
            }
        }));
    }
    fn writes(tools: &Live, session: &str, cwd: &Path, file: &Path, at: i64) {
        tools.tools.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Edit","session_id":session,"cwd":cwd.to_string_lossy(),"tool_input":{"file_path":file.to_string_lossy()}}), at);
    }
    fn look(c: &Coord, w: &mut Worker) -> Vec<(String, String, bool)> {
        c.0.st().force_full = true;
        w.step(0, now_ms());
        seen_by(w)
    }
    fn seen_by(w: &Worker) -> Vec<(String, String, bool)> {
        w.engine.changes().0.into_iter().filter(|x| x.kind != "known_before").map(|x| (x.path, x.kind, x.alert)).collect()
    }
    fn is(path: &str, kind: &str, alert: bool) -> Vec<(String, String, bool)> {
        vec![(path.to_string(), kind.to_string(), alert)]
    }

    #[test]
    fn a_write_announced_during_a_look_is_judged_with_its_announcement() {
        // Announced then written after the journal was read and before the file is: at two points of the round.
        for point in ["fed", "git"] {
            for (session, kind, alert) in [("s1", "announced_by_holder", false), ("codex:z", "other_announced", true)] {
                let e = env();
                let (c, mut w, d) = watched(&e, BOTH);
                let doc = e.root.join("TASKS.md");
                fs::write(&doc, "one").unwrap();
                look(&c, &mut w);
                let (live, f) = (e.live.clone(), doc.clone());
                once_at(&c, point, move || {
                    writes(&live, session, &d, &f, now_ms());
                    fs::write(&f, "two").unwrap();
                });
                assert_eq!(look(&c, &mut w), is("TASKS.md", kind, alert), "{point} {session}");
                assert_eq!(look(&c, &mut w), is("TASKS.md", kind, alert), "{point} {session}: the next look changes nothing");
            }
        }
    }

    #[test]
    fn an_announcement_that_arrives_late_corrects_the_verdict() {
        // The hook was sent before the write but is handled only once the file was judged.
        for (session, kind, alert) in [("s1", "announced_by_holder", false), ("codex:z", "other_announced", true)] {
            let e = env();
            let (c, mut w, d) = watched(&e, BOTH);
            let doc = e.root.join("TASKS.md");
            fs::write(&doc, "one").unwrap();
            look(&c, &mut w);
            let (live, f) = (e.live.clone(), doc.clone());
            let sent = now_ms();
            fs::write(&doc, "two").unwrap();
            once_at(&c, "judged", move || writes(&live, session, &d, &f, sent));
            assert_eq!(look(&c, &mut w), is("TASKS.md", "unexplained", true));
            w.step(0, now_ms()); // an ordinary step: no file is read again
            assert_eq!(seen_by(&w), is("TASKS.md", kind, alert), "{session}");
        }
    }

    #[test]
    fn a_write_after_the_file_was_read_belongs_to_the_next_look() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let doc = e.root.join("TASKS.md");
        fs::write(&doc, "one").unwrap();
        look(&c, &mut w);
        let (live, f) = (e.live.clone(), doc.clone());
        once_at(&c, "seen", move || {
            writes(&live, "s1", &d, &f, now_ms());
            fs::write(&f, "two").unwrap();
        });
        assert_eq!(look(&c, &mut w), []);
        assert_eq!(look(&c, &mut w), is("TASKS.md", "announced_by_holder", false));
    }

    #[test]
    fn what_the_holder_announces_after_the_reading_does_not_excuse_what_was_read() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let doc = e.root.join("TASKS.md");
        fs::write(&doc, "one").unwrap();
        look(&c, &mut w);
        fs::write(&doc, "written by nobody we know").unwrap();
        let (live, f) = (e.live.clone(), doc.clone());
        once_at(&c, "seen", move || {
            std::thread::sleep(Duration::from_millis(20));
            writes(&live, "s1", &d, &f, now_ms());
            fs::write(&f, "then by the holder").unwrap();
        });
        assert_eq!(look(&c, &mut w), is("TASKS.md", "unexplained", true));
        w.step(0, now_ms());
        assert_eq!(look(&c, &mut w), is("TASKS.md", "unexplained", true), "nobody checked it yet");
    }

    // ---- one generation after another

    /// The first round to reach "begin" runs `act`; the rounds of any later thread wait until the gate is opened.
    fn hold_the_next_thread(c: &Coord, act: impl FnOnce() + Send + 'static) -> std::sync::mpsc::Sender<()> {
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let (act, gate) = (Mutex::new(Some(act)), Mutex::new(gate));
        *c.0.probe.lock().unwrap() = Some(Arc::new(move |p| {
            if p != "begin" {
                return;
            }
            let first = act.lock().unwrap().take();
            match first {
                Some(f) => f(),
                None => drop(gate.lock().unwrap().recv_timeout(Duration::from_secs(5))),
            }
        }));
        open
    }
    fn ran(live: &Live, cwd: &Path, at: i64) {
        live.tools.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Bash","session_id":"s1","cwd":cwd.to_string_lossy()}), at);
    }

    #[test]
    fn an_old_round_does_not_take_the_commands_of_the_new_one() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let (c2, live, cwd) = (c.clone(), e.live.clone(), d.clone());
        let open = hold_the_next_thread(&c, move || {
            c2.set(serde_json::json!({ "ownerName": "Lou" })).unwrap();
            ran(&live, &cwd, 7_000);
        });
        assert!(matches!(w.step(0, now_ms()), Flow::Quit), "the settings moved on");
        let kept = e.live.tools.heard(c.0.gen.load(Ordering::SeqCst), 0).commands;
        assert_eq!(kept.iter().map(|x| x.at_ms).collect::<Vec<_>>(), [7_000]);
        drop(open);
        c.set(serde_json::json!({ "enabled": false })).unwrap();
    }

    #[test]
    fn an_old_thread_that_ends_does_not_close_the_journal_of_the_new_one() {
        let e = env();
        let (c, _w, d) = watched(&e, BOTH);
        c.0.st().running = true;
        let c2 = c.clone();
        once_at(&c, "finish", move || drop(c2.set(serde_json::json!({ "ownerName": "Lou" })).unwrap()));
        c.finish(0, "panics"); // the new thread starts between the two halves of the end of the old one
        assert!(c.0.st().running && c.0.st().problem.is_none());
        let gen = c.0.gen.load(Ordering::SeqCst);
        writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
        assert_eq!(e.live.tools.heard(gen, 0).writes.len(), 1, "the journal of the new thread is still open");
        c.set(serde_json::json!({ "enabled": false })).unwrap();
        writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms() + 60_000);
        assert!(e.live.tools.heard(gen, 0).writes.is_empty() && e.live.tools.heard(gen + 1, 0).writes.is_empty(), "really off");
    }

    #[test]
    fn switched_off_while_it_starts_the_journal_stays_closed() {
        let e = env();
        let (c, _w, d) = watched(&e, BOTH);
        c.0.st().running = false;
        let c2 = c.clone();
        once_at(&c, "start", move || drop(c2.set(serde_json::json!({ "enabled": false })).unwrap()));
        c.start(); // goes on opening the journal after the owner switched the module off
        writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
        assert!(kept(&e).is_empty());
        let st = c.0.st();
        assert_eq!((st.running, st.status), (false, "off"));
    }

    #[test]
    fn a_late_closing_does_not_reach_the_journal_opened_since() {
        let e = env();
        let t = &e.live.tools;
        let d = PathBuf::from("C:\\p");
        t.open_journal(3);
        writes(&e.live, "s1", &d, &d.join("a.txt"), 1_000);
        for old in 0..3 {
            t.close_journal(old);
            t.open_journal(old);
            assert!(t.heard(old, 0).writes.is_empty(), "not its own any more");
        }
        assert_eq!(t.heard(3, 0).writes.len(), 1);
        t.close_journal(3);
        t.open_journal(3);
        writes(&e.live, "s1", &d, &d.join("a.txt"), 2_000);
        assert!(t.heard(3, 0).writes.is_empty(), "closed for good for that generation");
        t.open_journal(4);
        writes(&e.live, "s1", &d, &d.join("a.txt"), 3_000);
        assert_eq!(t.heard(4, 0).writes.iter().map(|x| x.at_ms).collect::<Vec<_>>(), [3_000]);
    }

    #[test]
    fn settings_changed_many_times_in_a_row_leave_one_thread_and_a_journal_that_works() {
        let e = env();
        let (c, _w, d) = watched(&e, BOTH);
        writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
        for i in 0..12 {
            c.set(serde_json::json!({ "ownerName": format!("Lou{i}") })).unwrap();
            if i % 4 == 3 {
                c.set(serde_json::json!({ "enabled": false })).unwrap();
                assert!(!c.0.st().running);
                c.set(serde_json::json!({ "enabled": true })).unwrap();
                writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
            }
        }
        let gen = c.0.gen.load(Ordering::SeqCst);
        assert!(c.0.st().running && c.0.st().problem.is_none());
        assert_eq!(e.live.tools.heard(gen, 0).writes.len(), 1, "what came after it was last switched on");
        (0..gen).for_each(|g| assert!(e.live.tools.heard(g, 0).writes.is_empty()));
        c.set(serde_json::json!({ "enabled": false })).unwrap();
    }

    #[test]
    fn a_stop_in_the_middle_of_a_git_reading_publishes_and_keeps_nothing() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        w.step(0, now_ms());
        assert!(!c.0.st().body.docs.is_empty());
        writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
        let c2 = c.clone();
        once_at(&c, "git", move || drop(c2.set(serde_json::json!({ "enabled": false })).unwrap()));
        c.0.st().force_full = true;
        assert!(matches!(w.step(0, now_ms()), Flow::Quit));
        let st = c.0.st();
        assert!(st.status == "off" && st.body.docs.is_empty() && st.body.changes.is_empty());
        drop(st);
        assert!(kept(&e).is_empty());
    }

    /// Waits until `ok`, five seconds at most.
    fn wait_for(ok: impl Fn() -> bool) -> bool {
        let t = Instant::now();
        while !ok() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        ok()
    }

    #[test]
    fn stopped_by_its_file_or_by_panics_the_journal_closes_and_works_again_once_restarted() {
        for how in ["killed", "panics"] {
            let e = env();
            let (c, _w, d) = watched(&e, BOTH);
            if how == "killed" {
                fs::create_dir_all(&c.0.data).unwrap();
                fs::write(c.0.data.join("coordination.off"), "").unwrap();
            } else {
                let weak = Arc::downgrade(&c.0);
                *c.0.probe.lock().unwrap() = Some(Arc::new(move |p| {
                    if p == "begin" {
                        if let Some(sh) = weak.upgrade() {
                            sh.st().force_full = true; // the next round follows at once
                        }
                        panic!("on purpose, for a test");
                    }
                }));
            }
            c.set(serde_json::json!({ "ownerName": "Lou" })).unwrap();
            assert!(wait_for(|| c.0.st().status == "stopped"), "{how}");
            let (problem, running) = { let st = c.0.st(); (st.problem, st.running) };
            assert_eq!((problem, running), (Some(how), false));
            let gen = c.0.gen.load(Ordering::SeqCst);
            assert!(wait_for(|| {
                writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
                e.live.tools.heard(gen, 0).writes.is_empty()
            }), "{how}: closed");
            *c.0.probe.lock().unwrap() = None;
            drop(fs::remove_file(c.0.data.join("coordination.off")));
            c.set(serde_json::json!({ "enabled": true })).unwrap();
            assert!(wait_for(|| c.0.st().status == "ready"), "{how}: restarted");
            writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
            assert_eq!(e.live.tools.heard(gen + 1, 0).writes.len(), 1, "{how}: nothing of the first life, and it works");
            c.set(serde_json::json!({ "enabled": false })).unwrap();
        }
    }

    #[test]
    fn a_storm_of_switches_and_hooks_ends_in_the_last_state_asked() {
        let e = env();
        let (c, _w, d) = watched(&e, BOTH);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hooks: Vec<_> = (0..3)
            .map(|n| {
                let (live, d, stop) = (e.live.clone(), d.clone(), stop.clone());
                std::thread::spawn(move || {
                    let mut i = 0;
                    while !stop.load(Ordering::SeqCst) {
                        i += 1;
                        writes(&live, "s1", &d, &d.join(format!("{n}-{}.txt", i % 900)), now_ms());
                        ran(&live, &d, now_ms());
                    }
                    i
                })
            })
            .collect();
        let (done, over) = std::sync::mpsc::channel();
        let c2 = c.clone();
        std::thread::spawn(move || {
            for i in 0..40 {
                c2.set(serde_json::json!({ "enabled": i % 3 != 1, "ownerName": format!("Lou{}", i / 2) })).unwrap();
                c2.get(i % 2 == 0);
                std::thread::sleep(Duration::from_millis(i % 7));
            }
            done.send(()).unwrap();
        });
        assert!(over.recv_timeout(Duration::from_secs(20)).is_ok(), "nobody waits for ever");
        assert!(c.0.st().running, "the last one asked was on");
        let gen = c.0.gen.load(Ordering::SeqCst);
        assert!(wait_for(|| !e.live.tools.heard(gen, 0).writes.is_empty()), "the journal follows the last thread");
        c.set(serde_json::json!({ "enabled": false })).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        stop.store(true, Ordering::SeqCst);
        assert!(hooks.into_iter().map(|h| h.join().unwrap()).sum::<usize>() > 100, "hooks were never held");
        assert!(kept(&e).is_empty(), "off: nothing is kept although hooks went on");
    }

    // ---- bounded whatever comes in

    #[test]
    fn thousands_of_files_in_a_day_stay_bounded_and_the_reading_goes_on() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let t0 = now_ms() - 600_000;
        for round in 0..20 {
            for i in 0..400 {
                writes(&e.live, "s1", &d, &d.join(format!("gen/{round}-{i}.txt")), t0 + round * 1_000 + i);
            }
            w.step(0, t0 + round * 1_000 + 900);
        }
        assert_eq!(w.engine.announced().len(), 5_000);
        assert_eq!(c.0.st().body.lost, 3_000, "and it is told");
        assert!(w.fed.len() <= 500);
        look(&c, &mut w);
        std::thread::sleep(Duration::from_millis(20));
        writes(&e.live, "s1", &d, &d.join("a.txt"), now_ms());
        fs::write(d.join("a.txt"), "two").unwrap();
        assert_eq!(look(&c, &mut w), is("a.txt", "announced_by_holder", false), "back to normal");
    }

    #[test]
    fn a_path_too_long_is_never_cut_into_another_one() {
        let e = env();
        let t = &e.live.tools;
        t.open_journal(0);
        let long = |n: usize| format!("C:\\p\\{}", "é".repeat(n));
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Write","session_id":"s","cwd":"C:\\p","file":long(500_000)}), 1_000);
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Write","session_id":"s","cwd":long(500_000),"file":"C:\\p\\a.txt"}), 20_000);
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Write","session_id":"s","cwd":long(900),"file":"b.txt"}), 40_000);
        let a = t.heard(0, 0).writes;
        assert_eq!((a[0].path.is_none(), a[0].folder.as_str()), (true, "C:\\p"), "a write whose file is not known");
        assert_eq!((a[1].path.as_deref(), a[1].folder.as_str()), (Some(Path::new("C:\\p\\a.txt")), ""));
        assert_eq!(a[2].folder, long(900), "a long but usable folder is kept whole");
        assert!(a.iter().map(|x| x.folder.len() + x.path.as_ref().map_or(0, |p| p.as_os_str().len())).sum::<usize>() < 10_000);
    }

    #[test]
    fn the_journal_of_commands_keeps_no_text_is_emptied_when_read_and_is_idle_when_off() {
        let e = env();
        let t = &e.live.tools;
        let run = |at: i64| t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Bash","session_id":"codex:z","cwd":"C:\\p","tool_input":{"command":"echo secret"}}), at);
        run(1000);
        assert!(t.heard(0, 0).commands.is_empty(), "off");
        t.open_journal(0);
        run(2000);
        let h = t.heard(0, 0);
        assert!(h.writes.is_empty(), "a command is not an announced write");
        let got = h.commands;
        assert_eq!((got.len(), got[0].at_ms, got[0].agent.as_str(), got[0].folder.as_str()), (1, 2000, "codex", "C:\\p"));
        assert!(!format!("{got:?}").contains("secret"));
        assert!(t.heard(0, 0).commands.is_empty(), "read once");
        (0..700).for_each(|i| run(3000 + i));
        assert_eq!(t.heard(0, 0).commands.len(), 500);
        // Nobody read it for more than a day: what is older says nothing any more, and it is told that it was dropped.
        (0..3).for_each(|i| run(5000 + i));
        run(6000 + 24 * 3_600_000);
        let h = t.heard(0, 0);
        assert_eq!((h.commands.len(), h.lost), (1, 3));
        run(9000);
        t.close_journal(0);
        t.open_journal(1);
        assert!(t.heard(1, 0).commands.is_empty());
    }

    #[test]
    fn the_two_hooks_of_a_write_are_one_announcement_however_long_it_took() {
        let e = env();
        let t = &e.live.tools;
        t.open_journal(0);
        let say = |event: &str, file: &str, at: i64| t.announce(&serde_json::json!({"hook_event_name":event,"tool_name":"Edit","session_id":"s","cwd":"C:\\p","tool_input":{"file_path":file}}), at);
        let got = || t.heard(0, 0).writes.iter().map(|x| (x.at_ms, x.done_ms)).collect::<Vec<_>>();
        say("PreToolUse", "a", 1_000);
        say("PreToolUse", "a", 1_001); // relayed twice
        say("PreToolUse", "b", 1_100);
        say("PostToolUse", "a", 400_000); // the owner answered a question meanwhile
        say("PostToolUse", "a", 400_001);
        assert_eq!(got(), [(1_000, Some(400_000)), (1_100, None)]);
        say("PreToolUse", "a", 400_100); // the next write of the same file, at once
        say("PostToolUse", "a", 400_200);
        say("PostToolUse", "c", 500_000); // only the end was heard
        assert_eq!(got(), [(1_000, Some(400_000)), (1_100, None), (400_100, Some(400_200)), (500_000, Some(500_000))]);
    }

    #[test]
    fn a_full_journal_drops_the_oldest_and_tells_only_what_was_never_read() {
        let e = env();
        let t = &e.live.tools;
        t.open_journal(0);
        let say = |i: i64| t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Edit","session_id":"s","cwd":"C:\\p","tool_input":{"file_path":format!("f{i}")}}), 1_000 + i);
        (0..500).for_each(say);
        assert_eq!(t.heard(0, 0).lost, 0);
        (500..900).for_each(say);
        let h = t.heard(0, 0);
        assert_eq!((h.lost, h.writes.len(), h.writes[0].at_ms), (0, 500, 1_400), "those dropped had been read");
        (900..1_500).for_each(say);
        assert_eq!(t.heard(0, 0).lost, 100);
        assert_eq!(t.heard(0, 0).lost, 0, "told once");
        // A day later the old ones leave by themselves, and were read.
        t.announce(&serde_json::json!({"hook_event_name":"PreToolUse","tool_name":"Edit","session_id":"s","cwd":"C:\\p","tool_input":{"file_path":"z"}}), DAY + 10_000);
        let h = t.heard(0, 0);
        assert_eq!((h.lost, h.writes.len()), (0, 1));
    }
    const DAY: i64 = 24 * 3_600_000;

    #[test]
    fn what_is_more_than_a_day_old_leaves_the_journal_without_waiting_for_the_next_write() {
        let e = env();
        let t = &e.live.tools;
        t.open_journal(0);
        let say = |event: &str, tool: &str, file: &str, at: i64| t.announce(&serde_json::json!({"hook_event_name":event,"tool_name":tool,"session_id":"s","cwd":"C:\\p","tool_input":{"file_path":file}}), at);
        // A day without any other write: read before, then nothing left, and nothing to tell.
        say("PreToolUse", "Edit", "a", 1_000);
        assert_eq!(t.heard(0, 1_000 + DAY).writes.len(), 1, "a day exactly");
        let h = t.heard(0, 1_001 + DAY);
        assert_eq!((h.writes.len(), h.lost), (0, 0), "it had been read");
        // Never read: what left is counted, writes and commands, once.
        say("PreToolUse", "Edit", "a", 2_000);
        say("PreToolUse", "Bash", "", 2_000);
        say("PreToolUse", "Edit", "b", 3_000 + DAY / 2);
        let h = t.heard(0, 3_000 + DAY);
        assert_eq!((h.writes.len(), h.commands.len(), h.lost), (1, 0, 2));
        assert_eq!(t.heard(0, 3_000 + DAY).lost, 0);
        // The end of a write heard 25 hours after the beginning of another one is about itself.
        let t0 = 10 * DAY;
        say("PreToolUse", "Edit", "c", t0);
        say("PostToolUse", "Edit", "c", t0 + DAY + 3_600_000);
        let w = t.heard(0, t0 + DAY + 3_600_000).writes;
        assert_eq!(w.iter().map(|x| (x.at_ms, x.done_ms)).collect::<Vec<_>>(), [(t0 + DAY + 3_600_000, Some(t0 + DAY + 3_600_000))]);
        // A command also makes the old writes leave.
        say("PreToolUse", "Bash", "", t0 + 3 * DAY);
        assert_eq!(t.heard(0, 0).writes.len(), 0);
    }

    #[test]
    fn after_a_quiet_day_the_thread_keeps_no_path() {
        let e = env();
        let (c, mut w, d) = watched(&e, BOTH);
        let t0 = now_ms();
        writes(&e.live, "s1", &d, &d.join("a.txt"), t0);
        w.step(0, t0 + 10);
        assert_eq!((e.live.tools.heard(0, 0).writes.len(), w.fed.len(), w.engine.announced().len()), (1, 1, 1));
        w.step(0, t0 + DAY + 3_600_000);
        assert_eq!((e.live.tools.heard(0, 0).writes.len(), w.fed.len(), w.engine.announced().len()), (0, 0, 0));
        assert_eq!(c.0.st().body.lost, 0);
    }

    #[test]
    fn a_two_level_deploy_folder_gives_backup_names() {
        let e = env();
        let b = e.root.join("deploy").join("ATL-5").join("backup").join("avant-maj-1");
        fs::create_dir_all(&b).unwrap();
        fs::create_dir_all(e.root.join("deploy").join("ATL-6").join("backup")).unwrap();
        assert_eq!(backup_names(&e.root), ["ATL-5"]);
    }

    #[test]
    fn prefixes_and_slugs_are_normalised() {
        assert_eq!(norm_prefix("atl-"), Some("ATL".into()));
        assert_eq!(norm_prefix("ATL"), Some("ATL".into()));
        assert_eq!(norm_prefix("A"), None);
        assert_eq!(norm_prefix("AT1"), None);
        assert_eq!(slug("  Mon Projet!! "), "mon-projet");
        assert_eq!(slug("???"), "project");
    }
}
