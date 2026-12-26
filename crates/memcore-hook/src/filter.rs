//! Allow-list for the hook payload: only these keys leave the relay.
//! Command text, file contents, tool responses, transcript paths and notification texts are never forwarded:
//! of a shell command, only what `command::summary` makes of it leaves (fixed words and an opaque key).

use crate::command;
use serde_json::{Map, Value};

/// How much of a notification is looked at.
const MESSAGE_MAX_CHARS: usize = 200;
/// What Claude Code says when it only waits for the next prompt.
const IDLE_TEXT: &str = "waiting for your input";

/// Top-level string keys copied as they are.
const PLAIN_KEYS: [&str; 6] = [
    "hook_event_name",
    "session_id",
    "cwd",
    "tool_name",
    "tool_use_id",
    "file_path",
];

/// Categories: copied only when they are a single technical word.
const WORD_KEYS: [&str; 3] = ["notification_type", "load_reason", "source"];

/// `tool_input` keys, in order, the first string of which becomes `file`.
const FILE_KEYS: [&str; 3] = ["file_path", "notebook_path", "path"];

fn string_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn is_word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Returns the JSON body to send, or `None` when nothing must be sent (not a JSON object,
/// or no allowed key present).
pub fn filter(raw: &[u8]) -> Option<Vec<u8>> {
    filter_with(raw, command::install_salt)
}

/// `filter`, with the secret of the command keys given by the caller.
pub fn filter_with(raw: &[u8], salt: impl FnOnce() -> Option<[u8; 32]>) -> Option<Vec<u8>> {
    let input: Value = serde_json::from_slice(raw).ok()?;
    if !input.is_object() {
        return None;
    }
    let mut out = Map::new();
    for key in PLAIN_KEYS {
        if let Some(s) = string_of(&input, key) {
            out.insert(key.into(), Value::String(s.to_string()));
        }
    }
    if let Some(tool_input) = input.get("tool_input") {
        if let Some(file) = FILE_KEYS.iter().find_map(|k| string_of(tool_input, k)) {
            out.insert("file".into(), Value::String(file.to_string()));
        }
    }
    for key in WORD_KEYS {
        if let Some(s) = string_of(&input, key).filter(|s| is_word(s)) {
            out.insert(key.into(), Value::String(s.to_string()));
        }
    }
    // The text of a notification stays here: only what it means leaves.
    if string_of(&input, "hook_event_name") == Some("Notification")
        && string_of(&input, "message")
            .is_some_and(|m| m.chars().take(MESSAGE_MAX_CHARS).collect::<String>().to_lowercase().contains(IDLE_TEXT))
    {
        out.insert("notification_type".into(), Value::String("idle_prompt".into()));
    }
    if let Some(summary) = command::summary(&input, salt) {
        out.insert("command".into(), summary);
    }
    let patched = command::patched_files(&input);
    if !patched.is_empty() {
        out.insert("files".into(), patched.into());
    }
    if out.is_empty() {
        return None;
    }
    serde_json::to_vec(&Value::Object(out)).ok()
}

/// Name an AI may give itself with `--agent`: a short lowercase word. `claude` sends no mark, and `unknown` is what the
/// app shows when it cannot tell.
pub fn is_agent(name: &str) -> bool {
    name.len() <= 24
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && !matches!(name, "claude" | "unknown")
}
