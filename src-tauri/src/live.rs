//! Live sources: memory file watcher, hook receiver (which also feeds the brain view),
//! plus the shared state they feed (cache, journal, sessions).
//! Everything here runs without a Tauri runtime: emission goes through `Emit`.

use crate::code::{normalize_roots, CodeSet};
use crate::diag::Diag;
use crate::commands::{graph_dto, health_dto, ClashDto, CodeEventDto, FaceDto, FacesDto, GraphDto, HealthDto, SettingsDto, TreeDiffDto, TreeDto};
use memcore_core::backfill::backfill;
use memcore_core::faces::{project_slug, Faces};
use memcore_core::graph::{build_graph, folder_label};
use memcore_core::health::{health, is_local_disk};
use memcore_core::events::{brain_message_from_hook, classify_brain, classify_hook, is_memory_path, norm_path, MemEvent, MemEventKind};
use memcore_core::memory::{parse_memory, Memory};
use memcore_core::sessions::{is_agent, split_agent, Sessions};
use memcore_core::projtree::ProjectTree;
use memcore_core::stats::Journal;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_RECEIVER_PORT: u16 = 3545;
const DEBOUNCE: Duration = Duration::from_millis(300);
const DEBOUNCE_MAX: Duration = Duration::from_secs(2);
/// A watcher `Write` this close to a brain `Write` on the same file is the same write.
const WRITE_DEDUP_MS: i64 = 5_000;
const MAX_HOOK_BODY: u64 = 1 << 20;
/// At most one live-triggered `mem://graph` per second.
const GRAPH_MIN_INTERVAL: Duration = Duration::from_secs(1);
/// How often the deadlines of the faces and the satellites are judged.
const TICK: Duration = Duration::from_secs(1);

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn log(msg: &str) {
    eprintln!("[ai-interact] {msg}");
}

// ---------------------------------------------------------------- paths

#[derive(Debug, Clone)]
pub struct Paths {
    pub projects: PathBuf,
    pub settings: PathBuf,
    pub data: PathBuf,
    pub hook_exe: PathBuf,
    pub port: u16,
    /// Installed Memory Core data folder, read once on first launch to import settings.
    /// `None` = no import.
    pub import_from: Option<PathBuf>,
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub const HOOK_EXE_NAME: &str = if cfg!(windows) { "ai-interact-hook.exe" } else { "ai-interact-hook" };

/// The relay copy the hooks point at: `<data>/bin/<HOOK_EXE_NAME>`, which survives app updates
/// and moves.
pub fn stable_hook_exe(data: &Path) -> PathBuf {
    data.join("bin").join(HOOK_EXE_NAME)
}

/// Where the relay binary lives: next to the app exe (dev/target layout), else in the Tauri
/// resource directory (installed layout, also under `resources/`). Falls back to the exe-dir
/// path so that error messages name a sensible location when nothing exists.
pub fn resolve_hook_exe(exe_dir: Option<&Path>, resource_dir: Option<&Path>) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(d) = exe_dir {
        candidates.push(d.join(HOOK_EXE_NAME));
    }
    if let Some(d) = resource_dir {
        candidates.push(d.join(HOOK_EXE_NAME));
        candidates.push(d.join("resources").join(HOOK_EXE_NAME));
    }
    candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .or_else(|| candidates.into_iter().next())
        .unwrap_or_else(|| PathBuf::from(HOOK_EXE_NAME))
}

impl Paths {
    /// `AIINTERACT_PROJECTS`, `AIINTERACT_SETTINGS`, `AIINTERACT_DATA`, `AIINTERACT_PORT` override the defaults.
    /// `AIINTERACT_IMPORT_FROM` overrides the Memory Core folder to import from (empty = no import).
    pub fn from_env() -> Paths {
        let home = env_path("USERPROFILE").or_else(|| env_path("HOME")).unwrap_or_default();
        let claude = home.join(".claude");
        let data = env_path("AIINTERACT_DATA").unwrap_or_else(|| {
            env_path("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local")).join("AI-Interact")
        });
        let hook_exe = resolve_hook_exe(
            std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).as_deref(),
            None,
        );
        let port = std::env::var("AIINTERACT_PORT")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_RECEIVER_PORT);
        let import_from = match std::env::var_os("AIINTERACT_IMPORT_FROM") {
            Some(v) if v.is_empty() => None,
            Some(v) => Some(PathBuf::from(v)),
            None => Some(
                env_path("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local")).join("MemoryCore"),
            ),
        };
        Paths {
            projects: env_path("AIINTERACT_PROJECTS").unwrap_or_else(|| claude.join("projects")),
            settings: env_path("AIINTERACT_SETTINGS").unwrap_or_else(|| claude.join("settings.json")),
            data,
            hook_exe,
            port,
            import_from,
        }
    }

    /// Re-resolve `hook_exe` once the Tauri resource directory is known (installed layout).
    pub fn with_resource_dir(mut self, resource_dir: Option<&Path>) -> Paths {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        self.hook_exe = resolve_hook_exe(exe_dir.as_deref(), resource_dir);
        self
    }

    /// `~/.claude/CLAUDE.md`, i.e. next to the projects dir.
    pub fn home_claude_md(&self) -> Option<PathBuf> {
        self.projects.parent().map(|d| d.join("CLAUDE.md"))
    }

    pub fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }
}

// ---------------------------------------------------------------- memory cache

pub struct CachedMemory {
    pub mem: Memory,
    text: String,
    pub mtime_ms: Option<i64>,
    /// Shown as-is (lossy) after its retry failed, with no earlier valid version: its first
    /// valid read is still its creation.
    forced_new: bool,
}

impl CachedMemory {
    /// Size of the file as read.
    pub fn bytes(&self) -> usize {
        self.text.len()
    }
}

/// Outcome of re-reading one memory file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSync {
    /// Not a memory path, or content identical.
    Unchanged,
    Changed(MemEventKind),
    /// Half-written or unreadable: the previous version (if any) is kept. Worth one retry.
    Kept,
}

/// `path -> last valid Memory`. A half-written or unreadable file keeps its previous version.
#[derive(Default)]
pub struct MemCache {
    entries: BTreeMap<String, CachedMemory>,
}

enum FileRead {
    Missing,
    Invalid,
    Valid(String, Option<i64>),
}

/// A file is complete unless it is empty or opens a frontmatter it never closes.
fn is_complete(text: &str) -> bool {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    if t.trim().is_empty() {
        return false;
    }
    match t.strip_prefix("---\n") {
        None => true,
        Some(rest) => rest.starts_with("---") || rest.lines().any(|l| l.trim_end() == "---"),
    }
}

fn read_memory_file(path: &Path) -> FileRead {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return FileRead::Missing,
        Err(_) => return FileRead::Invalid,
    };
    if !meta.is_file() {
        return FileRead::Missing;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64);
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) if is_complete(&text) => FileRead::Valid(text, mtime),
            _ => FileRead::Invalid,
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => FileRead::Missing,
        Err(_) => FileRead::Invalid,
    }
}

fn slug_of(path: &Path) -> String {
    path.parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every `<projects>/<slug>/memory/*.md`.
fn list_memory_files(projects: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(projects) else { return out };
    for dir in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(dir.path().join("memory")) else { continue };
        for f in files.flatten() {
            let p = f.path();
            if p.is_file() && is_memory_path(&p.to_string_lossy(), projects) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

impl MemCache {
    /// At startup there is no retry: a file unreadable now is shown as it is.
    pub fn load(projects: &Path) -> MemCache {
        let mut c = MemCache::default();
        for p in c.sync_all(projects).kept {
            c.force_file(&p, projects);
        }
        c
    }

    /// Re-reads one file.
    pub fn sync_file(&mut self, path: &Path, projects: &Path) -> FileSync {
        if !is_memory_path(&path.to_string_lossy(), projects) {
            return FileSync::Unchanged;
        }
        let key = norm_path(&path.to_string_lossy());
        match read_memory_file(path) {
            FileRead::Missing => match self.entries.remove(&key) {
                Some(_) => FileSync::Changed(MemEventKind::Delete),
                None => FileSync::Unchanged,
            },
            FileRead::Invalid => FileSync::Kept,
            FileRead::Valid(text, mtime_ms) => {
                let kind = match self.entries.get_mut(&key) {
                    Some(e) if e.text == text && !e.forced_new => {
                        e.mtime_ms = mtime_ms;
                        return FileSync::Unchanged;
                    }
                    Some(e) if e.forced_new => MemEventKind::Create,
                    Some(_) => MemEventKind::Write,
                    None => MemEventKind::Create,
                };
                let mem = parse_memory(path, &slug_of(path), &text);
                self.entries.insert(key, CachedMemory { mem, text, mtime_ms, forced_new: false });
                FileSync::Changed(kind)
            }
        }
    }

    /// Last resort for a file still unreadable after its retry (empty, not UTF-8, frontmatter
    /// never closed): shown as it is, lossy, as an untyped node rather than hidden.
    /// Returns true if the cache changed.
    pub fn force_file(&mut self, path: &Path, projects: &Path) -> bool {
        if !is_memory_path(&path.to_string_lossy(), projects) {
            return false;
        }
        let Ok(bytes) = std::fs::read(path) else { return false };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let key = norm_path(&path.to_string_lossy());
        let previous = self.entries.get(&key);
        if previous.is_some_and(|e| e.text == text) {
            return false;
        }
        let forced_new = previous.is_none_or(|e| e.forced_new);
        let mtime_ms = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        let mem = parse_memory(path, &slug_of(path), &text);
        self.entries.insert(key, CachedMemory { mem, text, mtime_ms, forced_new });
        true
    }

    /// Re-reads the given files: (changes, files kept at their previous version).
    pub fn sync_files(&mut self, paths: impl IntoIterator<Item = PathBuf>, projects: &Path) -> SyncOutcome {
        let mut out = SyncOutcome::default();
        for p in paths {
            match self.sync_file(&p, projects) {
                FileSync::Changed(k) => out.changes.push((k, p)),
                FileSync::Kept => out.kept.push(p),
                FileSync::Unchanged => {}
            }
        }
        out
    }

    /// Full resync against the disk (new, changed and vanished files).
    pub fn sync_all(&mut self, projects: &Path) -> SyncOutcome {
        let mut paths = list_memory_files(projects);
        let on_disk: BTreeSet<String> = paths.iter().map(|p| norm_path(&p.to_string_lossy())).collect();
        paths.extend(
            self.entries
                .iter()
                .filter(|(k, _)| !on_disk.contains(*k))
                .map(|(_, e)| e.mem.path.clone()),
        );
        self.sync_files(paths, projects)
    }

    pub fn memories(&self) -> Vec<Memory> {
        self.entries.values().map(|e| e.mem.clone()).collect()
    }

    pub fn get(&self, path: &str) -> Option<&CachedMemory> {
        self.entries.get(&norm_path(path))
    }
}

#[derive(Debug, Default)]
pub struct SyncOutcome {
    pub changes: Vec<(MemEventKind, PathBuf)>,
    pub kept: Vec<PathBuf>,
}

// ---------------------------------------------------------------- core state

pub struct Core {
    pub paths: Paths,
    pub cache: MemCache,
    pub journal: Journal,
    pub sessions: Sessions,
    pub(crate) faces: Faces,
    /// Journal immediately, but hold the start that would create a satellite in the UI.
    deferred_starts: HashMap<String, MemEvent>,
    pub settings: SettingsDto,
    pub brain_online: bool,
    /// Project folder tree: real folders per slug (never change), and the last tree with the memory counts and
    /// time it was built from (`commands::project_tree`).
    pub folders: Mutex<FolderCache>,
    /// Brain `Write` events by normalized path -> local reception time.
    recent_writes: HashMap<String, i64>,
    /// Watcher `Create` events by normalized path -> local reception time.
    recent_creates: HashMap<String, i64>,
    /// Display name per project slug (lowercase), as the last graph gave it (`project_labels`): the faces use
    /// the same names, same-named projects included.
    pub project_labels: Mutex<HashMap<String, String>>,
}

/// See `Core::folders`.
#[derive(Default)]
pub struct FolderCache {
    pub real: HashMap<String, Option<String>>,
    pub tree: Option<(i64, HashMap<String, usize>, ProjectTree)>,
}

const BACKFILL_MARKER: &str = "backfill.done";

impl Core {
    /// Returns the core and whether a backfill has never completed (auto backfill wanted).
    pub fn open(paths: Paths) -> io::Result<(Core, bool)> {
        std::fs::create_dir_all(&paths.data)?;
        let needs_backfill = !paths.data.join(BACKFILL_MARKER).exists();
        let journal = Journal::open(&paths.data)?;
        if let Some(from) = &paths.import_from {
            if !paths.data.join("settings.json").exists() {
                crate::commands::import_memory_core(from, &paths.data);
            }
        }
        let settings = SettingsDto::load(&paths.data);
        let cache = MemCache::load(&paths.projects);
        Ok((
            Core {
                paths,
                cache,
                journal,
                sessions: Sessions::default(),
                faces: Faces::default(),
                deferred_starts: HashMap::new(),
                settings,
                brain_online: false,
                folders: Mutex::default(),
                recent_writes: HashMap::new(),
                recent_creates: HashMap::new(),
                project_labels: Mutex::default(),
            },
            needs_backfill,
        ))
    }

    /// Updates sessions, journals the events and returns those to emit (newly journaled,
    /// plus duplicates of one write kept only for the live flash).
    /// `SessionStart` also yields a `Recall` on the project's `MEMORY.md`.
    pub fn ingest(&mut self, evs: Vec<MemEvent>) -> Vec<MemEvent> {
        let mut out = Vec::new();
        for e in evs {
            let mut batch = vec![e];
            if let Some(r) = self.session_start_recall(&batch[0]) {
                batch.push(r);
            }
            for mut e in batch {
                let mut visible = true;
                let mut unknown = false;
                if let Some(sid) = &e.session {
                    if e.kind == MemEventKind::SessionEnd {
                        self.sessions.end(sid);
                        visible = self.deferred_starts.remove(sid).is_none();
                    } else if self.faces.is_ended(sid) {
                        // Late hook of an ended session: journaled, not shown.
                        visible = false;
                    } else if self.faces.is_pending(sid) {
                        visible = false;
                        if e.kind == MemEventKind::SessionStart {
                            self.deferred_starts.entry(sid.clone()).or_insert_with(|| e.clone());
                        }
                    } else if e.kind == MemEventKind::ClaudeMdLoad && !self.faces.is_visible(sid) {
                        // Provisional id of a resume, or a session that has not started yet.
                        unknown = true;
                    } else {
                        self.sessions.touch(sid, e.ts_ms);
                    }
                }
                if self.should_journal(&e) {
                    match self.journal.append(std::slice::from_ref(&e)) {
                        // Resume/compact replays SessionStart: MEMORY.md still flashes, journaled once.
                        Ok(0) if !is_session_start_recall(&e) => continue,
                        Err(err) => log(&format!("journal indisponible : {err}")),
                        _ => {}
                    }
                }
                if visible {
                    if unknown {
                        e.session = None;
                    }
                    out.push(e);
                }
            }
        }
        out
    }

    /// A new memory is seen twice (brain `Write` + watcher `Create`): journal only the first.
    fn should_journal(&mut self, e: &MemEvent) -> bool {
        let Some(p) = &e.path else { return true };
        let now = now_ms();
        self.recent_writes.retain(|_, t| now - *t <= WRITE_DEDUP_MS);
        self.recent_creates.retain(|_, t| now - *t <= WRITE_DEDUP_MS);
        let key = norm_path(&p.to_string_lossy());
        let from_watcher = e.tool_use_id.is_none() && e.session.is_none();
        match e.kind {
            // A pair (brain Write + watcher Create) is one write: once matched, the Create is
            // consumed, so a later Edit within the window still counts.
            MemEventKind::Write if e.tool_use_id.is_some() => {
                let dup = self.recent_creates.remove(&key).is_some();
                self.recent_writes.insert(key, now);
                !dup
            }
            MemEventKind::Create if from_watcher => {
                let dup = self.recent_writes.contains_key(&key);
                if !dup {
                    self.recent_creates.insert(key, now);
                }
                !dup
            }
            _ => true,
        }
    }

    fn session_start_recall(&self, e: &MemEvent) -> Option<MemEvent> {
        if e.kind != MemEventKind::SessionStart {
            return None;
        }
        let sid = e.session.as_ref()?;
        if split_agent(sid).0.is_some() {
            return None; // only Claude loads this index by itself
        }
        let cwd = e.path.as_ref()?.to_string_lossy().into_owned();
        let slug: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let index = self.paths.projects.join(slug).join("memory").join("MEMORY.md");
        index.is_file().then(|| MemEvent {
            kind: MemEventKind::Recall,
            path: Some(index),
            session: Some(sid.clone()),
            ts_ms: e.ts_ms,
            tool_use_id: Some(format!("{SESSION_START_TUID}{sid}")),
            detail: None,
        })
    }

    /// File changes -> events, minus watcher `Write`s already reported by the brain.
    fn file_events(&mut self, changes: Vec<(MemEventKind, PathBuf)>) -> Vec<MemEvent> {
        let now = now_ms();
        self.recent_writes.retain(|_, t| now - *t <= WRITE_DEDUP_MS);
        changes
            .into_iter()
            .filter(|(k, p)| {
                !(*k == MemEventKind::Write && self.recent_writes.contains_key(&norm_path(&p.to_string_lossy())))
            })
            .map(|(kind, p)| MemEvent { kind, path: Some(p), session: None, ts_ms: now, tool_use_id: None, detail: None })
            .collect()
    }
}

const SESSION_START_TUID: &str = "sessionstart:";

fn is_session_start_recall(e: &MemEvent) -> bool {
    e.kind == MemEventKind::Recall && e.tool_use_id.as_deref().is_some_and(|t| t.starts_with(SESSION_START_TUID))
}

// ---------------------------------------------------------------- emission

pub trait Emit: Send + Sync + 'static {
    fn graph(&self, g: &GraphDto);
    fn event(&self, e: &MemEvent);
    fn brain(&self, online: bool);
    fn health(&self, h: &HealthDto);
    fn tree(&self, t: &TreeDto);
    fn tree_diff(&self, d: &TreeDiffDto);
    fn code(&self, c: &CodeEventDto);
    /// `mem://scan`: the brain's project figures, for the "Code & memory" panel.
    fn scan(&self, _s: &memcore_core::codescan::CodeScan) {}
    /// `mem://settings`: the settings after a change (also when the file was edited by the CLI).
    fn settings(&self, _s: &SettingsDto) {}
    /// `mem://faces`: one face per live session, after a change.
    fn faces(&self, _f: &FacesDto) {}
    /// `mem://context`: an exact context reading or a compaction of one session.
    fn context(&self, _c: &crate::commands::ContextDto) {}
    /// `mem://tools`: tool runs and the issues they found.
    fn tools(&self, _t: &crate::tools::ToolsDto) {}
    /// `mem://tool-progress`: the runs being executed, while they progress.
    fn tool_progress(&self, _p: &crate::tools::ToolProgressDto) {}
    /// `mem://coordination`: the revision of the coordination snapshot (the application only, never browser mode).
    fn coordination(&self, _revision: u64) {}
    /// `mem://coordination-news`: what the user asked to be told of (the application only).
    fn coordination_news(&self, _n: &[crate::coord::News]) {}
    /// `mem://projects`: a project diagnosis started or ended (the application only, never browser mode).
    fn projects(&self) {}
}

/// Forwards every emission to each of its emitters (the app windows, the browser-mode clients).
pub struct MultiEmit(pub Vec<Arc<dyn Emit>>);

impl Emit for MultiEmit {
    fn graph(&self, g: &GraphDto) {
        self.0.iter().for_each(|e| e.graph(g));
    }
    fn event(&self, ev: &MemEvent) {
        self.0.iter().for_each(|e| e.event(ev));
    }
    fn brain(&self, online: bool) {
        self.0.iter().for_each(|e| e.brain(online));
    }
    fn health(&self, h: &HealthDto) {
        self.0.iter().for_each(|e| e.health(h));
    }
    fn tree(&self, t: &TreeDto) {
        self.0.iter().for_each(|e| e.tree(t));
    }
    fn tree_diff(&self, d: &TreeDiffDto) {
        self.0.iter().for_each(|e| e.tree_diff(d));
    }
    fn code(&self, c: &CodeEventDto) {
        self.0.iter().for_each(|e| e.code(c));
    }
    fn scan(&self, s: &memcore_core::codescan::CodeScan) {
        self.0.iter().for_each(|e| e.scan(s));
    }
    fn settings(&self, s: &SettingsDto) {
        self.0.iter().for_each(|e| e.settings(s));
    }
    fn faces(&self, f: &FacesDto) {
        self.0.iter().for_each(|e| e.faces(f));
    }
    fn context(&self, c: &crate::commands::ContextDto) {
        self.0.iter().for_each(|e| e.context(c));
    }
    fn tools(&self, t: &crate::tools::ToolsDto) {
        self.0.iter().for_each(|e| e.tools(t));
    }
    fn tool_progress(&self, p: &crate::tools::ToolProgressDto) {
        self.0.iter().for_each(|e| e.tool_progress(p));
    }
    fn coordination(&self, revision: u64) {
        self.0.iter().for_each(|e| e.coordination(revision));
    }
    fn coordination_news(&self, n: &[crate::coord::News]) {
        self.0.iter().for_each(|e| e.coordination_news(n));
    }
    fn projects(&self) {
        self.0.iter().for_each(|e| e.projects());
    }
}

/// What the `start_graph_emitter` thread still has to send.
#[derive(Default)]
struct Pending {
    graph: bool,
    /// Set by every `mem://graph`: a `mem://health` follows it.
    health: bool,
}

/// Pending `mem://graph` / `mem://health` requests, served by the `start_graph_emitter` thread.
#[derive(Default)]
struct GraphRequest {
    pending: Mutex<Pending>,
    cv: Condvar,
}

impl GraphRequest {
    fn set(&self, f: impl FnOnce(&mut Pending)) {
        f(&mut self.pending.lock().unwrap_or_else(|p| p.into_inner()));
        self.cv.notify_one();
    }
}

// ---------------------------------------------------------------- health

/// `GetDriveTypeW` on `X:\`; 0 (unknown) for anything but a letter. Windows answers without touching the drive.
#[cfg(windows)]
fn drive_type(d: char) -> u32 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    if !d.is_ascii_alphabetic() {
        return 0;
    }
    let root: Vec<u16> = format!("{}:\\", d.to_ascii_uppercase()).encode_utf16().chain([0]).collect();
    // SAFETY: `root` is a valid NUL-terminated UTF-16 string that outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) }
}

/// Fixed or removable only. Mapped network drives (`DRIVE_REMOTE`), CD-ROM, RAM disks and unknown drives are not local.
#[cfg(windows)]
pub fn drive_is_local(d: char) -> bool {
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    matches!(drive_type(d), DRIVE_FIXED | DRIVE_REMOVABLE)
}

/// A letter with nothing behind it now, such as an unplugged disk.
#[cfg(windows)]
pub fn drive_is_absent(d: char) -> bool {
    const DRIVE_NO_ROOT_DIR: u32 = 1;
    drive_type(d) == DRIVE_NO_ROOT_DIR
}

/// A USB stick or card.
#[cfg(windows)]
pub fn drive_is_removable(d: char) -> bool {
    const DRIVE_REMOVABLE: u32 = 2;
    drive_type(d) == DRIVE_REMOVABLE
}

#[cfg(not(windows))]
pub fn drive_is_removable(_d: char) -> bool {
    false
}

#[cfg(not(windows))]
pub fn drive_is_local(_d: char) -> bool {
    false
}

#[cfg(not(windows))]
pub fn drive_is_absent(_d: char) -> bool {
    false
}

/// "Missing paths" check: `None` (not checked) for anything that is not a plain path on a
/// local drive — decided lexically and by drive type before any filesystem call, so a UNC path
/// or a mapped network drive never causes SMB traffic.
pub fn health_path_exists(p: &Path, drive_is_local: impl Fn(char) -> bool) -> Option<bool> {
    if !is_local_disk(p, drive_is_local) {
        return None;
    }
    p.try_exists().ok()
}

/// Shared handle used by the sources and the commands.
#[derive(Clone)]
pub struct Live {
    /// Keep a hook's face, event and code emissions together across receiver threads and ticks.
    dispatch: Arc<Mutex<()>>,
    /// Hooks received and not handled yet.
    queued: Arc<AtomicUsize>,
    /// Held while a hook is dated and queued: the queue is in time order.
    admission: Arc<Mutex<()>>,
    /// Hooks refused (503) since the app started.
    refused: Arc<AtomicU64>,
    /// When the deadlines were last judged.
    judged: Arc<AtomicI64>,
    diag: Arc<Diag>,
    core: Arc<Mutex<Core>>,
    emit: Arc<dyn Emit>,
    request: Arc<GraphRequest>,
    /// Active sessions of the last emitted graph.
    shown_sessions: Arc<Mutex<Vec<String>>>,
    /// Code tree of the overview (own lock: never the core lock during filesystem work).
    pub code: Arc<CodeSet>,
    /// Last complete project scan received from the brain (`pstats`).
    brain_scan: Arc<Mutex<Option<memcore_core::codescan::CodeScan>>>,
    /// Last scan this app made itself (brain offline), with when it finished.
    local_scan: Arc<Mutex<HashMap<String, (Instant, memcore_core::codescan::CodeScan)>>>,
    /// Exact context fill per session, read from the transcripts (`mem://context`).
    pub ctx: Arc<crate::ctxwatch::ContextWatch>,
    /// Browser-mode event clients: every emission also goes to them (nothing to do while empty).
    pub web: Arc<crate::web::SseHub>,
    /// Files touched per session, tool runs and their issues (the Tools page).
    pub tools: Arc<crate::tools::ToolsState>,
    /// "Where was I?": the saved session records (own lock, never held with the core lock).
    pub resume: Arc<crate::resume::ResumeStore>,
}

/// Saves a context limit learned by `ctxwatch` into `settings.json` (`contextLearned`). Not emitted as
/// `mem://settings`: nothing on screen depends on it but the readings, which `ctxwatch` already updated.
fn learned_limit_saver(core: Arc<Mutex<Core>>) -> crate::ctxwatch::OnLearn {
    Box::new(move |model, limit| {
        let mut c = core.lock().unwrap_or_else(|p| p.into_inner());
        let mut next = c.settings.clone();
        next.context_learned.insert(model.to_string(), limit);
        match next.save(&c.paths.data) {
            Ok(()) => c.settings = next,
            Err(e) => log(&format!("context: learned limit not saved: {e}")),
        }
    })
}

impl Live {
    /// `emit` (the app windows) plus the browser-mode clients, through one `MultiEmit`.
    pub fn new(core: Core, emit: Arc<dyn Emit>) -> Live {
        let web = Arc::new(crate::web::SseHub::default());
        let emit: Arc<dyn Emit> = Arc::new(MultiEmit(vec![emit, Arc::new(crate::web::WebEmit(web.clone()))]));
        let (roots, notices) = normalize_roots(&core.settings.code_roots);
        for n in &notices {
            log(n);
        }
        let code = Arc::new(CodeSet::new(emit.clone(), roots, drive_is_local));
        let ctx = Arc::new(crate::ctxwatch::ContextWatch::new(core.paths.projects.clone(), emit.clone()));
        ctx.set_policy(core.settings.limit_policy());
        let diag = Arc::new(Diag::new(&core.paths.data));
        let resume = Arc::new(crate::resume::ResumeStore::open(&core.paths.data, now_ms()));
        let core = Arc::new(Mutex::new(core));
        ctx.set_on_learn(learned_limit_saver(core.clone()));
        Live {
            dispatch: Arc::default(),
            queued: Arc::default(),
            admission: Arc::default(),
            refused: Arc::default(),
            judged: Arc::default(),
            diag,
            ctx,
            code,
            core,
            emit,
            request: Arc::default(),
            shown_sessions: Arc::default(),
            brain_scan: Arc::default(),
            local_scan: Arc::default(),
            web,
            tools: Arc::default(),
            resume,
        }
    }

    /// Figures of the "Code & memory" panel for the code roots: the brain's when exactly one root is
    /// kept and the brain scanned it, otherwise this app's own walk of each root that passes
    /// `check_root` (reused 5 minutes per root), merged. Blocking: call off the main thread.
    pub fn code_scan(&self) -> Option<memcore_core::codescan::CodeScan> {
        use memcore_core::codescan::{merge_scans, scan_root};
        let roots: Vec<String> = self
            .code
            .roots()
            .iter()
            .filter(|r| crate::code::check_root(r, drive_is_local).is_ok())
            .map(|r| r.to_string_lossy().into_owned())
            .collect();
        if roots.is_empty() {
            return None;
        }
        if let [only] = roots.as_slice() {
            let same = |r: &str| norm_root(r) == norm_root(only);
            if let Some(b) = self.brain_scan.lock().unwrap_or_else(|p| p.into_inner()).clone().filter(|b| same(&b.root)) {
                return Some(b);
            }
        }
        let mut scans = Vec::new();
        for root in &roots {
            let key = norm_root(root);
            let cached = self
                .local_scan
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&key)
                .filter(|(at, _)| at.elapsed() < Duration::from_secs(300))
                .map(|(_, s)| s.clone());
            let s = match cached {
                Some(s) => s,
                None => {
                    let Some(s) = scan_root(Path::new(root), &|| false) else { continue };
                    self.local_scan.lock().unwrap_or_else(|p| p.into_inner()).insert(key, (Instant::now(), s.clone()));
                    s
                }
            };
            scans.push(s);
        }
        match scans.len() {
            0 => None,
            1 => Some(scans.remove(0)),
            _ => Some(merge_scans(&scans)),
        }
    }

    /// Re-reads `settings.json`, applies the code roots when they changed (`CodeSet::replace`) and emits
    /// `mem://settings`. Returns the notices of the roots dropped by `normalize_roots`.
    pub fn reload_settings(&self) -> Vec<String> {
        let settings = {
            let mut core = self.lock();
            let s = SettingsDto::load(&core.paths.data);
            core.settings = s.clone();
            s
        };
        let (roots, notices) = normalize_roots(&settings.code_roots);
        for n in &notices {
            log(n);
        }
        if roots != self.code.roots() {
            self.code.replace(roots);
        }
        self.ctx.set_policy(settings.limit_policy());
        self.emit.settings(&settings);
        notices
    }

    pub fn tree(&self) -> TreeDto {
        self.code.dto()
    }

    /// One brain message: memory events exactly as before (`classify_brain`), plus a
    /// `mem://code` for every `event` of phase `pre`.
    pub fn on_brain(&self, v: &Value, projects: &Path) {
        if let Some(e) = classify_brain(v, projects) {
            self.push_events(vec![e]);
        }
        if let Some(mut c) = self.code.code_event(v) {
            if let Some(f) = c.file.clone() {
                c.project = crate::commands::project_of_file(&self.lock(), &f);
            }
            self.emit.code(&c);
        }
        let stats = match v.get("kind").and_then(Value::as_str) {
            Some("pstats") => v.get("stats"),
            Some("hello") => v.get("pstats"),
            _ => None,
        };
        if let Some(s) = stats.and_then(memcore_core::codescan::from_brain) {
            *self.brain_scan.lock().unwrap_or_else(|p| p.into_inner()) = Some(s.clone());
            self.emit.scan(&s);
        }
    }

    /// The faces now, named from the project folder (nickname first).
    pub fn faces(&self) -> FacesDto {
        self.faces_at(now_ms())
    }

    /// The faces again: a setting changed what they show.
    pub fn refresh_faces(&self) {
        self.emit_faces(now_ms());
    }

    /// "Seen" on the alerts of a session.
    pub fn see_danger(&self, id: &str, upto: u64) {
        let news = self.lock().faces.see_danger(id, upto);
        if news {
            self.refresh_faces();
        }
    }

    /// Lends what each session did, in order (`memcore_core::facts`).
    pub fn facts_view<R>(&self, f: impl FnOnce(&memcore_core::facts::Facts) -> R) -> R {
        f(self.lock().faces.facts())
    }

    fn faces_at(&self, now_ms: i64) -> FacesDto {
        let core = self.lock();
        let snap = core.faces.snapshot(now_ms);
        let sessions = snap
            .into_iter()
            .map(|s| {
                let name = if s.folder.is_empty() {
                    let raw = split_agent(&s.id).1;
                    let start = raw.char_indices().rev().nth(7).map_or(0, |(i, _)| i);
                    format!("Session {}", &raw[start..])
                } else {
                    let slug = project_slug(&s.folder);
                    let known = core.project_labels.lock().unwrap_or_else(|p| p.into_inner()).get(&slug.to_lowercase()).cloned();
                    known.unwrap_or_else(|| folder_label(&s.folder, &core.settings.nicknames))
                };
                let state = serde_json::to_value(s.state).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let clashes = s.clashes.into_iter().map(|c| ClashDto { file: c.file, with: c.with }).collect();
                FaceDto { id: s.id, folder: s.folder, name, state, detail: s.detail, subagents: s.subagents, last_ms: s.last_ms, since_ms: s.since_ms, clashes, verdict: s.verdict, looping: s.looping, danger: s.danger.into_iter().filter(|a| core.settings.danger_alerts.allows(a.kind)).collect() }
            })
            .collect();
        FacesDto { sessions }
    }

    fn emit_faces(&self, now_ms: i64) {
        self.emit.faces(&self.faces_at(now_ms));
    }

    /// Feeds one relayed hook payload to the face state machine; emits `mem://faces` on a change.
    /// Returns false for a late hook of an ended session, which nothing else should follow.
    pub fn on_hook_faces(&self, v: &Value, now_ms: i64) -> bool {
        let text = |k: &str| v[k].as_str().unwrap_or("");
        // Before the end is applied: it forgets the facts of the session.
        if text("hook_event_name") == "SessionEnd" {
            crate::resume::note(self, text("session_id"), text("cwd"), now_ms);
        }
        self.update_faces(Some(v), now_ms);
        let ended = v["session_id"].as_str().is_some_and(|id| self.lock().faces.is_ended(id));
        if ended && v["hook_event_name"] != "SessionEnd" {
            return false;
        }
        if text("hook_event_name") == "Stop" {
            crate::resume::note(self, text("session_id"), text("cwd"), now_ms);
        }
        self.tools.announce(v, now_ms);
        if let Some(done) = self.tools.note_hook(v) {
            crate::tools::auto_run(self, done);
        }
        true
    }

    /// `mem://tools` for the app windows and the browser-mode clients.
    pub fn emit_tools(&self, t: &crate::tools::ToolsDto) {
        self.emit.tools(t);
    }

    /// `mem://coordination` for the app windows.
    pub fn emit_coordination(&self, revision: u64) {
        self.emit.coordination(revision);
    }

    /// `mem://coordination-news` for the app windows.
    pub fn emit_coordination_news(&self, n: &[crate::coord::News]) {
        self.emit.coordination_news(n);
    }

    /// `mem://projects` for the app windows.
    pub fn emit_projects(&self) {
        self.emit.projects();
    }

    /// `mem://tool-progress` for the app windows and the browser-mode clients.
    pub fn emit_tool_progress(&self, p: &crate::tools::ToolProgressDto) {
        self.emit.tool_progress(p);
    }

    /// Time-based fallbacks (called every second by the ticker); emits only when something changed.
    pub fn tick_faces(&self, now_ms: i64) -> bool {
        let _dispatch = self.dispatch.lock().unwrap_or_else(|p| p.into_inner());
        // A hook received in time may still wait for the worker: no deadline is judged before it.
        // The worker judges them itself as it goes (`judge_until`), so a busy queue delays none.
        if self.queued.load(Ordering::SeqCst) > 0 {
            return false;
        }
        self.judge(now_ms)
    }

    /// Called by the worker before a hook received at `at`: judges the deadlines passed by then, about once a
    /// second. The queue is in time order, so every earlier hook has been handled.
    fn judge_until(&self, at: i64) {
        let _dispatch = self.dispatch.lock().unwrap_or_else(|p| p.into_inner());
        if (at - self.judged.load(Ordering::SeqCst)).abs() >= TICK.as_millis() as i64 {
            self.judge(at);
        }
    }

    fn judge(&self, now_ms: i64) -> bool {
        self.judged.store(now_ms, Ordering::SeqCst);
        let waiting = if self.diag.on() { self.lock().faces.pending_ids() } else { Vec::new() };
        let changed = self.update_faces(None, now_ms);
        for id in waiting {
            let after = self.visibility(&id);
            if after != "hidden" {
                self.diag.note(&serde_json::json!({"session_id": id, "hook_event_name": "deadline"}), now_ms, 0, "hidden", after, self.refused.load(Ordering::SeqCst));
            }
        }
        changed
    }

    fn visibility(&self, id: &str) -> &'static str {
        let core = self.lock();
        if core.faces.is_visible(id) {
            "visible"
        } else if core.faces.is_pending(id) {
            "hidden"
        } else if core.faces.is_ended(id) {
            "ended"
        } else {
            "unknown"
        }
    }

    fn update_faces(&self, hook: Option<&Value>, now_ms: i64) -> bool {
        let mut core = self.lock();
        let changed = match hook {
            Some(v) => core.faces.on_hook(v, now_ms),
            None => core.faces.tick(now_ms),
        };
        // Every shown face has its satellite, even without a start or memory event.
        let Core { faces, sessions, .. } = &mut *core;
        match hook {
            Some(v) => {
                if let Some(id) = v["session_id"].as_str().filter(|id| faces.is_visible(id)) {
                    sessions.touch(id, now_ms);
                }
            }
            None if changed => {
                // Dated from its last hook, a silent session stays expired.
                for s in faces.snapshot(now_ms) {
                    sessions.touch(&s.id, s.last_ms);
                }
            }
            None => {}
        }
        if !changed {
            drop(core);
            self.follow_sessions(hook);
            return false;
        }
        let Core { faces, deferred_starts, .. } = &mut *core;
        let mut released = Vec::new();
        deferred_starts.retain(|id, start| {
            if faces.is_pending(id) {
                return true;
            }
            // A resume supplies its own start. Expired faces must not be resurrected.
            if !faces.is_visible(id) || hook.is_some_and(|v| {
                v["hook_event_name"] == "SessionStart" && v["session_id"] == id.as_str() && v["source"] != "fork"
            }) {
                return false;
            }
            released.push(start.clone());
            false
        });
        drop(core);
        self.emit_faces(now_ms);
        if !released.is_empty() {
            for start in released {
                self.emit.event(&start);
            }
            self.request_graph();
        }
        self.follow_sessions(hook);
        true
    }

    /// Tells the views when a hook added a satellite or time removed one. An end is told by its own event.
    fn follow_sessions(&self, hook: Option<&Value>) {
        if hook.is_none_or(|v| v["hook_event_name"] != "SessionEnd") && self.sessions_changed(now_ms()) {
            self.request_graph();
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn graph(&self) -> GraphDto {
        graph_dto(&self.lock(), now_ms())
    }

    pub fn emit_graph(&self) {
        let g = self.graph();
        self.emit_graph_dto(&g);
    }

    fn emit_graph_dto(&self, g: &GraphDto) {
        *self.shown_sessions.lock().unwrap_or_else(|p| p.into_inner()) = g.sessions.clone();
        self.emit.graph(g);
        self.request.set(|p| p.health = true);
    }

    /// Asks the emitter thread for a `mem://graph` (coalesced, at most one per second).
    pub fn request_graph(&self) {
        self.request.set(|p| p.graph = true);
    }

    /// Health report. The core lock is only held to copy what is needed: the path checks run
    /// after it is released. Blocking (disk): call off the UI thread.
    pub fn health(&self) -> HealthDto {
        let (graph, stats, start, mtimes) = {
            let core = self.lock();
            let mems = core.cache.memories();
            let mtimes: HashMap<String, i64> = mems
                .iter()
                .filter_map(|m| {
                    let id = m.path.to_string_lossy();
                    core.cache.get(&id).and_then(|c| c.mtime_ms).map(|t| (norm_path(&id), t))
                })
                .collect();
            let start = core.journal.events().iter().map(|e| e.ts_ms).min();
            (build_graph(mems), core.journal.aggregate(), start, mtimes)
        };
        // One `GetDriveTypeW` per drive letter and report.
        let drives = std::cell::RefCell::new(HashMap::<char, bool>::new());
        let local = |d: char| *drives.borrow_mut().entry(d).or_insert_with(|| drive_is_local(d));
        let report = health(
            &graph,
            &stats,
            start,
            now_ms(),
            |p| mtimes.get(&norm_path(&p.to_string_lossy())).copied(),
            |p| health_path_exists(p, local),
        );
        health_dto(&report, &graph.nodes)
    }

    fn emit_health(&self) {
        let h = self.health();
        self.emit.health(&h);
    }

    /// True when the active sessions at `now` differ from those of the last emitted graph.
    pub fn sessions_changed(&self, now: i64) -> bool {
        let active = self.lock().sessions.active(now);
        active != *self.shown_sessions.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Journal then emit live events. A recall, a write or a `CLAUDE.md` load (sizes, glow,
    /// ring) or a change of the active sessions (satellites) also asks for a new graph.
    pub fn push_events(&self, evs: Vec<MemEvent>) {
        let added = self.lock().ingest(evs);
        for e in &added {
            self.emit.event(e);
        }
        let reshapes = added
            .iter()
            .any(|e| matches!(e.kind, MemEventKind::Recall | MemEventKind::Write | MemEventKind::ClaudeMdLoad));
        if reshapes || self.sessions_changed(now_ms()) {
            self.request_graph();
        }
    }

    /// Shows files still unreadable after their retry (see `MemCache::force_file`).
    /// Nothing is journaled; the graph is emitted if the map changed.
    pub fn force_files(&self, paths: &[PathBuf]) {
        let graph = {
            let mut core = self.lock();
            let projects = core.paths.projects.clone();
            let mut changed = false;
            for p in paths {
                changed |= core.cache.force_file(p, &projects);
            }
            if !changed {
                return;
            }
            graph_dto(&core, now_ms())
        };
        self.emit_graph_dto(&graph);
    }

    /// Re-reads the given files (or everything when `full`), journals and emits the changes.
    /// Returns the files kept at their previous version (half-written or locked).
    pub fn files_changed(&self, paths: &BTreeSet<PathBuf>, full: bool) -> Vec<PathBuf> {
        let (added, graph, kept) = {
            let mut core = self.lock();
            let projects = core.paths.projects.clone();
            let outcome = if full {
                core.cache.sync_all(&projects)
            } else {
                core.cache.sync_files(paths.iter().cloned(), &projects)
            };
            if outcome.changes.is_empty() {
                return outcome.kept;
            }
            let evs = core.file_events(outcome.changes);
            let added = core.ingest(evs);
            (added, graph_dto(&core, now_ms()), outcome.kept)
        };
        for e in &added {
            self.emit.event(e);
        }
        self.emit_graph_dto(&graph);
        kept
    }

    pub fn set_brain(&self, online: bool) {
        let changed = {
            let mut core = self.lock();
            std::mem::replace(&mut core.brain_online, online) != online
        };
        if changed {
            log(if online { "live feed on" } else { "live feed off" });
            self.emit.brain(online);
        }
    }

    /// Runs the transcript backfill (blocking: call off the UI thread). Returns events added.
    /// Writes `<data>/backfill.done` once the events are journaled.
    pub fn backfill_now(&self) -> usize {
        let projects = self.lock().paths.projects.clone();
        // Events only: a session shows on the map with its face, from its next hook.
        let (evs, _) = backfill(&projects);
        let added = {
            let mut core = self.lock();
            match core.journal.append(&evs) {
                Ok(n) => {
                    if let Err(e) = std::fs::write(core.paths.data.join(BACKFILL_MARKER), b"") {
                        log(&format!("catch-up marker not written: {e}"));
                    }
                    n
                }
                Err(e) => {
                    log(&format!("catch-up not logged: {e}"));
                    0
                }
            }
        };
        log(&format!("catch-up: {added} event(s) added"));
        self.emit_graph();
        added
    }
}

// ---------------------------------------------------------------- graph emitter

/// One thread: serves `request_graph` (then waits `GRAPH_MIN_INTERVAL`, so requests made
/// meanwhile are coalesced).
/// Every `mem://graph` (sent here or elsewhere) is followed by a `mem://health` computed
/// here, off the UI thread, at the same rate.
pub fn start_graph_emitter(live: Live) {
    let spawned = std::thread::Builder::new().name("memcore-graph".into()).spawn(move || {
        loop {
            let due = {
                let pending = live.request.pending.lock().unwrap_or_else(|p| p.into_inner());
                let mut pending = live
                    .request
                    .cv
                    .wait_while(pending, |p| !p.graph && !p.health)
                    .unwrap_or_else(|p| p.into_inner());
                std::mem::take(&mut pending.graph)
            };
            if due {
                live.emit_graph();
            }
            live.request.set(|p| p.health = false);
            live.emit_health();
            std::thread::sleep(GRAPH_MIN_INTERVAL);
        }
    });
    if let Err(e) = spawned {
        log(&format!("live map update unavailable: {e}"));
    }
}

// ---------------------------------------------------------------- watcher

#[derive(Default)]
struct Batch {
    paths: BTreeSet<PathBuf>,
    full: bool,
}

impl Batch {
    /// Adds a notify event; returns true if it concerns memories (restarts the quiet window).
    fn take(&mut self, r: notify::Result<notify::Event>, projects: &Path) -> bool {
        let ev = match r {
            Ok(ev) => ev,
            Err(_) => {
                self.full = true;
                return true;
            }
        };
        let mut relevant = false;
        if ev.need_rescan() {
            self.full = true;
            relevant = true;
        }
        for p in ev.paths {
            match classify_watch_path(&p, projects) {
                WatchPath::Memory => {
                    self.paths.insert(p);
                    relevant = true;
                }
                WatchPath::Dir => {
                    self.full = true;
                    relevant = true;
                }
                WatchPath::Other => {}
            }
        }
        relevant
    }

    fn is_empty(&self) -> bool {
        !self.full && self.paths.is_empty()
    }
}

/// Waits until 300 ms without memory events (transcript noise does not extend it), at most 2 s.
/// Returns false when the channel is closed.
fn collect_window(rx: &mpsc::Receiver<notify::Result<notify::Event>>, batch: &mut Batch, projects: &Path) -> bool {
    let hard = Instant::now() + DEBOUNCE_MAX;
    let mut quiet_until = Instant::now() + DEBOUNCE;
    loop {
        let deadline = quiet_until.min(hard);
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        match rx.recv_timeout(deadline - now) {
            Ok(r) => {
                if batch.take(r, projects) {
                    quiet_until = Instant::now() + DEBOUNCE;
                }
            }
            Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Starts the recursive watcher with a 300 ms debounce. The watcher lives in its thread.
/// A file kept at its previous version (half-written, locked) is re-read once 300 ms later;
/// still unreadable then, it is shown as it is (`Live::force_files`).
pub fn start_watcher(live: Live) -> notify::Result<()> {
    use notify::{RecursiveMode, Watcher};
    let projects = live.lock().paths.projects.clone();
    let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(tx)?;
    watcher.watch(&projects, RecursiveMode::Recursive)?;
    std::thread::Builder::new().name("memcore-watcher".into()).spawn(move || {
        let _watcher = watcher;
        let mut retry: BTreeSet<PathBuf> = BTreeSet::new();
        let mut retry_at = Instant::now();
        loop {
            let mut batch = Batch::default();
            let got = if retry.is_empty() {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                rx.recv_timeout(retry_at.saturating_duration_since(Instant::now()))
            };
            match got {
                Ok(r) => {
                    if batch.take(r, &projects) && !collect_window(&rx, &mut batch, &projects) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let due = !retry.is_empty() && Instant::now() >= retry_at;
            if batch.is_empty() && !due {
                continue;
            }
            let retried = if due { std::mem::take(&mut retry) } else { BTreeSet::new() };
            batch.paths.extend(retried.iter().cloned());
            let (failed_again, kept): (Vec<PathBuf>, Vec<PathBuf>) =
                live.files_changed(&batch.paths, batch.full).into_iter().partition(|p| retried.contains(p));
            if !failed_again.is_empty() {
                live.force_files(&failed_again);
            }
            if !kept.is_empty() {
                retry.extend(kept);
                retry_at = Instant::now() + DEBOUNCE;
            }
        }
    })?;
    Ok(())
}

enum WatchPath {
    Memory,
    /// A project or `memory` directory itself: resync everything.
    Dir,
    Other,
}

fn classify_watch_path(p: &Path, projects: &Path) -> WatchPath {
    let s = p.to_string_lossy();
    if is_memory_path(&s, projects) {
        return WatchPath::Memory;
    }
    let base = norm_path(&projects.to_string_lossy());
    let n = norm_path(&s);
    let Some(rest) = n.strip_prefix(base.trim_end_matches('/')).and_then(|r| r.strip_prefix('/')) else {
        return WatchPath::Other;
    };
    let parts: Vec<&str> = rest.split('/').filter(|x| !x.is_empty()).collect();
    match parts.as_slice() {
        [_] | [_, "memory"] => WatchPath::Dir,
        _ => WatchPath::Other,
    }
}

// ---------------------------------------------------------------- hook receiver

/// Most requests with a body still to be read, each on its own thread; beyond that the receiver answers 503.
const MAX_IN_FLIGHT: usize = 8;
/// Tool hooks acknowledged and not handled yet, at most; beyond that the receiver answers 503.
const MAX_QUEUED_HOOKS: usize = 256;
/// Places kept for the other hooks. They are few, and losing one would show: a face that never leaves, never
/// rests or never asks.
const KEPT_PLACES: usize = 64;
/// `tiny_http` hands over a request whose body is this small only once the body is read.
const READ_AHEAD: usize = 1024;

/// Listens on `addr` (`127.0.0.1:<port>`; port 0 = ephemeral). Returns the bound port.
/// A hook already read is queued at once, so hooks keep the order in which they were read. Everything that can
/// wait for a client (the rest of a body, any answer) happens on a short-lived thread, never on the receiver's.
/// Two hooks sent at the same time have no order of their own; one sent after the answer to another comes after it.
pub fn start_receiver(addr: SocketAddr, live: Live) -> io::Result<u16> {
    let server = tiny_http::Server::http(addr).map_err(io::Error::other)?;
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(addr.port());
    let in_flight = Arc::new(AtomicUsize::new(0));
    // One worker: a hook acknowledged before the next one is sent is also handled before it.
    let (queue, hooks) = mpsc::sync_channel::<(Value, i64)>(MAX_QUEUED_HOOKS + KEPT_PLACES);
    let worker = live.clone();
    std::thread::Builder::new().name("memcore-hooks".into()).spawn(move || {
        for (v, at) in hooks {
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                worker.judge_until(at);
                dispatch_hook(&worker, v, at);
            }));
            if handled.is_err() {
                log("hook ignored: its handling failed");
            }
            worker.queued.fetch_sub(1, Ordering::SeqCst);
        }
    })?;
    std::thread::Builder::new().name("memcore-receiver".into()).spawn(move || {
        for req in server.incoming_requests() {
            if already_read(&req) {
                let mut req = req;
                let status = hook_status(&mut req, &live, port, &queue);
                let answer = std::thread::Builder::new().name("memcore-hook-ack".into()).spawn(move || {
                    let _ = req.respond(tiny_http::Response::empty(status));
                });
                if answer.is_err() {
                    log("hook not answered: thread unavailable");
                }
                continue;
            }
            // Even a refusal waits for the rest of the body (`tiny_http` reads it before it lets go): not on this thread.
            let (live, slots, queue) = (live.clone(), in_flight.clone(), queue.clone());
            let spawned = std::thread::Builder::new().name("memcore-hook-req".into()).spawn(move || {
                let mut req = req;
                let status = if slots.fetch_add(1, Ordering::SeqCst) < MAX_IN_FLIGHT {
                    hook_status(&mut req, &live, port, &queue)
                } else {
                    count_refusal(&live);
                    503
                };
                slots.fetch_sub(1, Ordering::SeqCst);
                let _ = req.respond(tiny_http::Response::empty(status));
            });
            if spawned.is_err() {
                log("hook request ignored: thread unavailable");
            }
        }
    })?;
    Ok(port)
}

fn header<'a>(req: &'a tiny_http::Request, name: &'static str) -> Option<&'a str> {
    req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str())
}

/// A hook that can be handled without waiting for its client.
fn already_read(req: &tiny_http::Request) -> bool {
    req.url() == "/hook"
        && req.body_length().is_some_and(|n| n <= READ_AHEAD)
        && header(req, "Expect").is_none()
        && header(req, "Connection").is_none_or(|c| !c.to_ascii_lowercase().contains("upgrade"))
}

/// Status for a request before its body is read. Browser pages cannot reach the
/// receiver: they send an `Origin`, a foreign `Host` (DNS rebinding), or a
/// "simple" content type (a JSON one forces a preflight that is never answered).
fn hook_precheck(req: &tiny_http::Request, port: u16) -> Option<u16> {
    if !matches!(req.url(), "/hook" | "/reload-settings") {
        return Some(404);
    }
    if *req.method() != tiny_http::Method::Post {
        return Some(405);
    }
    if header(req, "Origin").is_some() {
        return Some(403);
    }
    let host_ok = header(req, "Host").is_some_and(|h| {
        let h = h.trim().to_ascii_lowercase();
        h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")
    });
    if !host_ok {
        return Some(403);
    }
    let json = header(req, "Content-Type").is_some_and(|c| c.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return Some(415);
    }
    None
}

// Keep legacy Claude IDs intact for transcript lookup and backfill.
fn scope_session(v: &mut Value) {
    let Some(agent) = v["agent"].as_str().filter(|a| is_agent(a)) else { return };
    if let Some(id) = v["session_id"].as_str().filter(|s| !s.is_empty()) {
        v["session_id"] = Value::String(format!("{agent}:{id}"));
    }
}

/// Relays from before the notification categories still send the text: it is read here, then dropped.
fn drop_message(v: &mut Value) {
    let Some(text) = v.as_object_mut().and_then(|o| o.remove("message")) else { return };
    if v["hook_event_name"] == "Notification" && text.as_str().is_some_and(|t| t.to_lowercase().contains("waiting for your input")) {
        v["notification_type"] = "idle_prompt".into();
    }
}

/// Queues a hook; false when there is no place left for it. The answer is sent after this, and the worker does
/// the rest: Claude Code's latency does not depend on the core lock.
fn admit(live: &Live, mut v: Value, queue: &mpsc::SyncSender<(Value, i64)>) -> bool {
    drop_message(&mut v);
    let tool = matches!(v["hook_event_name"].as_str(), Some("PreToolUse" | "PostToolUse" | "PostToolUseFailure"));
    let _order = live.admission.lock().unwrap_or_else(|p| p.into_inner());
    // Counted before it is dated: the ticker sees it, or judges an earlier time.
    let waiting = live.queued.fetch_add(1, Ordering::SeqCst);
    if !(tool && waiting >= MAX_QUEUED_HOOKS) && queue.try_send((v, now_ms())).is_ok() {
        return true;
    }
    live.queued.fetch_sub(1, Ordering::SeqCst);
    count_refusal(live);
    false
}

fn count_refusal(live: &Live) {
    let n = live.refused.fetch_add(1, Ordering::SeqCst) + 1;
    if n.is_power_of_two() {
        log(&format!("hook refused, too many at once ({n} since the start)"));
    }
}

/// Reads the request, queues its hook and returns the status to answer.
fn hook_status(req: &mut tiny_http::Request, live: &Live, port: u16, queue: &mpsc::SyncSender<(Value, i64)>) -> u16 {
    match hook_precheck(req, port) {
        Some(s) => s,
        None if req.url() == "/reload-settings" => {
            live.reload_settings();
            204
        }
        None => {
            let mut body = Vec::new();
            match req.as_reader().take(MAX_HOOK_BODY + 1).read_to_end(&mut body) {
                Err(_) => 400,
                Ok(n) if n as u64 > MAX_HOOK_BODY => 413,
                Ok(_) => match serde_json::from_slice::<Value>(&body) {
                    Err(_) => 400,
                    Ok(v) => if admit(live, v, queue) { 204 } else { 503 },
                },
            }
        }
    }
}

fn dispatch_hook(live: &Live, mut v: Value, now: i64) {
    let _dispatch = live.dispatch.lock().unwrap_or_else(|p| p.into_inner());
    scope_session(&mut v);
    let traced = v["session_id"].as_str().filter(|_| live.diag.on()).map(|id| (id, live.visibility(id), now_ms() - now));
    // Ends before it was ever shown, with or without a start: journaled, and nothing for the views.
    let unseen = v["hook_event_name"] == "SessionEnd" && v["session_id"].as_str().is_some_and(|id| live.lock().faces.is_pending(id));
    let current = live.on_hook_faces(&v, now);
    if let Some((id, before, late)) = traced {
        live.diag.note(&v, now, late, before, live.visibility(id), live.refused.load(Ordering::SeqCst));
    }
    if current {
        live.ctx.on_hook(&v);
    }
    if let Some(mut e) = classify_hook(&v) {
        e.ts_ms = now;
        if unseen {
            live.lock().ingest(vec![e]);
        } else {
            live.push_events(vec![e]);
        }
    }
    if !current {
        return;
    }
    if let Some(msg) = brain_message_from_hook(&v, now) {
        let projects = live.lock().paths.projects.clone();
        live.on_brain(&msg, &projects);
    }
}

/// Starts every live source; failures are logged, the app keeps running.
pub fn start_all(live: &Live, needs_backfill: bool) {
    start_graph_emitter(live.clone());
    if let Err(e) = start_watcher(live.clone()) {
        log(&format!("memory watcher unavailable: {e}"));
    }
    live.code.start();
    live.ctx.start();
    let l = live.clone();
    let _ = std::thread::Builder::new().name("memcore-faces".into()).spawn(move || loop {
        std::thread::sleep(TICK);
        // Every deadline and every expiry rests on this thread.
        let judged = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.tick_faces(now_ms())));
        if judged.is_err() {
            log("deadlines not judged this time");
        }
    });
    let port = live.lock().paths.port;
    match start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), live.clone()) {
        Ok(p) => {
            log(&format!("hook receiver on 127.0.0.1:{p}"));
            live.set_brain(true);
        }
        Err(e) => log(&format!("hook receiver unavailable (port {port}): {e}")),
    }
    if needs_backfill {
        let l = live.clone();
        let _ = std::thread::Builder::new().name("memcore-backfill".into()).spawn(move || {
            l.backfill_now();
        });
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;

    #[derive(Default)]
    struct Rec {
        graphs: Mutex<Vec<GraphDto>>,
        events: Mutex<Vec<MemEvent>>,
        brain: Mutex<Vec<bool>>,
        healths: Mutex<Vec<HealthDto>>,
        codes: Mutex<Vec<CodeEventDto>>,
        settings: Mutex<Vec<SettingsDto>>,
        faces: Mutex<Vec<FacesDto>>,
    }
    impl Emit for Rec {
        fn faces(&self, f: &FacesDto) {
            self.faces.lock().unwrap().push(f.clone());
        }
        fn tree(&self, _: &TreeDto) {}
        fn tree_diff(&self, _: &TreeDiffDto) {}
        fn code(&self, c: &CodeEventDto) {
            self.codes.lock().unwrap().push(c.clone());
        }
        fn settings(&self, s: &SettingsDto) {
            self.settings.lock().unwrap().push(s.clone());
        }
        fn graph(&self, g: &GraphDto) {
            self.graphs.lock().unwrap().push(g.clone());
        }
        fn health(&self, h: &HealthDto) {
            self.healths.lock().unwrap().push(h.clone());
        }
        fn event(&self, e: &MemEvent) {
            self.events.lock().unwrap().push(e.clone());
        }
        fn brain(&self, online: bool) {
            self.brain.lock().unwrap().push(online);
        }
    }

    const MEM: &str = "---\nname: alpha\ndescription: d\nmetadata:\n  type: project\n---\nbody\n";
    const MEM2: &str = "---\nname: alpha\ndescription: d2\nmetadata:\n  type: feedback\n---\nbody 2\n";

    #[test]
    fn hook_exe_resolution_order() {
        let tmp = tempfile::tempdir().unwrap();
        let exe_dir = tmp.path().join("bin");
        let res = tmp.path().join("res");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(res.join("resources")).unwrap();
        // nothing exists: falls back to the exe-dir path
        assert_eq!(resolve_hook_exe(Some(&exe_dir), Some(&res)), exe_dir.join(HOOK_EXE_NAME));
        // only under resources/
        std::fs::write(res.join("resources").join(HOOK_EXE_NAME), b"x").unwrap();
        assert_eq!(resolve_hook_exe(Some(&exe_dir), Some(&res)), res.join("resources").join(HOOK_EXE_NAME));
        // resource dir root beats resources/
        std::fs::write(res.join(HOOK_EXE_NAME), b"x").unwrap();
        assert_eq!(resolve_hook_exe(Some(&exe_dir), Some(&res)), res.join(HOOK_EXE_NAME));
        // next to the exe beats everything
        std::fs::write(exe_dir.join(HOOK_EXE_NAME), b"x").unwrap();
        assert_eq!(resolve_hook_exe(Some(&exe_dir), Some(&res)), exe_dir.join(HOOK_EXE_NAME));
        assert_eq!(resolve_hook_exe(None, None), PathBuf::from(HOOK_EXE_NAME));
    }

    fn setup() -> (tempfile::TempDir, Paths) {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("projects");
        std::fs::create_dir_all(projects.join("C--Projects").join("memory")).unwrap();
        let paths = Paths {
            projects,
            settings: tmp.path().join("settings.json"),
            data: tmp.path().join("data"),
            hook_exe: tmp.path().join("ai-interact-hook.exe"),
            port: 0,
            import_from: None,
        };
        (tmp, paths)
    }

    fn new_live(paths: Paths) -> (Live, Arc<Rec>) {
        let rec = Arc::new(Rec::default());
        let (core, _) = Core::open(paths).unwrap();
        (Live::new(core, rec.clone()), rec)
    }

    fn wait_until(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        f()
    }

    // ---- watcher / cache

    #[test]
    fn half_written_memory_keeps_previous_version() {
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("alpha.md");
        std::fs::write(&file, MEM).unwrap();
        let mut cache = MemCache::load(&paths.projects);
        let key = file.to_string_lossy().into_owned();
        assert_eq!(cache.get(&key).unwrap().mem.description, "d");

        // Frontmatter opened, never closed.
        std::fs::write(&file, "---\nname: alpha\ndescr").unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Kept);
        assert_eq!(cache.get(&key).unwrap().mem.description, "d");
        // Invalid UTF-8.
        std::fs::write(&file, b"---\nname: \xff\xfe\n---\n").unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Kept);
        // Empty (truncated before rewrite).
        std::fs::write(&file, "").unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Kept);
        assert_eq!(cache.get(&key).unwrap().mem.description, "d");

        std::fs::write(&file, MEM2).unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Changed(MemEventKind::Write));
        assert_eq!(cache.get(&key).unwrap().mem.description, "d2");
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Unchanged, "unchanged content is not a write");

        std::fs::remove_file(&file).unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Changed(MemEventKind::Delete));
        assert!(cache.get(&key).is_none());
    }

    #[test]
    fn half_written_new_file_does_not_appear_until_complete() {
        let (_tmp, paths) = setup();
        let mut cache = MemCache::load(&paths.projects);
        let file = paths.projects.join("C--Projects").join("memory").join("test-memcore.md");
        std::fs::write(&file, "---\nname: test").unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Kept);
        assert!(cache.memories().is_empty());
        std::fs::write(&file, MEM).unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Changed(MemEventKind::Create));
        assert_eq!(cache.memories().len(), 1);
        // Non-memory paths are ignored.
        assert_eq!(cache.sync_file(&paths.projects.join("C--Projects").join("x.jsonl"), &paths.projects), FileSync::Unchanged);
    }

    #[test]
    fn watcher_debounces_and_updates_graph() {
        let (_tmp, paths) = setup();
        let dir = paths.projects.join("C--Projects").join("memory");
        std::fs::write(dir.join("MEMORY.md"), "- [[alpha]]\n").unwrap();
        let (live, rec) = new_live(paths);
        start_watcher(live.clone()).unwrap();
        let file = dir.join("test-memcore.md");
        let has_node = |live: &Live| live.graph().nodes.iter().any(|n| n.id.ends_with("test-memcore.md"));

        // Half-written then completed: no error. Still unreadable after its retry, it shows as
        // an untyped node (no lying map); once complete it takes its real type.
        std::fs::write(&file, "---\nname: test-memcore\ndesc").unwrap();
        let mtype = |live: &Live| {
            live.graph().nodes.iter().find(|n| n.id.ends_with("test-memcore.md")).map(|n| n.mtype.clone())
        };
        assert!(wait_until(Duration::from_secs(5), || mtype(&live).as_deref() == Some("unknown")), "shown after retry");
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(b"ription: x\nmetadata:\n  type: user\n---\nbody\n").unwrap();
        drop(f);
        assert!(wait_until(Duration::from_secs(5), || mtype(&live).as_deref() == Some("user")), "real type once complete");
        assert!(wait_until(Duration::from_secs(2), || rec
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.kind == MemEventKind::Create)));
        assert!(!rec.graphs.lock().unwrap().is_empty(), "mem://graph emitted");

        std::fs::remove_file(&file).unwrap();
        assert!(wait_until(Duration::from_secs(5), || !has_node(&live)), "node disappears");
        assert!(wait_until(Duration::from_secs(2), || rec
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.kind == MemEventKind::Delete)));
    }

    #[test]
    fn watcher_write_after_brain_write_is_not_counted_twice() {
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("alpha.md");
        std::fs::write(&file, MEM).unwrap();
        let projects = paths.projects.clone();
        let (live, _rec) = new_live(paths);
        let hook = serde_json::json!({"hook_event_name": "PostToolUse", "session_id": "s1", "tool_name": "Write",
            "tool_use_id": "toolu_1", "file": file.to_string_lossy()});
        live.on_brain(&brain_message_from_hook(&hook, now_ms()).unwrap(), &projects);
        std::fs::write(&file, MEM2).unwrap();
        live.files_changed(&BTreeSet::from([file.clone()]), false);
        let stats = live.lock().journal.aggregate();
        assert_eq!(stats[&norm_path(&file.to_string_lossy())].writes, 1);
    }

    // ---- receiver

    /// Same bytes as memcore-hook, with `headers` replacing Host/Content-Type when given.
    fn raw_request(port: u16, path_method: &str, headers: Option<&str>, body: &[u8]) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let std_headers = format!("Host: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n");
        let head = format!(
            "{path_method} HTTP/1.1\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
            headers.map(str::to_string).unwrap_or(std_headers),
            body.len()
        );
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(body).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    fn raw_post(port: u16, path_method: &str, body: &[u8]) -> String {
        raw_request(port, path_method, None, body)
    }

    const LOAD: &[u8] = br#"{"hook_event_name":"InstructionsLoaded","session_id":"s9","file_path":"C:\\x\\CLAUDE.md","load_reason":"session_start"}"#;

    fn receiver() -> (tempfile::TempDir, Live, u16) {
        let (tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        (tmp, live, port)
    }

    #[test]
    fn receiver_reload_settings_route() {
        let (_tmp, live, port) = receiver();
        let data = live.lock().paths.data.clone();
        let mut edited = SettingsDto::default();
        edited.shortcut = "Ctrl+Alt+R".into();
        edited.save(&data).unwrap();
        let h = format!("Host: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n");
        let r = raw_request(port, "POST /reload-settings", Some(&h), b"{}");
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
        assert_eq!(live.lock().settings.shortcut, "Ctrl+Alt+R");
        // Same guards as /hook.
        let bad = format!("{h}Origin: https://evil.example\r\n");
        assert!(raw_request(port, "POST /reload-settings", Some(&bad), b"{}").starts_with("HTTP/1.1 403"));
        assert!(raw_post(port, "GET /reload-settings", b"").starts_with("HTTP/1.1 405"));
        let foreign = "Host: evil.example:1\r\nContent-Type: application/json\r\n";
        assert!(raw_request(port, "POST /reload-settings", Some(foreign), b"{}").starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn reload_settings_emits_mem_settings() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let data = live.lock().paths.data.clone();
        let mut edited = SettingsDto::default();
        edited.shortcut = "Ctrl+Alt+E".into();
        edited.save(&data).unwrap();
        assert!(live.reload_settings().is_empty());
        let got = rec.settings.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].shortcut, "Ctrl+Alt+E");
    }

    #[test]
    fn receiver_rejects_browser_origin() {
        let (_tmp, live, port) = receiver();
        let h = format!("Host: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nOrigin: https://evil.example\r\n");
        let r = raw_request(port, "POST /hook", Some(&h), LOAD);
        assert!(r.starts_with("HTTP/1.1 403"), "{r}");
        assert!(live.lock().journal.events().is_empty());
    }

    #[test]
    fn receiver_rejects_foreign_host() {
        let (_tmp, live, port) = receiver();
        let h = format!("Host: evil.example:{port}\r\nContent-Type: application/json\r\n");
        let r = raw_request(port, "POST /hook", Some(&h), LOAD);
        assert!(r.starts_with("HTTP/1.1 403"), "{r}");
        let r = raw_request(port, "POST /hook", Some("Content-Type: application/json\r\n"), LOAD);
        assert!(r.starts_with("HTTP/1.1 403"), "missing Host: {r}");
        assert!(live.lock().journal.events().is_empty());
    }

    #[test]
    fn receiver_rejects_simple_content_types() {
        let (_tmp, live, port) = receiver();
        for ct in ["text/plain", "application/x-www-form-urlencoded", "multipart/form-data; boundary=x"] {
            let h = format!("Host: 127.0.0.1:{port}\r\nContent-Type: {ct}\r\n");
            let r = raw_request(port, "POST /hook", Some(&h), LOAD);
            assert!(r.starts_with("HTTP/1.1 415"), "{ct}: {r}");
        }
        let r = raw_request(port, "POST /hook", Some(&format!("Host: 127.0.0.1:{port}\r\n")), LOAD);
        assert!(r.starts_with("HTTP/1.1 415"), "no content type: {r}");
        assert!(live.lock().journal.events().is_empty());
    }

    #[test]
    fn receiver_is_not_blocked_by_a_stalled_client() {
        let (_tmp, live, port) = receiver();
        // Announces 100 bytes, sends 10, then stalls with the socket open.
        let mut stalled = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let head = format!(
            "POST /hook HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{{\"hook_ev"
        );
        stalled.write_all(head.as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        let r = raw_post(port, "POST /hook", LOAD);
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
        assert!(start.elapsed() < Duration::from_secs(2));
        eventually("journal", || live.lock().journal.events().len() == 1);
        drop(stalled);
    }

    // ---- faces

    /// The hook is processed after its 204 is sent: wait (up to 3 s) for the effect.
    fn eventually(what: &str, mut cond: impl FnMut() -> bool) {
        let t = Instant::now();
        while !cond() {
            assert!(t.elapsed() < Duration::from_secs(3), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn post_hook(port: u16, v: &Value) {
        let r = raw_post(port, "POST /hook", v.to_string().as_bytes());
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
    }

    #[test]
    fn receiver_feeds_faces_and_emits() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        post_hook(port, &serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": "abcd1234efgh", "cwd": "C:\\Projects"}));
        eventually("faces", || !rec.faces.lock().unwrap().is_empty());
        let got = rec.faces.lock().unwrap();
        let last = got.last().expect("mem://faces emitted");
        assert_eq!(last.sessions.len(), 1);
        assert_eq!(last.sessions[0].state, "think");
        assert_eq!(last.sessions[0].id, "abcd1234efgh");
        drop(got);
        assert_eq!(live.faces().sessions.len(), 1);
    }

    #[test]
    fn receiver_reports_a_file_edited_by_two_sessions() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        for id in ["one", "two"] {
            post_hook(port, &serde_json::json!({"hook_event_name": "PostToolUse", "session_id": id, "cwd": "C:\\p", "tool_name": "Edit", "file": "C:\\p\\a.rs"}));
        }
        eventually("shared file", || rec.faces.lock().unwrap().last().is_some_and(|f| f.sessions.iter().filter(|s| !s.clashes.is_empty()).count() == 2));
        let json = serde_json::to_value(live.faces()).unwrap();
        let one = json["sessions"].as_array().unwrap().iter().find(|s| s["id"] == "one").unwrap();
        assert_eq!(one["clashes"], serde_json::json!([{"file": "a.rs", "with": ["two"]}]));
    }

    #[test]
    fn receiver_gives_a_verdict_once_the_turn_has_ended() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        for (name, extra) in [
            ("SessionStart", serde_json::json!({"source": "startup"})),
            ("UserPromptSubmit", serde_json::json!({})),
            ("PostToolUse", serde_json::json!({"tool_name": "Edit", "file": "C:\\p\\a.rs"})),
            ("Stop", serde_json::json!({})),
        ] {
            let mut v = serde_json::json!({"hook_event_name": name, "session_id": "one", "cwd": "C:\\p"});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            post_hook(port, &v);
        }
        eventually("verdict", || live.faces().sessions.first().is_some_and(|s| s.verdict.is_some()));
        let json = serde_json::to_value(live.faces()).unwrap();
        assert_eq!(json["sessions"][0]["verdict"], serde_json::json!({
            "state": "notVerified", "reasons": [{"kind": "testsNotSeen", "count": 0, "files": [], "kinds": []}],
            "files": 1, "docs": 0, "test": null, "build": null, "lint": null, "partial": false}));
    }

    #[test]
    fn face_name_uses_nickname() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        live.lock().settings.nicknames.insert("C--Projects".into(), "Home Base".into());
        let hook = |sid: &str, cwd: &str| serde_json::json!({"hook_event_name": "SessionStart", "session_id": sid, "cwd": cwd});
        live.on_hook_faces(&hook("s-nick-0001", "C:\\Projects"), 1_000);
        live.on_hook_faces(&hook("nofolder-12345", ""), 1_000);
        let f = live.faces();
        let by = |id: &str| f.sessions.iter().find(|s| s.id == id).unwrap().name.clone();
        assert_eq!(by("s-nick-0001"), "Home Base");
        assert_eq!(by("nofolder-12345"), "Session er-12345");
    }

    #[test]
    fn face_name_keeps_the_whole_folder_name() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let folders = [("D:\\Code\\deploy\\RC-11", "RC-11"), ("D:/Work Space/my_app.v2/", "my_app.v2"),
            ("/home/me/caf\u{e9}-bar", "caf\u{e9}-bar"), ("D:\\", "D"), ("/", "-")];
        for (i, (cwd, _)) in folders.iter().enumerate() {
            let start = serde_json::json!({"hook_event_name": "SessionStart", "session_id": format!("s{i}"), "cwd": cwd});
            live.on_hook_faces(&start, 1_000);
        }
        let f = live.faces();
        for (i, (_, name)) in folders.iter().enumerate() {
            assert_eq!(f.sessions.iter().find(|s| s.id == format!("s{i}")).unwrap().name, *name);
        }
    }

    #[test]
    fn rules_of_an_unknown_session_show_no_face_or_satellite() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let send = |sid: &str, event: &str, offset| {
            dispatch_hook(&live, serde_json::json!({"session_id": sid, "hook_event_name": event, "source": "resume",
                "cwd": "C:/Projects", "file_path": "C:\\x\\CLAUDE.md"}), now_ms() + offset);
        };
        send("provisional", "InstructionsLoaded", 0);
        assert!(live.faces().sessions.is_empty());
        assert!(live.graph().sessions.is_empty());
        {
            // The rules still light up, but no view may attach a session to them.
            let shown = rec.events.lock().unwrap();
            assert_eq!(shown.len(), 1);
            assert_eq!((shown[0].kind, shown[0].session.as_deref()), (MemEventKind::ClaudeMdLoad, None));
        }
        assert_eq!(live.lock().journal.events()[0].session.as_deref(), Some("provisional"));
        send("real", "SessionStart", 1);
        send("real", "InstructionsLoaded", 2);
        assert_eq!(live.graph().sessions, vec!["real"]);
        assert_eq!(rec.events.lock().unwrap().last().unwrap().session.as_deref(), Some("real"));
    }

    #[test]
    fn a_session_known_by_its_tools_only_gets_a_satellite() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let t = now_ms();
        let send = |id: &str, agent: &str, event: &str, at: i64| {
            dispatch_hook(&live, serde_json::json!({"agent": agent, "session_id": id, "hook_event_name": event,
                "tool_name": "Bash", "tool_use_id": "c", "cwd": "C:/Projects"}), at);
        };
        send("late", "claude", "PreToolUse", t);
        assert_eq!(live.graph().sessions, vec!["late"]);
        assert!(live.request.pending.lock().unwrap().graph, "the views are told");
        // Reopened by activity after its end.
        send("late", "claude", "SessionEnd", t + 1);
        send("late", "claude", "Stop", t + 2);
        assert!(live.graph().sessions.is_empty());
        send("late", "claude", "PreToolUse", t + 6_000);
        assert_eq!(live.graph().sessions, vec!["late"]);
        // Unknown Codex session: hidden, then revealed by the ticker.
        send("x", "codex", "UserPromptSubmit", t);
        assert_eq!(live.graph().sessions, vec!["late"]);
        live.tick_faces(t + 2_500);
        assert_eq!(live.graph().sessions, vec!["codex:x", "late"]);
    }

    #[test]
    fn any_named_ai_gets_its_own_face_and_no_claude_memory() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        for (agent, id) in [("gemini", "x"), ("claude", "x"), ("Not A Name", "y")] {
            dispatch_hook(&live, serde_json::json!({"agent": agent, "session_id": id, "hook_event_name": "SessionStart",
                "cwd": "E:\\Code", "source": "startup"}), now_ms());
        }
        assert_eq!(live.graph().sessions, vec!["gemini:x", "x", "y"]);
        assert_eq!(live.faces().sessions.len(), 3);
    }

    #[test]
    fn a_codex_session_back_after_its_face_was_forgotten_gets_its_satellite() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let now = now_ms();
        let send = |event: &str, at: i64| {
            dispatch_hook(&live, serde_json::json!({"agent": "codex", "session_id": "x", "hook_event_name": event,
                "tool_name": "Bash", "tool_use_id": "c", "cwd": "C:/Projects"}), at);
        };
        // Codex sends no end: the face is forgotten, the old activity is still recorded.
        send("PreToolUse", now - 13 * 3_600_000);
        live.tick_faces(now - 10_000);
        assert!(live.faces().sessions.is_empty());
        send("UserPromptSubmit", now - 5_000);
        live.tick_faces(now - 2_000);
        assert_eq!(live.faces().sessions.len(), 1);
        assert_eq!(live.graph().sessions, vec!["codex:x"]);
    }

    #[test]
    fn a_fork_revealed_late_is_dated_from_its_last_hook() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let now = now_ms();
        for (id, at) in [("old", now - 40 * 60_000), ("fresh", now - 20_000)] {
            dispatch_hook(&live, serde_json::json!({"agent": "codex", "session_id": id, "hook_event_name": "SessionStart",
                "source": "fork", "cwd": "C:/Projects"}), at);
        }
        // First ticker pass after the PC slept.
        assert!(live.tick_faces(now));
        assert_eq!(live.faces().sessions.len(), 2);
        assert_eq!(live.graph().sessions, vec!["codex:fresh"]);
        assert_eq!(rec.events.lock().unwrap().len(), 2, "both starts are told");
    }

    #[test]
    fn catch_up_adds_no_satellite_without_a_face() {
        let (_tmp, paths) = setup();
        std::fs::write(paths.projects.join("C--Projects").join("quiet.jsonl"), future_transcript("quiet")).unwrap();
        let (live, _rec) = new_live(paths);
        live.backfill_now();
        assert!(live.faces().sessions.is_empty());
        assert!(live.graph().sessions.is_empty());
        // Its next hook shows both.
        dispatch_hook(&live, serde_json::json!({"session_id": "quiet", "hook_event_name": "PreToolUse", "tool_name": "Bash",
            "cwd": "C:/Projects"}), now_ms());
        assert_eq!(live.faces().sessions.len(), 1);
        assert_eq!(live.graph().sessions, vec!["quiet"]);
    }

    /// The rule behind the map, over a long random life: a satellite for each shown face heard of in the last
    /// 30 minutes, and none besides.
    #[test]
    fn satellites_always_match_the_recent_faces() {
        let (_tmp, paths) = setup();
        std::fs::write(paths.projects.join("C--Projects").join("quiet.jsonl"), future_transcript("quiet")).unwrap();
        let (live, _rec) = new_live(paths);
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut pick = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 33) as usize % n
        };
        const HOOKS: [&str; 12] = ["SessionStart", "SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "PermissionRequest",
            "Notification", "Stop", "SubagentStart", "SubagentStop", "InstructionsLoaded", "SessionEnd"];
        const GAPS: [i64; 9] = [0, 40, 900, 2_500, 6_000, 16_000, 11 * 60_000, 31 * 60_000, 13 * 3_600_000];
        let mut t = now_ms();
        for step in 0..4_000 {
            t += GAPS[pick(GAPS.len())];
            let what = match pick(10) {
                0..=2 => {
                    live.tick_faces(t);
                    "tick".to_string()
                }
                3 if step % 50 == 0 => {
                    live.backfill_now();
                    "catch-up".to_string()
                }
                _ => {
                    // As the worker does, or as if the last judgement was too recent.
                    if pick(2) == 0 {
                        live.judge_until(t);
                    }
                    let (agent, id) = (["claude", "codex"][pick(2)], ["a", "b", "c"][pick(3)]);
                    let (event, source) = (HOOKS[pick(HOOKS.len())], ["startup", "resume", "fork", "compact"][pick(4)]);
                    dispatch_hook(&live, serde_json::json!({"agent": agent, "session_id": id, "hook_event_name": event,
                        "source": source, "tool_name": "Bash", "tool_use_id": step.to_string(), "cwd": "C:/Projects"}), t);
                    format!("{agent}:{id} {event} {source}")
                }
            };
            let core = live.lock();
            let mut recent: Vec<String> = core.faces.snapshot(t).into_iter()
                .filter(|s| t - s.last_ms <= memcore_core::sessions::SESSION_TTL_MS).map(|s| s.id).collect();
            recent.sort();
            assert_eq!(core.sessions.active(t), recent, "step {step}: {what}");
        }
    }

    #[test]
    fn a_ticker_change_never_renews_a_silent_session() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let now = now_ms();
        for (id, event, at) in [("silent", "Stop", now - 40 * 60_000), ("recent", "Stop", now - 60_000)] {
            dispatch_hook(&live, serde_json::json!({"session_id": id, "hook_event_name": "SessionStart", "source": "startup",
                "cwd": "C:/Projects"}), at - 1);
            dispatch_hook(&live, serde_json::json!({"session_id": id, "hook_event_name": event, "cwd": "C:/Projects"}), at);
        }
        assert!(live.tick_faces(now), "done turns idle");
        assert_eq!(live.faces().sessions.len(), 2);
        assert_eq!(live.graph().sessions, vec!["recent"]);
    }

    #[test]
    fn tool_activity_keeps_the_satellite_but_an_idle_face_does_not() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let old = now_ms() - 40 * 60_000;
        for id in ["busy", "idle"] {
            dispatch_hook(&live, serde_json::json!({"session_id": id, "hook_event_name": "SessionStart", "source": "startup",
                "cwd": "C:/Projects"}), old);
        }
        dispatch_hook(&live, serde_json::json!({"session_id": "busy", "hook_event_name": "PostToolUse", "tool_name": "Bash",
            "cwd": "C:/Projects"}), now_ms());
        live.tick_faces(now_ms());
        assert_eq!(live.graph().sessions, vec!["busy"]);
        assert_eq!(live.faces().sessions.len(), 2);
    }

    #[test]
    fn faces_ticker_emits_done_to_idle() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let t0 = 1_000_000;
        live.on_hook_faces(&serde_json::json!({"hook_event_name": "Stop", "session_id": "s1", "cwd": "C:\\Projects"}), t0);
        assert_eq!(rec.faces.lock().unwrap().last().unwrap().sessions[0].state, "done");
        let n = rec.faces.lock().unwrap().len();
        assert!(!live.tick_faces(t0 + 1_000), "nothing changed yet");
        assert_eq!(rec.faces.lock().unwrap().len(), n, "no emission without a change");
        assert!(live.tick_faces(t0 + memcore_core::faces::DONE_TO_IDLE_MS + 1));
        assert_eq!(rec.faces.lock().unwrap().last().unwrap().sessions[0].state, "idle");
    }

    // ---- busy queue, refusals, late starts

    fn codex(id: &str, event: &str, source: &str) -> Value {
        serde_json::json!({"agent": "codex", "session_id": id, "hook_event_name": event, "source": source,
            "tool_name": "Bash", "cwd": "C:/Projects"})
    }

    fn shown(live: &Live) -> Vec<String> {
        let mut ids: Vec<String> = live.faces().sessions.into_iter().map(|s| s.id).collect();
        ids.sort();
        ids
    }

    #[test]
    fn a_queue_that_is_never_empty_does_not_hold_deadlines_back() {
        let (_tmp, live, port) = receiver();
        let now = now_ms();
        dispatch_hook(&live, codex("quiet", "SessionStart", "fork"), now - 14_000);
        dispatch_hook(&live, codex("ended", "SessionStart", "fork"), now - 14_000);
        dispatch_hook(&live, codex("ended", "SessionEnd", ""), now - 10);
        // Another hook always waits: the ticker never gets its turn.
        live.queued.fetch_add(1, Ordering::SeqCst);
        let mut visible_at = None;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(3_500) {
            post_hook(port, &serde_json::json!({"session_id": "busy", "hook_event_name": "PreToolUse", "tool_name": "Bash",
                "cwd": "C:/Projects"}));
            assert!(!live.tick_faces(now_ms()), "the ticker stays behind the queue");
            if visible_at.is_none() && shown(&live).contains(&"codex:quiet".to_string()) {
                visible_at = Some(now_ms() - (now - 14_000));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let at = visible_at.expect("the silent fork is shown while another agent keeps the queue busy");
        assert!((15_000..17_500).contains(&at), "shown after {at} ms");
        assert_eq!(shown(&live), vec!["busy", "codex:quiet"], "an ended fork never shows");
        assert_eq!(live.graph().sessions, vec!["busy", "codex:quiet"]);
    }

    #[test]
    fn a_deadline_never_passes_before_an_earlier_hook_still_queued() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        dispatch_hook(&live, codex("x", "SessionStart", "fork"), now_ms() - 14_000);
        let other = serde_json::json!({"session_id": "busy", "hook_event_name": "UserPromptSubmit", "cwd": "C:/Projects"});
        let busy = live.dispatch.lock().unwrap();
        // Both in time; the worker, late, takes them after the deadline of the fork.
        post_hook(port, &other);
        post_hook(port, &codex("x", "SessionEnd", ""));
        std::thread::sleep(Duration::from_millis(1_200));
        post_hook(port, &other);
        drop(busy);
        eventually("worker", || live.queued.load(Ordering::SeqCst) == 0);
        live.tick_faces(now_ms());
        assert_eq!(shown(&live), vec!["busy"]);
        assert!(!format!("{:?}", rec.faces.lock().unwrap()).contains("codex:x"), "not even for an instant");
        assert!(rec.events.lock().unwrap().iter().all(|e| e.session.as_deref() != Some("codex:x")));
    }

    /// Fills the queue with tool hooks while the worker is held; returns how many were taken.
    fn fill_queue(port: u16) -> usize {
        let body = serde_json::json!({"session_id": "busy", "hook_event_name": "PreToolUse", "tool_name": "Bash", "cwd": "C:/Projects"});
        let mut taken = 0;
        while raw_post(port, "POST /hook", body.to_string().as_bytes()).starts_with("HTTP/1.1 204") {
            taken += 1;
            assert!(taken < 2_000, "the queue has a limit");
        }
        taken
    }

    #[test]
    fn a_full_queue_still_takes_the_end_of_a_session() {
        let (_tmp, live, port) = receiver();
        for id in ["gone", "stays"] {
            post_hook(port, &codex(id, "SessionStart", "startup"));
        }
        eventually("faces", || shown(&live).len() == 2);
        let busy = live.dispatch.lock().unwrap();
        assert!(fill_queue(port) >= 256);
        post_hook(port, &codex("gone", "SessionEnd", ""));
        drop(busy);
        eventually("worker", || live.queued.load(Ordering::SeqCst) == 0);
        assert_eq!(shown(&live), vec!["busy", "codex:stays"]);
        assert_eq!(live.graph().sessions, vec!["busy", "codex:stays"]);
    }

    #[test]
    fn stalled_clients_never_make_the_receiver_refuse_a_hook() {
        let (_tmp, live, port) = receiver();
        let stalled: Vec<TcpStream> = [100, 5_000].iter().cycle().take(40).map(|len| {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let head = format!("POST /hook HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n\r\n{{\"hook_ev");
            s.write_all(head.as_bytes()).unwrap();
            s
        }).collect();
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        for i in 0..50 {
            post_hook(port, &codex(&format!("s{i}"), "SessionStart", "startup"));
        }
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        eventually("faces", || shown(&live).len() == 50);
        drop(stalled);
    }

    #[test]
    fn hooks_are_queued_in_the_order_of_their_dates() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let (queue, hooks) = mpsc::sync_channel::<(Value, i64)>(MAX_QUEUED_HOOKS + KEPT_PLACES);
        let senders: Vec<_> = (0..32).map(|_| {
            let (live, queue) = (live.clone(), queue.clone());
            std::thread::spawn(move || (0..4_000).filter(|_| admit(&live, serde_json::json!({"hook_event_name": "Stop"}), &queue)).count())
        }).collect();
        drop(queue);
        let (mut taken, mut last) = (0, 0);
        for (_, at) in hooks {
            assert!(at >= last, "a hook dated {at} came after one dated {last}");
            (taken, last) = (taken + 1, at);
            live.queued.fetch_sub(1, Ordering::SeqCst);
        }
        assert_eq!(taken, senders.into_iter().map(|s| s.join().unwrap()).sum::<usize>(), "none lost, none twice");
        assert_eq!(live.queued.load(Ordering::SeqCst), 0);
        assert_eq!(live.refused.load(Ordering::SeqCst) as usize, 32 * 4_000 - taken, "each refusal is counted once");
    }

    /// The answer to a hook may have to wait for an earlier answer on the same connection.
    #[test]
    fn an_answer_that_waits_never_blocks_the_receiver() {
        let (_tmp, live, port) = receiver();
        let core = live.lock();
        let mut slow = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let body = codex("behind", "SessionStart", "startup").to_string();
        let host = format!("Host: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n");
        slow.write_all(format!("POST /reload-settings HTTP/1.1\r\n{host}Content-Length: 2\r\n\r\n{{}}\
            POST /hook HTTP/1.1\r\n{host}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        post_hook(port, &codex("other", "SessionStart", "startup"));
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
        drop(core);
        eventually("faces", || shown(&live).len() == 2);
    }

    #[test]
    fn a_session_that_ends_before_it_is_shown_leaves_in_silence() {
        for source in [None, Some("fork")] {
            let (_tmp, paths) = setup();
            let (live, rec) = new_live(paths);
            let t = now_ms();
            dispatch_hook(&live, codex("brief", "UserPromptSubmit", ""), t);
            if let Some(source) = source {
                dispatch_hook(&live, codex("brief", "SessionStart", source), t + 100);
            }
            dispatch_hook(&live, codex("brief", "SessionEnd", ""), t + 1_000);
            assert!(rec.events.lock().unwrap().is_empty() && rec.faces.lock().unwrap().iter().all(|f| f.sessions.is_empty()), "{source:?}");
            let journaled = live.lock().journal.events().iter().filter(|e| e.kind == MemEventKind::SessionEnd).count();
            assert_eq!(journaled, 1, "{source:?}");
            // One that was shown still says goodbye.
            dispatch_hook(&live, codex("seen", "SessionStart", "startup"), t);
            dispatch_hook(&live, codex("seen", "SessionEnd", ""), t + 1_000);
            assert!(rec.events.lock().unwrap().iter().any(|e| e.kind == MemEventKind::SessionEnd));
        }
    }

    #[test]
    fn hundreds_of_hooks_at_once_leave_the_right_faces() {
        let (_tmp, live, port) = receiver();
        // The ticker runs all along, much faster than the real one.
        let (ticked, stop) = (live.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let stopped = stop.clone();
        let ticker = std::thread::spawn(move || while !stopped.load(Ordering::SeqCst) {
            ticked.tick_faces(now_ms());
            std::thread::sleep(Duration::from_millis(5));
        });
        // 40 agents at the same time, each sending its own hooks one after the other, as Claude and Codex do.
        let agents: Vec<_> = (0..40).map(|n| std::thread::spawn(move || {
            let agent = if n % 2 == 0 { "codex" } else { "claude" };
            let send = |event: &str| {
                let v = serde_json::json!({"agent": agent, "session_id": format!("same-{}", n / 2), "hook_event_name": event,
                    "source": "startup", "tool_name": "Bash", "tool_use_id": "t", "cwd": "C:/Projects",
                    // Too long to be read ahead: these go through a thread of their own.
                    "file": "x".repeat(if n % 5 == 0 { 2 * READ_AHEAD } else { 0 })});
                let mut tries = 0;
                while !raw_post(port, "POST /hook", v.to_string().as_bytes()).starts_with("HTTP/1.1 204") {
                    tries += 1;
                    assert!(tries < 50, "{event} never taken");
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            send("SessionStart");
            for _ in 0..6 {
                send("PreToolUse");
                send("PostToolUse");
            }
            send("Stop");
            if n % 4 < 2 {
                send("SessionEnd");
            }
        })).collect();
        agents.into_iter().for_each(|a| a.join().unwrap());
        let t = Instant::now();
        while live.queued.load(Ordering::SeqCst) > 0 {
            assert!(t.elapsed() < Duration::from_secs(20), "the worker keeps up");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
        ticker.join().unwrap();
        let dates: Vec<i64> = live.lock().journal.events().iter().map(|e| e.ts_ms).collect();
        assert!(!dates.is_empty() && dates.is_sorted(), "hooks are handled in the order of their dates");
        let mut want: Vec<String> = (0..40).filter(|n| n % 4 >= 2)
            .map(|n| format!("{}same-{}", if n % 2 == 0 { "codex:" } else { "" }, n / 2)).collect();
        want.sort();
        assert_eq!(shown(&live), want);
        assert_eq!(live.graph().sessions, want);
        assert!(live.faces().sessions.iter().all(|s| s.state == "done"), "every Stop came last");
    }

    #[test]
    fn starts_that_come_late_or_never() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let t = now_ms();
        let send = |id: &str, event: &str, source: &str, at: i64| dispatch_hook(&live, codex(id, event, source), t + at);
        // The start overtaken by the prompt, in time: the fork is recognised.
        send("late", "UserPromptSubmit", "", 0);
        send("late", "SessionStart", "fork", 1_900);
        // No start at all, or one after the 2 s wait: shown as an ordinary session, and never hidden again.
        send("never", "UserPromptSubmit", "", 0);
        send("too-late", "UserPromptSubmit", "", 0);
        // The end first: nothing shows.
        send("over", "SessionEnd", "", 0);
        send("over", "SessionStart", "fork", 10);
        assert!(shown(&live).is_empty());
        live.tick_faces(t + 2_000);
        assert_eq!(shown(&live), vec!["codex:never", "codex:too-late"]);
        send("too-late", "SessionStart", "fork", 2_500);
        assert_eq!(shown(&live), vec!["codex:never", "codex:too-late"]);
        // Technical hooks that are neither a tool nor a request keep a fork hidden.
        for (i, event) in ["Stop", "Notification", "PreCompact", "SubagentStart", "SubagentStop", "InstructionsLoaded"].iter().enumerate() {
            send("late", event, "", 3_000 + i as i64);
        }
        live.tick_faces(t + 16_899);
        assert_eq!(shown(&live), vec!["codex:never", "codex:too-late"]);
        live.tick_faces(t + 16_900);
        assert_eq!(shown(&live), vec!["codex:late", "codex:never", "codex:too-late"]);
        assert_eq!(live.graph().sessions, shown(&live));
    }

    /// Many random lives of a fork among busy agents: nothing shows it before a real reason, and a reason shows it at once.
    #[test]
    fn a_fork_stays_hidden_until_a_real_reason() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let mut seed = 0xD1B5_4A32_D192_ED03_u64;
        let mut pick = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 33) as usize % n
        };
        let mut t = now_ms();
        for life in 0..400 {
            let id = format!("fork-{life}");
            let key = format!("codex:{id}");
            t += 20_000;
            // The prompt may overtake the start.
            let mut prompts = 0;
            if pick(4) == 0 {
                dispatch_hook(&live, codex(&id, "UserPromptSubmit", ""), t);
                prompts += 1;
                t += pick(1_900) as i64;
            }
            let start = t;
            dispatch_hook(&live, codex(&id, "SessionStart", "fork"), t);
            loop {
                t += pick(1_500) as i64;
                live.judge_until(t);
                // Two other sessions, one with the same raw id, keep working in the same folder.
                for other in ["busy", id.as_str()] {
                    dispatch_hook(&live, serde_json::json!({"session_id": other, "hook_event_name": "PreToolUse", "tool_name": "Bash",
                        "cwd": "C:/Projects"}), t);
                }
                // The deadline is judged about once a second.
                let due = t - start >= 16_000;
                let event = ["Stop", "Notification", "PreCompact", "SubagentStart", "SubagentStop", "SessionStart", "UserPromptSubmit",
                    "PreToolUse", "PostToolUse", "PermissionRequest", "SessionEnd"][pick(11)];
                let told = rec.events.lock().unwrap().len();
                let hidden = !shown(&live).contains(&key);
                if t - start < 15_000 {
                    assert!(hidden, "life {life}: shown {} ms after its start without a reason", t - start);
                } else if due {
                    assert!(!hidden, "life {life}: still hidden after {} ms", t - start);
                }
                dispatch_hook(&live, codex(&id, event, "fork"), t);
                prompts += usize::from(event == "UserPromptSubmit");
                let reason = matches!(event, "PreToolUse" | "PostToolUse" | "PermissionRequest") || prompts == 2 || !hidden;
                if event == "SessionEnd" {
                    assert!(!shown(&live).contains(&key));
                    if hidden {
                        assert_eq!(rec.events.lock().unwrap().len(), told, "life {life}: a hidden fork ends in silence");
                    }
                    break;
                }
                if t - start < 15_000 {
                    assert_eq!(shown(&live).contains(&key), reason, "life {life}: {event} after {} ms", t - start);
                }
                let satellite = live.lock().sessions.active(t).contains(&key);
                assert_eq!(satellite, shown(&live).contains(&key), "life {life}: {event}");
                if shown(&live).contains(&key) {
                    dispatch_hook(&live, codex(&id, "SessionEnd", ""), t + 1);
                    break;
                }
            }
            dispatch_hook(&live, serde_json::json!({"session_id": id, "hook_event_name": "SessionEnd"}), t + 2);
        }
        assert_eq!(shown(&live), vec!["busy"]);
    }

    #[test]
    fn the_trace_tells_what_showed_a_face_and_the_tool_name() {
        let (_tmp, paths) = setup();
        let data = paths.data.clone();
        let (live, _rec) = new_live(paths);
        let t = now_ms() - 30_000;
        dispatch_hook(&live, codex("PRIVATE-0", "SessionStart", "fork"), t);
        assert!(!data.join("diagnostic.jsonl").exists(), "off by default");
        std::fs::write(data.join("diagnostic.on"), b"").unwrap();
        let (live, _rec) = { drop(live); let mut p = setup().1; p.data = data.clone(); new_live(p) };
        for (id, event, source, at) in [("PRIVATE-1", "SessionStart", "fork", 0), ("PRIVATE-1", "UserPromptSubmit", "", 100),
            ("PRIVATE-2", "SessionStart", "fork", 200), ("PRIVATE-1", "PreToolUse", "", 300)] {
            dispatch_hook(&live, codex(id, event, source), t + at);
        }
        live.tick_faces(t + 15_200);
        let text = std::fs::read_to_string(data.join("diagnostic.jsonl")).unwrap();
        assert!(!text.contains("PRIVATE") && !text.contains("Projects"), "{text}");
        let got: Vec<String> = text.lines().map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            let s = |k: &str| v[k].as_str().unwrap_or("-").to_string();
            format!("{} {} {} {} {}>{}", v["at"].as_i64().unwrap() - t, s("session"), s("event"), s("tool"), s("before"), s("after"))
        }).collect();
        assert_eq!(got, vec!["0 codex-1 SessionStart Bash unknown>hidden", "100 codex-1 UserPromptSubmit Bash hidden>hidden",
            "200 codex-2 SessionStart Bash unknown>hidden", "300 codex-1 PreToolUse Bash hidden>visible", "15200 codex-2 deadline - hidden>visible"]);
    }

    // ---- the map follows an expiry

    #[test]
    fn an_expired_satellite_leaves_the_map_within_seconds() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        start_graph_emitter(live.clone());
        let l = live.clone();
        // The ticker of `start_all`.
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            l.tick_faces(now_ms());
        });
        let hook = |id: &str, at: i64| dispatch_hook(&live, serde_json::json!({"session_id": id, "hook_event_name": "SessionStart",
            "source": "startup", "cwd": "C:/Projects"}), at);
        let now = now_ms();
        hook("fresh", now);
        hook("old", now - memcore_core::sessions::SESSION_TTL_MS + 1_500);
        let last = || rec.graphs.lock().unwrap().last().map(|g| g.sessions.clone()).unwrap_or_default();
        assert!(wait_until(Duration::from_secs(1), || last() == ["fresh", "old"]), "both on the map: {:?}", last());
        assert!(wait_until(Duration::from_secs(5), || last() == ["fresh"]), "still on the map: {:?}", last());
        assert_eq!(live.faces().sessions.len(), 2, "the sleeping face stays");
        // Nothing changes any more: the map is not sent again and again.
        std::thread::sleep(Duration::from_millis(1_200));
        let sent = rec.graphs.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(2_500));
        assert_eq!(rec.graphs.lock().unwrap().len(), sent);
    }

    // ---- notification text

    #[test]
    fn the_text_of_a_notification_goes_no_further_than_the_receiver() {
        let (_tmp, paths) = setup();
        let data = paths.data.clone();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        // What a relay from before this version sends.
        for (id, text, state) in [("idle", "Claude is Waiting For Your Input PRIVATE-MARK", "idle"), ("ask", "PRIVATE-MARK needs you", "wait")] {
            post_hook(port, &serde_json::json!({"hook_event_name": "SessionStart", "session_id": id, "source": "startup", "cwd": "C:/Projects"}));
            post_hook(port, &serde_json::json!({"hook_event_name": "Notification", "session_id": id, "message": text, "cwd": "C:/Projects"}));
            eventually("worker", || live.queued.load(Ordering::SeqCst) == 0);
            assert_eq!(live.faces().sessions.iter().find(|s| s.id == id).unwrap().state, state, "{id}");
        }
        let seen = format!("{:?}{:?}{:?}", rec.faces.lock().unwrap(), rec.events.lock().unwrap(), rec.codes.lock().unwrap());
        assert!(!seen.contains("PRIVATE-MARK"), "{seen}");
        for f in std::fs::read_dir(&data).unwrap().flatten().filter(|f| f.path().is_file()) {
            assert!(!String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).contains("PRIVATE-MARK"), "{:?}", f.path());
        }
    }

    // ---- write / create deduplication, backfill marker, debounce

    fn brain_write(file: &Path) -> MemEvent {
        MemEvent {
            kind: MemEventKind::Write,
            path: Some(file.to_path_buf()),
            session: Some("s1".into()),
            ts_ms: now_ms(),
            tool_use_id: Some("toolu_new".into()),
            detail: None,
        }
    }

    #[test]
    fn new_memory_counts_one_write_whatever_the_order() {
        // Brain first, then watcher Create: Create emitted live, not journaled.
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("new.md");
        let (live, rec) = new_live(paths);
        live.push_events(vec![brain_write(&file)]);
        std::fs::write(&file, MEM).unwrap();
        live.files_changed(&BTreeSet::from([file.clone()]), false);
        let key = norm_path(&file.to_string_lossy());
        assert_eq!(live.lock().journal.aggregate()[&key].writes, 1);
        assert!(rec.events.lock().unwrap().iter().any(|e| e.kind == MemEventKind::Create), "flash kept");

        // Watcher Create first, then brain Write: the Write is not journaled.
        let (_tmp2, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("new.md");
        let (live, rec) = new_live(paths);
        std::fs::write(&file, MEM).unwrap();
        live.files_changed(&BTreeSet::from([file.clone()]), false);
        live.push_events(vec![brain_write(&file)]);
        let key = norm_path(&file.to_string_lossy());
        assert_eq!(live.lock().journal.aggregate()[&key].writes, 1);
        assert_eq!(rec.events.lock().unwrap().len(), 2, "both still emitted live");
    }

    #[test]
    fn edit_right_after_creation_still_counts() {
        let second = |file: &Path| MemEvent { tool_use_id: Some("toolu_edit".into()), ..brain_write(file) };

        // Write tool (brain), watcher Create, then an Edit a few seconds later: 2 writes.
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("new.md");
        let (live, _rec) = new_live(paths);
        live.push_events(vec![brain_write(&file)]);
        std::fs::write(&file, MEM).unwrap();
        live.files_changed(&BTreeSet::from([file.clone()]), false);
        live.push_events(vec![second(&file)]);
        let key = norm_path(&file.to_string_lossy());
        assert_eq!(live.lock().journal.aggregate()[&key].writes, 2);

        // Watcher Create first, its brain Write, then the Edit: 2 writes.
        let (_tmp2, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("new.md");
        let (live, _rec) = new_live(paths);
        std::fs::write(&file, MEM).unwrap();
        live.files_changed(&BTreeSet::from([file.clone()]), false);
        live.push_events(vec![brain_write(&file)]);
        live.push_events(vec![second(&file)]);
        let key = norm_path(&file.to_string_lossy());
        assert_eq!(live.lock().journal.aggregate()[&key].writes, 2);
    }

    #[test]
    fn auto_backfill_until_marker_written() {
        let (_tmp, paths) = setup();
        let (core, needs) = Core::open(paths.clone()).unwrap();
        assert!(needs);
        drop(core);
        // Interrupted run: journal exists, marker does not -> still wanted.
        let (core, needs) = Core::open(paths.clone()).unwrap();
        assert!(needs && paths.data.join("events.jsonl").exists());
        let live = Live::new(core, Arc::new(Rec::default()));
        live.backfill_now();
        drop(live);
        let (_core, needs) = Core::open(paths).unwrap();
        assert!(!needs);
    }

    fn ev(p: &Path) -> notify::Result<notify::Event> {
        Ok(notify::Event::new(notify::EventKind::Any).add_path(p.to_path_buf()))
    }

    #[test]
    fn transcript_noise_does_not_extend_the_debounce() {
        let projects = PathBuf::from(r"C:\p");
        let mem = projects.join("C--Projects").join("memory").join("a.md");
        let noise = projects.join("C--Projects").join("s.jsonl");
        let (tx, rx) = mpsc::channel();
        let feeder = std::thread::spawn(move || {
            for _ in 0..30 {
                if tx.send(ev(&noise)).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let mut batch = Batch::default();
        assert!(batch.take(ev(&mem), &projects));
        let start = Instant::now();
        assert!(collect_window(&rx, &mut batch, &projects));
        let took = start.elapsed();
        assert!(took < Duration::from_millis(700), "{took:?}");
        assert_eq!(batch.paths.len(), 1);
        drop(rx);
        feeder.join().unwrap();
    }

    #[test]
    fn continuous_memory_events_are_flushed_within_two_seconds() {
        let projects = PathBuf::from(r"C:\p");
        let mem = projects.join("C--Projects").join("memory").join("a.md");
        let (tx, rx) = mpsc::channel();
        let m2 = mem.clone();
        let feeder = std::thread::spawn(move || {
            for _ in 0..80 {
                if tx.send(ev(&m2)).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let mut batch = Batch::default();
        let start = Instant::now();
        assert!(collect_window(&rx, &mut batch, &projects));
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(1900) && took < Duration::from_millis(2500), "{took:?}");
        drop(rx);
        feeder.join().unwrap();
    }

    #[test]
    fn files_changed_reports_kept_files_for_retry() {
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("half.md");
        std::fs::write(&file, "---\nname: half").unwrap();
        let (live, _rec) = new_live(paths);
        assert_eq!(live.files_changed(&BTreeSet::from([file.clone()]), false), vec![file]);
    }

    #[test]
    fn receiver_journals_hook_and_rejects_bad_requests() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();

        let body = br#"{"hook_event_name":"InstructionsLoaded","session_id":"s9","file_path":"C:\\x\\CLAUDE.md","load_reason":"session_start"}"#;
        let r = raw_post(port, "POST /hook", body);
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
        // Answered first, then journaled, then emitted: wait for the last step.
        eventually("event", || rec.events.lock().unwrap().len() == 1);
        assert_eq!(live.lock().journal.events().len(), 1);
        assert_eq!(live.lock().journal.events()[0].kind, MemEventKind::ClaudeMdLoad);
        assert!(live.graph().claude_md.iter().any(|p| p.ends_with("CLAUDE.md")));

        let r = raw_post(port, "POST /hook", &body[..body.len() / 2]);
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        assert_eq!(live.lock().journal.events().len(), 1, "truncated body journals nothing");

        let r = raw_post(port, "GET /hook", b"");
        assert!(r.starts_with("HTTP/1.1 405"), "{r}");
        let r = raw_post(port, "POST /other", body);
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
        assert_eq!(live.lock().journal.events().len(), 1);
    }

    #[test]
    fn receiver_turns_tool_hooks_into_code_and_memory_events() {
        let (tmp, paths) = setup();
        let mem = paths.projects.join("C--Projects").join("memory").join("alpha.md");
        std::fs::write(&mem, MEM).unwrap();
        let root = tmp.path().join("code");
        std::fs::create_dir_all(&root).unwrap();
        let (mut core, _) = Core::open(paths).unwrap();
        core.settings.code_roots = vec![root.to_string_lossy().into_owned()];
        let rec = Arc::new(Rec::default());
        let live = Live::new(core, rec.clone());
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        let body = serde_json::json!({"hook_event_name": "PreToolUse", "session_id": "abcd1234", "tool_name": "Read",
            "tool_use_id": "toolu_r", "file": mem.to_string_lossy()});
        let r = raw_post(port, "POST /hook", body.to_string().as_bytes());
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
        eventually("events", || !rec.events.lock().unwrap().is_empty() && !rec.codes.lock().unwrap().is_empty());
        let evs = rec.events.lock().unwrap().clone();
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].kind, MemEventKind::Recall);
        let codes = rec.codes.lock().unwrap().clone();
        assert_eq!(codes.len(), 1, "{codes:?}");
        assert_eq!(codes[0].kind, "read");
    }

    #[test]
    fn start_all_marks_the_feed_online() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        start_all(&live, false);
        assert!(live.lock().brain_online);
        assert_eq!(*rec.brain.lock().unwrap(), vec![true]);
    }

    #[test]
    fn pending_fork_is_journaled_without_a_face_or_satellite() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let t = now_ms();
        let send = |id: &str, event: &str, offset| {
            dispatch_hook(&live, serde_json::json!({
                "agent":"codex", "session_id":id, "hook_event_name":event,
                "cwd":"C:/Projects", "source":"fork"
            }), t + offset);
        };
        send("short", "SessionStart", 0);
        send("short", "UserPromptSubmit", 1);
        assert!(live.graph().sessions.is_empty());
        assert!(live.faces().sessions.is_empty());
        send("short", "SessionEnd", 14_999);
        assert!(!live.tick_faces(t + 15_000));
        assert_eq!(live.lock().journal.events().len(), 2);
        assert!(rec.events.lock().unwrap().is_empty());
        assert!(rec.faces.lock().unwrap().is_empty());
        send("long", "SessionStart", 20_000);
        assert!(!live.tick_faces(t + 34_999));
        assert!(live.tick_faces(t + 35_000));
        assert_eq!(live.graph().sessions, vec!["codex:long"]);
        assert_eq!(live.faces().sessions[0].id, "codex:long");
        assert_eq!(rec.events.lock().unwrap().len(), 1);
        assert!(live.lock().deferred_starts.is_empty());
        send("long", "SessionEnd", 36_000);
        assert!(live.graph().sessions.is_empty());
        assert_eq!(rec.events.lock().unwrap().len(), 2);
    }

    #[test]
    fn hooks_are_handled_in_the_order_they_were_acknowledged() {
        let (_tmp, paths) = setup();
        let root = paths.projects.clone();
        let (live, rec) = new_live(paths);
        live.code.replace(vec![root]);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        for round in 0..20 {
            let busy = live.dispatch.lock().unwrap();
            for i in 0..6 {
                post_hook(port, &serde_json::json!({"hook_event_name": "PreToolUse", "session_id": "s",
                    "tool_name": "Bash", "tool_use_id": format!("{round}-{i}"), "cwd": "C:/Projects"}));
            }
            drop(busy);
            eventually("codes", || rec.codes.lock().unwrap().len() == 6);
            let got: Vec<_> = rec.codes.lock().unwrap().drain(..).filter_map(|c| c.tool_use_id).collect();
            assert_eq!(got, (0..6).map(|i| format!("{round}-{i}")).collect::<Vec<_>>());
        }
    }

    #[test]
    fn late_hooks_leave_no_face_satellite_or_recap_but_stay_journaled() {
        let (_tmp, paths) = setup();
        let root = paths.projects.clone();
        let (live, rec) = new_live(paths);
        live.code.replace(vec![root]);
        let t = now_ms();
        let send = |agent: &str, event: &str, source: &str, offset| {
            dispatch_hook(&live, serde_json::json!({"agent":agent, "session_id":"same", "hook_event_name":event,
                "source":source, "cwd":"C:/Projects", "tool_name":"Bash", "tool_use_id":"call"}), t + offset);
        };
        send("claude", "SessionStart", "startup", 0);
        send("codex", "SessionStart", "startup", 1);
        send("codex", "SessionEnd", "", 2);
        let shown = rec.events.lock().unwrap().len();
        for event in ["PreToolUse", "PostToolUse", "Stop", "UserPromptSubmit"] {
            send("codex", event, "", 3);
        }
        // Same raw id: the Claude session is untouched.
        assert_eq!(live.graph().sessions, vec!["same"]);
        assert_eq!(live.faces().sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["same"]);
        assert!(rec.codes.lock().unwrap().is_empty());
        assert_eq!(rec.events.lock().unwrap().len(), shown);
        send("codex", "SessionStart", "resume", 4);
        send("codex", "PreToolUse", "", 5);
        assert_eq!(live.graph().sessions, vec!["codex:same", "same"]);
        assert_eq!(rec.codes.lock().unwrap().len(), 1);
        assert_eq!(rec.events.lock().unwrap().len(), shown + 1);
    }

    #[test]
    fn a_start_overtaken_by_its_end_is_journaled_only() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let t = now_ms();
        for (event, offset) in [("UserPromptSubmit", 0), ("SessionEnd", 10), ("SessionStart", 20)] {
            dispatch_hook(&live, serde_json::json!({"agent":"codex", "session_id":"x", "hook_event_name":event,
                "source":"fork", "cwd":"C:/Projects"}), t + offset);
        }
        live.tick_faces(t + 60_000);
        assert!(live.graph().sessions.is_empty());
        assert!(live.faces().sessions.is_empty());
        assert!(live.lock().deferred_starts.is_empty());
        assert!(rec.events.lock().unwrap().iter().all(|e| e.kind != MemEventKind::SessionStart));
        assert_eq!(live.lock().journal.events().iter().filter(|e| e.kind == MemEventKind::SessionStart).count(), 1);
    }

    #[test]
    fn a_fork_start_waiting_for_the_worker_is_not_revealed_by_the_ticker() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        let hook = |event: &str| serde_json::json!({"agent": "codex", "session_id": "x",
            "hook_event_name": event, "source": "fork", "cwd": "C:/Projects"});
        dispatch_hook(&live, hook("UserPromptSubmit"), now_ms());
        let busy = live.dispatch.lock().unwrap();
        post_hook(port, &hook("SessionStart"));
        let ticker = { let l = live.clone(); std::thread::spawn(move || l.tick_faces(now_ms() + 2_500)) };
        std::thread::sleep(Duration::from_millis(50));
        drop(busy);
        assert!(!ticker.join().unwrap());
        eventually("worker", || live.queued.load(Ordering::SeqCst) == 0);
        assert!(!live.tick_faces(now_ms() + 2_500));
        assert!(live.faces().sessions.is_empty());
        // The ticker works again once nothing waits.
        assert!(live.tick_faces(now_ms() + 16_000));
        assert_eq!(live.faces().sessions.len(), 1);
        // While a hook waits, no deadline is judged.
        live.queued.fetch_add(1, Ordering::SeqCst);
        assert!(!live.tick_faces(now_ms() + 400_000));
        live.queued.fetch_sub(1, Ordering::SeqCst);
        assert!(live.tick_faces(now_ms() + 400_000));
    }

    /// A transcript whose last line never gets old.
    fn future_transcript(id: &str) -> String {
        serde_json::json!({"type": "custom-title", "customTitle": "t", "sessionId": id,
            "timestamp": "2099-01-01T00:00:00.000Z"}).to_string() + "\n"
    }

    #[test]
    fn catch_up_does_not_bring_back_an_ended_session() {
        let (_tmp, paths) = setup();
        let dir = paths.projects.join("C--Projects");
        let ts = now_ms();
        for id in ["gone", "alive"] {
            std::fs::write(dir.join(format!("{id}.jsonl")), future_transcript(id)).unwrap();
        }
        let (live, _rec) = new_live(paths);
        for (id, event) in [("gone", "SessionStart"), ("gone", "SessionEnd"), ("alive", "SessionStart")] {
            dispatch_hook(&live, serde_json::json!({"session_id": id, "hook_event_name": event,
                "source": "startup", "cwd": "C:/Projects"}), ts);
        }
        live.backfill_now();
        assert_eq!(live.graph().sessions, vec!["alive"]);
    }

    #[test]
    fn resuming_a_pending_fork_keeps_other_faces_and_emits_only_the_resume() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        let t = now_ms();
        let start = |agent: &str, id: &str, source: &str, offset| {
            dispatch_hook(&live, serde_json::json!({"agent":agent,"session_id":id,
                "hook_event_name":"SessionStart","source":source,"cwd":"C:/Projects"}), t + offset);
        };
        start("claude", "same", "fork", 0);
        start("codex", "other", "startup", 1);
        start("codex", "same", "fork", 2);
        assert_eq!(live.graph().sessions, vec!["codex:other", "same"]);
        assert_eq!(live.faces().sessions.len(), 2);
        start("codex", "same", "resume", 3);
        assert_eq!(live.graph().sessions, vec!["codex:other", "codex:same", "same"]);
        assert_eq!(live.faces().sessions.len(), 3);
        let events = rec.events.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[2].detail.as_deref(), Some("resume"));
    }

    #[test]
    fn fork_tool_promotes_and_code_dto_keeps_identity_without_command_text() {
        let (_tmp, paths) = setup();
        let root = paths.projects.clone();
        let (live, rec) = new_live(paths);
        live.code.replace(vec![root]);
        let t = now_ms();
        dispatch_hook(&live, serde_json::json!({"agent":"codex","session_id":"x",
            "hook_event_name":"SessionStart","source":"fork"}), t);
        for tool in ["Bash", "PowerShell", "apply_patch", "Read", "NotebookRead", "Grep"] {
            dispatch_hook(&live, serde_json::json!({"agent":"codex","session_id":"x",
                "hook_event_name":"PreToolUse","tool_name":tool,"tool_use_id":"opaque-call",
                "cwd":"C:/Projects","tool_input":{"command":"private-marker"},
                "detail":"private-marker","command":"private-marker"}), t + 1);
        }
        assert_eq!(live.graph().sessions, vec!["codex:x"]);
        assert_eq!(live.faces().sessions.len(), 1);
        assert_eq!(rec.events.lock().unwrap().len(), 1);
        let codes = rec.codes.lock().unwrap();
        assert_eq!(codes.len(), 6);
        for (c, kind) in codes.iter().zip(["bash", "bash", "write", "read", "read", "read"]) {
            let dto = serde_json::to_value(c).unwrap();
            assert_eq!(dto["toolUseId"], "opaque-call");
            assert_eq!(dto["session"], "codex:x");
            assert_eq!(dto["kind"], kind);
            assert!(!dto.to_string().contains("private-marker"));
            assert_eq!(c.file.as_deref(), (c.tool.as_deref() == Some("Grep")).then_some("C:/Projects"));
        }
    }

    #[test]
    fn session_key_survives_fanout_and_folderless_label_uses_tail() {
        let (_tmp, paths) = setup();
        let projects = paths.projects.clone();
        let (live, rec) = new_live(paths);
        live.code.replace(vec![projects.clone()]);
        let id = "01234567-abcd-98765432";
        for agent in ["claude", "codex"] {
            let key = if agent == "codex" { format!("codex:{id}") } else { id.to_owned() };
            let mut start = serde_json::json!({"hook_event_name":"SessionStart","agent":agent,"session_id":id});
            scope_session(&mut start);
            live.on_hook_faces(&start, now_ms());
            live.push_events(vec![classify_hook(&start).unwrap()]);
            let faces = live.faces();
            let face = faces.sessions.iter().find(|f| f.id == key).unwrap();
            assert_eq!(face.name, "Session 98765432");
            assert_eq!(rec.events.lock().unwrap().last().unwrap().session.as_deref(), Some(key.as_str()));
            assert!(live.graph().sessions.contains(&key));

            let mut edit = serde_json::json!({"hook_event_name":"PreToolUse","agent":agent,
                "session_id":id,"tool_name":"Edit","cwd":"C:\\Projects","file":format!("{agent}.rs")});
            scope_session(&mut edit);
            live.on_hook_faces(&edit, now_ms());
            live.on_brain(&brain_message_from_hook(&edit, now_ms()).unwrap(), &projects);
            assert_eq!(rec.codes.lock().unwrap().last().unwrap().session.as_deref(), Some(key.as_str()));
            assert_eq!(live.tools.touched(&key).unwrap().1, vec![PathBuf::from(format!("{agent}.rs"))]);
        }
        assert_eq!(live.graph().sessions.len(), 2);
    }

    #[test]
    fn codex_is_separate_and_does_not_recall_claude_index() {
        let (_tmp, paths) = setup();
        let index = paths.projects.join("C--Projects").join("memory").join("MEMORY.md");
        std::fs::write(&index, "test").unwrap();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        let body = br#"{"hook_event_name":"SessionStart","agent":"codex","session_id":"abcdefgh-A","cwd":"C:\\Projects"}"#;
        assert!(raw_post(port, "POST /hook", body).starts_with("HTTP/1.1 204"));
        eventually("codex", || !rec.events.lock().unwrap().is_empty());
        assert_eq!(live.graph().sessions, vec!["codex:abcdefgh-A".to_string()]);
        assert!(!live.lock().journal.events().iter().any(|e| e.kind == MemEventKind::Recall));
    }

    #[test]
    fn session_start_recalls_project_index_and_tracks_session() {
        let (_tmp, paths) = setup();
        let index = paths.projects.join("C--Projects").join("memory").join("MEMORY.md");
        std::fs::write(&index, "- [[alpha]]\n").unwrap();
        let (live, rec) = new_live(paths);
        let port = start_receiver(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), live.clone()).unwrap();
        let body = br#"{"hook_event_name":"SessionStart","session_id":"s1","cwd":"C:\\Projects","source":"startup"}"#;
        assert!(raw_post(port, "POST /hook", body).starts_with("HTTP/1.1 204"));
        eventually("events", || rec.events.lock().unwrap().len() >= 2);
        let evs = rec.events.lock().unwrap().clone();
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[1].kind, MemEventKind::Recall);
        assert_eq!(evs[1].path.as_deref(), Some(index.as_path()));
        assert_eq!(evs[1].tool_use_id.as_deref(), Some("sessionstart:s1"));
        assert_eq!(live.graph().sessions, vec!["s1".to_string()]);
        // Replayed hook (resume, compact): MEMORY.md flashes again, but is journaled once.
        raw_post(port, "POST /hook", body);
        eventually("replay", || rec.events.lock().unwrap().iter().filter(|e| e.kind == MemEventKind::Recall).count() == 2);
        assert_eq!(live.lock().journal.events().iter().filter(|e| e.kind == MemEventKind::Recall).count(), 1);

        let end = br#"{"hook_event_name":"SessionEnd","session_id":"s1","cwd":"C:\\Projects"}"#;
        raw_post(port, "POST /hook", end);
        eventually("session end", || live.graph().sessions.is_empty());
    }

    #[test]
    fn full_session_id_tracks_one_satellite_across_sources() {
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("alpha.md");
        std::fs::write(&file, MEM).unwrap();
        let projects = paths.projects.clone();
        let (live, _rec) = new_live(paths);
        let full = "0123abcd-1111-2222-3333-444455556666";
        let hook = |name: &str| {
            classify_hook(&serde_json::json!({"hook_event_name": name, "session_id": full, "cwd": "Z:\\nowhere"})).unwrap()
        };
        live.push_events(vec![hook("SessionStart")]);
        let recall = serde_json::json!({"type": "read", "phase": "pre", "file": file.to_string_lossy(),
            "session": full, "timestamp": now_ms(), "tuid": "toolu_r"});
        live.push_events(vec![classify_brain(&recall, &projects).unwrap()]);
        assert_eq!(live.graph().sessions, vec![full.to_string()], "one satellite");
        live.push_events(vec![hook("SessionEnd")]);
        assert!(live.graph().sessions.is_empty(), "then none");
    }

    // ---- unreadable files (shown after their retry)

    #[test]
    fn empty_or_non_utf8_memory_is_shown_untyped() {
        let (_tmp, paths) = setup();
        let dir = paths.projects.join("C--Projects").join("memory");
        std::fs::write(dir.join("empty.md"), "").unwrap();
        std::fs::write(dir.join("bad.md"), b"\xff\xfe body").unwrap();
        let cache = MemCache::load(&paths.projects);
        let mems = cache.memories();
        assert_eq!(mems.len(), 2, "both visible at startup");
        assert!(mems.iter().all(|m| m.mtype == memcore_core::memory::MemType::Unknown));
        let bad = mems.iter().find(|m| m.path.ends_with("bad.md")).unwrap();
        assert!(bad.body.contains("body"), "lossy text kept: {:?}", bad.body);
    }

    #[test]
    fn forced_file_then_completed_is_a_create() {
        let (_tmp, paths) = setup();
        let mut cache = MemCache::load(&paths.projects);
        let file = paths.projects.join("C--Projects").join("memory").join("half.md");
        std::fs::write(&file, "---\nname: half").unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Kept);
        assert!(cache.memories().is_empty());
        assert!(cache.force_file(&file, &paths.projects), "shown after the retry failed");
        assert!(!cache.force_file(&file, &paths.projects), "same content: unchanged");
        assert_eq!(cache.memories().len(), 1);
        std::fs::write(&file, MEM).unwrap();
        assert_eq!(cache.sync_file(&file, &paths.projects), FileSync::Changed(MemEventKind::Create));
        assert_eq!(cache.memories()[0].mtype, memcore_core::memory::MemType::Project);
    }

    #[test]
    fn force_files_emits_graph() {
        let (_tmp, paths) = setup();
        let (live, rec) = new_live(paths.clone());
        let file = paths.projects.join("C--Projects").join("memory").join("empty.md");
        std::fs::write(&file, "").unwrap();
        live.force_files(&[file.clone()]);
        assert!(live.graph().nodes.iter().any(|n| n.id.ends_with("empty.md")));
        assert_eq!(rec.graphs.lock().unwrap().len(), 1);
        assert!(rec.events.lock().unwrap().is_empty(), "nothing journaled or flashed");
    }

    // ---- graph re-emission on live events and time

    fn recall(file: &Path, tuid: &str) -> MemEvent {
        MemEvent {
            kind: MemEventKind::Recall,
            path: Some(file.to_path_buf()),
            session: Some("s1".into()),
            ts_ms: now_ms(),
            tool_use_id: Some(tuid.into()),
            detail: None,
        }
    }

    #[test]
    fn live_recalls_re_emit_a_coalesced_graph() {
        let (_tmp, paths) = setup();
        let file = paths.projects.join("C--Projects").join("memory").join("alpha.md");
        std::fs::write(&file, MEM).unwrap();
        let (live, rec) = new_live(paths);
        start_graph_emitter(live.clone());
        for i in 0..10 {
            live.push_events(vec![recall(&file, &format!("t{i}"))]);
        }
        assert!(wait_until(Duration::from_secs(2), || !rec.graphs.lock().unwrap().is_empty()), "graph re-emitted");
        std::thread::sleep(Duration::from_millis(1500));
        let graphs = rec.graphs.lock().unwrap();
        assert!(graphs.len() <= 2, "coalesced: {} graphs", graphs.len());
        let last = graphs.last().unwrap();
        let n = last.nodes.iter().find(|n| n.id.ends_with("alpha.md")).unwrap();
        assert_eq!(n.recalls, 10, "size follows the recalls");
        assert_eq!(last.sessions, vec!["s1".to_string()], "new satellite in the graph");
    }

    #[test]
    fn unseen_claude_md_joins_the_ring_live() {
        let (tmp, paths) = setup();
        let (live, rec) = new_live(paths);
        start_graph_emitter(live.clone());
        let md = tmp.path().join("repo").join("CLAUDE.md");
        live.push_events(vec![MemEvent {
            kind: MemEventKind::ClaudeMdLoad,
            path: Some(md.clone()),
            session: Some("s1".into()),
            ts_ms: now_ms(),
            tool_use_id: None,
            detail: None,
        }]);
        let want = md.to_string_lossy().into_owned();
        assert!(wait_until(Duration::from_secs(2), || rec
            .graphs
            .lock()
            .unwrap()
            .iter()
            .any(|g| g.claude_md.contains(&want))));
    }

    #[test]
    fn session_expiry_is_noticed_against_the_last_emitted_graph() {
        let (_tmp, paths) = setup();
        let (live, _rec) = new_live(paths);
        let t0 = now_ms();
        live.lock().sessions.touch("abcd1234", t0);
        live.emit_graph();
        assert!(!live.sessions_changed(t0 + 60_000), "still active");
        assert!(live.sessions_changed(t0 + 31 * 60_000), "expired: re-emit");
        live.lock().sessions.end("abcd1234");
        live.emit_graph();
        assert!(!live.sessions_changed(t0 + 31 * 60_000));
    }

    // ---- health

    const DAY: i64 = 86_400_000;

    fn health_fixture() -> (tempfile::TempDir, Paths, PathBuf) {
        let (tmp, paths) = setup();
        let dir = paths.projects.join("C--Projects").join("memory");
        let gone = tmp.path().join("gone-folder").join("x.md");
        std::fs::write(dir.join("MEMORY.md"), "- [[a]] a.md\n").unwrap();
        let a = format!("---\nname: a\ndescription: release installer build rules\n---\nsee [[nowhere]] and {}\n", gone.display());
        std::fs::write(dir.join("a.md"), a).unwrap();
        std::fs::write(dir.join("b.md"), "---\nname: b\ndescription: release installer build rules\n---\nbody\n").unwrap();
        // Old file: a candidate for "never recalled".
        let old = SystemTime::now() - Duration::from_millis((60 * DAY) as u64);
        std::fs::File::options().write(true).open(dir.join("b.md")).unwrap().set_modified(old).unwrap();
        (tmp, paths, dir)
    }

    fn old_journal(live: &Live, dir: &Path) {
        live.lock().ingest(vec![MemEvent {
            kind: MemEventKind::Recall,
            path: Some(dir.join("MEMORY.md")),
            session: Some("old".into()),
            ts_ms: now_ms() - 40 * DAY,
            tool_use_id: Some("toolu_old".into()),
            detail: None,
        }]);
    }

    #[test]
    fn health_follows_files_changed_and_matches_get_health() {
        let (_tmp, paths, dir) = health_fixture();
        let (live, rec) = new_live(paths);
        old_journal(&live, &dir);
        start_graph_emitter(live.clone());
        std::fs::write(dir.join("c.md"), "---\nname: c\ndescription: other words entirely\n---\nx\n").unwrap();
        live.files_changed(&BTreeSet::from([dir.join("c.md")]), false);
        assert!(wait_until(Duration::from_secs(3), || !rec.healths.lock().unwrap().is_empty()), "mem://health emitted");
        assert!(!rec.graphs.lock().unwrap().is_empty(), "after a mem://graph");
        let h = rec.healths.lock().unwrap().last().unwrap().clone();
        assert!(h.not_recalled_active);
        assert_eq!(h.coverage_days, 40);
        for (k, n) in [("notRecalled", 1), ("brokenLink", 1), ("orphan", 2), ("notInIndex", 2), ("duplicate", 1), ("missingPath", 1)] {
            assert_eq!(h.counts.get(k).copied(), Some(n), "{k}: {:?}", h.counts);
        }
        let b = h.items.iter().find(|i| i.kind == "notRecalled").unwrap();
        assert!(b.id.ends_with("b.md") && b.name == "b" && b.project == "C--Projects");
        let dup = h.items.iter().find(|i| i.kind == "duplicate").unwrap();
        let ids: Vec<String> = live.graph().nodes.iter().map(|n| n.id.clone()).collect();
        assert!(ids.contains(&dup.id) && ids.contains(dup.other.as_ref().unwrap()), "ids as in NodeDto.id");
        assert_eq!(live.health().counts, h.counts, "get_health gives the same counts");
        let json = serde_json::to_value(&h).unwrap();
        for k in ["items", "coverageDays", "notRecalledActive", "counts"] {
            assert!(json.get(k).is_some(), "{k}");
        }
    }

    #[test]
    fn health_short_history_does_not_count_not_recalled() {
        let (_tmp, paths, _dir) = health_fixture();
        let (live, _rec) = new_live(paths);
        let h = live.health();
        assert!(!h.not_recalled_active);
        assert_eq!(h.counts.get("notRecalled").copied(), Some(0));
        assert_eq!(h.counts.get("brokenLink").copied(), Some(1), "other checks still work");
    }

    #[test]
    fn health_path_check_skips_non_local_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("nope.md");
        let all_local = |_: char| true;
        let calls = std::cell::Cell::new(0);
        let none_local = |_: char| {
            calls.set(calls.get() + 1);
            false
        };
        if cfg!(windows) {
            assert_eq!(health_path_exists(&missing, all_local), Some(false));
            assert_eq!(health_path_exists(tmp.path(), all_local), Some(true));
            assert_eq!(health_path_exists(&missing, none_local), None, "drive said not local");
            assert_eq!(calls.get(), 1);
        }
        assert_eq!(health_path_exists(Path::new(r"\\server\share\f.md"), all_local), None);
        assert_eq!(health_path_exists(Path::new(r"\\?\UNC\server\share\f.md"), all_local), None);
        assert_eq!(health_path_exists(Path::new(r"Z:\mapped\f.md"), |d| d != 'Z'), None);
    }

    #[cfg(windows)]
    #[test]
    fn system_drive_is_local() {
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(drive_is_local(sys.chars().next().unwrap()));
    }

    // ---- brain messages

    #[test]
    fn brain_messages_light_the_code_tree_and_still_feed_memories() {
        let (tmp, paths) = setup();
        let root = tmp.path().join("code");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src").join("main.rs"), "").unwrap();
        let mem = paths.projects.join("C--Projects").join("memory").join("alpha.md");
        std::fs::write(&mem, MEM).unwrap();
        let projects = paths.projects.clone();
        let (mut core, _) = Core::open(paths).unwrap();
        core.settings.code_roots = vec![root.to_string_lossy().into_owned()];
        let rec = Arc::new(Rec::default());
        let live = Live::new(core, rec.clone());
        assert!(live.tree().nodes.is_empty(), "empty until the first scan");
        live.code.scan_now();
        assert!(!live.tree().nodes.is_empty());

        let file = root.join("src").join("main.rs");
        live.on_brain(&serde_json::json!({"kind": "event", "type": "write", "phase": "pre",
            "file": file.to_string_lossy(), "session": "abcd1234", "tuid": "toolu_w"}), &projects);
        live.on_brain(&serde_json::json!({"kind": "event", "type": "read", "phase": "pre",
            "file": mem.to_string_lossy(), "session": "abcd1234", "tuid": "toolu_r", "timestamp": now_ms()}), &projects);
        live.on_brain(&serde_json::json!({"kind": "event", "type": "read", "phase": "post",
            "file": file.to_string_lossy(), "session": "abcd1234"}), &projects);
        let codes = rec.codes.lock().unwrap().clone();
        assert_eq!(codes.len(), 2, "pre only: {codes:?}");
        assert_eq!((codes[0].id.as_deref(), codes[0].kind.as_str(), codes[0].session.as_deref()), (Some("code/src/main.rs"), "write", Some("abcd1234")));
        assert_eq!(codes[0].file.as_deref(), Some(&*file.to_string_lossy()));
        assert_eq!(codes[1].id, None, "memory file outside the code root");
        // Code scan: this app's own walk until the brain sends its figures for the same root.
        assert_eq!(live.code_scan().unwrap().source, "local");
        let other = serde_json::json!({"kind": "pstats", "stats": {"root": "Z:\\elsewhere", "files": 1, "done": true}});
        live.on_brain(&other, &projects);
        assert_eq!(live.code_scan().unwrap().source, "local", "brain scanned another root");
        let mine = serde_json::json!({"kind": "hello", "pstats": {"root": root.to_string_lossy().to_uppercase(), "files": 94400, "done": true}});
        live.on_brain(&mine, &projects);
        let s = live.code_scan().unwrap();
        assert_eq!((s.source.as_str(), s.files), ("brain", 94400));
        assert_eq!(codes[1].kind, "read");
        let evs = rec.events.lock().unwrap();
        assert_eq!(evs.len(), 1, "the recall still flows as in v1");
        assert_eq!(evs[0].kind, MemEventKind::Recall);
    }

    #[test]
    fn code_scan_skips_a_root_that_fails_the_check() {
        let (tmp, paths) = setup();
        let root = tmp.path().join("code");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src").join("main.rs"), "fn main() {}\n").unwrap();
        let (mut core, _) = Core::open(paths).unwrap();
        let gone = tmp.path().join("gone").to_string_lossy().into_owned();
        core.settings.code_roots = vec![root.to_string_lossy().into_owned(), gone];
        let live = Live::new(core, Arc::new(Rec::default()));
        assert_eq!(live.code.roots().len(), 2, "a saved root still loads");
        let s = live.code_scan().expect("the existing root is still scanned");
        assert_eq!((s.source.as_str(), s.files), ("local", 1));
        assert_eq!(s.root, root.to_string_lossy(), "the missing root is not walked nor merged");
    }
}

/// Root path compared case-insensitively, separators and trailing slash ignored.
fn norm_root(r: &str) -> String {
    r.replace('\\', "/").trim_end_matches('/').to_lowercase()
}
