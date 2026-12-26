//! Live Claude sessions: a session is active until `SessionEnd` or 30 minutes without events.
use std::collections::HashMap;

/// 30 minutes.
pub const SESSION_TTL_MS: i64 = 1_800_000;
/// Display length only. Never truncate identity keys.
pub const SHORT_ID_CHARS: usize = 8;

/// First 8 characters of a session id: for display only.
pub fn short_id(id: &str) -> &str {
    match id.char_indices().nth(SHORT_ID_CHARS) {
        Some((i, _)) => &id[..i],
        None => id,
    }
}

/// The AI named at the start of a session key (`codex:<id>`, `gemini:<id>`…) and the id it uses itself. A key
/// without a name is a Claude session.
pub fn split_agent(key: &str) -> (Option<&str>, &str) {
    match key.split_once(':') {
        Some((agent, id)) if is_agent(agent) => (Some(agent), id),
        _ => (None, key),
    }
}

/// Same rule as the relay (`memcore-hook`, `is_agent`): a short lowercase word, neither `claude` nor `unknown`.
pub fn is_agent(name: &str) -> bool {
    name.len() <= 24
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && !matches!(name, "claude" | "unknown")
}

#[derive(Debug, Clone, Default)]
pub struct Sessions {
    last_seen: HashMap<String, i64>,
}

impl Sessions {
    /// Records activity; an older timestamp never ages the session. Keyed by full session id.
    pub fn touch(&mut self, id: &str, ts_ms: i64) {
        let t = self.last_seen.entry(id.to_string()).or_insert(ts_ms);
        *t = (*t).max(ts_ms);
    }

    pub fn end(&mut self, id: &str) {
        self.last_seen.remove(id);
    }

    /// Active session ids, sorted.
    pub fn active(&self, now_ms: i64) -> Vec<String> {
        let mut v: Vec<String> = self
            .last_seen
            .iter()
            .filter(|(_, &t)| now_ms - t <= SESSION_TTL_MS)
            .map(|(id, _)| id.clone())
            .collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_is_read_from_the_start_of_the_key() {
        assert_eq!(split_agent("codex:01-a"), (Some("codex"), "01-a"));
        assert_eq!(split_agent("some-ai_2:x:y"), (Some("some-ai_2"), "x:y"));
        for plain in ["01-a", "claude:x", "Bad:x", ":x", ""] {
            assert_eq!(split_agent(plain), (None, plain));
        }
    }
}
