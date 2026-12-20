use memcore_core::hooks::{hook_command, EVENTS, hooks_status, install_hooks, uninstall_hooks, HookError, HookState, MARKER};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const FIXTURE: &str = r#"{
  "model": "opus",
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "*",
        "hooks": [
          { "type": "command", "command": "node \"C:/Users/test/.claude-brain-visualizer/hook.js\"", "timeout": 6 }
        ]
      }
    ],
    "PostToolUse": [
      {
        "matcher": "*",
        "hooks": [
          { "type": "command", "command": "node \"C:/Users/test/.claude-brain-visualizer/hook.js\"", "timeout": 6 }
        ]
      }
    ]
  },
  "theme": "dark"
}
"#;

struct Env {
    _dir: tempfile::TempDir,
    settings: PathBuf,
    backups: PathBuf,
    exe: PathBuf,
}

fn env_with(content: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    fs::write(&settings, content).unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir_all(&backups).unwrap();
    let exe = dir.path().join("bin").join("ai-interact-hook.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"relay").unwrap();
    Env { settings, backups, exe, _dir: dir }
}

fn read(p: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

#[test]
fn install_then_uninstall_roundtrip() {
    let e = env_with(FIXTURE);
    let original = read(&e.settings);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);
    uninstall_hooks(&e.settings, &e.backups).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Absent);
    let after = read(&e.settings);
    assert_eq!(after, original);
    assert_eq!(keys(&after), keys(&original));
    assert_eq!(keys(&after["hooks"]), keys(&original["hooks"]));
}

#[test]
fn brain_hooks_untouched() {
    let e = env_with(FIXTURE);
    let original = read(&e.settings);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let after = read(&e.settings);
    // The brain's entries stay first and unchanged; ours is appended after them.
    for ev in ["PreToolUse", "PostToolUse"] {
        let arr = after["hooks"][ev].as_array().unwrap();
        assert_eq!(arr.len(), 2, "{ev}");
        assert_eq!(arr[0], original["hooks"][ev][0], "{ev}");
        assert!(arr[1]["hooks"][0]["command"].as_str().unwrap().contains(MARKER));
    }
    for ev in ["InstructionsLoaded", "SessionStart", "SessionEnd"] {
        let entry = &after["hooks"][ev][0];
        assert_eq!(entry["matcher"], "*");
        assert_eq!(entry["hooks"][0]["type"], "command");
        assert_eq!(entry["hooks"][0]["timeout"], 2);
        assert!(entry["hooks"][0]["command"].as_str().unwrap().contains(MARKER));
    }
}

#[test]
fn idempotent() {
    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let after = read(&e.settings);
    for ev in ["InstructionsLoaded", "SessionStart", "SessionEnd"] {
        assert_eq!(after["hooks"][ev].as_array().unwrap().len(), 1);
    }
}

#[test]
fn backup_written() {
    let e = env_with(FIXTURE);
    let b = install_hooks(&e.settings, &e.exe, &e.backups).unwrap().expect("backup");
    assert!(b.exists());
    assert!(b.starts_with(&e.backups));
    assert!(b.file_name().unwrap().to_string_lossy().starts_with("settings.json.ai-interact-backup-"));
    assert_eq!(fs::read_to_string(&b).unwrap(), FIXTURE);
}

#[test]
fn invalid_json_refused() {
    let e = env_with("{oops");
    let r = install_hooks(&e.settings, &e.exe, &e.backups);
    assert!(matches!(r, Err(HookError::InvalidJson)));
    assert_eq!(fs::read_to_string(&e.settings).unwrap(), "{oops");
    assert!(matches!(uninstall_hooks(&e.settings, &e.backups), Err(HookError::InvalidJson)));
    assert_eq!(fs::read_to_string(&e.settings).unwrap(), "{oops");
}

#[test]
fn user_edit_between() {
    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let mut v = read(&e.settings);
    v.as_object_mut().unwrap().insert("foo".into(), Value::from(1));
    fs::write(&e.settings, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    uninstall_hooks(&e.settings, &e.backups).unwrap();
    let after = read(&e.settings);
    assert_eq!(after["foo"], 1);
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Absent);
}

#[test]
fn existing_session_start_entries_kept() {
    let src = r#"{"hooks":{"SessionStart":[{"matcher":"*","hooks":[{"type":"command","command":"echo hi"}]}]}}"#;
    let e = env_with(src);
    let original = read(&e.settings);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    assert_eq!(read(&e.settings)["hooks"]["SessionStart"].as_array().unwrap().len(), 2);
    uninstall_hooks(&e.settings, &e.backups).unwrap();
    assert_eq!(read(&e.settings), original);
}

#[test]
fn missing_file_is_created_and_cleaned() {
    let e = env_with("");
    fs::remove_file(&e.settings).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Absent);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);
    uninstall_hooks(&e.settings, &e.backups).unwrap();
    assert_eq!(read(&e.settings), serde_json::json!({}));
}

fn backup_count(e: &Env) -> usize {
    fs::read_dir(&e.backups).unwrap().count()
}

#[test]
fn invalid_json_leaves_no_backup() {
    let e = env_with("{oops");
    let _ = install_hooks(&e.settings, &e.exe, &e.backups);
    let _ = uninstall_hooks(&e.settings, &e.backups);
    assert_eq!(backup_count(&e), 0);
    let e = env_with(r#"{"hooks":{"SessionStart":"nope"}}"#);
    assert!(matches!(install_hooks(&e.settings, &e.exe, &e.backups), Err(HookError::InvalidJson)));
    assert_eq!(backup_count(&e), 0);
}

#[test]
fn preexisting_empty_arrays_kept() {
    // An empty array we did not touch must survive an uninstall that removes our entries elsewhere.
    let src = r#"{"hooks":{"SessionStart":[],"SessionEnd":[{"matcher":"*","hooks":[{"type":"command","command":"\"C:/x/ai-interact-hook.exe\""}]}]}}"#;
    let e = env_with(src);
    uninstall_hooks(&e.settings, &e.backups).unwrap();
    assert_eq!(read(&e.settings), serde_json::json!({"hooks":{"SessionStart":[]}}));
}

#[test]
fn uninstall_with_nothing_installed_writes_nothing() {
    let e = env_with(FIXTURE);
    let r = uninstall_hooks(&e.settings, &e.backups).unwrap();
    assert!(r.is_none());
    assert_eq!(fs::read_to_string(&e.settings).unwrap(), FIXTURE);
    assert_eq!(backup_count(&e), 0);
    let e = env_with(r#"{"hooks":{}}"#);
    assert!(uninstall_hooks(&e.settings, &e.backups).unwrap().is_none());
    assert_eq!(fs::read_to_string(&e.settings).unwrap(), r#"{"hooks":{}}"#);
}

#[test]
fn repeat_install_writes_nothing() {
    let e = env_with(FIXTURE);
    assert!(install_hooks(&e.settings, &e.exe, &e.backups).unwrap().is_some());
    let bytes = fs::read(&e.settings).unwrap();
    assert!(install_hooks(&e.settings, &e.exe, &e.backups).unwrap().is_none());
    assert_eq!(fs::read(&e.settings).unwrap(), bytes);
    assert_eq!(backup_count(&e), 1);
}

#[test]
fn uninstall_writes_backup() {
    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let installed = fs::read_to_string(&e.settings).unwrap();
    let b = uninstall_hooks(&e.settings, &e.backups).unwrap().expect("backup");
    assert_eq!(fs::read_to_string(b).unwrap(), installed);
}

#[test]
fn mixed_entry_keeps_user_hook() {
    let src = r#"{"hooks":{"SessionEnd":[{"matcher":"*","hooks":[
      {"type":"command","command":"echo mine"},
      {"type":"command","command":"\"C:/x/ai-interact-hook.exe\"","timeout":2}]}]}}"#;
    let e = env_with(src);
    uninstall_hooks(&e.settings, &e.backups).unwrap();
    let after = read(&e.settings);
    let h = after["hooks"]["SessionEnd"][0]["hooks"].as_array().unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0]["command"], "echo mine");
}


/// The FIXTURE plus our 14 entries pointing at an old, backslashed relay path.
fn stale_fixture() -> String {
    let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
    for ev in EVENTS {
        let ours = serde_json::json!({ "matcher": "*", "hooks": [
            { "type": "command", "command": "\"C:\\Old Place\\ai-interact-hook.exe\"", "timeout": 2 }
        ]});
        match v["hooks"].get_mut(ev).and_then(Value::as_array_mut) {
            Some(arr) => arr.push(ours),
            None => v["hooks"][ev] = serde_json::json!([ours]),
        }
    }
    serde_json::to_string_pretty(&v).unwrap()
}

#[test]
fn command_is_quoted_with_forward_slashes() {
    let c = hook_command(std::path::Path::new(r"C:\Program Files\Memory Core\ai-interact-hook.exe"));
    assert_eq!(c, "\"C:/Program Files/Memory Core/ai-interact-hook.exe\"");
    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let cmd = read(&e.settings)["hooks"]["SessionStart"][0]["hooks"][0]["command"].as_str().unwrap().to_string();
    assert_eq!(cmd, hook_command(&e.exe));
    assert!(!cmd.contains('\\') && cmd.starts_with('"') && cmd.ends_with('"'), "{cmd}");
}

#[test]
fn stale_path_is_rewritten_in_place_with_backup() {
    let src = stale_fixture();
    let e = env_with(&src);
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Stale);
    let b = install_hooks(&e.settings, &e.exe, &e.backups).unwrap().expect("backup");
    assert_eq!(fs::read_to_string(&b).unwrap(), src, "backup of the stale file");
    let after = read(&e.settings);
    for ev in EVENTS {
        let arr = after["hooks"][ev].as_array().unwrap();
        let ours: Vec<&Value> = arr.iter().filter(|en| en.to_string().contains(MARKER)).collect();
        assert_eq!(ours.len(), 1, "{ev}: rewritten, not duplicated");
        assert_eq!(ours[0]["hooks"][0]["command"], hook_command(&e.exe));
        assert_eq!(ours[0]["hooks"][0]["timeout"], 2);
    }
    let original: Value = serde_json::from_str(FIXTURE).unwrap();
    for ev in ["PreToolUse", "PostToolUse"] {
        assert_eq!(after["hooks"][ev].as_array().unwrap().len(), 2, "{ev}");
        assert_eq!(after["hooks"][ev][0], original["hooks"][ev][0], "{ev}: brain entry first and unchanged");
    }
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);
    // Same path now: nothing written.
    assert!(install_hooks(&e.settings, &e.exe, &e.backups).unwrap().is_none());
    assert_eq!(backup_count(&e), 1);
}

#[test]
fn missing_relay_or_partial_install_is_stale() {
    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    fs::remove_file(&e.exe).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Stale, "relay file missing");

    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let mut v = read(&e.settings);
    v["hooks"].as_object_mut().unwrap().shift_remove("SessionEnd");
    fs::write(&e.settings, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Stale, "one event missing");
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);
}

#[test]
fn hook_state_serializes_lowercase() {
    assert_eq!(serde_json::to_value(HookState::Stale).unwrap(), "stale");
    assert_eq!(serde_json::to_value(HookState::Installed).unwrap(), "installed");
    assert_eq!(serde_json::to_value(HookState::Absent).unwrap(), "absent");
}

/// `(event, command)` pairs of the installed Memory Core relay (`memcore-hook`).
fn memcore_commands(v: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (ev, arr) in v["hooks"].as_object().unwrap() {
        for entry in arr.as_array().unwrap() {
            for h in entry["hooks"].as_array().unwrap() {
                let c = h["command"].as_str().unwrap_or("");
                if c.contains("memcore-hook") {
                    out.push((ev.clone(), c.to_string()));
                }
            }
        }
    }
    out.sort();
    out
}

const MEMORY_CORE_ONLY: &str = r#"{
  "hooks": {
    "InstructionsLoaded": [{"matcher":"*","hooks":[{"type":"command","command":"\"C:/Program Files/Memory Core/memcore-hook.exe\"","timeout":2}]}],
    "SessionStart": [{"matcher":"*","hooks":[{"type":"command","command":"\"C:/Program Files/Memory Core/memcore-hook.exe\"","timeout":2}]}],
    "SessionEnd": [{"matcher":"*","hooks":[{"type":"command","command":"\"C:/Program Files/Memory Core/memcore-hook.exe\"","timeout":2}]}]
  }
}
"#;

#[test]
fn memory_core_entries_are_left_alone() {
    let e = env_with(MEMORY_CORE_ONLY);
    let before = read(&e.settings);
    assert_eq!(memcore_commands(&before).len(), 3);
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Absent, "Memory Core's entries are not ours");

    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let after_install = read(&e.settings);
    assert_eq!(memcore_commands(&after_install), memcore_commands(&before));
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);

    uninstall_hooks(&e.settings, &e.backups).unwrap();
    let after_uninstall = read(&e.settings);
    assert_eq!(memcore_commands(&after_uninstall), memcore_commands(&before));
    assert!(!after_uninstall.to_string().contains("ai-interact-hook"));
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Absent);
}

#[test]
fn events_list_is_the_14_expected() {
    assert_eq!(
        EVENTS,
        [
            "SessionStart", "SessionEnd", "InstructionsLoaded", "UserPromptSubmit", "PreToolUse",
            "PostToolUse", "PostToolUseFailure", "Stop", "StopFailure", "Notification",
            "PermissionRequest", "SubagentStart", "SubagentStop", "PreCompact"
        ]
    );
}

#[test]
fn install_registers_all_14_events() {
    let e = env_with("{}");
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let v = read(&e.settings);
    assert_eq!(EVENTS.len(), 14);
    for ev in EVENTS {
        let arr = v["hooks"][ev].as_array().unwrap_or_else(|| panic!("{ev} missing"));
        let ours: usize = arr
            .iter()
            .flat_map(|en| en["hooks"].as_array().unwrap())
            .filter(|h| h["command"].as_str().unwrap_or("").contains(MARKER))
            .count();
        assert_eq!(ours, 1, "{ev}");
    }
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);
}

#[test]
fn one_missing_event_is_stale() {
    let e = env_with("{}");
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let mut v = read(&e.settings);
    v["hooks"].as_object_mut().unwrap().shift_remove("PermissionRequest");
    fs::write(&e.settings, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Stale);
}

#[test]
fn an_install_from_before_precompact_is_stale_and_gains_only_precompact() {
    let e = env_with(FIXTURE);
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap();
    let mut v = read(&e.settings);
    v["hooks"].as_object_mut().unwrap().shift_remove("PreCompact");
    fs::write(&e.settings, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Stale, "PreCompact missing");
    install_hooks(&e.settings, &e.exe, &e.backups).unwrap().expect("written");
    let mut after = read(&e.settings);
    let pc = after["hooks"].as_object_mut().unwrap().shift_remove("PreCompact").expect("PreCompact added");
    assert_eq!(pc.as_array().unwrap().len(), 1);
    assert!(pc.to_string().contains(MARKER));
    assert_eq!(after, v, "every other entry untouched");
    assert_eq!(hooks_status(&e.settings, &e.exe).unwrap(), HookState::Installed);
}
