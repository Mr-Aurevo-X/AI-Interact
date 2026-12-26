//! "Going in circles": is a session stuck repeating itself in its current turn? Pure: it only reads `facts.rs`.
//!
//! Three signs, the strongest first:
//! * `Failing`: the same command (same `key`) failed again and again and has not passed since.
//! * `Churn`: the same file was rewritten again and again, with a failed test, build or code check between the writes.
//!   It catches the session that changes its command a little at every try.
//! * `Repeating`: the same command again and again, and nothing says how it went (Codex and other AIs, or a line like
//!   `npm test | tail`). Never called a failure. Only told while the AI works.
//!
//! What keeps ordinary work quiet:
//! * A run that passes, or a wider run that covers it, ends the streak.
//! * After the first fix, a try preceded by a change to a file not touched yet in the streak is new ground: the count
//!   starts again (fixing one compile error after another moves from file to file). Drafts and documents do not count,
//!   and `FAILS_WHATEVER` failures in a row are told even then.
//! * Commands whose failing is part of ordinary work (searches, downloads, deletions, unknown ones) need more tries.

use crate::facts::{is_document, Command, CommandKind, Fact, Facts, Outcome, Step, What, MAX_NAMES};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Failures of a test, build, code check, installation or push. Twice is ordinary (try, fix, try).
pub const FAILS: usize = 3;
/// The same for any other command: a search that finds nothing "fails" too.
pub const FAILS_OTHER: usize = 5;
/// Failures without a pass, even if new files were changed between them.
pub const FAILS_WHATEVER: usize = 8;
/// Runs without a known result. Much higher: most of them may well have passed.
pub const REPEATS: usize = 6;
pub const REPEATS_OTHER: usize = 8;
/// Times the same file was written again after a failed check (the file is then written `CHURN + 1` times).
pub const CHURN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoopKind {
    Failing,
    Churn,
    Repeating,
}

/// Counts and file names only: the words are the interface's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loop {
    pub kind: LoopKind,
    /// Tries of the command; writes of the file for `Churn`.
    pub count: usize,
    /// What the command was for; `None` for `Churn`.
    pub command: Option<CommandKind>,
    /// The file rewritten (`Churn`).
    pub file: Option<String>,
    /// Files changed between the tries of the command, at most `MAX_NAMES`, and how many there are.
    pub between: Vec<String>,
    pub changed: usize,
    /// When the turn began: "dismiss" holds for this turn only.
    pub turn: i64,
}

#[derive(Default)]
struct Streak<'a> {
    /// Since the last new ground.
    failed: usize,
    runs: usize,
    /// Since the last pass.
    failed_all: usize,
    between: Vec<(&'a str, &'a str)>,
    /// Changed since the last run of the command.
    pending: Vec<(&'a str, &'a str)>,
    seen: HashSet<&'a str>,
    tries: usize,
    /// Steps of the last run that was not a pass: what a wider run has to cover.
    steps: Vec<&'a Step>,
    last: u64,
}

impl<'a> Streak<'a> {
    fn another_try(&mut self, seq: u64, c: &'a Command, failed: bool) {
        // The changes after the first run are the first fix: nothing to compare them with yet.
        let new_ground = self.tries > 1 && self.pending.iter().any(|(path, _)| !self.seen.contains(path));
        if new_ground {
            (self.failed, self.runs) = (0, 0);
            self.between.clear();
        }
        for (path, name) in std::mem::take(&mut self.pending) {
            self.seen.insert(path);
            if !self.between.iter().any(|b| b.0 == path) {
                self.between.push((path, name));
            }
        }
        self.tries += 1;
        self.runs += 1;
        if failed {
            self.failed += 1;
            self.failed_all += 1;
        }
        self.steps = c.steps.iter().collect();
        self.last = seq;
    }

    fn answered_by(&self, passed: &Step) -> bool {
        self.steps.iter().any(|s| {
            s.kind == passed.kind
                && ((s.key.is_some() && s.key == passed.key) || passed.covers.as_ref().is_some_and(|c| s.within.contains(c)))
        })
    }

    fn kind(&self) -> CommandKind {
        use CommandKind::*;
        [Test, Build, Lint, Install, Push].into_iter().find(|k| self.steps.iter().any(|s| s.kind == *k)).unwrap_or(Other)
    }
}

enum Ran {
    Passed,
    Failed,
    Unknown,
}

/// `None` while it has not reported back. A line that "succeeded" without speaking for each step (a pipe) proves nothing.
fn ran(c: &Command) -> Option<Ran> {
    match c.outcome {
        Outcome::Pending => None,
        Outcome::Failed | Outcome::NotRun => Some(Ran::Failed),
        Outcome::Ok if c.steps.iter().all(|s| s.outcome == Outcome::Ok) => Some(Ran::Passed),
        _ => Some(Ran::Unknown),
    }
}

fn is_check(kind: CommandKind) -> bool {
    matches!(kind, CommandKind::Test | CommandKind::Build | CommandKind::Lint)
}

#[derive(Default)]
struct Rewrites<'a> {
    name: &'a str,
    rounds: usize,
    failed_since: bool,
    last: u64,
}

/// The alert of a session for its current turn, or `None`.
pub fn alert(facts: &Facts, id: &str) -> Option<Loop> {
    let turn = facts.turn(id).next()?.at_ms;
    let mut streaks: HashMap<&str, Streak> = HashMap::new();
    let mut files: HashMap<&str, Rewrites> = HashMap::new();
    let mut failed_checks: Vec<CommandKind> = Vec::new();
    let mut rests = false;
    for Fact { seq, what, .. } in facts.turn(id) {
        match what {
            What::File { path, name, draft } if !draft && !is_document(name) => {
                rests = false;
                for s in streaks.values_mut() {
                    s.pending.push((path, name));
                }
                let f = files.entry(path).or_default();
                if std::mem::take(&mut f.failed_since) {
                    f.rounds += 1;
                }
                (f.name, f.last) = (name, *seq);
            }
            What::Command(c) => {
                rests = false;
                let Some(outcome) = ran(c) else { continue };
                match outcome {
                    Ran::Passed => {
                        if let Some(key) = &c.key {
                            streaks.remove(key.as_str());
                        }
                        streaks.retain(|_, s| !c.steps.iter().any(|p| s.answered_by(p)));
                        if c.steps.iter().any(|s| failed_checks.contains(&s.kind)) {
                            files.clear();
                            failed_checks.clear();
                        }
                    }
                    Ran::Failed | Ran::Unknown => {
                        let failed = matches!(outcome, Ran::Failed);
                        if failed {
                            let checks: Vec<CommandKind> = c.steps.iter().filter(|s| is_check(s.kind) && s.outcome != Outcome::Ok).map(|s| s.kind).collect();
                            if !checks.is_empty() {
                                failed_checks.extend(checks);
                                for f in files.values_mut() {
                                    f.failed_since = true;
                                }
                            }
                        }
                        if let Some(key) = &c.key {
                            streaks.entry(key).or_default().another_try(*seq, c, failed);
                        }
                    }
                }
            }
            What::TurnEnded => rests = true,
            _ => {}
        }
    }

    let command_alert = |kind, s: &Streak, count| Loop {
        kind,
        count,
        command: Some(s.kind()),
        file: None,
        between: s.between.iter().take(MAX_NAMES).map(|b| b.1.to_string()).collect(),
        changed: s.between.len(),
        turn,
    };
    let failing = streaks
        .values()
        .filter(|s| {
            let enough = if s.kind() == CommandKind::Other { FAILS_OTHER } else { FAILS };
            s.failed >= enough || s.failed_all >= FAILS_WHATEVER
        })
        .max_by_key(|s| (s.failed_all, s.last));
    if let Some(s) = failing {
        return Some(command_alert(LoopKind::Failing, s, s.failed_all));
    }
    if let Some(f) = files.values().filter(|f| f.rounds >= CHURN).max_by_key(|f| (f.rounds, f.last)) {
        return Some(Loop { kind: LoopKind::Churn, count: f.rounds + 1, command: None, file: Some(f.name.to_string()), between: Vec::new(), changed: 0, turn });
    }
    let repeating = streaks
        .values()
        .filter(|s| !rests && s.runs >= if s.kind() == CommandKind::Other { REPEATS_OTHER } else { REPEATS })
        .max_by_key(|s| (s.runs, s.last));
    repeating.map(|s| command_alert(LoopKind::Repeating, s, s.runs))
}
