//! Configurable tool buttons: which files a session touched, running a tool on a scope in a thread,
//! the issues it found (flags for the code tree and the faces) and the commands behind the Tools page.
//! The pure logic (parsers, runner, report store) is in `memcore_core::tools` / `toolrun`.

use crate::live::{log, now_ms, Live};
use memcore_core::events::{norm_path, RUN_TOOLS, WRITE_TOOLS};
use memcore_core::toolrun::Progress;
use memcore_core::tools::{
    list_reports, load_report, save_report, Finding, Format, Report, ReportSummary, Scope, ToolDef,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Files kept per session, and project folders remembered (bounded: hooks never stop coming).
const MAX_FILES_PER_SESSION: usize = 500;
const MAX_FOLDERS: usize = 200;
/// Announced writes, and commands, kept for the coordination view: bounded in number and age.
const MAX_ANNOUNCED: usize = 500;
const ANNOUNCED_KEEP_MS: i64 = 24 * 3_600_000;
/// The same event relayed twice comes this close.
const TWICE_MS: i64 = 5_000;
/// Longest folder or file name kept, in bytes. A longer one counts as unknown: cut short, it would name something else.
const MAX_PATH: usize = 4_096;

// ---------------------------------------------------------------- DTOs

/// A file with findings; `node_id` is its place in the merged code tree when it is inside a code root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileIssue {
    pub path: String,
    pub node_id: Option<String>,
    pub count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct IssuesDto {
    /// Findings per session id (the last run of each tool for that session).
    pub sessions: BTreeMap<String, u32>,
    pub files: Vec<FileIssue>,
}

/// A run being executed right now (the map draws its scan on the project holding `root`; the Tools page
/// console shows its progress and can stop it with `token`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveRun {
    pub tool_id: String,
    pub tool_name: String,
    pub root: String,
    pub scope: Scope,
    pub token: u64,
    pub started_ms: i64,
    pub timeout_secs: u64,
    pub progress: Progress,
}

/// `mem://tool-progress`: the runs being executed, sent while they progress (lighter than `mem://tools`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ToolProgressDto {
    pub runs: Vec<ActiveRun>,
}

/// `mem://tools`: what the Tools page, the code tree flags and the map scans need.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ToolsDto {
    /// Runs asked and not finished yet (queued ones included).
    pub running: u32,
    /// The runs being executed now, oldest first (the jobs of one request run one after the other).
    pub scanning: Vec<ActiveRun>,
    pub reports: Vec<ReportSummary>,
    pub issues: IssuesDto,
}

/// A session that ended with files touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionDone {
    pub session: String,
    pub folder: String,
    pub files: Vec<PathBuf>,
}

// ---------------------------------------------------------------- state

#[derive(Default)]
struct Touched {
    folder: String,
    files: BTreeSet<String>,
}

#[derive(Default)]
struct Inner {
    touched: HashMap<String, Touched>,
    /// Project folders seen in hook payloads (valid targets for a run).
    folders: BTreeSet<String>,
    running: u32,
    /// Runs being executed, by token (`job_begin`).
    active: BTreeMap<u64, ActiveRun>,
    /// Stop flag of each run in `active`, by token.
    stops: BTreeMap<u64, Arc<AtomicBool>>,
    next_token: u64,
    /// Findings of the last run per (tool id, normalized root, scope).
    findings: BTreeMap<(String, String, Scope), Vec<Finding>>,
    /// Findings per (session id, tool id).
    sessions: BTreeMap<(String, String), u32>,
}

/// A write announced by a hook, with its file when the relay knew it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announce {
    /// Before the tool ran.
    pub at_ms: i64,
    /// Once it was over (the two hooks of a write are one announcement). Equal to `at_ms` when only the end was announced.
    pub done_ms: Option<i64>,
    /// `claude` or `codex`.
    pub agent: String,
    /// Empty when it is not known.
    pub folder: String,
    pub path: Option<PathBuf>,
}

/// A command run by an agent: when, and from which folder. Its text is never kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub at_ms: i64,
    /// `claude` or `codex`.
    pub agent: String,
    pub folder: String,
}

/// What the journal gives to the thread it belongs to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Every announced write still kept, oldest first.
    pub writes: Vec<Announce>,
    /// The commands run since the last reading, oldest first.
    pub commands: Vec<Ran>,
    /// Events dropped before they were read, for lack of room or because they were more than a day old.
    pub lost: usize,
}

/// Kept for one thread of the coordination module at a time, known by its generation. Everything about whose it is is
/// decided here, under this lock alone: a thread of the past cannot close it, empty it or read it.
#[derive(Default)]
struct Journal {
    /// The lowest generation that may still open or close it.
    next: u64,
    /// The generation it is open for; `None`: idle, nothing is kept.
    owner: Option<u64>,
    writes: VecDeque<Announce>,
    commands: VecDeque<Ran>,
    /// How many of the last `writes` were not read yet.
    unread: usize,
    lost: usize,
}

impl Journal {
    /// The oldest write leaves; it is lost when nobody read it.
    fn drop_write(&mut self) {
        if self.unread >= self.writes.len() && self.unread > 0 {
            self.unread -= 1;
            self.lost += 1;
        }
        self.writes.pop_front();
    }

    fn drop_command(&mut self) {
        self.lost += self.commands.pop_front().is_some() as usize; // read ones are not kept
    }

    /// What is more than a day old leaves, before anything is compared with it or read.
    fn expire(&mut self, now_ms: i64) {
        let oldest = now_ms - ANNOUNCED_KEEP_MS;
        while self.writes.front().is_some_and(|a| a.at_ms < oldest) {
            self.drop_write();
        }
        while self.commands.front().is_some_and(|r| r.at_ms < oldest) {
            self.drop_command();
        }
    }
}

/// A folder or file name that can be used: a full path of a sane length.
fn usable(p: &str) -> Option<&str> {
    (p.len() <= MAX_PATH && Path::new(p).has_root()).then_some(p)
}

#[derive(Default)]
pub struct ToolsState {
    inner: Mutex<Inner>,
    /// Announced writes, kept after `SessionEnd`; empty and idle while the coordination module is off. No other lock is
    /// taken while it is held.
    journal: Mutex<Journal>,
}

fn file_of(v: &Value) -> String {
    let s = |x: Option<&Value>| x.and_then(Value::as_str).unwrap_or("").to_string();
    let direct = s(v.get("file"));
    if !direct.is_empty() {
        return direct;
    }
    let input = v.get("tool_input");
    ["file_path", "notebook_path", "path"].iter().map(|k| s(input.and_then(|i| i.get(*k)))).find(|f| !f.is_empty()).unwrap_or_default()
}

impl ToolsState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Feeds one relayed hook payload: remembers the folder and the files written by write tools; on
    /// `SessionEnd` forgets the session and returns what it touched (when it touched anything).
    pub fn note_hook(&self, v: &Value) -> Option<SessionDone> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let id = s("session_id");
        if id.is_empty() {
            return None;
        }
        let mut g = self.lock();
        let cwd = s("cwd");
        if !cwd.is_empty() && g.folders.len() < MAX_FOLDERS {
            g.folders.insert(cwd.to_string());
        }
        if s("hook_event_name") == "SessionEnd" {
            let t = g.touched.remove(id)?;
            if t.files.is_empty() {
                return None;
            }
            return Some(SessionDone { session: id.to_string(), folder: t.folder, files: t.files.into_iter().map(PathBuf::from).collect() });
        }
        if !WRITE_TOOLS.contains(&s("tool_name")) {
            return None;
        }
        let file = file_of(v);
        if file.is_empty() {
            return None;
        }
        let t = g.touched.entry(id.to_string()).or_default();
        if t.folder.is_empty() {
            t.folder = cwd.to_string();
        }
        if t.files.len() < MAX_FILES_PER_SESSION {
            t.files.insert(file);
        }
        None
    }

    fn journal(&self) -> std::sync::MutexGuard<'_, Journal> {
        self.journal.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Opens the journal for generation `gen`, unless a later one had it already. What was announced before stays: only
    /// closing it forgets.
    pub fn open_journal(&self, gen: u64) {
        let mut j = self.journal();
        if gen >= j.next {
            j.next = gen;
            j.owner = Some(gen);
        }
    }

    /// Closes the journal and forgets everything, unless a later generation has it. Generation `gen` never opens it again.
    pub fn close_journal(&self, gen: u64) {
        let mut j = self.journal();
        if gen >= j.next {
            *j = Journal { next: gen + 1, ..Journal::default() };
        }
    }

    /// Notes a write announced by `PreToolUse` or `PostToolUse` of a write tool, or that a command was run: it does not say
    /// what it writes (nothing while the journal is closed).
    pub fn announce(&self, v: &Value, now_ms: i64) {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let (event, tool) = (s("hook_event_name"), s("tool_name"));
        let ran = RUN_TOOLS.contains(&tool) && matches!(event, "PreToolUse" | "PostToolUse" | "PostToolUseFailure");
        if !ran && !(WRITE_TOOLS.contains(&tool) && matches!(event, "PreToolUse" | "PostToolUse")) {
            return;
        }
        let named = memcore_core::sessions::split_agent(s("session_id")).0;
        let agent = named.unwrap_or(if tool == "apply_patch" { "codex" } else { "claude" });
        let folder = usable(s("cwd")).unwrap_or("");
        let mut guard = self.journal();
        let j = &mut *guard;
        if j.owner.is_none() {
            return;
        }
        j.expire(now_ms);
        if ran {
            if folder.is_empty() {
                return; // run nobody knows where: it says nothing
            }
            if j.commands.len() >= MAX_ANNOUNCED {
                j.drop_command();
            }
            j.commands.push_back(Ran { at_ms: now_ms, agent: agent.to_string(), folder: folder.to_string() });
            return;
        }
        let file = file_of(v);
        let full = if Path::new(&file).has_root() || folder.is_empty() { PathBuf::from(&file) } else { Path::new(folder).join(&file) };
        let path = full.to_str().and_then(usable).map(PathBuf::from).filter(|_| !file.is_empty());
        let ended = event == "PostToolUse";
        // The same write is announced before and after the tool: one entry.
        if let Some(x) = j.writes.iter_mut().rev().find(|x| x.agent == agent && x.path == path && x.folder == folder) {
            match (ended, x.done_ms) {
                (true, None) => {
                    x.done_ms = Some(now_ms);
                    return;
                }
                (true, Some(t)) if now_ms - t < TWICE_MS => return,
                (false, None) if now_ms - x.at_ms < TWICE_MS => return,
                _ => {}
            }
        }
        if j.writes.len() >= MAX_ANNOUNCED {
            j.drop_write();
        }
        j.unread += 1;
        j.writes.push_back(Announce { at_ms: now_ms, done_ms: ended.then_some(now_ms), agent: agent.to_string(), folder: folder.to_string(), path });
    }

    /// What was announced during the last day, for generation `gen`; nothing when the journal is not its own.
    pub fn heard(&self, gen: u64, now_ms: i64) -> Heard {
        let mut j = self.journal();
        if j.owner != Some(gen) {
            return Heard::default();
        }
        j.expire(now_ms);
        j.unread = 0;
        Heard { writes: j.writes.iter().cloned().collect(), commands: j.commands.drain(..).collect(), lost: std::mem::take(&mut j.lost) }
    }

    /// Folder and files touched so far by a live session.
    pub fn touched(&self, session: &str) -> Option<(String, Vec<PathBuf>)> {
        let g = self.lock();
        let t = g.touched.get(session)?;
        Some((t.folder.clone(), t.files.iter().map(PathBuf::from).collect()))
    }

    /// Project folders seen in the hooks (plus nothing else: code roots are known to the code set).
    pub fn known_folders(&self) -> Vec<PathBuf> {
        self.lock().folders.iter().map(PathBuf::from).collect()
    }

    fn job_started(&self) {
        self.lock().running += 1;
    }

    /// A queued job starts executing: listed in `scanning` until `record` or `job_aborted` with the same token.
    /// Returns the token and the run's stop flag (set by `stop`).
    fn job_begin(&self, def: &ToolDef, scope: Scope, root: &Path, started_ms: i64) -> (u64, Arc<AtomicBool>) {
        let mut g = self.lock();
        g.next_token += 1;
        let token = g.next_token;
        let run = ActiveRun {
            tool_id: def.id.clone(),
            tool_name: def.name.clone(),
            root: root.to_string_lossy().into_owned(),
            scope,
            token,
            started_ms,
            timeout_secs: def.timeout_secs,
            progress: Progress::default(),
        };
        g.active.insert(token, run);
        let flag = Arc::new(AtomicBool::new(false));
        g.stops.insert(token, flag.clone());
        (token, flag)
    }

    /// New progress of a run being executed (ignored once it has left).
    fn set_progress(&self, token: u64, p: Progress) {
        if let Some(r) = self.lock().active.get_mut(&token) {
            r.progress = p;
        }
    }

    /// Asks a run to stop. An unknown token (finished, never given) does nothing.
    /// Forgets the flags of one run's findings (its report was deleted).
    fn forget(&self, tool_id: &str, root: &str, scope: Scope) {
        let mut g = self.lock();
        g.findings.remove(&(tool_id.to_string(), norm_path(root), scope));
        if scope == Scope::Files {
            g.sessions.retain(|(_, t), _| t != tool_id);
        }
    }

    /// Forgets every finding flag (all reports were deleted).
    fn forget_all(&self) {
        let mut g = self.lock();
        g.findings.clear();
        g.sessions.clear();
    }

    pub fn stop(&self, token: u64) {
        if let Some(f) = self.lock().stops.get(&token) {
            f.store(true, Ordering::Relaxed);
        }
    }

    /// The runs being executed, oldest first.
    pub fn active_runs(&self) -> Vec<ActiveRun> {
        self.lock().active.values().cloned().collect()
    }

    /// Stores the findings of a finished run (failed runs keep the previous ones).
    pub fn record(&self, token: u64, report: &Report, session: Option<&str>) {
        let mut g = self.lock();
        g.running = g.running.saturating_sub(1);
        g.active.remove(&token);
        g.stops.remove(&token);
        if report.error.is_some() || report.timed_out || report.stopped {
            return;
        }
        g.findings.insert((report.tool_id.clone(), norm_path(&report.root), report.scope), report.findings.clone());
        if let Some(s) = session {
            g.sessions.insert((s.to_string(), report.tool_id.clone()), report.findings.len() as u32);
        }
    }

    /// A run that never produced a report (the runner panicked): the counter goes down and it leaves `scanning`.
    fn job_aborted(&self, token: u64) {
        let mut g = self.lock();
        g.running = g.running.saturating_sub(1);
        g.active.remove(&token);
        g.stops.remove(&token);
    }

    pub fn dto(&self, reports: Vec<ReportSummary>, locate: impl Fn(&str) -> Option<String>) -> ToolsDto {
        let g = self.lock();
        let mut per_file: BTreeMap<String, (String, u32)> = BTreeMap::new();
        for f in g.findings.values().flatten() {
            let e = per_file.entry(norm_path(&f.file)).or_insert_with(|| (f.file.clone(), 0));
            e.1 += 1;
        }
        let files = per_file
            .into_values()
            .map(|(path, count)| FileIssue { node_id: locate(&path), path, count })
            .collect();
        let mut sessions: BTreeMap<String, u32> = BTreeMap::new();
        for ((s, _), n) in &g.sessions {
            *sessions.entry(s.clone()).or_default() += n;
        }
        sessions.retain(|_, n| *n > 0);
        let scanning = g.active.values().cloned().collect();
        ToolsDto { running: g.running, scanning, reports, issues: IssuesDto { sessions, files } }
    }
}

// ---------------------------------------------------------------- paths

/// True when `path` is inside one of `roots` (case-insensitive, no `..`, no leading `-`, no NUL).
pub fn path_allowed(path: &str, roots: &[PathBuf]) -> bool {
    if path.is_empty() || path.starts_with('-') || path.contains('\0') {
        return false;
    }
    let n = norm_path(path);
    if n.split('/').any(|seg| seg == "..") {
        return false;
    }
    roots.iter().any(|r| {
        let root = norm_path(&r.to_string_lossy());
        let root = root.trim_end_matches('/');
        !root.is_empty() && (n == root || n.starts_with(&format!("{root}/")))
    })
}

fn allowed_roots(live: &Live) -> Vec<PathBuf> {
    let mut roots = live.code.roots();
    roots.extend(live.tools.known_folders());
    roots
}

// ---------------------------------------------------------------- runs

fn reports_dir(live: &Live) -> PathBuf {
    live.lock().paths.data.join("reports")
}

/// The Tools page state, with the code tree place of each flagged file.
pub fn state(live: &Live) -> ToolsDto {
    let reports = list_reports(&reports_dir(live));
    live.tools.dto(reports, |p| live.code.locate_abs(p))
}

/// Publishes `mem://tools`.
pub fn publish(live: &Live) {
    live.emit_tools(&state(live));
}

/// One unit of work: a folder and, for the `Files` scope, the files to check in it.
type Job = (PathBuf, Vec<PathBuf>);

/// Replaces the gitleaks config placeholder with the config file, written (if changed) in `data`. When it
/// cannot be written, the `--config` pair is dropped and gitleaks falls back to its own default rules.
pub fn resolve_config(mut def: ToolDef, data: &Path) -> ToolDef {
    use memcore_core::tools::{GITLEAKS_CONFIG, GITLEAKS_CONFIG_ARG};
    let Some(i) = def.args.iter().position(|a| a == GITLEAKS_CONFIG_ARG) else { return def };
    let file = data.join("gitleaks.toml");
    let fresh = std::fs::read_to_string(&file).is_ok_and(|s| s == GITLEAKS_CONFIG);
    let written = fresh || std::fs::create_dir_all(data).and_then(|_| std::fs::write(&file, GITLEAKS_CONFIG)).is_ok();
    if written {
        def.args[i] = file.to_string_lossy().into_owned();
    } else {
        log("tools: gitleaks config not written, default rules used");
        let start = if i > 0 && def.args[i - 1] == "--config" { i - 1 } else { i };
        def.args.drain(start..=i);
    }
    def
}

/// gitleaks prints the files it reads only at the trace log level: the run (not the stored preset) gets
/// `--log-level trace`, added when absent. Other tools are untouched.
pub fn force_trace_log(mut def: ToolDef) -> ToolDef {
    if def.format != Format::Gitleaks {
        return def;
    }
    match def.args.iter().position(|a| a == "--log-level") {
        Some(i) if i + 1 < def.args.len() => def.args[i + 1] = "trace".into(),
        Some(_) => def.args.push("trace".into()),
        None => def.args.extend(["--log-level".to_string(), "trace".to_string()]),
    }
    def
}

/// Publishes `mem://tool-progress` (the runs being executed only; no report file is read).
pub fn publish_progress(live: &Live) {
    live.emit_tool_progress(&ToolProgressDto { runs: live.tools.active_runs() });
}

/// Runs `def` on every job in one background thread; each finished run is saved, recorded and published.
fn spawn_jobs(live: &Live, def: ToolDef, scope: Scope, jobs: Vec<Job>, session: Option<String>) {
    let dir = reports_dir(live);
    let def = force_trace_log(resolve_config(def, &live.lock().paths.data));
    for _ in &jobs {
        live.tools.job_started();
    }
    publish(live);
    let live = live.clone();
    std::thread::spawn(move || {
        for (root, files) in jobs {
            let files: Vec<PathBuf> = files.into_iter().filter(|f| f.is_file()).collect();
            let started = now_ms();
            let (token, stop) = live.tools.job_begin(&def, scope, &root, started);
            publish(&live);
            // The runner already sends at most ~4 updates a second.
            let on_progress = |p: Progress| {
                live.tools.set_progress(token, p);
                publish_progress(&live);
            };
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                memcore_core::toolrun::run_tool_with(&def, scope, &root, &files, started, &on_progress, &stop)
            }));
            let Ok(report) = run else {
                log(&format!("tools: {} crashed on {}", def.id, root.display()));
                live.tools.job_aborted(token);
                publish(&live);
                continue;
            };
            if let Err(e) = save_report(&dir, &report) {
                log(&format!("tools: report not saved: {e}"));
            }
            live.tools.record(token, &report, session.as_deref());
            publish(&live);
        }
    });
}

fn find_tool(live: &Live, tool_id: &str) -> Result<ToolDef, String> {
    live.lock().settings.tools.iter().find(|t| t.id == tool_id).cloned().ok_or_else(|| format!("unknown tool: {tool_id}"))
}

/// A run asked from the Tools page. `session` is needed for `Files`; `folder` for `Project`.
pub fn run_tool(live: &Live, tool_id: &str, scope: Scope, session: Option<String>, folder: Option<String>) -> Result<(), String> {
    let def = find_tool(live, tool_id)?;
    if !def.scopes.contains(&scope) {
        return Err(format!("{} does not run on this scope", def.name));
    }
    let roots = allowed_roots(live);
    let jobs: Vec<Job> = match scope {
        Scope::Files => {
            let sid = session.clone().ok_or("no session chosen")?;
            let (dir, files) = live.tools.touched(&sid).ok_or("this session has touched no file yet")?;
            if !path_allowed(&dir, &roots) {
                return Err("folder refused: not a known project".into());
            }
            vec![(PathBuf::from(dir), files)]
        }
        Scope::Project => {
            let dir = folder.ok_or("no folder chosen")?;
            if !path_allowed(&dir, &roots) {
                return Err("folder refused: not a code root nor a session folder".into());
            }
            vec![(PathBuf::from(dir), Vec::new())]
        }
        Scope::All => {
            let code = live.code.roots();
            if code.is_empty() {
                return Err("no code root set".into());
            }
            code.into_iter().map(|r| (r, Vec::new())).collect()
        }
        // One process, whatever the number of code roots: the tool scans its own place.
        Scope::Once => vec![(live.code.roots().into_iter().next().unwrap_or_else(home_dir), Vec::new())],
    };
    spawn_jobs(live, def, scope, jobs, session);
    Ok(())
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Called when a session ended with touched files: runs every tool marked `autoRun` on them.
pub fn auto_run(live: &Live, done: SessionDone) {
    let tools: Vec<ToolDef> =
        live.lock().settings.tools.iter().filter(|t| t.auto_run && t.scopes.contains(&Scope::Files)).cloned().collect();
    if tools.is_empty() || !path_allowed(&done.folder, &allowed_roots(live)) {
        return;
    }
    for def in tools {
        spawn_jobs(live, def, Scope::Files, vec![(PathBuf::from(&done.folder), done.files.clone())], Some(done.session.clone()));
    }
}

/// Parses a scope name from the UI.
pub fn parse_scope(s: &str) -> Result<Scope, String> {
    match s {
        "files" => Ok(Scope::Files),
        "project" => Ok(Scope::Project),
        "all" => Ok(Scope::All),
        "once" => Ok(Scope::Once),
        other => Err(format!("unknown scope: {other}")),
    }
}

/// Deletes one report; the file flags of its findings go with it.
pub fn delete_report(live: &Live, id: &str) -> Result<(), String> {
    let gone = memcore_core::tools::delete_report(&reports_dir(live), id).map_err(|e| format!("cannot delete the report: {e}"))?;
    if let Some(r) = gone {
        live.tools.forget(&r.tool_id, &r.root, r.scope);
    }
    publish(live);
    Ok(())
}

/// Deletes every report and every finding flag.
pub fn clear_reports(live: &Live) -> Result<usize, String> {
    let n = memcore_core::tools::clear_reports(&reports_dir(live)).map_err(|e| format!("cannot delete the reports: {e}"))?;
    live.tools.forget_all();
    publish(live);
    Ok(n)
}

pub fn get_report(live: &Live, id: &str) -> Result<Report, String> {
    load_report(&reports_dir(live), id).ok_or_else(|| format!("unknown report: {id}"))
}

/// Opens a finding at its line with `open` (editor first, default opener as the caller's fallback).
/// Only files inside a code root or a known session folder.
pub fn open_finding(live: &Live, path: &str, line: u32, open: impl FnOnce(&str, u32) -> Result<(), String>) -> Result<(), String> {
    if !path_allowed(path, &allowed_roots(live)) {
        return Err("open refused: not inside a code root nor a session folder".into());
    }
    if !Path::new(path).is_file() {
        return Err("open refused: not a file".into());
    }
    open(path, line)
}

/// `code -g <path>:<line>` when VS Code's launcher is on the PATH. Args are separate, no shell.
pub fn open_in_code(path: &str, line: u32) -> Result<(), String> {
    let launcher = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("code.cmd"))
        .find(|c| c.is_file())
        .ok_or("VS Code (code) is not on the PATH")?;
    let mut cmd = std::process::Command::new(launcher);
    cmd.arg("-g").arg(format!("{path}:{}", line.max(1)));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("cannot start code: {e}"))
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(sid: &str, file: &str) -> Value {
        json!({"hook_event_name":"PostToolUse","session_id":sid,"cwd":"C:\\p","tool_name":"Edit","file":file})
    }

    #[test]
    fn touched_files_collected_from_write_events() {
        let st = ToolsState::default();
        assert!(st.note_hook(&write("s1", "C:\\p\\a.py")).is_none());
        st.note_hook(&write("s1", "C:\\p\\a.py"));
        st.note_hook(&write("s1", "C:\\p\\b.py"));
        st.note_hook(&json!({"hook_event_name":"PostToolUse","session_id":"s1","cwd":"C:\\p","tool_name":"Read","file":"C:\\p\\c.py"}));
        st.note_hook(&json!({"hook_event_name":"PostToolUse","session_id":"s1","cwd":"C:\\p","tool_name":"Write","tool_input":{"file_path":"C:\\p\\d.py"}}));
        let (folder, files) = st.touched("s1").unwrap();
        assert_eq!(folder, "C:\\p");
        assert_eq!(files.len(), 3, "a, b and d once each; the Read is not a write");
        assert!(st.touched("other").is_none());
    }

    #[test]
    fn session_end_returns_files_and_forgets() {
        let st = ToolsState::default();
        st.note_hook(&write("s1", "C:\\p\\a.py"));
        let end = json!({"hook_event_name":"SessionEnd","session_id":"s1","cwd":"C:\\p"});
        let done = st.note_hook(&end).unwrap();
        assert_eq!((done.session.as_str(), done.folder.as_str()), ("s1", "C:\\p"));
        assert_eq!(done.files, vec![PathBuf::from("C:\\p\\a.py")]);
        assert!(st.touched("s1").is_none());
        assert!(st.note_hook(&end).is_none(), "nothing touched, nothing to run");
        assert_eq!(st.known_folders(), vec![PathBuf::from("C:\\p")]);
    }

    #[test]
    fn resolve_config_writes_the_file_or_drops_the_flag() {
        let tmp = tempfile::tempdir().unwrap();
        let gl = memcore_core::tools::presets().into_iter().find(|t| t.id == "gitleaks").unwrap();
        let out = resolve_config(gl.clone(), tmp.path());
        let file = tmp.path().join("gitleaks.toml");
        let at = out.args.iter().position(|a| a == "--config").unwrap();
        assert_eq!(out.args[at + 1], file.to_string_lossy());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), memcore_core::tools::GITLEAKS_CONFIG);
        // A data path that is a file: nothing can be written under it, gitleaks keeps its own rules.
        let blocked = tmp.path().join("gitleaks.toml").join("sub");
        let out = resolve_config(gl.clone(), &blocked);
        assert!(!out.args.iter().any(|a| a == "--config" || a.contains("gitleaks-config")));
        assert_eq!(out.args.len(), gl.args.len() - 2);
        let ruff = memcore_core::tools::presets().into_iter().find(|t| t.id == "ruff").unwrap();
        assert_eq!(resolve_config(ruff.clone(), tmp.path()), ruff, "other tools are untouched");
    }

    #[test]
    fn path_allowed_rejects_outside_and_dash() {
        let roots = vec![PathBuf::from("C:\\Code\\App")];
        assert!(path_allowed("c:/code/app/src/x.rs", &roots));
        assert!(path_allowed("C:\\Code\\App", &roots));
        assert!(!path_allowed("C:\\Code\\App2\\x.rs", &roots), "a sibling with the same prefix");
        assert!(!path_allowed("C:\\Code\\App\\..\\Other\\x.rs", &roots));
        assert!(!path_allowed("-rf", &roots));
        assert!(!path_allowed("", &roots));
        assert!(!path_allowed("C:\\Windows\\x", &roots));
    }

    fn report(tool: &str, root: &str, scope: Scope, files: &[&str], error: bool) -> Report {
        Report {
            id: "r".into(),
            tool_id: tool.into(),
            tool_name: tool.into(),
            scope,
            root: root.into(),
            started_ms: 1,
            duration_ms: 1,
            exit_code: Some(0),
            timed_out: false,
            stopped: false,
            error: error.then(|| "boom".to_string()),
            findings: files.iter().map(|f| Finding { file: (*f).into(), line: 3, rule: "R".into(), message: "m".into() }).collect(),
            raw: String::new(),
        }
    }

    fn def(id: &str) -> ToolDef {
        memcore_core::tools::presets().into_iter().find(|t| t.id == id).unwrap()
    }

    /// One job of `id` on `root`, from queued to begun; returns its token.
    fn begin(st: &ToolsState, id: &str, root: &str) -> u64 {
        st.job_started();
        st.job_begin(&def(id), Scope::Project, Path::new(root), 5).0
    }

    #[test]
    fn issues_per_session_and_file_counts() {
        let st = ToolsState::default();
        let t = begin(&st, "ruff", "C:\\p");
        st.record(t, &report("ruff", "C:\\p", Scope::Files, &["C:\\p\\a.py", "C:\\p\\a.py", "C:\\p\\b.py"], false), Some("s1"));
        let t = begin(&st, "gitleaks", "C:\\p");
        st.record(t, &report("gitleaks", "C:\\p", Scope::Project, &["C:\\p\\a.py"], false), None);
        let d = st.dto(Vec::new(), |p| p.ends_with("a.py").then(|| "p/a.py".to_string()));
        assert_eq!(d.running, 0);
        assert_eq!(d.issues.sessions["s1"], 3);
        let a = d.issues.files.iter().find(|f| f.path.ends_with("a.py")).unwrap();
        assert_eq!((a.count, a.node_id.as_deref()), (3, Some("p/a.py")));
        // A clean re-run replaces the old findings of that tool and scope.
        let t = begin(&st, "ruff", "C:\\p");
        st.record(t, &report("ruff", "C:\\p", Scope::Files, &[], false), Some("s1"));
        let d = st.dto(Vec::new(), |_| None);
        assert!(!d.issues.sessions.contains_key("s1"));
        assert_eq!(d.issues.files.len(), 1, "only the gitleaks finding is left");
    }

    #[test]
    fn deleted_reports_take_their_flags_with_them() {
        let st = ToolsState::default();
        let t = begin(&st, "ruff", "C:\\p");
        st.record(t, &report("ruff", "C:\\p", Scope::Project, &["C:\\p\\a.py"], false), Some("s1"));
        let t = begin(&st, "gitleaks", "C:\\q");
        st.record(t, &report("gitleaks", "C:\\q", Scope::Project, &["C:\\q\\k.env"], false), None);
        st.forget("ruff", "c:/P", Scope::Project);
        let d = st.dto(Vec::new(), |_| None);
        assert_eq!(d.issues.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["C:\\q\\k.env"]);
        st.forget_all();
        let d = st.dto(Vec::new(), |_| None);
        assert!(d.issues.files.is_empty() && d.issues.sessions.is_empty());
    }

    #[test]
    fn failed_run_keeps_previous_findings_and_counter_goes_down() {
        let st = ToolsState::default();
        let t = begin(&st, "ruff", "C:\\p");
        st.record(t, &report("ruff", "C:\\p", Scope::Project, &["C:\\p\\a.py"], false), None);
        let t = begin(&st, "ruff", "C:\\p");
        st.record(t, &report("ruff", "C:\\p", Scope::Project, &[], true), None);
        let d = st.dto(Vec::new(), |_| None);
        assert_eq!(d.running, 0);
        assert!(d.scanning.is_empty(), "a failed run leaves the scanning list too");
        assert_eq!(d.issues.files.len(), 1);
        let t = begin(&st, "ruff", "C:\\p");
        st.job_aborted(t);
        let d = st.dto(Vec::new(), |_| None);
        assert_eq!((d.running, d.scanning.len()), (0, 0), "a crashed run is cleared from both");
    }

    #[test]
    fn scanning_lists_the_runs_being_executed() {
        let st = ToolsState::default();
        // An "All code folders" request: two jobs queued, executed one after the other.
        st.job_started();
        st.job_started();
        let (t1, _) = st.job_begin(&def("gitleaks"), Scope::All, Path::new("C:\\a"), 42);
        let d = st.dto(Vec::new(), |_| None);
        assert_eq!(d.running, 2);
        assert_eq!(
            d.scanning,
            vec![ActiveRun {
                tool_id: "gitleaks".into(),
                tool_name: "gitleaks".into(),
                root: "C:\\a".into(),
                scope: Scope::All,
                token: t1,
                started_ms: 42,
                timeout_secs: 600,
                progress: Progress::default(),
            }]
        );
        // Another tool on another folder at the same time.
        let t2 = begin(&st, "ruff", "C:\\b");
        assert_eq!(st.dto(Vec::new(), |_| None).scanning.len(), 2);
        st.record(t1, &report("gitleaks", "C:\\a", Scope::All, &["C:\\a\\k.env"], false), None);
        let (t3, _) = st.job_begin(&def("gitleaks"), Scope::All, Path::new("C:\\c"), 43);
        let d = st.dto(Vec::new(), |_| None);
        let roots: Vec<&str> = d.scanning.iter().map(|r| r.root.as_str()).collect();
        assert_eq!(roots, vec!["C:\\b", "C:\\c"], "the first job left, the next one of the sequence came in");
        st.job_aborted(t3);
        st.record(t2, &report("ruff", "C:\\b", Scope::Project, &[], false), None);
        let d = st.dto(Vec::new(), |_| None);
        assert_eq!((d.running, d.scanning.len()), (0, 0));
        // A token never given (or already cleared) changes nothing but the counter floor.
        st.job_aborted(99);
        assert_eq!(st.dto(Vec::new(), |_| None).running, 0);
    }

    #[test]
    fn tools_dto_serializes_scanning_in_camel_case() {
        let st = ToolsState::default();
        begin(&st, "gitleaks", "C:\\p");
        let v = serde_json::to_value(st.dto(Vec::new(), |_| None)).unwrap();
        assert_eq!(v["running"], 1);
        assert_eq!(v["scanning"][0]["toolId"], "gitleaks");
        assert_eq!(v["scanning"][0]["toolName"], "gitleaks");
        assert_eq!(v["scanning"][0]["root"], "C:\\p");
        assert_eq!(v["scanning"][0]["scope"], "project");
        assert_eq!(v["scanning"][0]["token"], 1);
        assert_eq!(v["scanning"][0]["startedMs"], 5);
        assert_eq!(v["scanning"][0]["timeoutSecs"], 600);
        assert_eq!(v["scanning"][0]["progress"], serde_json::json!({"step": 0, "steps": 0, "filesRead": 0, "current": null}));
    }

    #[test]
    fn progress_and_stop_by_token() {
        let st = ToolsState::default();
        st.job_started();
        let (t, flag) = st.job_begin(&def("gitleaks"), Scope::Project, Path::new("C:\\p"), 1);
        let p = Progress { step: 1, steps: 1, files_read: 12, current: Some("src\\a.rs".into()) };
        st.set_progress(t, p.clone());
        assert_eq!(st.active_runs()[0].progress, p);
        let v = serde_json::to_value(ToolProgressDto { runs: st.active_runs() }).unwrap();
        assert_eq!(v["runs"][0]["progress"]["filesRead"], 12);
        assert_eq!(v["runs"][0]["progress"]["current"], "src\\a.rs");
        st.stop(999);
        assert!(!flag.load(Ordering::Relaxed), "an unknown token is a no-op");
        st.stop(t);
        assert!(flag.load(Ordering::Relaxed));
        // A stopped run leaves the list and keeps the previous findings.
        let mut r = report("gitleaks", "C:\\p", Scope::Project, &[], false);
        r.stopped = true;
        st.record(t, &r, None);
        assert!(st.active_runs().is_empty());
        st.set_progress(t, Progress::default());
        st.stop(t);
        assert_eq!(st.dto(Vec::new(), |_| None).running, 0);
    }

    #[test]
    fn gitleaks_runs_at_trace_level_without_changing_the_preset() {
        let gl = def("gitleaks");
        let out = force_trace_log(gl.clone());
        let at = out.args.iter().position(|a| a == "--log-level").unwrap();
        assert_eq!(out.args[at + 1], "trace");
        assert_eq!(out.args.len(), gl.args.len(), "the value is replaced in place");
        assert_eq!(def("gitleaks").args[at + 1], "error", "the stored preset keeps its level");
        let mut bare = gl.clone();
        bare.args.retain(|a| a != "--log-level" && a != "error");
        let out = force_trace_log(bare.clone());
        assert_eq!(&out.args[out.args.len() - 2..], ["--log-level", "trace"], "added when absent");
        let mut dangling = bare.clone();
        dangling.args.push("--log-level".into());
        assert_eq!(force_trace_log(dangling).args.last().map(String::as_str), Some("trace"));
        let ruff = def("ruff");
        assert_eq!(force_trace_log(ruff.clone()), ruff, "other tools are untouched");
    }

    fn test_live() -> (tempfile::TempDir, Live) {
        use crate::live::{Core, Emit, Paths};
        struct NoEmit;
        impl Emit for NoEmit {
            fn graph(&self, _: &crate::commands::GraphDto) {}
            fn event(&self, _: &memcore_core::events::MemEvent) {}
            fn brain(&self, _: bool) {}
            fn health(&self, _: &crate::commands::HealthDto) {}
            fn tree(&self, _: &crate::commands::TreeDto) {}
            fn tree_diff(&self, _: &crate::commands::TreeDiffDto) {}
            fn code(&self, _: &crate::commands::CodeEventDto) {}
        }
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        let paths = Paths {
            projects,
            settings: tmp.path().join("settings.json"),
            data: tmp.path().join("data"),
            hook_exe: tmp.path().join("h.exe"),
            port: 0,
            import_from: None,
        };
        let (core, _) = Core::open(paths).unwrap();
        (tmp, Live::new(core, std::sync::Arc::new(NoEmit)))
    }

    #[test]
    fn scope_not_allowed_or_folder_unknown_is_refused() {
        let (tmp, live) = test_live();
        // cargo-audit is declared for Project and All only.
        let e = run_tool(&live, "cargo-audit", Scope::Files, Some("s1".into()), None).unwrap_err();
        assert!(e.contains("does not run on this scope"), "{e}");
        assert!(run_tool(&live, "nope", Scope::All, None, None).unwrap_err().contains("unknown tool"));
        let outside = tmp.path().join("elsewhere");
        let e = run_tool(&live, "ruff", Scope::Project, None, Some(outside.to_string_lossy().into_owned())).unwrap_err();
        assert!(e.contains("refused"), "{e}");
        assert!(run_tool(&live, "ruff", Scope::All, None, None).unwrap_err().contains("no code root"));
        assert!(run_tool(&live, "ruff", Scope::Files, Some("s1".into()), None).unwrap_err().contains("no file"));
        assert_eq!(state(&live).running, 0);
    }

    #[test]
    fn open_finding_refuses_outside_paths() {
        let (tmp, live) = test_live();
        let f = tmp.path().join("a.txt");
        std::fs::write(&f, "x").unwrap();
        let path = f.to_string_lossy().into_owned();
        let e = open_finding(&live, &path, 1, |_, _| Ok(())).unwrap_err();
        assert!(e.contains("refused"), "not in any root: {e}");
        live.tools.note_hook(&json!({"hook_event_name":"SessionStart","session_id":"s","cwd":tmp.path().to_string_lossy()}));
        let mut seen = None;
        open_finding(&live, &path, 7, |p, l| { seen = Some((p.to_string(), l)); Ok(()) }).unwrap();
        assert_eq!(seen, Some((path.clone(), 7)));
        assert!(open_finding(&live, &tmp.path().to_string_lossy(), 1, |_, _| Ok(())).unwrap_err().contains("not a file"));
    }

    #[test]
    fn parse_scope_names() {
        assert_eq!(parse_scope("files"), Ok(Scope::Files));
        assert_eq!(parse_scope("once"), Ok(Scope::Once));
        assert!(parse_scope("everything").is_err());
    }
}
