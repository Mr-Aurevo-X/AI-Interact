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
fn each_hook_maps_to_its_state() {
    let mut idle_prompt = ev("Notification", "s");
    idle_prompt["notification_type"] = json!("idle_prompt");
    let mut waiting_input = ev("Notification", "s");
    waiting_input["message"] = json!("Claude is Waiting For Your Input");
    let mut notif = ev("Notification", "s");
    notif["message"] = json!("Claude needs your attention");
    let cases: Vec<(Value, FaceState, &str)> = vec![
        (ev("SessionStart", "s"), FaceState::Idle, ""),
        (ev("UserPromptSubmit", "s"), FaceState::Think, ""),
        (tool("PreToolUse", "s", "AskUserQuestion", None), FaceState::Wait, "Question for you"),
        (tool("PreToolUse", "s", "ExitPlanMode", None), FaceState::Wait, "Question for you"),
        (tool("PreToolUse", "s", "Read", Some("D:\\a\\b\\main.rs")), FaceState::Read, "main.rs"),
        (tool("PreToolUse", "s", "Grep", None), FaceState::Read, "Grep"),
        (tool("PreToolUse", "s", "Edit", Some("D:/a/b/lib.rs")), FaceState::Write, "lib.rs"),
        (tool("PreToolUse", "s", "Bash", None), FaceState::Run, "Command"),
        (tool("PreToolUse", "s", "Task", None), FaceState::Think, "Task"),
        (tool("PreToolUse", "s", "mcp__srv__do_thing", None), FaceState::Think, "do_thing"),
        (tool("PostToolUseFailure", "s", "Bash", None), FaceState::Error, "Failed: Bash"),
        (ev("PermissionRequest", "s"), FaceState::Wait, "Permission requested"),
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
    for p in [idle_prompt, waiting_input] {
        let mut f = Faces::default();
        f.on_hook(&ev("UserPromptSubmit", "s"), 1000);
        f.on_hook(&p, 2000);
        let s = one(&f, 2000);
        assert_eq!(s.state, FaceState::Think);
        assert_eq!(s.last_ms, 2000);
    }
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
fn folder_is_frozen_at_first_event() {
    let mut f = Faces::default();
    f.on_hook(&ev("SessionStart", "s"), 1000);
    let mut p = ev("UserPromptSubmit", "s");
    p["cwd"] = json!("D:\\Other");
    f.on_hook(&p, 2000);
    assert_eq!(one(&f, 2000).folder, "D:\\Code\\X");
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
