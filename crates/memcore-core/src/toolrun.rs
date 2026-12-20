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

fn drain(mut r: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.read_to_end(&mut buf);
        let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
    });
    rx
}

/// Reads the error output line by line. gitleaks: only the scanned path of trace lines is used, nothing is
/// kept (its output may hold secrets). Other tools: kept up to `MAX_RAW` bytes, the rest is read and dropped.
fn drain_err(r: impl Read + Send + 'static, gitleaks: bool, seen: Arc<Mutex<Seen>>) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(r);
        let mut line = Vec::new();
        let mut kept: Vec<u8> = Vec::new();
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
            } else if kept.len() <= MAX_RAW {
                kept.extend_from_slice(&line);
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&kept).into_owned());
    });
    rx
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
    // A finished process closes its pipes; a killed one may leave them to a grandchild: wait a little only.
    let (stdout, stderr) = if timed_out || stopped {
        (out.recv_timeout(DRAIN_GRACE).unwrap_or_default(), err.recv_timeout(DRAIN_GRACE).unwrap_or_default())
    } else {
        (out.recv().unwrap_or_default(), err.recv().unwrap_or_default())
    };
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
