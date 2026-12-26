//! Runs a configured tool: one process per argv list from `tools::build_runs`, no shell, output
//! captured on threads, killed at the timeout or when the user stops it. Progress (process index, files
//! read by gitleaks) is reported to a callback. Blocking: callers run it off the UI thread.
use crate::tools::{build_runs, gitleaks_scanned_path, parse_report, report_id, truncate_raw, Finding, Format, Report, Scope, ToolDef, MAX_RAW};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Progress callbacks at most this often (plus one at each process start).
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// How long the output threads are waited for once the process is killed (a grandchild may hold the pipes).
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// The same after a normal end: long enough to read what is left on a slow computer.
const LEFT_BEHIND_GRACE: Duration = Duration::from_secs(10);

/// Where a run is: process `step` of `steps` (1-based), files read so far and the last one (gitleaks only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub step: usize,
    pub steps: usize,
    pub files_read: u64,
    pub current: Option<String>,
}

/// Shared between the error-output thread and the wait loop.
#[derive(Default)]
struct Seen {
    files_read: u64,
    current: Option<String>,
    dirty: bool,
}

struct Outcome {
    stdout: String,
    stderr: String,
    code: Option<i32>,
    timed_out: bool,
    stopped: bool,
}

/// What a pipe gave so far. `closed` disconnects when nothing more can come.
struct Pipe {
    /// `None` once taken: what comes later is read and dropped.
    text: Arc<Mutex<Option<Vec<u8>>>>,
    closed: mpsc::Receiver<()>,
}

impl Pipe {
    /// The output, once the pipe is closed or at `until`: a process left behind may hold it for hours.
    fn take(self, until: Instant) -> Vec<u8> {
        let _ = self.closed.recv_timeout(until.saturating_duration_since(Instant::now()));
        self.text.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default()
    }
}

fn drain(mut r: impl Read + Send + 'static) -> Pipe {
    let (tx, closed) = mpsc::channel::<()>();
    let text = Arc::new(Mutex::new(Some(Vec::new())));
    let kept = text.clone();
    std::thread::spawn(move || {
        let _open = tx;
        let mut buf = [0u8; 16 << 10];
        loop {
            match r.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Some(t) = kept.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                        t.extend_from_slice(&buf[..n]);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    Pipe { text, closed }
}

/// A line as its program wrote it: UTF-8, else the code page of the Windows consoles (PowerShell 5.1 on a pipe).
fn console_text(line: &[u8]) -> String {
    match std::str::from_utf8(line) {
        Ok(s) => s.to_string(),
        Err(_) => from_console_page(line).unwrap_or_else(|| String::from_utf8_lossy(line).into_owned()),
    }
}

#[cfg(windows)]
fn from_console_page(b: &[u8]) -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn MultiByteToWideChar(page: u32, flags: u32, src: *const u8, len: i32, out: *mut u16, size: i32) -> i32;
    }
    const CP_OEMCP: u32 = 1;
    let len = i32::try_from(b.len()).ok()?;
    // SAFETY: both calls get pointers with the exact lengths of live buffers; a null output with size 0 only asks for the size.
    let size = unsafe { MultiByteToWideChar(CP_OEMCP, 0, b.as_ptr(), len, std::ptr::null_mut(), 0) };
    let mut out = vec![0u16; usize::try_from(size).ok().filter(|n| *n > 0)?];
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, b.as_ptr(), len, out.as_mut_ptr(), size) };
    out.truncate(usize::try_from(n).ok().filter(|n| *n > 0)?);
    Some(String::from_utf16_lossy(&out))
}

#[cfg(not(windows))]
fn from_console_page(_b: &[u8]) -> Option<String> {
    None
}

/// Reads the error output line by line. gitleaks: only the scanned path of trace lines is used, nothing is
/// kept (its output may hold secrets). Other tools: kept up to `MAX_RAW` bytes, the rest is read and dropped.
fn drain_err(r: impl Read + Send + 'static, gitleaks: bool, seen: Arc<Mutex<Seen>>) -> Pipe {
    let (tx, closed) = mpsc::channel::<()>();
    let text = Arc::new(Mutex::new(Some(Vec::new())));
    let out = text.clone();
    std::thread::spawn(move || {
        let _open = tx;
        let mut reader = BufReader::new(r);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if gitleaks {
                if let Some(p) = gitleaks_scanned_path(&String::from_utf8_lossy(&line)) {
                    let mut s = seen.lock().unwrap_or_else(|e| e.into_inner());
                    s.files_read += 1;
                    s.current = Some(p);
                    s.dirty = true;
                }
            } else if let Some(kept) = out.lock().unwrap_or_else(|e| e.into_inner()).as_mut().filter(|k| k.len() <= MAX_RAW) {
                kept.extend_from_slice(console_text(&line).as_bytes());
            }
        }
    });
    Pipe { text, closed }
}

/// Kills the process and, on Windows, the processes it started (`taskkill /T`, no shell).
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let exe = std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32").join("taskkill.exe"))
            .unwrap_or_else(|| PathBuf::from("taskkill.exe"));
        let _ = Command::new(exe)
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct Ctx<'a> {
    deadline: Instant,
    stop: &'a AtomicBool,
    seen: Arc<Mutex<Seen>>,
    progress: Progress,
    on_progress: &'a dyn Fn(Progress),
    last_sent: Instant,
}

impl Ctx<'_> {
    /// Sends the progress when the error-output thread saw something new and enough time has passed.
    fn maybe_send(&mut self, force: bool) {
        let mut s = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if !force && !(s.dirty && self.last_sent.elapsed() >= PROGRESS_EVERY) {
            return;
        }
        s.dirty = false;
        self.progress.files_read = s.files_read;
        self.progress.current = s.current.clone();
        drop(s);
        self.last_sent = Instant::now();
        (self.on_progress)(self.progress.clone());
    }
}

fn run_one(command: &str, argv: &[String], cwd: &Path, gitleaks: bool, ctx: &mut Ctx) -> Result<Outcome, String> {
    let mut cmd = Command::new(command);
    cmd.args(argv).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start {command}: {e}"))?;
    let out = drain(child.stdout.take().ok_or("no stdout")?);
    let err = drain_err(child.stderr.take().ok_or("no stderr")?, gitleaks, ctx.seen.clone());
    let (code, timed_out, stopped) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.code(), false, false),
            Ok(None) if ctx.stop.load(Ordering::Relaxed) => {
                kill_tree(&mut child);
                break (None, false, true);
            }
            Ok(None) if Instant::now() >= ctx.deadline => {
                kill_tree(&mut child);
                break (None, true, false);
            }
            Ok(None) => {
                ctx.maybe_send(false);
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("cannot wait for {command}: {e}")),
        }
    };
    // A finished process closes its pipes, unless something it started goes on and holds them: never wait for that one.
    let until = Instant::now() + if timed_out || stopped { DRAIN_GRACE } else { LEFT_BEHIND_GRACE };
    let (stdout, stderr) = (String::from_utf8_lossy(&out.take(until)).into_owned(), String::from_utf8_lossy(&err.take(until)).into_owned());
    ctx.maybe_send(false);
    Ok(Outcome { stdout, stderr, code, timed_out, stopped })
}

/// Runs `def` for `scope` on `root` (and `files` for the `Files` scope). No progress, never stopped.
pub fn run_tool(def: &ToolDef, scope: Scope, root: &Path, files: &[PathBuf], now_ms: i64) -> Report {
    run_tool_with(def, scope, root, files, now_ms, &|_| {}, &AtomicBool::new(false))
}

/// [`run_tool`] with progress reports and a stop flag: when `stop` is set, the running process is killed,
/// the remaining ones are not started and the report is marked `stopped`.
pub fn run_tool_with(
    def: &ToolDef,
    scope: Scope,
    root: &Path,
    files: &[PathBuf],
    now_ms: i64,
    on_progress: &dyn Fn(Progress),
    stop: &AtomicBool,
) -> Report {
    let started = Instant::now();
    let mut report = Report {
        id: report_id(now_ms, &def.id),
        tool_id: def.id.clone(),
        tool_name: def.name.clone(),
        scope,
        root: root.to_string_lossy().into_owned(),
        started_ms: now_ms,
        duration_ms: 0,
        exit_code: None,
        timed_out: false,
        stopped: false,
        error: None,
        findings: Vec::new(),
        raw: String::new(),
    };
    let runs = build_runs(def, scope, root, files);
    if runs.is_empty() {
        report.error = Some("nothing to scan".into());
    }
    let mut ctx = Ctx {
        deadline: started + Duration::from_secs(def.timeout_secs.max(1)),
        stop,
        seen: Arc::new(Mutex::new(Seen::default())),
        progress: Progress { step: 0, steps: runs.len(), files_read: 0, current: None },
        on_progress,
        last_sent: started,
    };
    let gitleaks = def.format == Format::Gitleaks;
    let (mut raw, mut stderr_all): (String, String) = (String::new(), String::new());
    let mut findings: Vec<Finding> = Vec::new();
    for (i, argv) in runs.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            report.stopped = true;
            break;
        }
        ctx.progress.step = i + 1;
        ctx.maybe_send(true);
        match run_one(&def.command, argv, root, gitleaks, &mut ctx) {
            Err(e) => {
                report.error = Some(e);
                break;
            }
            Ok(o) => {
                report.exit_code = o.code;
                if o.stopped {
                    report.stopped = true;
                    break;
                }
                if o.timed_out {
                    report.timed_out = true;
                    break;
                }
                match def.format {
                    Format::Raw => raw.push_str(&o.stdout),
                    f => match parse_report(f, &o.stdout, root) {
                        Ok(mut v) => findings.append(&mut v),
                        Err(e) => {
                            report.error = Some(e);
                            break;
                        }
                    },
                }
                if stderr_all.len() <= MAX_RAW {
                    stderr_all.push_str(&o.stderr);
                }
            }
        }
    }
    report.findings = findings;
    // A tool that printed nothing usable explains itself on stderr. Never for gitleaks (secrets).
    if def.format == Format::Raw {
        if !stderr_all.trim().is_empty() {
            raw.push_str("\n[stderr]\n");
            raw.push_str(&stderr_all);
        }
        report.raw = truncate_raw(&raw);
    } else if report.error.is_some() && !gitleaks {
        report.raw = truncate_raw(&stderr_all);
    }
    report.duration_ms = started.elapsed().as_millis() as u64;
    report
}
