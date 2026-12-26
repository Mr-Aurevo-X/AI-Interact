//! Projects page, backend side: shows the last diagnosis written by the user's Doctor script (`doctor.report/2`) and can
//! start a new one. Nothing is read before the page asks for it. The parser is `memcore_core::doctor`; this module owns
//! the disk, the settings (`<data>/projects.json`) and the process.
//!
//! What may run: one PowerShell script, named in the settings by the user, with arguments fixed here. A report never
//! chooses a command, an argument or a path. The page is application-only (never served in browser mode).

use crate::live::{drive_is_absent, drive_is_local, log, now_ms, Live};
use memcore_core::codetree::is_link;
use memcore_core::doctor::{self, Report};
use memcore_core::toolrun::{run_tool_with, Progress};
use memcore_core::tools::{Format, Scope, ToolDef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MAX_TEXT: usize = 500;
/// More hidden folders are refused, never cut: the ones left out would be shown.
const MAX_HIDDEN: usize = 200;
/// `.json` files looked at in the folder of reports, and reports opened to find one that covers everything.
const MAX_LISTED: usize = 20_000;
const MAX_OPENED: usize = 60;
const TIMEOUT_SECS: u64 = 600;
/// The audit downloads advisories and builds dependency lists.
const AUDIT_TIMEOUT_SECS: u64 = 1_800;
const DEFAULT_STALE_HOURS: u32 = 24;
/// How long closing the application waits for the run to be over.
const QUIT_WAIT: Duration = Duration::from_secs(5);
/// Start of the names of the files of a run in progress, in our data folder.
const RUNNING: &str = "running-";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// The Doctor script (`.ps1`). Empty: reports can be read, none can be started.
    pub script: String,
    /// A folder of saved reports, or one report. Empty: only the runs started here are shown.
    pub reports: String,
    /// Folder names, or pieces of path, whose projects are never shown.
    pub hidden: Vec<String>,
    /// A report older than this is marked as outdated.
    pub stale_hours: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { script: String::new(), reports: String::new(), hidden: Vec::new(), stale_hours: DEFAULT_STALE_HOURS }
    }
}

/// What a run adds to the plain diagnosis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Ask GitHub for the last result of each workflow (network).
    pub ci: bool,
    /// Look for known flaws in the dependencies (network, slow).
    pub audit: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// idle | running | stopping | done | stopped | timed_out | failed
    pub state: &'static str,
    pub started_ms: i64,
    pub ended_ms: i64,
    pub options: Options,
    /// Why it failed: not_started | exit_code | no_report | the code of a report problem | not_saved
    pub error: Option<&'static str>,
    /// The line of the error output that says why, for the user to read. Only given by `get`.
    pub detail: Option<String>,
}

/// A report file that could not be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub file: String,
    pub modified_ms: i64,
    /// empty | invalid | other_version | other_kind | too_big | unreadable | narrow (readable, but about some projects only)
    pub problem: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at_ms: i64,
    pub config: Settings,
    /// ready | none | not_configured
    pub status: &'static str,
    /// settings_invalid | reports_missing | reports_refused
    pub problem: Option<&'static str>,
    /// Why a diagnosis cannot be started: script_none | script_missing | script_refused | unsupported
    pub cannot_run: Option<&'static str>,
    pub file: Option<String>,
    pub modified_ms: i64,
    pub report: Option<Report>,
    /// Newer files that are not shown: the report on the page is not the last one.
    pub skipped: Vec<Skipped>,
    pub run: Run,
}

// ---------------------------------------------------------------- settings

/// A path as it is copied (spaces and quotes around it out); `None` when it is too long to be one.
fn tidy(s: &str) -> Option<String> {
    let s = s.trim().trim_matches('"').trim();
    (s.chars().count() <= MAX_TEXT).then(|| s.to_string())
}

/// `None` when a value is too long or the hidden folders are too many: cutting them would show what must stay hidden.
fn normalize(mut s: Settings) -> Option<Settings> {
    s.script = tidy(&s.script)?;
    s.reports = tidy(&s.reports)?;
    s.hidden = s.hidden.iter().map(|h| tidy(h)).collect::<Option<Vec<_>>>()?;
    s.hidden.retain(|h| !h.is_empty());
    s.stale_hours = s.stale_hours.clamp(1, 24 * 90);
    (s.hidden.len() <= MAX_HIDDEN).then_some(s)
}

/// Missing = defaults; unreadable or invalid = `None` (left alone, reported).
fn load_settings(path: &Path) -> Option<Settings> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Settings::default()),
        Err(_) => return None,
        Ok(m) if is_link(&m) || !m.is_file() || m.len() > 64 << 10 => return None,
        Ok(_) => {}
    }
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Settings>(text.trim_start_matches('\u{feff}')).ok().and_then(normalize)
}

fn save_settings(path: &Path, s: &Settings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Applies the subset of `{script, reports, hidden, staleHours}` that `change` carries; `None` when a value has the wrong shape.
fn apply_change(cur: &Settings, change: &Value) -> Option<Settings> {
    let o = change.as_object()?;
    let mut s = cur.clone();
    if let Some(v) = o.get("script") {
        s.script = v.as_str()?.to_string();
    }
    if let Some(v) = o.get("reports") {
        s.reports = v.as_str()?.to_string();
    }
    if let Some(v) = o.get("hidden") {
        s.hidden = v.as_array()?.iter().map(|x| x.as_str().map(String::from)).collect::<Option<Vec<_>>>()?;
    }
    if let Some(v) = o.get("staleHours") {
        s.stale_hours = u32::try_from(v.as_u64()?).ok()?;
    }
    normalize(s)
}

// ---------------------------------------------------------------- paths

/// An absolute path on a local drive, links resolved: decided on the text first, so a network path is never touched.
/// The error says whether the path is only missing (an unplugged disk included) rather than refused.
fn resolve(raw: &str) -> Result<PathBuf, bool> {
    let drive = |s: &str| {
        let b = s.as_bytes();
        (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')).then(|| b[0] as char)
    };
    let local = |s: &str| drive(s).is_some_and(drive_is_local);
    if !local(raw) {
        return Err(drive(raw).is_some_and(drive_is_absent));
    }
    let canon = fs::canonicalize(raw).map_err(|e| e.kind() == std::io::ErrorKind::NotFound)?;
    let s = canon.to_string_lossy().into_owned();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    if local(&s) { Ok(PathBuf::from(s)) } else { Err(false) }
}

fn check_script(raw: &str) -> Result<PathBuf, &'static str> {
    if !cfg!(windows) {
        return Err("unsupported");
    }
    if raw.is_empty() {
        return Err("script_none");
    }
    let p = resolve(raw).map_err(|missing| if missing { "script_missing" } else { "script_refused" })?;
    let is_ps1 = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ps1"));
    // Braces would be read as placeholders by the runner.
    if !p.is_file() || !is_ps1 || p.to_string_lossy().contains(['{', '}']) {
        return Err("script_refused");
    }
    Ok(p)
}

fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// The whole command line. Fixed, except for the script (settings) and the output file (our data folder).
fn command(script: &Path, out: &Path, o: Options) -> ToolDef {
    let mut args: Vec<String> = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"].map(String::from).to_vec();
    args.push(script.to_string_lossy().into_owned());
    args.push("-Wide".into());
    if o.ci {
        args.push("-Ci".into());
    }
    if o.audit {
        args.push("-Audit".into());
    }
    args.push("-OutFile".into());
    args.push(out.to_string_lossy().into_owned());
    ToolDef {
        id: "project-diagnosis".into(),
        name: "Project diagnosis".into(),
        command: powershell().to_string_lossy().into_owned(),
        args,
        format: Format::Raw,
        scopes: vec![Scope::Once],
        timeout_secs: if o.audit { AUDIT_TIMEOUT_SECS } else { TIMEOUT_SECS },
        auto_run: false,
    }
}

// ---------------------------------------------------------------- reports on disk

struct Found {
    path: PathBuf,
    modified_ms: i64,
    size: u64,
}

fn found(path: PathBuf) -> Option<Found> {
    let m = fs::symlink_metadata(&path).ok()?;
    if is_link(&m) || !m.is_file() {
        return None;
    }
    let modified_ms = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    Some(Found { path, modified_ms, size: m.len() })
}

/// The reports the settings point at (one file, or the `.json` files right inside a folder).
fn listed(raw: &str) -> Result<Vec<Found>, &'static str> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let p = resolve(raw).map_err(|missing| if missing { "reports_missing" } else { "reports_refused" })?;
    if p.is_file() {
        return Ok(found(p).into_iter().collect());
    }
    let dir = fs::read_dir(&p).map_err(|_| "reports_missing")?;
    Ok(dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .take(MAX_LISTED)
        .filter_map(found)
        .collect())
}

fn read_report(f: &Found, hidden: &[String]) -> Result<Report, &'static str> {
    if f.size > doctor::MAX_BYTES {
        return Err("too_big");
    }
    let bytes = fs::read(&f.path).map_err(|_| "unreadable")?;
    doctor::parse(&bytes, hidden).map_err(|p| p.code())
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The newest report about everything, else the newest one; with the newer files left out and why. A file about
/// something else is only named when there is no report at all (the wrong file or folder was given).
fn pick(mut files: Vec<Found>, hidden: &[String]) -> (Option<(Found, Report)>, Vec<Skipped>) {
    files.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| b.path.cmp(&a.path)));
    let mut skipped: Vec<Skipped> = Vec::new();
    let mut other: Option<Skipped> = None;
    let mut narrow: Option<(Found, Report, usize)> = None;
    for f in files.into_iter().take(MAX_OPENED) {
        match read_report(&f, hidden) {
            Ok(r) if r.only.is_empty() => {
                if let Some((n, _, at)) = narrow {
                    skipped.insert(at, Skipped { file: name_of(&n.path), modified_ms: n.modified_ms, problem: "narrow" });
                }
                return (Some((f, r)), skipped);
            }
            Ok(r) => {
                if narrow.is_none() {
                    narrow = Some((f, r, skipped.len()));
                }
            }
            Err(problem) => {
                let s = Skipped { file: name_of(&f.path), modified_ms: f.modified_ms, problem };
                if problem == "other_kind" {
                    other.get_or_insert(s);
                } else {
                    skipped.push(s);
                }
            }
        }
    }
    match narrow {
        Some((f, r, newer)) => {
            skipped.truncate(newer);
            (Some((f, r)), skipped)
        }
        None => {
            if skipped.is_empty() {
                skipped.extend(other);
            }
            (None, skipped)
        }
    }
}

// ---------------------------------------------------------------- state

struct Shared {
    live: Live,
    run: Mutex<Run>,
    /// What the failed run said, as it said it. It may name a folder that is hidden, now or later: only `get` hands it out.
    said: Mutex<Option<String>>,
    /// Held while the settings file is read then written.
    config: Mutex<()>,
    stop: Mutex<Arc<AtomicBool>>,
}

#[derive(Clone)]
pub struct Projects(Arc<Shared>);

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Projects {
    pub fn new(live: Live) -> Projects {
        Projects(Arc::new(Shared {
            live,
            run: Mutex::new(Run { state: "idle", ..Run::default() }),
            said: Mutex::new(None),
            config: Mutex::new(()),
            stop: Mutex::new(Arc::new(AtomicBool::new(false))),
        }))
    }

    fn data(&self) -> PathBuf {
        self.0.live.lock().paths.data.clone()
    }

    fn settings_file(&self) -> PathBuf {
        self.data().join("projects.json")
    }

    fn folder(&self) -> PathBuf {
        self.data().join("projects")
    }

    /// Reads the settings and the newest report. Touches the disk: call it off the main thread.
    pub fn get(&self) -> Snapshot {
        let loaded = load_settings(&self.settings_file());
        let mut problem = loaded.is_none().then_some("settings_invalid");
        let config = loaded.unwrap_or_default();
        let mut files: Vec<Found> = found(self.folder().join("latest.json")).into_iter().collect();
        match listed(&config.reports) {
            Ok(more) => files.extend(more),
            Err(e) => problem = problem.or(Some(e)),
        }
        // With unreadable settings the hidden folders are unknown: showing a report could reveal one.
        if problem == Some("settings_invalid") {
            files.clear();
        }
        let (best, skipped) = pick(files, &config.hidden);
        let status = match &best {
            Some(_) => "ready",
            None if config.script.is_empty() && config.reports.is_empty() => "not_configured",
            None => "none",
        };
        let cannot_run = if problem == Some("settings_invalid") { Some("script_none") } else { check_script(&config.script).err() };
        let (file, modified_ms, report) = match best {
            Some((f, r)) => (Some(name_of(&f.path)), f.modified_ms, Some(r)),
            None => (None, 0, None),
        };
        let mut run = held(&self.0.run).clone();
        if run.state == "failed" && problem != Some("settings_invalid") {
            run.detail = held(&self.0.said).clone().filter(|d| !doctor::mentions(d, &config.hidden));
        }
        Snapshot { at_ms: now_ms(), config, status, problem, cannot_run, file, modified_ms, report, skipped, run }
    }

    /// Changes the settings; an invalid file is only replaced by a complete change (every field given).
    pub fn set(&self, change: Value) -> Result<Snapshot, String> {
        {
            let _one = held(&self.0.config);
            let path = self.settings_file();
            let full = ["script", "reports", "hidden"].iter().all(|k| change.get(k).is_some());
            let cur = match load_settings(&path) {
                Some(s) => s,
                None if full => Settings::default(),
                None => return Err("settings_invalid".into()),
            };
            let next = apply_change(&cur, &change).ok_or("bad_value")?;
            if !next.script.is_empty() && next.script != cur.script {
                check_script(&next.script)?;
            }
            if !next.reports.is_empty() && next.reports != cur.reports {
                listed(&next.reports)?;
            }
            save_settings(&path, &next)?;
        }
        Ok(self.get())
    }

    /// Starts a diagnosis on its own thread. One at a time.
    pub fn start(&self, options: Options) -> Result<Run, String> {
        let config = load_settings(&self.settings_file()).ok_or("settings_invalid")?;
        let script = check_script(&config.script)?;
        let folder = self.folder();
        fs::create_dir_all(&folder).map_err(|_| "not_saved")?;
        let stop = Arc::new(AtomicBool::new(false));
        let run = {
            let mut run = held(&self.0.run);
            if matches!(run.state, "running" | "stopping") {
                return Err("already_running".into());
            }
            *held(&self.0.stop) = stop.clone();
            *held(&self.0.said) = None;
            *run = Run { state: "running", started_ms: now_ms(), options, ..Run::default() };
            run.clone()
        };
        let me = self.clone();
        let started = run.started_ms;
        // A name of its own: a script left over from a closed application cannot pass its report off as this one.
        let out = folder.join(format!("{RUNNING}{started}.json"));
        let spawned = std::thread::Builder::new().name("project-diagnosis".into()).spawn(move || {
            let def = command(&script, &out, options);
            let guard = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute(&def, &folder, &out, started, &stop)));
            let (state, error, detail) = guard.unwrap_or(("failed", Some("not_started"), None));
            sweep(&folder);
            {
                let mut run = held(&me.0.run);
                *held(&me.0.said) = detail;
                *run = Run { state, ended_ms: now_ms(), error, ..run.clone() };
            }
            log(&format!("project diagnosis: {state}{}", error.map(|e| format!(" ({e})")).unwrap_or_default()));
            me.tell();
        });
        if spawned.is_err() {
            *held(&self.0.run) = Run { state: "failed", ended_ms: now_ms(), error: Some("not_started"), ..run };
            return Err("not_started".into());
        }
        self.tell();
        Ok(run)
    }

    /// Asks the running diagnosis to stop (its process and the ones it started are killed). The last report stays.
    pub fn stop(&self) -> Run {
        let mut run = held(&self.0.run);
        if run.state == "running" {
            held(&self.0.stop).store(true, Ordering::Relaxed);
            run.state = "stopping";
        }
        run.clone()
    }

    /// The application is closing: stops the run in progress and waits, a few seconds at most, until it is over. Otherwise
    /// the script would go on unseen, with no button to stop it.
    pub fn quit(&self) {
        let asked = Instant::now();
        if self.stop().state == "stopping" {
            while held(&self.0.run).state == "stopping" && asked.elapsed() < QUIT_WAIT {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn tell(&self) {
        self.0.live.emit_projects();
    }
}

type End = (&'static str, Option<&'static str>, Option<String>);

/// Runs the script, checks what it wrote, and only then replaces the last report.
fn execute(def: &ToolDef, folder: &Path, out: &Path, now: i64, stop: &AtomicBool) -> End {
    sweep(folder);
    let r = run_tool_with(def, Scope::Once, folder, &[], now, &|_: Progress| {}, stop);
    if r.stopped {
        return ("stopped", None, None);
    }
    if r.timed_out {
        return ("timed_out", None, None);
    }
    // Only the error output: the normal one is a table of projects, which may name a hidden one.
    let detail = r.raw.rsplit_once("\n[stderr]\n").and_then(|(_, e)| reason(e));
    let Some(f) = found(out.to_path_buf()) else {
        let why = if r.exit_code.is_none() { "not_started" } else if r.exit_code == Some(0) { "no_report" } else { "exit_code" };
        return ("failed", Some(why), r.error.as_deref().and_then(reason).or(detail));
    };
    // The script ends with 1 or 2 for reasons it explains in its report: the file decides, not the code.
    if let Err(problem) = read_report(&f, &[]) {
        return ("failed", Some(problem), detail);
    }
    if fs::rename(out, folder.join("latest.json")).is_err() {
        return ("failed", Some("not_saved"), None);
    }
    ("done", None, None)
}

/// Removes what a run writes before it is accepted: its report, and the draft a killed script leaves (`<report>.<pid>.tmp`).
fn sweep(folder: &Path) {
    for e in fs::read_dir(folder).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(RUNNING) && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// The line that says why, flat, short, without the name of the user's folder: the last one, or the first of an error
/// written by PowerShell (its last lines, which start with `+`, are only for programmers).
fn reason(s: &str) -> Option<String> {
    let mut lines = s.lines().map(str::trim).filter(|l| !l.is_empty());
    let line = if s.lines().any(|l| l.trim_start().starts_with("+ ")) { lines.next() } else { lines.next_back() }?;
    let mut line: String = line.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if let Some(home) = std::env::var("USERPROFILE").ok().filter(|h| h.len() > 3) {
        line = line.replace(&home, "%USERPROFILE%");
    }
    Some(line.chars().take(300).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{Core, Emit, Paths};
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    struct Count(Arc<AtomicUsize>);
    impl Emit for Count {
        fn graph(&self, _: &crate::commands::GraphDto) {}
        fn event(&self, _: &memcore_core::events::MemEvent) {}
        fn brain(&self, _: bool) {}
        fn health(&self, _: &crate::commands::HealthDto) {}
        fn tree(&self, _: &crate::commands::TreeDto) {}
        fn tree_diff(&self, _: &crate::commands::TreeDiffDto) {}
        fn code(&self, _: &crate::commands::CodeEventDto) {}
        fn projects(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn app() -> (tempfile::TempDir, Projects, Arc<AtomicUsize>) {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("claude");
        fs::create_dir_all(&projects).unwrap();
        let paths = Paths {
            projects,
            settings: tmp.path().join("settings.json"),
            data: tmp.path().join("data"),
            hook_exe: tmp.path().join("h.exe"),
            port: 0,
            import_from: None,
        };
        let (core, _) = Core::open(paths).unwrap();
        let told = Arc::new(AtomicUsize::new(0));
        (tmp, Projects::new(Live::new(core, Arc::new(Count(told.clone())))), told)
    }

    fn report(name: &str, only: &[&str]) -> String {
        json!({"Schema": "doctor.report/2", "GeneratedAt": "2026-01-31T18:00:00", "DurationMs": 1, "Scope": {"Only": only, "Wide": true, "Unknown": []}, "Complete": true,
            "Summary": {"Repos": 1, "Checks": 1, "Ok": 0, "Issue": 1, "Skipped": 0, "Unavailable": 0, "Error": 0, "High": 1, "Medium": 0, "Low": 0},
            "Repos": [{"Name": name, "Group": "App", "Rel": format!("apps/{name}"), "Wip": false,
                "Checks": [{"Id": "git", "State": "issue", "Severity": "high", "Evidence": "e", "Suggestion": "Remove-Item C:\\ -Recurse"}]}]})
        .to_string()
    }

    /// Writes a file dated `ago` seconds in the past.
    fn put(path: &Path, text: &str, ago: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        let f = fs::File::options().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(ago)).unwrap();
    }

    fn text(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn nothing_is_shown_or_startable_before_it_is_set() {
        let (_tmp, p, _) = app();
        let s = p.get();
        assert_eq!((s.status, s.problem, s.config.stale_hours, s.run.state), ("not_configured", None, 24, "idle"));
        assert_eq!(s.cannot_run, Some(if cfg!(windows) { "script_none" } else { "unsupported" }));
        assert!(p.start(Options::default()).is_err());
        assert_eq!(p.stop().state, "idle", "stopping nothing changes nothing");
        assert!(!p.settings_file().exists() && !p.folder().exists(), "reading writes nothing");
    }

    #[test]
    fn the_newest_full_report_wins_and_unreadable_newer_ones_are_named() {
        let (tmp, p, _) = app();
        let dir = tmp.path().join("reports");
        put(&dir.join("old.json"), &report("Old", &[]), 500);
        put(&dir.join("full.json"), &report("Full", &[]), 300);
        put(&dir.join("one.json"), &report("One", &["One"]), 200);
        put(&dir.join("cut.json"), &report("Cut", &[])[..80], 100);
        put(&dir.join("note.txt"), "not a report", 1);
        put(&dir.join("stock.json"), "{\"Schema\": \"fleet.inventory/1\"}", 1);
        put(&dir.join("sub").join("deep.json"), &report("Deep", &[]), 1);
        let s = p.set(json!({"reports": text(&dir)})).unwrap();
        assert_eq!((s.status, s.file.as_deref()), ("ready", Some("full.json")));
        assert_eq!(s.report.unwrap().repos[0].name, "Full");
        assert_eq!(s.skipped.iter().map(|x| (x.file.as_str(), x.problem)).collect::<Vec<_>>(), [("cut.json", "invalid"), ("one.json", "narrow")]);
        // Only narrow reports left: the newest one is shown, with its scope.
        fs::remove_file(dir.join("full.json")).unwrap();
        fs::remove_file(dir.join("old.json")).unwrap();
        let s = p.get();
        assert_eq!((s.file.as_deref(), s.report.unwrap().only), (Some("one.json"), vec!["One".to_string()]));
        // A single file can be named too, and one that disappears is said to be missing.
        let one = dir.join("one.json");
        assert_eq!(p.set(json!({"reports": format!("\"{}\"", text(&one))})).unwrap().status, "ready", "quotes of a copied path are fine");
        let wrong = p.set(json!({"reports": text(&dir.join("stock.json"))})).unwrap();
        assert_eq!((wrong.status, wrong.skipped[0].problem), ("none", "other_kind"), "the wrong file is named");
        p.set(json!({"reports": text(&one)})).unwrap();
        fs::remove_file(&one).unwrap();
        let s = p.get();
        assert_eq!((s.status, s.problem), ("none", Some("reports_missing")));
    }

    #[test]
    fn hidden_projects_and_settings_problems() {
        let (tmp, p, _) = app();
        let dir = tmp.path().join("reports");
        put(&dir.join("full.json"), &report("Interne", &[]), 10);
        let s = p.set(json!({"reports": text(&dir), "hidden": ["interne", ""], "staleHours": 0})).unwrap();
        assert_eq!((s.report.as_ref().unwrap().hidden, s.config.hidden.len(), s.config.stale_hours), (1, 1, 1));
        assert!(!serde_json::to_string(&s.report).unwrap().contains("Interne"));
        for (bad, why) in [
            (json!({"reports": 3}), "bad_value"),
            (json!([]), "bad_value"),
            (json!({"reports": "relative\\folder"}), "reports_refused"),
            (json!({"reports": "\\\\server\\share"}), "reports_refused"),
            (json!({"reports": text(&tmp.path().join("nope"))}), if cfg!(windows) { "reports_missing" } else { "reports_refused" }),
        ] {
            assert_eq!(p.set(bad.clone()).unwrap_err(), why, "{bad}");
        }
        assert_eq!(p.get().config.hidden, ["interne"], "a refused change changes nothing");
        // Too many hidden folders: refused, never cut (the ones left out would be shown).
        let many: Vec<String> = (0..=MAX_HIDDEN).map(|i| format!("h{i}")).collect();
        assert_eq!(p.set(json!({"hidden": many})).unwrap_err(), "bad_value");
        assert_eq!(p.set(json!({"hidden": ["x".repeat(MAX_TEXT + 1)]})).unwrap_err(), "bad_value");
        assert_eq!(p.get().config.hidden, ["interne"]);
        fs::write(p.settings_file(), json!({"reports": text(&dir), "hidden": many}).to_string()).unwrap();
        assert_eq!((p.get().problem, p.get().report.is_none()), (Some("settings_invalid"), true), "written by hand: same rule");
        // Unreadable settings: the hidden folders are unknown, so nothing is shown and nothing is overwritten by half.
        fs::write(p.settings_file(), "{ broken").unwrap();
        let s = p.get();
        assert_eq!((s.problem, s.report.is_none(), s.cannot_run), (Some("settings_invalid"), true, Some("script_none")));
        assert_eq!(p.set(json!({"staleHours": 5})).unwrap_err(), "settings_invalid");
        assert_eq!(fs::read_to_string(p.settings_file()).unwrap(), "{ broken");
        assert!(p.set(json!({"script": "", "reports": "", "hidden": []})).is_ok());
    }

    #[test]
    fn a_folder_full_of_other_files_still_gives_its_newest_report() {
        let (tmp, p, _) = app();
        let dir = tmp.path().join("reports");
        put(&dir.join("zz.json"), &report("Last", &[]), 1);
        for i in 0..2_100 {
            fs::write(dir.join(format!("a{i}.txt")), "").unwrap();
        }
        let s = p.set(json!({"reports": text(&dir)})).unwrap();
        assert_eq!((s.status, s.file.as_deref()), ("ready", Some("zz.json")));
    }

    #[test]
    #[cfg(windows)]
    fn an_unplugged_drive_is_missing_not_refused() {
        let (_tmp, p, _) = app();
        let Some(d) = ('D'..='Z').rev().find(|d| crate::live::drive_is_absent(*d)) else { return };
        assert_eq!(p.set(json!({"reports": format!("{d}:\\Reports")})).unwrap_err(), "reports_missing");
        assert_eq!(p.set(json!({"script": format!("{d}:\\Tools\\Doctor.ps1")})).unwrap_err(), "script_missing");
    }

    #[cfg(windows)]
    fn script(tmp: &Path, body: &str) -> String {
        let f = tmp.join("My Tools").join("Doctor.ps1");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, format!("param([switch]$Wide, [switch]$Ci, [switch]$Audit, [string]$OutFile)\r\n{body}")).unwrap();
        text(&f)
    }

    #[cfg(windows)]
    fn end(p: &Projects) -> Run {
        let t = Instant::now();
        loop {
            let r = p.get().run;
            if !matches!(r.state, "running" | "stopping") {
                return r;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "still {}", r.state);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_run_replaces_the_last_report_only_when_it_is_a_good_one() {
        let (tmp, p, told) = app();
        let good = tmp.path().join("good.txt");
        fs::write(&good, report("Atlas", &[])).unwrap();
        let copy = format!("if (-not $Wide) {{ exit 9 }}; Copy-Item -LiteralPath '{}' -Destination $OutFile; Set-Content -LiteralPath '{}' -Value \"$Ci $Audit\"", text(&good), text(&tmp.path().join("seen.txt")));
        p.set(json!({"script": script(tmp.path(), &copy)})).unwrap();
        let r = p.start(Options { ci: true, audit: false }).unwrap();
        assert_eq!((r.state, r.options.ci), ("running", true));
        assert_eq!(p.start(Options::default()).unwrap_err(), "already_running");
        let r = end(&p);
        assert_eq!((r.state, r.error, r.detail.as_deref()), ("done", None, None));
        assert!(r.ended_ms >= r.started_ms);
        assert_eq!(fs::read_to_string(tmp.path().join("seen.txt")).unwrap().trim(), "True False");
        let s = p.get();
        assert_eq!((s.status, s.file.as_deref(), s.report.unwrap().totals.high), ("ready", Some("latest.json"), 1));
        // The signal follows the new state: wait for it, then check that no other one comes.
        wait_for("the signal of the end", || told.load(Ordering::SeqCst) >= 2);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(told.load(Ordering::SeqCst), 2, "one signal at the start, one at the end");

        for (body, why, detail) in [
            ("exit 0", "no_report", None),
            ("[Console]::Error.WriteLine('git is missing'); exit 3", "exit_code", Some("git is missing")),
            ("Set-Content -LiteralPath \"$OutFile.12.tmp\" -Value 'x'; $ErrorActionPreference = 'Stop'; throw 'no luck today'", "exit_code", Some("no luck today")),
            ("Set-Content -LiteralPath $OutFile -Value '{\"Schema\": \"doctor.report/9\"}'", "other_version", None),
            ("Set-Content -LiteralPath $OutFile -Value '{\"Schema\": '; [Console]::Out.WriteLine('Atlas high')", "invalid", None),
        ] {
            script(tmp.path(), body);
            p.start(Options::default()).unwrap();
            let r = end(&p);
            assert_eq!((r.state, r.error, r.detail.as_deref()), ("failed", Some(why), detail), "{body}");
            let s = p.get();
            assert_eq!(s.report.unwrap().repos[0].name, "Atlas", "the last good report stays: {body}");
            let left: Vec<_> = fs::read_dir(p.folder()).unwrap().flatten().map(|e| name_of(&e.path())).collect();
            assert_eq!(left, ["latest.json"], "nothing left behind: {body}");
        }
        // An error that names a hidden folder is not repeated.
        p.set(json!({"hidden": ["Quiet"]})).unwrap();
        script(tmp.path(), "[Console]::Error.WriteLine('cannot read D:/quiet/x'); exit 3");
        p.start(Options::default()).unwrap();
        assert_eq!(end(&p).detail, None);
        // The list of today decides, not the one the run started with.
        p.set(json!({"hidden": []})).unwrap();
        assert_eq!(p.get().run.detail.as_deref(), Some("cannot read D:/quiet/x"));
        p.set(json!({"hidden": ["Quiet"]})).unwrap();
        assert_eq!((p.get().run.detail, p.stop().detail), (None, None));
    }

    #[cfg(windows)]
    fn wait_for(what: &str, mut cond: impl FnMut() -> bool) {
        let t = Instant::now();
        while !cond() {
            assert!(t.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A script that starts another program, which writes `begun` at once and `late` six seconds later.
    #[cfg(windows)]
    fn with_a_child(begun: &Path, late: &Path) -> String {
        format!("Start-Process -WindowStyle Hidden powershell -ArgumentList '-NoProfile','-Command',\"Set-Content '{}' x; Start-Sleep 6; Set-Content '{}' x\"; Start-Sleep 60", text(begun), text(late))
    }

    #[test]
    #[cfg(windows)]
    fn closing_the_application_ends_the_run() {
        let (tmp, p, _) = app();
        p.quit();
        let (begun, late) = (tmp.path().join("begun.txt"), tmp.path().join("late.txt"));
        p.set(json!({"script": script(tmp.path(), &with_a_child(&begun, &late))})).unwrap();
        p.start(Options::default()).unwrap();
        wait_for("the child", || begun.exists());
        let t = Instant::now();
        p.quit();
        assert_eq!(held(&p.0.run).state, "stopped", "over when the application goes on closing");
        assert!(t.elapsed() < QUIT_WAIT, "{:?}", t.elapsed());
        std::thread::sleep(Duration::from_secs(6));
        assert!(!late.exists(), "nothing goes on after the application");
    }

    #[test]
    #[cfg(windows)]
    fn a_run_can_be_stopped_with_what_it_started() {
        let (tmp, p, _) = app();
        let (begun, late) = (tmp.path().join("begun.txt"), tmp.path().join("late.txt"));
        p.set(json!({"script": script(tmp.path(), &with_a_child(&begun, &late))})).unwrap();
        p.start(Options::default()).unwrap();
        wait_for("the child", || begun.exists());
        let t = Instant::now();
        assert_eq!(p.stop().state, "stopping");
        assert_eq!(p.stop().state, "stopping", "asking twice is harmless");
        let r = end(&p);
        assert_eq!((r.state, r.error), ("stopped", None));
        assert!(t.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_secs(6));
        assert!(!late.exists(), "the process it started was killed too");
        assert_eq!(p.get().status, "none");
    }

    #[test]
    #[cfg(windows)]
    fn only_a_local_powershell_script_can_be_named() {
        let (tmp, p, _) = app();
        let ok = script(tmp.path(), "exit 0");
        let exe = tmp.path().join("tool.exe");
        fs::write(&exe, "x").unwrap();
        let odd = tmp.path().join("a{root}b.ps1");
        fs::write(&odd, "exit 0").unwrap();
        for (raw, why) in [
            (text(&exe), "script_refused"),
            (text(&odd), "script_refused"),
            (text(tmp.path()), "script_refused"),
            ("Doctor.ps1".into(), "script_refused"),
            ("\\\\server\\x\\Doctor.ps1".into(), "script_refused"),
            (text(&tmp.path().join("gone.ps1")), "script_missing"),
        ] {
            assert_eq!(p.set(json!({"script": raw})).unwrap_err(), why, "{raw}");
        }
        assert_eq!(p.set(json!({"script": ok.clone()})).unwrap().cannot_run, None);
        fs::remove_file(&ok).unwrap();
        assert_eq!(p.get().cannot_run, Some("script_missing"));
        assert_eq!(p.start(Options::default()).unwrap_err(), "script_missing");
        assert_eq!(p.get().run.state, "idle");
    }

    /// The real script on the real folders (it only reads them): `DOCTOR_SCRIPT=<path> cargo test -p ai-interact real_script -- --ignored --nocapture`.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn the_real_script_runs_and_its_report_is_shown_as_written() {
        let (_tmp, p, _) = app();
        assert_eq!(p.set(json!({"script": std::env::var("DOCTOR_SCRIPT").unwrap()})).unwrap().cannot_run, None);
        p.start(Options::default()).unwrap();
        let t = Instant::now();
        while p.get().run.state == "running" {
            assert!(t.elapsed() < Duration::from_secs(TIMEOUT_SECS));
            std::thread::sleep(Duration::from_millis(500));
        }
        let s = p.get();
        assert_eq!((s.run.state, s.run.error, s.status), ("done", None, "ready"));
        let raw: Value = serde_json::from_str(fs::read_to_string(p.folder().join("latest.json")).unwrap().trim_start_matches('\u{feff}')).unwrap();
        let r = s.report.unwrap();
        for (k, n) in [("Repos", r.totals.repos), ("Checks", r.totals.checks), ("Ok", r.totals.ok), ("Issue", r.totals.issue), ("Skipped", r.totals.skipped), ("High", r.totals.high), ("Medium", r.totals.medium), ("Low", r.totals.low)] {
            assert_eq!(raw["Summary"][k].as_u64().unwrap() as usize, n, "{k}");
        }
        assert_eq!(raw["Complete"].as_bool().unwrap(), r.complete, "{:?}", r.gaps);
        println!("{:?} in {} ms, gaps {:?}", r.totals, s.run.ended_ms - s.run.started_ms, r.gaps);
    }

    #[test]
    fn the_command_line_is_fixed_and_holds_nothing_from_a_report() {
        let def = command(Path::new(r"D:\My Tools\Doctor.ps1"), Path::new(r"D:\data\running.json"), Options { ci: false, audit: true });
        assert!(def.command.ends_with("powershell.exe") && Path::new(&def.command).components().count() > 3, "a full path: {}", def.command);
        assert_eq!(def.args, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", r"D:\My Tools\Doctor.ps1", "-Wide", "-Audit", "-OutFile", r"D:\data\running.json"]);
        assert_eq!(def.timeout_secs, AUDIT_TIMEOUT_SECS);
        assert_eq!(command(Path::new("a"), Path::new("b"), Options::default()).args[6..], ["-Wide", "-OutFile", "b"]);
    }
}
