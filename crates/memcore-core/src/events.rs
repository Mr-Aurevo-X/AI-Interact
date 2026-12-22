//! Event classification: brain broadcasts and Claude Code hook payloads -> `MemEvent`.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemEventKind {
    Recall,
    Write,
    Create,
    Delete,
    ClaudeMdLoad,
    SessionStart,
    SessionEnd,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemEvent {
    pub kind: MemEventKind,
    pub path: Option<PathBuf>,
    pub session: Option<String>,
    pub ts_ms: i64,
    pub tool_use_id: Option<String>,
    pub detail: Option<String>,
}

/// Forward slashes, lowercase.
pub fn norm_path(p: &str) -> String {
    p.replace('\\', "/").to_lowercase()
}

/// True only for `<projects_dir>/<one slug>/memory/<file>.md`.
pub fn is_memory_path(p: &str, projects_dir: &Path) -> bool {
    let base = norm_path(&projects_dir.to_string_lossy());
    let base = base.trim_end_matches('/');
    let n = norm_path(p);
    let Some(rest) = n.strip_prefix(base).and_then(|r| r.strip_prefix('/')) else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    parts.len() == 3
        && !parts[0].is_empty()
        && parts[1] == "memory"
        && parts[2].len() > 3
        && parts[2].ends_with(".md")
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

/// Ends in `.md`, any case.
pub fn is_md_path(p: &str) -> bool {
    p.len() > 3 && p.get(p.len() - 3..).is_some_and(|ext| ext.eq_ignore_ascii_case(".md"))
}

fn is_claude_md(p: &str) -> bool {
    norm_path(p).rsplit('/').next() == Some("claude.md")
}

pub fn classify_brain(v: &Value, projects_dir: &Path) -> Option<MemEvent> {
    let ty = v.get("type")?.as_str()?;
    let phase = v.get("phase")?.as_str()?;
    let file = s(v, "file").filter(|f| !f.is_empty())?;
    let kind = match (ty, phase) {
        ("read", "pre") if is_memory_path(&file, projects_dir) => MemEventKind::Recall,
        ("read", "pre") if is_claude_md(&file) => MemEventKind::ClaudeMdLoad,
        ("write", "post") if is_memory_path(&file, projects_dir) => MemEventKind::Write,
        _ => return None,
    };
    let ts_ms = v
        .get("timestamp")
        .and_then(|t| t.as_i64().or_else(|| t.as_f64().map(|f| f as i64)))
        .unwrap_or_else(now_ms);
    Some(MemEvent {
        kind,
        path: Some(PathBuf::from(file)),
        session: s(v, "session"),
        ts_ms,
        tool_use_id: s(v, "tuid"),
        detail: None,
    })
}

pub fn classify_hook(v: &Value) -> Option<MemEvent> {
    let name = v.get("hook_event_name")?.as_str()?;
    let (kind, path, detail) = match name {
        "InstructionsLoaded" => (
            MemEventKind::ClaudeMdLoad,
            Some(s(v, "file_path").filter(|p| is_md_path(p))?),
            s(v, "load_reason"),
        ),
        "SessionStart" => (MemEventKind::SessionStart, s(v, "cwd"), s(v, "source")),
        "SessionEnd" => (MemEventKind::SessionEnd, s(v, "cwd"), None),
        _ => return None,
    };
    Some(MemEvent {
        kind,
        path: path.map(PathBuf::from),
        session: s(v, "session_id"),
        ts_ms: now_ms(),
        tool_use_id: None,
        detail,
    })
}

pub const READ_TOOLS: &[&str] = &["Read", "Glob", "Grep", "LS", "NotebookRead", "WebFetch", "WebSearch"];
pub const WRITE_TOOLS: &[&str] = &["Write", "Edit", "MultiEdit", "NotebookEdit", "apply_patch"];
pub const RUN_TOOLS: &[&str] = &["Bash", "PowerShell", "BashOutput", "KillShell", "Monitor"];

/// The message Neural Core used to broadcast for a tool call, built from a relayed
/// `PreToolUse` / `PostToolUse` payload. Fed to `classify_brain` and the code tree.
/// Never carries command text or file contents: the relay does not forward them.
pub fn brain_message_from_hook(v: &Value, now_ms: i64) -> Option<Value> {
    let phase = match v.get("hook_event_name")?.as_str()? {
        "PreToolUse" => "pre",
        "PostToolUse" => "post",
        _ => return None,
    };
    let tool = s(v, "tool_name")?;
    let file = s(v, "file").filter(|f| !f.trim().is_empty());
    let (ty, file, detail) = if READ_TOOLS.contains(&tool.as_str()) {
        let target = match tool.as_str() {
            "Grep" | "Glob" | "LS" => file.or_else(|| s(v, "cwd")),
            _ => file,
        };
        ("read", target, None)
    } else if WRITE_TOOLS.contains(&tool.as_str()) {
        ("write", file, Some(if tool == "Write" { "create/overwrite" } else { "edit" }))
    } else if RUN_TOOLS.contains(&tool.as_str()) {
        ("bash", None, None)
    } else {
        ("think", None, None)
    };
    Some(serde_json::json!({
        "kind": "event",
        "type": ty,
        "phase": phase,
        "file": file,
        "tool": tool,
        "session": s(v, "session_id"),
        "tuid": s(v, "tool_use_id"),
        "timestamp": now_ms,
        "detail": detail,
    }))
}
