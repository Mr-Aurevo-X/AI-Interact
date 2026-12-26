//! Two live sessions that edited the same file a short time apart. Pure: no I/O and no clock.
//! Only edits that went through count (`PostToolUse`), and only when the tool names its file:
//! a file changed by a shell command is not seen.
use crate::events::norm_path;
use serde::Serialize;
use std::collections::HashMap;

/// How long an edit can still clash with one from another session.
pub const CLASH_WINDOW_MS: i64 = 1_800_000;
/// Files remembered at most; past that, the oldest edit makes room.
const MAX_FILES: usize = 2_000;

/// A file this session shares with others: its name only, and the other sessions' ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Clash {
    pub file: String,
    pub with: Vec<String>,
}

#[derive(Debug)]
struct Touched {
    name: String,
    /// session id -> its last edit of this file
    by: HashMap<String, i64>,
}

#[derive(Debug, Default)]
pub struct Edits {
    files: HashMap<String, Touched>,
}

/// One key per file: relative paths start from `cwd`, `.` and `..` are resolved, case and slashes do not count.
pub(crate) fn key_of(path: &str, cwd: &str) -> String {
    let p = norm_path(path);
    let absolute = p.starts_with('/') || p.as_bytes().get(1) == Some(&b':');
    let full = if absolute || cwd.is_empty() { p } else { format!("{}/{p}", norm_path(cwd)) };
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

impl Edits {
    pub fn note(&mut self, session: &str, path: &str, cwd: &str, now_ms: i64) {
        let key = key_of(path, cwd);
        if key.is_empty() {
            return;
        }
        if self.files.len() >= MAX_FILES && !self.files.contains_key(&key) {
            let oldest = self.files.iter().min_by_key(|(_, t)| t.by.values().max().copied()).map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                self.files.remove(&k);
            }
        }
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let t = self.files.entry(key).or_insert_with(|| Touched { name, by: HashMap::new() });
        t.by.insert(session.to_string(), now_ms);
    }

    /// The session has ended: nobody is left to clash with.
    pub fn forget(&mut self, session: &str) {
        self.files.retain(|_, t| {
            t.by.remove(session);
            !t.by.is_empty()
        });
    }

    pub fn expire(&mut self, now_ms: i64) {
        self.files.retain(|_, t| {
            t.by.retain(|_, at| now_ms - *at < CLASH_WINDOW_MS);
            !t.by.is_empty()
        });
    }

    /// session id -> the files it shares with other sessions, latest edit first. Sessions that `shown` refuses do not count.
    pub fn clashes(&self, shown: impl Fn(&str) -> bool) -> HashMap<String, Vec<Clash>> {
        let mut found: Vec<(i64, &str, Vec<&String>)> = Vec::new();
        for t in self.files.values().filter(|t| t.by.len() > 1) {
            let mut who: Vec<&String> = t.by.keys().filter(|id| shown(id)).collect();
            if who.len() > 1 {
                who.sort();
                found.push((who.iter().map(|id| t.by[*id]).max().unwrap_or(0), &t.name, who));
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)).then_with(|| a.2.cmp(&b.2)));
        let mut out: HashMap<String, Vec<Clash>> = HashMap::new();
        for (_, name, who) in found {
            for id in &who {
                let with = who.iter().filter(|o| *o != id).map(|o| o.to_string()).collect();
                out.entry(id.to_string()).or_default().push(Clash { file: name.to_string(), with });
            }
        }
        out
    }
}
