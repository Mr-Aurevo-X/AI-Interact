//! What another AI needs to carry a session's work on, taken from its facts. Pure: no I/O and no clock.
//! No goal, command, prompt or answer is known here: the interface asks the AI for those.

use crate::facts::{CommandKind, Facts, Outcome, Verdict, What};
use crate::sessions::split_agent;
use serde::Serialize;

/// Files named at most; `more` counts the rest.
pub const MAX_FILES: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handover {
    /// `claude`, or the name another AI gave itself.
    pub agent: String,
    /// Edited files, as paths from the project folder, latest first. Folder names are in lower case (as facts keep them).
    pub files: Vec<String>,
    pub more: usize,
    /// Edited files that are not in the project folder: counted, never named.
    pub outside: usize,
    /// The last test and build of the session; `None`: none was seen.
    pub test: Option<Outcome>,
    pub build: Option<Outcome>,
    /// `None` while the AI works, or when there was nothing to prove.
    pub verdict: Option<Verdict>,
    /// The AI had not handed back.
    pub working: bool,
    /// The whole session was seen: "no file" and "no test" can be said.
    pub whole: bool,
}

/// `folder` is the session's project folder; `""` when unknown, and files are then named without a path.
pub fn gather(facts: &Facts, id: &str, folder: &str) -> Handover {
    let root = crate::clash::key_of(folder, "");
    let mut seen: Vec<&str> = Vec::new();
    let (mut files, mut more, mut outside) = (Vec::new(), 0, 0);
    for fact in facts.facts(id).rev() {
        let What::File { path, name, draft: false } = &fact.what else { continue };
        if seen.contains(&path.as_str()) {
            continue;
        }
        seen.push(path);
        let shown = if root.is_empty() {
            Some(name.clone())
        } else {
            path.strip_prefix(&root).and_then(|r| r.strip_prefix('/')).map(|rest| match rest.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/{name}"),
                None => name.clone(),
            })
        };
        match shown {
            None => outside += 1,
            Some(_) if files.len() >= MAX_FILES => more += 1,
            Some(f) => files.push(f),
        }
    }
    let unread = facts.facts(id).any(|f| matches!(&f.what, What::Command(c) if !c.readable));
    let last = |kind: CommandKind| {
        facts
            .facts(id)
            .rev()
            .find_map(|f| match &f.what {
                What::Command(c) => c.steps.iter().rev().find(|s| s.kind == kind && s.outcome != Outcome::NotRun).map(|s| s.outcome),
                _ => None,
            })
            .map(|o| if o == Outcome::Pending { Outcome::Unknown } else { o })
    };
    let working = facts.facts(id).rev().find(|f| !matches!(f.what, What::Helper { .. })).is_some_and(|f| f.what != What::TurnEnded);
    Handover {
        agent: split_agent(id).0.unwrap_or("claude").to_string(),
        files,
        more,
        outside,
        // A command that was not told apart may have been a test.
        test: last(CommandKind::Test).or(unread.then_some(Outcome::Unknown)),
        build: last(CommandKind::Build),
        verdict: facts.verdict(id),
        working,
        whole: facts.whole(id),
    }
}
