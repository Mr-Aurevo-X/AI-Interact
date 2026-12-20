use memcore_core::tools::*;
use std::path::{Path, PathBuf};

fn report(id_ms: i64, findings: Vec<Finding>) -> Report {
    Report {
        id: report_id(id_ms, "gitleaks"),
        tool_id: "gitleaks".into(),
        tool_name: "gitleaks".into(),
        scope: Scope::Project,
        root: "C:\\p".into(),
        started_ms: id_ms,
        duration_ms: 5,
        exit_code: Some(0),
        timed_out: false,
        stopped: false,
        error: None,
        findings,
        raw: String::new(),
    }
}

#[test]
fn gitleaks_findings_drop_secret_values() {
    let json = r#"[{"RuleID":"aws-access-token","Description":"AWS key","StartLine":3,"EndLine":3,
      "Match":"key = AKIAIOSFODNN7EXAMPLE","Secret":"AKIAIOSFODNN7EXAMPLE","Line":"key = AKIAIOSFODNN7EXAMPLE",
      "File":"src/a.py","Fingerprint":"src/a.py:aws-access-token:3"}]"#;
    let f = parse_report(Format::Gitleaks, json, Path::new("C:\\p")).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].line, f[0].rule.as_str()), (3, "aws-access-token"));
    assert_eq!(f[0].file, "C:\\p\\src\\a.py");
    let saved = serde_json::to_string(&report(1, f)).unwrap();
    assert!(!saved.contains("AKIAIOSFODNN7EXAMPLE"), "{saved}");
}

#[test]
fn ruff_json_parsed() {
    let json = r#"[{"code":"F401","message":"`os` imported but unused","filename":"C:\\p\\a.py","location":{"row":7,"column":8}}]"#;
    let f = parse_report(Format::Ruff, json, Path::new("C:\\p")).unwrap();
    assert_eq!(f, vec![Finding { file: "C:\\p\\a.py".into(), line: 7, rule: "F401".into(), message: "`os` imported but unused".into() }]);
}

#[test]
fn cargo_audit_json_parsed() {
    let json = r#"{"vulnerabilities":{"found":true,"count":1,"list":[{"advisory":{"id":"RUSTSEC-2020-0001","title":"Bad thing"},"package":{"name":"foo","version":"1.0.0"}}]},
      "warnings":{"unmaintained":[{"advisory":null,"package":{"name":"bar","version":"0.2.0"}}]}}"#;
    let f = parse_report(Format::CargoAudit, json, Path::new("C:\\p")).unwrap();
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].rule, "RUSTSEC-2020-0001");
    assert_eq!(f[0].file, "C:\\p\\Cargo.lock");
    assert_eq!(f[0].message, "foo 1.0.0: Bad thing");
    assert_eq!(f[1].rule, "warning");
}

#[test]
fn garbage_json_is_an_error_and_empty_is_clean() {
    assert!(parse_report(Format::Ruff, "not json", Path::new("C:\\p")).is_err());
    assert!(parse_report(Format::Gitleaks, "{}", Path::new("C:\\p")).is_err());
    assert_eq!(parse_report(Format::Gitleaks, "  ", Path::new("C:\\p")).unwrap(), vec![]);
}

#[test]
fn build_runs_target_per_file_and_targets_together() {
    let p = presets();
    let gl = p.iter().find(|t| t.id == "gitleaks").unwrap();
    let ruff = p.iter().find(|t| t.id == "ruff").unwrap();
    let files = vec![PathBuf::from("C:\\p\\a b.py"), PathBuf::from("C:\\p\\c.py")];
    let runs = build_runs(gl, Scope::Files, Path::new("C:\\p"), &files);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0][1], "C:\\p\\a b.py", "a path with a space stays one argument");
    let one = build_runs(ruff, Scope::Files, Path::new("C:\\p"), &files);
    assert_eq!(one.len(), 1);
    assert_eq!(&one[0][one[0].len() - 2..], &["C:\\p\\a b.py", "C:\\p\\c.py"]);
    let proj = build_runs(ruff, Scope::Project, Path::new("C:\\p"), &files);
    assert_eq!(proj[0].last().unwrap(), "C:\\p");
    assert!(build_runs(ruff, Scope::Files, Path::new("C:\\p"), &[]).is_empty());
}

#[test]
fn unsafe_arg_paths_rejected() {
    assert!(!is_safe_arg_path("--config=evil"));
    assert!(!is_safe_arg_path(""));
    assert!(is_safe_arg_path("C:\\p\\a.py"));
    let gl = &presets()[0];
    let runs = build_runs(gl, Scope::Files, Path::new("C:\\p"), &[PathBuf::from("-x"), PathBuf::from("C:\\p\\ok.py")]);
    assert_eq!(runs.len(), 1);
}

#[test]
fn sanitize_tools_clamps_and_dedups() {
    let mk = |id: &str, name: &str, cmd: &str, t: u64| ToolDef { id: id.into(), name: name.into(), command: cmd.into(), timeout_secs: t, ..ToolDef::default() };
    let out = sanitize_tools(vec![mk("a", "A", "x", 99999), mk("a", "A2", "y", 0), mk("", "No cmd", "  ", 5), mk("", "My Tool!", "z", 5)]);
    assert_eq!(out.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "a-2", "my-tool-"]);
    assert_eq!((out[0].timeout_secs, out[1].timeout_secs), (1800, 1));
}

#[test]
fn report_store_roundtrip_and_prune() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..(KEEP_REPORTS as i64 + 1) {
        save_report(dir.path(), &report(1000 + i, vec![])).unwrap();
    }
    let list = list_reports(dir.path());
    assert_eq!(list.len(), KEEP_REPORTS);
    assert_eq!(list[0].started_ms, 1000 + KEEP_REPORTS as i64);
    let one = report(5000, vec![Finding { file: "f".into(), line: 2, rule: "r".into(), message: "m".into() }]);
    save_report(dir.path(), &one).unwrap();
    assert_eq!(load_report(dir.path(), &one.id), Some(one.clone()));
    assert_eq!(load_report(dir.path(), "..\\evil"), None);
    let s = list_reports(dir.path()).into_iter().find(|s| s.id == one.id).unwrap();
    let file = dir.path().join(format!("{}.json", one.id));
    assert_eq!(Path::new(&s.path), std::path::absolute(&file).unwrap(), "the summary names its report file");
    assert!(Path::new(&s.path).is_absolute() && Path::new(&s.path).is_file());
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["path"], s.path.as_str());
    assert_eq!(v["stopped"], false);
}

#[test]
fn old_report_without_stopped_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = serde_json::to_value(report(7000, vec![])).unwrap();
    v.as_object_mut().unwrap().remove("stopped");
    std::fs::write(dir.path().join("7000-gitleaks.json"), v.to_string()).unwrap();
    let r = load_report(dir.path(), "7000-gitleaks").expect("an old report loads");
    assert!(!r.stopped);
    assert_eq!(list_reports(dir.path()).len(), 1);
}

#[test]
fn a_stopped_run_is_not_a_failure() {
    let mut r = report(1, vec![]);
    r.stopped = true;
    let s = r.summary();
    assert!(s.stopped && !s.failed);
    r.timed_out = true;
    assert!(r.summary().failed);
}

#[test]
fn gitleaks_trace_line_gives_the_scanned_path() {
    let line = "\x1b[90m10:37AM\x1b[0m \x1b[34mTRC\x1b[0m scanning path \x1b[36mpath=\x1b[0m\"ui\\\\column.js\"\n";
    assert_eq!(gitleaks_scanned_path(line).as_deref(), Some("ui\\column.js"));
    assert_eq!(gitleaks_scanned_path("10:37AM TRC scanning path path=\"a b/\\\"q\\\".txt\"").as_deref(), Some("a b/\"q\".txt"));
    assert_eq!(gitleaks_scanned_path("\x1b[90m10:37AM\x1b[0m \x1b[33mDBG\x1b[0m skipping file: global allowlist \x1b[36mpath=\x1b[0m\"x.png\""), None);
    assert_eq!(gitleaks_scanned_path("10:37AM WRN leaks found: 3"), None);
    assert_eq!(gitleaks_scanned_path("TRC scanning path path=\"unterminated"), None);
}

#[test]
fn reports_can_be_deleted_one_or_all() {
    let dir = tempfile::tempdir().unwrap();
    let a = report(1000, vec![]);
    let b = report(2000, vec![]);
    save_report(dir.path(), &a).unwrap();
    save_report(dir.path(), &b).unwrap();
    std::fs::write(dir.path().join("notes.txt"), "keep").unwrap();
    assert_eq!(delete_report(dir.path(), &a.id).unwrap(), Some(a.clone()));
    assert_eq!(delete_report(dir.path(), &a.id).unwrap(), None, "already gone");
    assert_eq!(delete_report(dir.path(), "..\\evil").unwrap(), None);
    assert_eq!(list_reports(dir.path()).len(), 1);
    assert_eq!(clear_reports(dir.path()).unwrap(), 1);
    assert!(list_reports(dir.path()).is_empty());
    assert!(dir.path().join("notes.txt").exists(), "other files are left alone");
    assert_eq!(clear_reports(&dir.path().join("missing")).unwrap(), 0);
}

#[test]
fn truncate_raw_marks_and_keeps_utf8() {
    let s = "é".repeat(MAX_RAW);
    let t = truncate_raw(&s);
    assert!(t.ends_with("…[truncated]") && t.len() < MAX_RAW + 32);
    assert_eq!(truncate_raw("short"), "short");
}

#[test]
fn gitleaks_preset_uses_the_config_and_skips_big_files() {
    let gl = presets().into_iter().find(|t| t.id == "gitleaks").unwrap();
    let runs = build_runs(&gl, Scope::Project, Path::new("C:\\p"), &[]);
    let argv = &runs[0];
    let at = argv.iter().position(|a| a == "--config").unwrap();
    assert_eq!(argv[at + 1], GITLEAKS_CONFIG_ARG, "the app swaps the placeholder for the file");
    let mb = argv.iter().position(|a| a == "--max-target-megabytes").unwrap();
    assert_eq!(argv[mb + 1], "5");
    assert!(GITLEAKS_CONFIG.contains("useDefault = true"), "the default rules stay on");
    for dir in ["node_modules", "target", "\\.venv", "dist", "build"] {
        assert!(GITLEAKS_CONFIG.contains(dir), "{dir} is skipped");
    }
}

#[test]
fn upgrade_presets_only_touches_an_unchanged_old_gitleaks() {
    let old: Vec<String> = ["dir", "{target}", "--no-banner", "--redact", "--exit-code", "0", "--report-format", "json", "--report-path", "-", "--log-level", "error"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mk = |args: Vec<String>| ToolDef { id: "gitleaks".into(), name: "gitleaks".into(), command: "gitleaks".into(), args, ..ToolDef::default() };
    let mut tools = vec![mk(old.clone())];
    upgrade_presets(&mut tools);
    assert_eq!(tools[0].args, presets()[0].args);
    assert_eq!(tools[0].timeout_secs, GITLEAKS_TIMEOUT, "the old 120 s timeout is raised with the args");
    assert_eq!(presets()[0].timeout_secs, 600);
    // Current args, still at 120 s: the timeout is raised.
    let mut tools = vec![mk(presets()[0].args.clone())];
    upgrade_presets(&mut tools);
    assert_eq!(tools[0].timeout_secs, 600);
    // A timeout the user changed is kept, and so is the timeout of a tool with edited args.
    let mut tools = vec![ToolDef { timeout_secs: 90, ..mk(old.clone()) }];
    upgrade_presets(&mut tools);
    assert_eq!((tools[0].args.clone(), tools[0].timeout_secs), (presets()[0].args.clone(), 90));
    let mut other = presets()[0].args.clone();
    other.push("--verbose".into());
    let mut tools = vec![mk(other.clone())];
    upgrade_presets(&mut tools);
    assert_eq!((tools[0].args.clone(), tools[0].timeout_secs), (other, 120));
    let mut edited = old.clone();
    edited.push("--verbose".into());
    let mut tools = vec![mk(edited.clone())];
    upgrade_presets(&mut tools);
    assert_eq!(tools[0].args, edited, "an edited tool is left alone");
}

#[test]
fn presets_have_expected_ids() {
    let ids: Vec<String> = presets().into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["gitleaks", "ruff", "cargo-audit"]);
}

#[test]
fn once_scope_runs_one_process_on_the_working_folder() {
    let def = ToolDef { id: "x".into(), name: "x".into(), command: "x".into(), args: vec!["-File".into(), "{root}".into(), "{targets}".into()], scopes: vec![Scope::Once], ..ToolDef::default() };
    let runs = build_runs(&def, Scope::Once, Path::new("C:\\w"), &[]);
    assert_eq!(runs, vec![vec!["-File".to_string(), "C:\\w".to_string(), "C:\\w".to_string()]]);
    assert_eq!(serde_json::to_string(&Scope::Once).unwrap(), "\"once\"");
}

fn tool(id: &str, command: &str) -> ToolDef {
    ToolDef { id: id.into(), name: id.into(), command: command.into(), ..ToolDef::default() }
}

#[test]
fn import_merges_by_id_and_reports_what_changed() {
    let existing = vec![tool("ruff", "ruff"), tool("mine", "old")];
    let json = r#"[{"id":"mine","name":"Mine","command":"new","scopes":["once"],"timeoutSecs":99},
                   {"id":"fresh","name":"Fresh","command":"c","format":"raw"}]"#;
    let plan = plan_import(&existing, json).unwrap();
    assert_eq!(plan.added, vec!["fresh"]);
    assert_eq!(plan.replaced, vec!["mine"]);
    assert_eq!(plan.skipped, 0);
    let ids: Vec<&str> = plan.tools.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, vec!["ruff", "mine", "fresh"]);
    assert_eq!(plan.tools[1].command, "new");
    assert_eq!(plan.tools[1].scopes, vec![Scope::Once]);
    assert_eq!(plan.tools[1].timeout_secs, 99);
}

#[test]
fn import_accepts_wrapper_object_and_bom_and_skips_bad_entries() {
    let json = "\u{feff}{\"tools\":[{\"name\":\"ok\",\"command\":\"c\"},{\"name\":\"\",\"command\":\"c\"},{\"name\":\"bad\",\"command\":\"c\",\"format\":\"nope\"},{\"name\":\"nocmd\"}]}";
    let plan = plan_import(&[], json).unwrap();
    assert_eq!(plan.tools.len(), 1);
    assert_eq!(plan.tools[0].id, "ok");
    assert_eq!(plan.added, vec!["ok"]);
    assert_eq!(plan.skipped, 3);
}

#[test]
fn import_rejects_non_tool_files_and_clamps_timeouts() {
    assert!(plan_import(&[], "nope").is_err());
    assert!(plan_import(&[], "42").is_err());
    assert!(plan_import(&[], "{\"a\":1}").is_err());
    let plan = plan_import(&[], r#"[{"name":"a","command":"c","timeoutSecs":99999999}]"#).unwrap();
    assert!(plan.tools[0].timeout_secs <= 3600);
    assert_eq!(plan.tools[0].scopes, vec![Scope::Project, Scope::All]);
}

#[test]
fn import_never_exceeds_the_tool_cap() {
    let existing: Vec<ToolDef> = (0..MAX_TOOLS).map(|i| tool(&format!("t{i}"), "c")).collect();
    let plan = plan_import(&existing, r#"[{"name":"extra","command":"c"}]"#).unwrap();
    assert_eq!(plan.tools.len(), MAX_TOOLS);
    assert!(plan.added.is_empty());
}
