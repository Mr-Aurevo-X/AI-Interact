use memcore_core::clash::CLASH_WINDOW_MS;
use memcore_core::faces::*;
use serde_json::{json, Value};

fn ev(name: &str, sid: &str) -> Value {
    json!({"hook_event_name": name, "session_id": sid, "cwd": "D:\\Code\\X"})
}
fn tool(name: &str, sid: &str, t: &str, file: Option<&str>) -> Value {
    let mut v = ev(name, sid);
    v["tool_name"] = json!(t);
    if let Some(f) = file {
        v["file"] = json!(f);
    }
    v
}
fn one(f: &Faces, now: i64) -> FaceSession {
    let s = f.snapshot(now);
    assert_eq!(s.len(), 1);
    s.into_iter().next().unwrap()
}

#[test]
fn fork_visibility_is_scoped_and_one_way() {
    for (id, source) in [
        ("s", "fork"), ("codex:s", "startup"), ("codex:s", "resume"),
        ("codex:s", "compact"), ("codex:s", "other"), ("codex:s", ""),
    ] {
        let mut f = Faces::default();
        let mut start = ev("SessionStart", id);
        if !source.is_empty() {
            start["source"] = json!(source);
        }
        assert!(f.on_hook(&start, 0));
        start["source"] = json!("fork");
        f.on_hook(&start, 1);
        assert_eq!(one(&f, 1).id, id);
    }
}

#[test]
fn fork_promotes_on_activity_or_deadline_and_can_end_silently() {
    let id = "codex:s";
    let mut start = ev("SessionStart", id);
    start["source"] = json!("fork");
    for event in ["SessionEnd", "tick", "UserPromptSubmit", "PermissionRequest",
                  "PreToolUse", "PostToolUse", "PostToolUseFailure", "SessionStart"] {
        let mut f = Faces::default();
        assert!(!f.on_hook(&start, 0));
        assert!(!f.on_hook(&ev("UserPromptSubmit", id), 100));
        assert!(!f.on_hook(&ev("Stop", id), 200));
        assert!(!f.tick(14_999));
        assert!(f.snapshot(14_999).is_empty());
        if event == "SessionEnd" {
            assert!(!f.on_hook(&ev(event, id), 14_999));
            assert!(!f.tick(15_000));
            assert!(f.snapshot(15_000).is_empty());
            continue;
        }
        if event == "tick" {
            assert!(f.tick(15_000));
        } else {
            let mut v = ev(event, id);
            v["source"] = json!("resume");
            assert!(f.on_hook(&v, 14_999), "{event}");
        }
        assert_eq!(one(&f, 15_000).id, id);
        assert!(f.on_hook(&tool("PreToolUse", id, "apply_patch", None), 16_000));
        assert_eq!(one(&f, 16_000).state, FaceState::Write);
    }
}

#[test]
fn each_hook_maps_to_its_state() {
    let mut idle_prompt = ev("Notification", "s");
    idle_prompt["notification_type"] = json!("idle_prompt");
    let mut notif = ev("Notification", "s");
    notif["notification_type"] = json!("permission_prompt");
    let cases: Vec<(Value, FaceState, &str)> = vec![
        (ev("SessionStart", "s"), FaceState::Idle, ""),
        (ev("UserPromptSubmit", "s"), FaceState::Think, ""),
        (tool("PreToolUse", "s", "AskUserQuestion", None), FaceState::Wait, "Question for you"),
        (tool("PreToolUse", "s", "ExitPlanMode", None), FaceState::Wait, "Plan to approve"),
        (tool("PreToolUse", "s", "Read", Some("D:\\a\\b\\main.rs")), FaceState::Read, "main.rs"),
        (tool("PreToolUse", "s", "Grep", None), FaceState::Read, "Grep"),
        (tool("PreToolUse", "s", "Edit", Some("D:/a/b/lib.rs")), FaceState::Write, "lib.rs"),
        (tool("PreToolUse", "s", "Bash", None), FaceState::Run, "Command"),
        (tool("PreToolUse", "s", "Task", None), FaceState::Think, "Task"),
        (tool("PreToolUse", "s", "mcp__srv__do_thing", None), FaceState::Think, "do_thing"),
        (tool("PostToolUseFailure", "s", "Bash", None), FaceState::Error, "Failed: Bash"),
        (ev("PermissionRequest", "s"), FaceState::Wait, "Permission requested"),
        (tool("PermissionRequest", "s", "Bash", None), FaceState::Wait, "Wants to run a command"),
        (tool("PermissionRequest", "s", "Edit", Some("D:/a/b/lib.rs")), FaceState::Wait, "Wants to edit lib.rs"),
        (tool("PermissionRequest", "s", "apply_patch", None), FaceState::Wait, "Wants to edit a file"),
        (tool("PermissionRequest", "s", "Read", Some("D:\\a\\main.rs")), FaceState::Wait, "Wants to read main.rs"),
        (tool("PermissionRequest", "s", "mcp__srv__do_thing", None), FaceState::Wait, "Wants to use do_thing"),
        (tool("PermissionRequest", "s", "AskUserQuestion", None), FaceState::Wait, "Question for you"),
        (tool("PermissionRequest", "s", "ExitPlanMode", None), FaceState::Wait, "Plan to approve"),
        (notif, FaceState::Wait, "Waiting for you"),
        (ev("Stop", "s"), FaceState::Done, ""),
        (ev("StopFailure", "s"), FaceState::Error, "API error"),
    ];
    for (payload, state, detail) in cases {
        let mut f = Faces::default();
        assert!(f.on_hook(&payload, 1000));
        let s = one(&f, 1000);
        assert_eq!(s.state, state, "{payload}");
        assert_eq!(s.detail, detail, "{payload}");
    }
    let mut f = Faces::default();
    f.on_hook(&ev("UserPromptSubmit", "s"), 1000);
    f.on_hook(&idle_prompt, 2000);
    let s = one(&f, 2000);
    assert_eq!(s.state, FaceState::Think);
    assert_eq!(s.last_ms, 2000);
}

#[test]
fn a_notification_keeps_the_reason_given_by_the_request() {
    let mut f = Faces::default();
    f.on_hook(&tool("PermissionRequest", "s", "Bash", None), 1000);
    let mut notif = ev("Notification", "s");
    notif["notification_type"] = json!("permission_prompt");
    f.on_hook(&notif, 7000);
    let s = one(&f, 7000);
    assert_eq!((s.state, s.detail.as_str(), s.since_ms, s.last_ms), (FaceState::Wait, "Wants to run a command", 1000, 7000));
}

#[test]
fn post_tool_use_recovers_from_wait_and_error_only() {
    let mut f = Faces::default();
    f.on_hook(&tool("PreToolUse", "s", "Read", Some("a.rs")), 1000);
    f.on_hook(&tool("PostToolUse", "s", "Read", None), 2000);
    let s = one(&f, 2000);
    assert_eq!((s.state, s.last_ms, s.since_ms), (FaceState::Read, 2000, 1000));
    f.on_hook(&tool("PostToolUseFailure", "s", "Read", None), 3000);
    f.on_hook(&tool("PostToolUse", "s", "Read", None), 4000);
    assert_eq!(one(&f, 4000).state, FaceState::Think);
    f.on_hook(&ev("PermissionRequest", "s"), 5000);
    f.on_hook(&tool("PostToolUse", "s", "Bash", None), 6000);
    assert_eq!(one(&f, 6000).state, FaceState::Think);
}

#[test]
fn folder_tracks_prompts_and_resumes_but_not_subagent_tools() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionStart", "s"), 1000);
    let mut p = ev("UserPromptSubmit", "s");
    p["cwd"] = json!("D:\\Other");
    f.on_hook(&p, 2000);
    assert_eq!(one(&f, 2000).folder, "D:\\Other");
    for event in ["SubagentStart", "PreToolUse", "PostToolUse", "SubagentStop"] {
        f.on_hook(&ev(event, "s"), 3000);
    }
    p["cwd"] = json!("   ");
    f.on_hook(&p, 4000);
    p.as_object_mut().unwrap().remove("cwd");
    f.on_hook(&p, 5000);
    assert_eq!(one(&f, 5000).folder, "D:\\Other");
    f.on_hook(&ev("SessionStart", "s"), 6000);
    assert_eq!(one(&f, 6000).folder, "D:\\Code\\X");
}

#[test]
fn subagent_cannot_seed_a_missing_folder_and_prompt_refreshes_label() {
    let mut f = Faces::default();
    for event in ["SubagentStart", "PreToolUse", "SubagentStop"] {
        f.on_hook(&ev(event, "s"), 1000);
    }
    assert_eq!(one(&f, 1000).folder, "");
    let mut p = ev("UserPromptSubmit", "s");
    p["cwd"] = json!("D:\\Code\\deploy\\RC-07");
    f.on_hook(&p, 2000);
    let label = |f: &Faces| memcore_core::graph::folder_label(&one(f, 3000).folder, &Default::default());
    assert_eq!(label(&f), "RC-07");
    p["cwd"] = json!("D:\\Code");
    f.on_hook(&p, 3000);
    assert_eq!(label(&f), "Code");
}

#[test]
fn folder_change_alone_updates_the_correct_session() {
    let mut f = Faces::default();
    for id in ["s", "codex:s"] {
        f.on_hook(&ev("UserPromptSubmit", id), 1000);
    }
    let mut p = ev("UserPromptSubmit", "codex:s");
    p["cwd"] = json!("D:\\Other");
    assert!(f.on_hook(&p, 1000));
    let sessions = f.snapshot(1000);
    assert_eq!(sessions.len(), 2);
    for s in sessions {
        assert_eq!(s.folder, if s.id == "codex:s" { "D:\\Other" } else { "D:\\Code\\X" });
    }
}

#[test]
fn first_event_without_session_start_creates_session() {
    let mut f = Faces::default();
    assert!(f.on_hook(&tool("PreToolUse", "abc", "Bash", None), 1000));
    let s = one(&f, 1000);
    assert_eq!(s.id, "abc");
    assert_eq!(s.folder, "D:\\Code\\X");
    assert_eq!(s.state, FaceState::Run);
}

#[test]
fn missing_cwd_gives_empty_folder() {
    let mut f = Faces::default();
    f.on_hook(&json!({"hook_event_name": "SessionStart", "session_id": "s"}), 1000);
    assert_eq!(one(&f, 1000).folder, "");
    let mut g = Faces::default();
    g.on_hook(&json!({"hook_event_name": "SessionStart", "session_id": "s", "cwd": ""}), 1000);
    assert_eq!(one(&g, 1000).folder, "");
    assert!(!g.on_hook(&json!({"hook_event_name": "Stop"}), 1000));
    assert_eq!(g.snapshot(1000).len(), 1);
}

#[test]
fn session_end_removes() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionStart", "s"), 1000);
    assert!(f.on_hook(&ev("SessionEnd", "s"), 2000));
    assert!(f.snapshot(2000).is_empty());
}

fn from(source: &str, id: &str) -> Value {
    let mut v = ev("SessionStart", id);
    v["source"] = json!(source);
    v
}

#[test]
fn late_events_never_bring_an_ended_session_back() {
    for id in ["s", "codex:s"] {
        for late in ["Stop", "StopFailure", "PostToolUse", "PostToolUseFailure", "SubagentStop",
                     "Notification", "PreCompact", "UserPromptSubmit", "PreToolUse", "PermissionRequest"] {
            let mut f = Faces::default();
            f.on_hook(&from("startup", id), 0);
            f.on_hook(&from("startup", "other"), 0);
            assert!(f.on_hook(&ev("SessionEnd", id), 1_000));
            assert!(!f.on_hook(&ev(late, id), 1_001), "{id} {late}");
            assert!(f.is_ended(id) && !f.is_ended("other"));
            assert_eq!(one(&f, 1_001).id, "other", "{id} {late}");
        }
        // Closing events carry no activity: ignored even long after the end.
        let mut f = Faces::default();
        f.on_hook(&ev("SessionEnd", id), 0);
        assert!(!f.on_hook(&ev("Stop", id), 60_000));
        assert!(f.snapshot(60_000).is_empty());
    }
}

#[test]
fn an_ended_session_can_be_resumed() {
    for id in ["s", "codex:s"] {
        // A resume, or any start after a complete life, shows at once.
        for source in ["resume", "startup", "clear", "compact"] {
            let mut f = Faces::default();
            f.on_hook(&from("startup", id), 0);
            f.on_hook(&ev("SessionEnd", id), 1_000);
            assert!(f.on_hook(&from(source, id), 1_001), "{id} {source}");
            assert!(!f.is_ended(id));
            assert!(f.on_hook(&ev("UserPromptSubmit", id), 1_002));
            assert_eq!(one(&f, 1_002).state, FaceState::Think);
        }
        // Resumed without a start hook: real activity is trusted once stragglers can no longer come.
        let mut f = Faces::default();
        f.on_hook(&from("startup", id), 0);
        f.on_hook(&ev("SessionEnd", id), 1_000);
        assert!(!f.on_hook(&tool("PreToolUse", id, "Read", None), 1_000 + END_GRACE_MS - 1));
        assert!(f.on_hook(&tool("PreToolUse", id, "Read", None), 1_000 + END_GRACE_MS));
        assert_eq!(one(&f, 1_000 + END_GRACE_MS).state, FaceState::Read);
    }
}

#[test]
fn a_start_overtaken_by_its_own_end_stays_hidden() {
    for (id, source) in [("s", "startup"), ("codex:s", "startup"), ("codex:s", "fork")] {
        let mut f = Faces::default();
        assert!(!f.on_hook(&ev("SessionEnd", id), 1_000));
        assert!(!f.on_hook(&from(source, id), 1_010), "{id} {source}");
        f.tick(60_000);
        assert!(f.snapshot(60_000).is_empty(), "{id} {source}");
        assert!(f.on_hook(&from("resume", id), 60_001));
        assert_eq!(one(&f, 60_001).id, id);
    }
}

#[test]
fn ended_sessions_are_forgotten_after_12_h() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionEnd", "s"), 0);
    f.tick(FORGET_AFTER_MS - 1);
    assert!(f.is_ended("s"));
    f.tick(FORGET_AFTER_MS);
    assert!(!f.is_ended("s"));
}

#[test]
fn a_prompt_before_its_fork_start_shows_no_face() {
    let id = "codex:s";
    let mut f = Faces::default();
    assert!(!f.on_hook(&ev("UserPromptSubmit", id), 0));
    assert!(!f.on_hook(&from("fork", id), 50));
    assert!(!f.tick(START_WAIT_MS));
    assert!(!f.on_hook(&ev("Stop", id), 7_000));
    assert!(!f.on_hook(&ev("SessionEnd", id), 7_001));
    assert!(!f.tick(60_000));
    // Kept alive: visible 15 s after its start, or on its second prompt.
    let mut f = Faces::default();
    f.on_hook(&ev("UserPromptSubmit", id), 0);
    f.on_hook(&from("fork", id), 50);
    assert!(!f.tick(FORK_DELAY_MS + 49));
    assert!(f.tick(FORK_DELAY_MS + 50));
    let mut f = Faces::default();
    f.on_hook(&ev("UserPromptSubmit", id), 0);
    f.on_hook(&from("fork", id), 50);
    assert!(f.on_hook(&ev("UserPromptSubmit", id), 100));
    assert_eq!(one(&f, 100).id, id);
}

#[test]
fn a_codex_session_without_a_start_shows_shortly() {
    let id = "codex:s";
    // Another start: at once. No start at all: after a short wait. A tool: at once.
    let mut f = Faces::default();
    assert!(!f.on_hook(&ev("UserPromptSubmit", id), 0));
    assert!(f.on_hook(&from("startup", id), 50));
    assert_eq!(one(&f, 50).id, id);
    let mut f = Faces::default();
    f.on_hook(&ev("UserPromptSubmit", id), 0);
    assert!(!f.tick(START_WAIT_MS - 1));
    assert!(f.tick(START_WAIT_MS));
    assert_eq!(one(&f, START_WAIT_MS).state, FaceState::Think);
    let mut f = Faces::default();
    f.on_hook(&ev("UserPromptSubmit", id), 0);
    assert!(f.on_hook(&tool("PreToolUse", id, "Bash", None), 10));
    // Claude has no such forks: never delayed.
    let mut f = Faces::default();
    assert!(f.on_hook(&ev("UserPromptSubmit", "s"), 0));
}

#[test]
fn done_returns_to_idle_after_15_s() {
    let mut f = Faces::default();
    f.on_hook(&ev("Stop", "s"), 0);
    assert!(!f.tick(DONE_TO_IDLE_MS - 1));
    assert_eq!(one(&f, DONE_TO_IDLE_MS - 1).state, FaceState::Done);
    assert!(f.tick(DONE_TO_IDLE_MS));
    assert_eq!(one(&f, DONE_TO_IDLE_MS).state, FaceState::Idle);
    assert!(!f.tick(DONE_TO_IDLE_MS + 1));
}

#[test]
fn idle_becomes_sleep_after_5_min_in_snapshot() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionStart", "s"), 0);
    assert_eq!(one(&f, SLEEP_AFTER_MS).state, FaceState::Idle);
    assert_eq!(one(&f, SLEEP_AFTER_MS + 1).state, FaceState::Sleep);
    let mut g = Faces::default();
    g.on_hook(&ev("Stop", "s"), 0);
    assert_eq!(one(&g, SLEEP_AFTER_MS + 1).state, FaceState::Sleep);
}

#[test]
fn interrupted_think_falls_back_after_3_min() {
    for first in [ev("UserPromptSubmit", "s"), tool("PreToolUse", "s", "Read", Some("a"))] {
        let mut f = Faces::default();
        f.on_hook(&first, 0);
        assert!(!f.tick(STALE_ACTIVE_MS - 1));
        assert!(f.tick(STALE_ACTIVE_MS));
        assert_eq!(one(&f, STALE_ACTIVE_MS).state, FaceState::Idle);
    }
}

#[test]
fn long_command_stays_run_until_30_min() {
    let mut f = Faces::default();
    f.on_hook(&tool("PreToolUse", "s", "Bash", None), 0);
    assert!(!f.tick(STALE_ACTIVE_MS + 1));
    assert_eq!(one(&f, STALE_ACTIVE_MS + 1).state, FaceState::Run);
    assert!(!f.tick(STALE_RUN_MS - 1));
    assert!(f.tick(STALE_RUN_MS));
    // long idle since the last event: shown asleep (derived from last_ms)
    assert_eq!(one(&f, STALE_RUN_MS).state, FaceState::Sleep);
    // no pending tool: the short limit applies
    let mut g = Faces::default();
    g.on_hook(&tool("PreToolUse", "s", "Bash", None), 0);
    g.on_hook(&tool("PostToolUse", "s", "Bash", None), 10);
    assert_eq!(one(&g, 20).state, FaceState::Run);
    assert!(g.tick(10 + STALE_ACTIVE_MS));
    assert_eq!(one(&g, 10 + STALE_ACTIVE_MS).state, FaceState::Idle);
}

#[test]
fn wait_falls_back_after_30_min() {
    let mut f = Faces::default();
    f.on_hook(&ev("PermissionRequest", "s"), 0);
    assert!(!f.tick(STALE_WAIT_MS - 1));
    assert_eq!(one(&f, STALE_WAIT_MS - 1).state, FaceState::Wait);
    assert!(f.tick(STALE_WAIT_MS));
    assert_eq!(one(&f, STALE_WAIT_MS).state, FaceState::Sleep);
}

#[test]
fn forgotten_after_12_h() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionStart", "s"), 0);
    assert!(f.tick(SLEEP_AFTER_MS + 1)); // falls asleep
    assert!(!f.tick(FORGET_AFTER_MS - 1));
    assert_eq!(f.snapshot(FORGET_AFTER_MS - 1).len(), 1);
    assert!(f.tick(FORGET_AFTER_MS));
    assert!(f.snapshot(FORGET_AFTER_MS).is_empty());
}

#[test]
fn subagents_count_and_reset_on_stop() {
    let mut f = Faces::default();
    f.on_hook(&ev("SubagentStop", "s"), 0);
    assert_eq!(one(&f, 0).subagents, 0);
    f.on_hook(&ev("SubagentStart", "s"), 1);
    f.on_hook(&ev("SubagentStart", "s"), 2);
    assert_eq!(one(&f, 2).subagents, 2);
    f.on_hook(&ev("SubagentStop", "s"), 3);
    assert_eq!(one(&f, 3).subagents, 1);
    f.on_hook(&ev("Stop", "s"), 4);
    assert_eq!(one(&f, 4).subagents, 0);
}

#[test]
fn pending_tools_reset_on_stop() {
    let mut f = Faces::default();
    f.on_hook(&tool("PreToolUse", "s", "Bash", None), 0);
    f.on_hook(&ev("Stop", "s"), 1);
    f.on_hook(&ev("UserPromptSubmit", "s"), 2);
    f.on_hook(&tool("PreToolUse", "s", "Bash", None), 3);
    f.on_hook(&tool("PostToolUse", "s", "Bash", None), 4);
    // pending is 0 again, so the short limit applies
    assert!(f.tick(4 + STALE_ACTIVE_MS));
}

#[test]
fn snapshot_order_is_by_urgency_then_recency() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionStart", "idle"), 100);
    f.on_hook(&ev("Stop", "done"), 200);
    f.on_hook(&ev("UserPromptSubmit", "think-old"), 300);
    f.on_hook(&tool("PreToolUse", "run-new", "Bash", None), 400);
    f.on_hook(&tool("PostToolUseFailure", "err", "Bash", None), 150);
    f.on_hook(&ev("PermissionRequest", "wait"), 120);
    let ids: Vec<String> = f.snapshot(500).into_iter().map(|s| s.id).collect();
    assert_eq!(ids, ["wait", "err", "run-new", "think-old", "done", "idle"]);
}

#[test]
fn idle_notification_does_not_wait() {
    let mut f = Faces::default();
    f.on_hook(&ev("Stop", "s"), 0);
    let mut n = ev("Notification", "s");
    n["notification_type"] = json!("idle_prompt");
    assert!(f.on_hook(&n, 5000));
    let s = one(&f, 5000);
    assert_eq!(s.state, FaceState::Done);
    assert_eq!(s.last_ms, 5000);
}

#[test]
fn loading_rules_does_not_create_a_face() {
    let mut f = Faces::default();
    for id in ["provisional", "codex:provisional"] {
        assert!(!f.on_hook(&ev("InstructionsLoaded", id), 0));
        assert!(!f.on_hook(&ev("InstructionsLoaded", id), 10));
    }
    assert!(!f.tick(60_000));
    assert!(f.snapshot(60_000).is_empty());
    // A real session loads its rules before its start: the start shows it.
    assert!(f.on_hook(&ev("SessionStart", "provisional"), 61_000));
    assert_eq!(one(&f, 61_000).id, "provisional");
}

#[test]
fn loading_rules_refreshes_a_known_face() {
    let mut f = Faces::default();
    f.on_hook(&ev("UserPromptSubmit", "s"), 0);
    assert!(f.on_hook(&ev("InstructionsLoaded", "s"), 5000));
    let s = one(&f, 5000);
    assert_eq!((s.state, s.last_ms), (FaceState::Think, 5000));
}

#[test]
fn project_slug_matches_claude() {
    assert_eq!(project_slug("D:\\Code\\X"), "D--Code-X");
    assert_eq!(project_slug("/home/a b/c.d"), "-home-a-b-c-d");
    assert_eq!(project_slug(""), "");
}

#[test]
fn serde_shape() {
    let mut f = Faces::default();
    f.on_hook(&ev("Stop", "s"), 7);
    let v = serde_json::to_value(one(&f, 7)).unwrap();
    assert_eq!(v["state"], "done");
    assert_eq!(v["lastMs"], 7);
    assert_eq!(v["sinceMs"], 7);
}

#[test]
fn error_falls_back_after_3_min() {
    let mut f = Faces::default();
    f.on_hook(&ev("StopFailure", "s"), 0);
    assert!(!f.tick(STALE_ACTIVE_MS - 1));
    assert_eq!(one(&f, STALE_ACTIVE_MS - 1).state, FaceState::Error);
    assert!(f.tick(STALE_ACTIVE_MS));
    assert_eq!(one(&f, STALE_ACTIVE_MS).state, FaceState::Idle);
}

/// An edit that went through, as the relay sends it.
fn edit(f: &mut Faces, sid: &str, file: &str, at: i64) -> bool {
    f.on_hook(&tool("PostToolUse", sid, "Edit", Some(file)), at)
}
fn shared(f: &Faces, now: i64, sid: &str) -> Vec<(String, Vec<String>)> {
    let all = f.snapshot(now);
    all.into_iter().find(|s| s.id == sid).map(|s| s.clashes.into_iter().map(|c| (c.file, c.with)).collect()).unwrap_or_default()
}

#[test]
fn two_sessions_editing_one_file_are_both_told() {
    let mut f = Faces::default();
    edit(&mut f, "a", "D:\\Code\\X\\src\\Main.rs", 0);
    assert!(shared(&f, 0, "a").is_empty(), "alone on the file");
    // Another spelling of the same path: slashes, case, relative to the folder.
    assert!(edit(&mut f, "b", "src/../src/main.rs", 1000));
    assert_eq!(shared(&f, 1000, "a"), [("Main.rs".to_string(), vec!["b".to_string()])]);
    assert_eq!(shared(&f, 1000, "b"), [("Main.rs".to_string(), vec!["a".to_string()])]);
    let v = serde_json::to_value(f.snapshot(1000)).unwrap().to_string();
    assert!(!v.contains("src"), "the path stays inside: {v}");
}

#[test]
fn no_clash_without_two_real_edits_of_the_same_file() {
    let mut f = Faces::default();
    edit(&mut f, "a", "D:\\Code\\X\\main.rs", 0);
    edit(&mut f, "a", "D:\\Code\\X\\main.rs", 10);
    edit(&mut f, "b", "D:\\Code\\X-copy\\main.rs", 20); // same name, another copy of the project
    f.on_hook(&tool("PostToolUse", "c", "Read", Some("D:\\Code\\X\\main.rs")), 30);
    f.on_hook(&tool("PreToolUse", "c", "Edit", Some("D:\\Code\\X\\main.rs")), 40); // asked, not done
    f.on_hook(&tool("PostToolUseFailure", "c", "Edit", Some("D:\\Code\\X\\main.rs")), 50);
    f.on_hook(&tool("PostToolUse", "c", "apply_patch", None), 60);
    assert!(f.snapshot(60).iter().all(|s| s.clashes.is_empty()));
}

#[test]
fn a_clash_ends_with_time_or_with_the_session() {
    let mut f = Faces::default();
    edit(&mut f, "a", "D:\\x.rs", 0);
    edit(&mut f, "b", "D:\\x.rs", 1000);
    edit(&mut f, "b", "D:\\y.rs", 2000);
    f.tick(CLASH_WINDOW_MS - 1);
    assert_eq!(shared(&f, CLASH_WINDOW_MS - 1, "b").len(), 1);
    assert!(f.tick(CLASH_WINDOW_MS), "the end is announced");
    assert!(shared(&f, CLASH_WINDOW_MS, "b").is_empty());

    let mut f = Faces::default();
    edit(&mut f, "a", "D:\\x.rs", 0);
    edit(&mut f, "b", "D:\\x.rs", 1000);
    assert!(f.on_hook(&ev("SessionEnd", "a"), 2000));
    assert!(shared(&f, 2000, "b").is_empty());
}

#[test]
fn three_sessions_and_the_latest_file_first() {
    let mut f = Faces::default();
    for (at, sid) in ["a", "b", "c"].into_iter().enumerate() {
        edit(&mut f, sid, "D:\\old.rs", at as i64);
    }
    edit(&mut f, "a", "D:\\new.rs", 10);
    edit(&mut f, "b", "D:\\new.rs", 11);
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(shared(&f, 11, "a"), [("new.rs".to_string(), ids(&["b"])), ("old.rs".to_string(), ids(&["b", "c"]))]);
    assert_eq!(shared(&f, 11, "c"), [("old.rs".to_string(), ids(&["a", "b"]))]);
}

#[test]
fn a_risky_command_is_on_the_face_until_it_is_seen() {
    let mut f = Faces::default();
    let hook = |event: &str| serde_json::json!({"session_id": "s", "hook_event_name": event, "cwd": "D:/w", "tool_name": "Bash", "tool_use_id": "1",
        "command": {"steps": [{"kind": "push", "outcome": "pending"}], "outcome": "pending"}});
    f.on_hook(&hook("PreToolUse"), 1);
    let upto = one(&f, 2).danger[0].upto;
    assert!(f.see_danger("s", upto));
    assert!(one(&f, 3).danger.is_empty() && !f.see_danger("s", upto));
}
