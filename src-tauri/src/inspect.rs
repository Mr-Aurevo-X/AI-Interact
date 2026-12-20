//! Memory inspector commands: usage history, `CLAUDE.md` coherence and "what would Claude recall?".
//! Read-only on Claude's data.

use crate::commands::{claude_md_list, is_local_disk_path};
use crate::live::{Core, Live};
use memcore_core::rules::{check, parse_rules, RuleFile, RuleIssue, RuleIssueKind, RuleRef};
use memcore_core::textsim::Ranker;
use memcore_core::usage::{history, UsageKind};
use serde::Serialize;
use std::path::Path;
use tauri::State;

const HISTORY_LIMIT: usize = 40;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_FILES: usize = 20;
const MAX_BODY_CHARS: usize = 4000;
const TOP: usize = 30;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageEntryDto {
    pub kind: &'static str,
    pub session: Option<String>,
    pub ts_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsageDto {
    pub session: String,
    pub reads: u32,
    pub writes: u32,
    pub last_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryDto {
    pub entries: Vec<UsageEntryDto>,
    pub sessions: Vec<SessionUsageDto>,
    pub last_used_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleFileDto {
    pub path: String,
    pub rules: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleIssueDto {
    pub kind: &'static str,
    pub a: RuleRef,
    pub b: RuleRef,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesDto {
    pub files: Vec<RuleFileDto>,
    pub issues: Vec<RuleIssueDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallMemoryDto {
    pub id: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallRuleDto {
    pub path: String,
    pub line: u32,
    pub text: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallDto {
    pub memories: Vec<RecallMemoryDto>,
    pub rules: Vec<RecallRuleDto>,
}

pub fn history_dto(core: &Core, path: &str) -> HistoryDto {
    let h = history(core.journal.events(), path, HISTORY_LIMIT);
    HistoryDto {
        entries: h
            .entries
            .into_iter()
            .map(|e| UsageEntryDto {
                kind: if e.kind == UsageKind::Read { "read" } else { "write" },
                session: e.session,
                ts_ms: e.ts_ms,
            })
            .collect(),
        sessions: h
            .sessions
            .into_iter()
            .map(|s| SessionUsageDto { session: s.session, reads: s.reads, writes: s.writes, last_ms: s.last_ms })
            .collect(),
        last_used_ms: h.last_used_ms,
    }
}

/// Parses one known `CLAUDE.md`; unreadable, too big or non-local files are skipped.
fn read_rules(path: &str) -> Option<RuleFile> {
    let p = Path::new(path);
    if !is_local_disk_path(p) {
        return None;
    }
    let meta = std::fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    Some(RuleFile { path: path.to_string(), rules: parse_rules(&String::from_utf8_lossy(&bytes)), global: false })
}

fn rule_files(core: &Core) -> Vec<RuleFile> {
    let norm = |s: &str| s.replace('\\', "/").to_lowercase();
    let home = core.paths.home_claude_md().map(|h| norm(&h.to_string_lossy()));
    claude_md_list(core)
        .iter()
        .take(MAX_FILES)
        .filter_map(|p| read_rules(p))
        .map(|mut f| {
            f.global = home.as_deref() == Some(norm(&f.path).as_str());
            f
        })
        .collect()
}

pub fn rules_dto(files: &[RuleFile]) -> RulesDto {
    RulesDto {
        files: files.iter().map(|f| RuleFileDto { path: f.path.clone(), rules: f.rules.len() }).collect(),
        issues: check(files)
            .into_iter()
            .map(|RuleIssue { kind, a, b }| RuleIssueDto {
                kind: if kind == RuleIssueKind::Duplicate { "duplicate" } else { "contradiction" },
                a,
                b,
            })
            .collect(),
    }
}

pub fn recall_dto(core: &Core, files: &[RuleFile], query: &str) -> RecallDto {
    let docs: Vec<(String, String, String)> = core
        .cache
        .memories()
        .iter()
        .filter(|m| !m.is_index)
        .map(|m| {
            (
                m.path.to_string_lossy().into_owned(),
                format!("{} {}", m.name, m.description),
                m.body.chars().take(MAX_BODY_CHARS).collect(),
            )
        })
        .collect();
    let memories = Ranker::new(&docs)
        .rank(query)
        .into_iter()
        .take(TOP)
        .map(|(id, score)| RecallMemoryDto { id, score })
        .collect();
    let mut rule_docs = Vec::new();
    let mut at = Vec::new();
    for f in files {
        for r in &f.rules {
            rule_docs.push((format!("{}#{}", f.path, r.line), r.text.clone(), String::new()));
            at.push((f.path.clone(), r.clone()));
        }
    }
    let idx: std::collections::HashMap<String, usize> =
        rule_docs.iter().enumerate().map(|(i, d)| (d.0.clone(), i)).collect();
    let rules = Ranker::new(&rule_docs)
        .rank(query)
        .into_iter()
        .take(TOP)
        .filter_map(|(key, score)| {
            let (path, r) = &at[*idx.get(&key)?];
            Some(RecallRuleDto { path: path.clone(), line: r.line, text: r.text.clone(), score })
        })
        .collect();
    RecallDto { memories, rules }
}

pub mod api {
    use super::*;

    pub fn memory_history(live: &Live, path: &str) -> HistoryDto {
        history_dto(&live.lock(), path)
    }

    /// Blocking: reads the `CLAUDE.md` files.
    pub fn claude_md_check(live: &Live) -> RulesDto {
        let files = rule_files(&live.lock());
        rules_dto(&files)
    }

    /// Blocking: ranks every memory body.
    pub fn recall(live: &Live, query: &str) -> RecallDto {
        let core = live.lock();
        let files = rule_files(&core);
        recall_dto(&core, &files, query)
    }
}

#[tauri::command]
pub fn memory_history(live: State<'_, Live>, path: String) -> HistoryDto {
    api::memory_history(&live, &path)
}

#[tauri::command]
pub async fn claude_md_check(live: State<'_, Live>) -> Result<RulesDto, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || api::claude_md_check(&l))
        .await
        .map_err(|e| format!("check interrupted: {e}"))
}

#[tauri::command]
pub async fn recall(live: State<'_, Live>, query: String) -> Result<RecallDto, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || api::recall(&l, &query))
        .await
        .map_err(|e| format!("recall interrupted: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use memcore_core::rules::Rule;

    fn rf(path: &str, lines: &[&str]) -> RuleFile {
        RuleFile {
            path: path.into(),
            rules: lines.iter().enumerate().map(|(i, t)| Rule { line: i as u32 + 1, text: (*t).into() }).collect(),
            global: false,
        }
    }

    #[test]
    fn rules_dto_serializes_camel_case_and_kind_names() {
        let d = rules_dto(&[
            rf("g", &["Always commit directly to the main branch"]),
            rf("p", &["Never commit directly to the main branch"]),
        ]);
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["issues"][0]["kind"], "contradiction");
        assert_eq!(v["files"][0]["rules"], 1);
    }

    #[test]
    fn read_rules_skips_missing_and_oversized_files() {
        assert!(read_rules("Z:\\definitely\\not\\here\\CLAUDE.md").is_none());
        assert!(read_rules("relative/CLAUDE.md").is_none());
        let dir = std::env::temp_dir().join("ai-interact-inspect-test");
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.md");
        std::fs::write(&big, vec![b'a'; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        assert!(read_rules(&big.to_string_lossy()).is_none());
        let ok = dir.join("ok.md");
        std::fs::write(&ok, b"- Always run the unit tests first\n\xff\xfe junk").unwrap();
        assert_eq!(read_rules(&ok.to_string_lossy()).unwrap().rules.len(), 1);
    }
}
