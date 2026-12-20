//! Usage history of one memory file, from the event journal.
use crate::events::{norm_path, MemEvent, MemEventKind};
use crate::sessions::short_id;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageKind {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageEntry {
    pub kind: UsageKind,
    pub session: Option<String>,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionUsage {
    pub session: String,
    pub reads: u32,
    pub writes: u32,
    pub last_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct UsageHistory {
    /// Newest first, at most `limit`.
    pub entries: Vec<UsageEntry>,
    /// Newest activity first.
    pub sessions: Vec<SessionUsage>,
    pub last_used_ms: Option<i64>,
}

pub fn history(events: &[MemEvent], path: &str, limit: usize) -> UsageHistory {
    let want = norm_path(path);
    let mut all: Vec<UsageEntry> = events
        .iter()
        .filter(|e| e.path.as_ref().is_some_and(|p| norm_path(&p.to_string_lossy()) == want))
        .filter_map(|e| {
            let kind = match e.kind {
                MemEventKind::Recall | MemEventKind::ClaudeMdLoad => UsageKind::Read,
                MemEventKind::Write | MemEventKind::Create => UsageKind::Write,
                _ => return None,
            };
            Some(UsageEntry { kind, session: e.session.as_deref().map(|s| short_id(s).to_string()), ts_ms: e.ts_ms })
        })
        .collect();
    all.sort_by(|a, b| b.ts_ms.cmp(&a.ts_ms));
    let mut sessions: Vec<SessionUsage> = Vec::new();
    for e in &all {
        let Some(s) = &e.session else { continue };
        let slot = match sessions.iter().position(|x| &x.session == s) {
            Some(i) => i,
            None => {
                sessions.push(SessionUsage { session: s.clone(), reads: 0, writes: 0, last_ms: e.ts_ms });
                sessions.len() - 1
            }
        };
        match e.kind {
            UsageKind::Read => sessions[slot].reads += 1,
            UsageKind::Write => sessions[slot].writes += 1,
        }
    }
    let last_used_ms = all.first().map(|e| e.ts_ms);
    all.truncate(limit);
    UsageHistory { entries: all, sessions, last_used_ms }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn ev(kind: MemEventKind, path: &str, session: &str, ts: i64) -> MemEvent {
        MemEvent { kind, path: Some(PathBuf::from(path)), session: Some(session.into()), ts_ms: ts, tool_use_id: None, detail: None }
    }

    #[test]
    fn history_groups_by_session_newest_first() {
        let evs = vec![
            ev(MemEventKind::Recall, "C:\\m\\a.md", "s1", 10),
            ev(MemEventKind::Write, "c:/m/a.md", "s2", 30),
            ev(MemEventKind::Recall, "C:/m/a.md", "s1", 20),
        ];
        let h = history(&evs, "C:/m/a.md", 10);
        assert_eq!(h.entries.iter().map(|e| e.ts_ms).collect::<Vec<_>>(), vec![30, 20, 10]);
        assert_eq!(h.sessions[0].session, "s2");
        assert_eq!((h.sessions[1].reads, h.sessions[1].writes, h.sessions[1].last_ms), (2, 0, 20));
        assert_eq!(h.last_used_ms, Some(30));
    }

    #[test]
    fn history_ignores_other_paths_and_kinds() {
        let evs = vec![
            ev(MemEventKind::Recall, "C:/m/b.md", "s1", 10),
            ev(MemEventKind::SessionStart, "C:/m/a.md", "s1", 11),
            ev(MemEventKind::Delete, "C:/m/a.md", "s1", 12),
        ];
        assert_eq!(history(&evs, "C:/m/a.md", 10), UsageHistory::default());
    }

    #[test]
    fn history_empty_without_events() {
        let h = history(&[], "C:/m/a.md", 10);
        assert!(h.entries.is_empty() && h.sessions.is_empty() && h.last_used_ms.is_none());
    }

    #[test]
    fn history_respects_limit() {
        let evs: Vec<_> = (0..5).map(|i| ev(MemEventKind::Recall, "C:/m/a.md", "s1", i)).collect();
        let h = history(&evs, "C:/m/a.md", 2);
        assert_eq!(h.entries.len(), 2);
        assert_eq!(h.sessions[0].reads, 5);
    }
}
