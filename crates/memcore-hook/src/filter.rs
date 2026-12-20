//! Allow-list for the hook payload: only these keys leave the relay.
//! Command text, file contents, tool responses and transcript paths are never forwarded.

use serde_json::{Map, Value};

const MESSAGE_MAX_CHARS: usize = 200;

/// Top-level string keys copied as they are.
const PLAIN_KEYS: [&str; 8] = [
    "hook_event_name",
    "session_id",
    "cwd",
    "tool_name",
    "tool_use_id",
    "notification_type",
    "file_path",
    "load_reason",
];

/// `tool_input` keys, in order, the first string of which becomes `file`.
const FILE_KEYS: [&str; 3] = ["file_path", "notebook_path", "path"];

fn string_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Returns the JSON body to send, or `None` when nothing must be sent (not a JSON object,
/// or no allowed key present).
pub fn filter(raw: &[u8]) -> Option<Vec<u8>> {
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
    if let Some(m) = string_of(&input, "message") {
        out.insert("message".into(), Value::String(m.chars().take(MESSAGE_MAX_CHARS).collect()));
    }
    if let Some(s) = string_of(&input, "source") {
        out.insert("source".into(), Value::String(s.to_string()));
    }
    if out.is_empty() {
        return None;
    }
    serde_json::to_vec(&Value::Object(out)).ok()
}
