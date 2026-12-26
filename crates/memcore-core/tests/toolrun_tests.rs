use memcore_core::toolrun::run_tool;
use memcore_core::tools::{Format, Scope, ToolDef};
use std::path::Path;

fn ps(script: &str, timeout: u64) -> ToolDef {
    ToolDef {
        id: "t".into(),
        name: "t".into(),
        command: "powershell".into(),
        args: vec!["-NoProfile".into(), "-Command".into(), script.into()],
        format: Format::Raw,
        timeout_secs: timeout,
        ..ToolDef::default()
    }
}

#[test]
fn missing_command_gives_error_report() {
    let def = ToolDef { id: "x".into(), name: "x".into(), command: "definitely-not-a-tool-xyz".into(), ..ToolDef::default() };
    let r = run_tool(&def, Scope::Project, Path::new("."), &[], 1);
    assert!(r.error.unwrap().contains("cannot start"));
    assert!(r.findings.is_empty());
}

#[test]
fn timeout_kills_and_flags() {
    let r = run_tool(&ps("Start-Sleep 20", 1), Scope::Project, Path::new("."), &[], 1);
    assert!(r.timed_out);
    assert!(r.duration_ms < 10_000, "{}", r.duration_ms);
}

#[test]
fn raw_format_captures_output() {
    let r = run_tool(&ps("Write-Output hello-raw", 30), Scope::Project, Path::new("."), &[], 1);
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.raw.contains("hello-raw"), "{}", r.raw);
    assert_eq!(r.exit_code, Some(0));
}

#[test]
fn bad_json_from_a_parsed_tool_is_an_error() {
    let mut def = ps("Write-Output 'not json'", 30);
    def.format = Format::Ruff;
    let r = run_tool(&def, Scope::Project, Path::new("."), &[], 1);
    assert!(r.error.unwrap().contains("unreadable report"));
}

#[cfg(windows)]
#[test]
fn stop_ends_a_long_process_quickly() {
    use memcore_core::toolrun::run_tool_with;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let def = ToolDef {
        id: "p".into(),
        name: "p".into(),
        command: "powershell.exe".into(),
        args: vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), "Start-Sleep -Seconds 30".into()],
        format: Format::Raw,
        timeout_secs: 120,
        ..ToolDef::default()
    };
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        flag.store(true, Ordering::Relaxed);
    });
    let t0 = std::time::Instant::now();
    let r = run_tool_with(&def, Scope::Project, Path::new("."), &[], 1, &|_| {}, &stop);
    assert!(r.stopped, "{r:?}");
    assert!(!r.timed_out && r.error.is_none());
    assert!(!r.summary().failed, "a stop is not a failure");
    assert!(t0.elapsed() < std::time::Duration::from_secs(8), "{:?}", t0.elapsed());
}

#[cfg(windows)]
#[test]
fn a_program_left_behind_does_not_hold_the_run() {
    // `ping` keeps the output of PowerShell open long after PowerShell is over.
    let r = run_tool(&ps("Write-Output kept; Start-Process -NoNewWindow ping -ArgumentList '-n','40','127.0.0.1'", 120), Scope::Project, Path::new("."), &[], 1);
    assert!(r.duration_ms < 25_000, "{}", r.duration_ms);
    assert!(r.raw.contains("kept"), "what was written is not lost: {}", r.raw);
    assert_eq!((r.exit_code, r.timed_out, r.error), (Some(0), false, None));
}

#[cfg(windows)]
#[test]
fn accents_of_an_error_survive() {
    // PowerShell 5.1 writes to a pipe in the code page of the console, not in UTF-8.
    let r = run_tool(&ps("[Console]::Error.WriteLine('acc' + [char]0xE8 + 's refus' + [char]0xE9)", 60), Scope::Project, Path::new("."), &[], 1);
    assert!(r.raw.contains("acc\u{e8}s refus\u{e9}"), "{}", r.raw);
    let utf8 = run_tool(&ps("[Console]::OutputEncoding = [Text.Encoding]::UTF8; [Console]::Error.WriteLine('acc' + [char]0xE8 + 's')", 60), Scope::Project, Path::new("."), &[], 1);
    assert!(utf8.raw.contains("acc\u{e8}s"), "{}", utf8.raw);
}

#[test]
fn stop_set_before_the_run_starts_nothing() {
    use memcore_core::toolrun::run_tool_with;
    let stop = std::sync::atomic::AtomicBool::new(true);
    let r = run_tool_with(&ps("Write-Output x", 30), Scope::Project, Path::new("."), &[], 1, &|_| {}, &stop);
    assert!(r.stopped && r.raw.trim().is_empty() && r.exit_code.is_none());
}

#[test]
fn progress_reports_each_process_of_a_multi_file_run() {
    use memcore_core::toolrun::{run_tool_with, Progress};
    use std::cell::RefCell;
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<std::path::PathBuf> = (0..3).map(|i| {
        let f = dir.path().join(format!("f{i}.txt"));
        std::fs::write(&f, "x").unwrap();
        f
    }).collect();
    // One process per file ({target}).
    let def = ToolDef {
        id: "e".into(),
        name: "e".into(),
        command: "powershell".into(),
        args: vec!["-NoProfile".into(), "-Command".into(), "Write-Output {target}".into()],
        format: Format::Raw,
        scopes: vec![Scope::Files],
        timeout_secs: 60,
        ..ToolDef::default()
    };
    let seen: RefCell<Vec<Progress>> = RefCell::new(Vec::new());
    let stop = std::sync::atomic::AtomicBool::new(false);
    let r = run_tool_with(&def, Scope::Files, dir.path(), &files, 1, &|p| seen.borrow_mut().push(p), &stop);
    assert!(r.error.is_none() && !r.stopped, "{r:?}");
    let seen = seen.into_inner();
    let steps: Vec<(usize, usize)> = seen.iter().map(|p| (p.step, p.steps)).collect();
    assert_eq!(steps, vec![(1, 3), (2, 3), (3, 3)], "one call at each process start, nothing else for a quiet tool");
    assert!(seen.iter().all(|p| p.files_read == 0 && p.current.is_none()));
}

#[test]
fn gitleaks_error_output_is_counted_never_kept() {
    use memcore_core::toolrun::{run_tool_with, Progress};
    use std::cell::RefCell;
    // A fake gitleaks: trace lines on stderr (one with a secret-looking value), an empty report on stdout.
    let script = "[Console]::Error.WriteLine('1:00AM TRC scanning path path=\"a\\\\x.js\"'); \
                  [Console]::Error.WriteLine('1:00AM TRC scanning path path=\"b.py\"'); \
                  [Console]::Error.WriteLine('1:00AM DBG secret AKIAFAKEFAKEFAKE'); \
                  Start-Sleep -Milliseconds 400; Write-Output '[]'";
    let mut def = ps(script, 60);
    def.format = Format::Gitleaks;
    let seen: RefCell<Vec<Progress>> = RefCell::new(Vec::new());
    let stop = std::sync::atomic::AtomicBool::new(false);
    let r = run_tool_with(&def, Scope::Project, Path::new("."), &[], 1, &|p| seen.borrow_mut().push(p), &stop);
    assert!(r.error.is_none(), "{r:?}");
    let last = seen.into_inner().pop().unwrap();
    assert_eq!(last.files_read, 2);
    assert_eq!(last.current.as_deref(), Some("b.py"));
    let saved = serde_json::to_string(&r).unwrap();
    assert!(!saved.contains("AKIAFAKE"), "{saved}");
}
