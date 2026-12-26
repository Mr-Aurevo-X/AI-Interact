//! "Where was I?": what a session leaves behind, small enough to be kept across restarts. Pure: no I/O and no clock.
//!
//! Built from the facts of `facts.rs` when a turn ends. A record holds the project folder, the session, when it last did
//! something, the names of the files it changed (never their content, no drafts), the last test and build and the verdict.
//! No goal: the app does not know what the work was for. A session that only read files leaves no record.

use crate::facts::{is_document, CommandKind, Facts, Outcome, Verdict, What};
use serde::{Deserialize, Serialize};

/// File names kept in one record; `more` tells how many others there were.
pub const MAX_FILES: usize = 20;
/// Records older than this are dropped.
pub const MAX_AGE_MS: i64 = 30 * 86_400_000;
/// Records kept at most, the latest.
pub const MAX_RECORDS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Record {
    /// Scoped session id (`<id>` for Claude, `codex:<id>`…): it also says which AI.
    pub session: String,
    pub folder: String,
    /// Last thing the session was seen doing.
    pub at_ms: i64,
    /// Last change of a file that a test could cover; 0: none.
    pub changed_ms: i64,
    /// Names only, latest change first.
    pub files: Vec<String>,
    pub more: usize,
    pub test: Option<Outcome>,
    pub build: Option<Outcome>,
    pub verdict: Option<Verdict>,
    /// The beginning of the session was not seen.
    pub partial: bool,
    /// When the user last put it away: only what happens after is listed, and nothing until something does.
    pub done_ms: Option<i64>,
}

impl Record {
    /// Put away, and nothing done since.
    pub fn put_away(&self) -> bool {
        self.done_ms.is_some_and(|d| d >= self.at_ms)
    }
}

/// The record of session `id` as the facts have it now. `after_ms` is when the user put it away (0: never): older
/// changes are not listed again. `None`: nothing worth remembering.
pub fn record(facts: &Facts, id: &str, folder: &str, after_ms: i64) -> Option<Record> {
    if folder.trim().is_empty() {
        return None;
    }
    let mut files: Vec<&str> = Vec::new();
    let (mut test, mut build) = (None, None);
    let (mut at_ms, mut changed_ms, mut worked) = (0, 0, false);
    for f in facts.facts(id).rev() {
        at_ms = at_ms.max(f.at_ms);
        if f.at_ms <= after_ms {
            continue;
        }
        match &f.what {
            What::File { name, draft: false, .. } => {
                worked = true;
                if !files.contains(&name.as_str()) {
                    files.push(name);
                }
                if !is_document(name) {
                    changed_ms = changed_ms.max(f.at_ms);
                }
            }
            What::Command(c) => {
                for s in c.steps.iter().rev().filter(|s| s.outcome != Outcome::NotRun) {
                    let seen = match s.kind {
                        CommandKind::Test => &mut test,
                        CommandKind::Build => &mut build,
                        CommandKind::Lint => {
                            worked = true;
                            continue;
                        }
                        _ => continue,
                    };
                    worked = true;
                    seen.get_or_insert(if s.outcome == Outcome::Pending { Outcome::Unknown } else { s.outcome });
                }
            }
            _ => {}
        }
    }
    let verdict = facts.verdict(id);
    if (files.is_empty() && verdict.is_none()) || (after_ms > 0 && !worked) {
        return None;
    }
    let more = files.len().saturating_sub(MAX_FILES);
    Some(Record {
        session: id.to_string(),
        folder: folder.to_string(),
        at_ms,
        changed_ms,
        files: files.into_iter().take(MAX_FILES).map(str::to_string).collect(),
        more,
        test,
        build,
        verdict,
        partial: !facts.whole(id),
        done_ms: None,
    })
}

/// The new record of a session over the one already saved. After a restart the facts only hold what came since, so
/// the names are added up. An earlier verdict is only kept while no code changed after it.
pub fn merge(old: Option<&Record>, mut new: Record) -> Record {
    let Some(old) = old else { return new };
    new.done_ms = old.done_ms;
    // Put away: what was done before does not come back.
    if old.put_away() {
        return new;
    }
    let mut dropped = 0;
    for name in &old.files {
        if new.files.contains(name) {
            continue;
        }
        if new.files.len() < MAX_FILES {
            new.files.push(name.clone());
        } else {
            dropped += 1;
        }
    }
    new.more = (new.more + dropped).max(old.more);
    if new.verdict.is_none() && new.changed_ms <= old.at_ms {
        new.verdict = old.verdict.clone();
    }
    new.changed_ms = new.changed_ms.max(old.changed_ms);
    new.test = new.test.or(old.test);
    new.build = new.build.or(old.build);
    new.partial |= old.partial;
    new
}

/// Keeps the latest records, within the age and number bounds. One per session.
pub fn prune(records: &mut Vec<Record>, now_ms: i64) {
    records.retain(|r| !r.session.is_empty() && now_ms.saturating_sub(r.at_ms) <= MAX_AGE_MS);
    records.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.session.cmp(&b.session)));
    let mut seen = std::collections::HashSet::new();
    records.retain(|r| seen.insert(r.session.clone()));
    records.truncate(MAX_RECORDS);
}

/// The project a folder belongs to: a Claude Code worktree counts with the project it was cut from.
pub fn project_folder(folder: &str) -> &str {
    let flat = folder.replace('\\', "/").to_ascii_lowercase(); // same length: the position holds in `folder`
    let end = flat.find("/.claude/worktrees/").filter(|i| *i > 0).unwrap_or(folder.len());
    folder[..end].trim_end_matches(['/', '\\'])
}
