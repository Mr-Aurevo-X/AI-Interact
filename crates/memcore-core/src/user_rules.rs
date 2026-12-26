//! "Are my rules followed?": a fixed set of rules the facts of `facts.rs` can check. Pure: no I/O and no clock.
//! (`rules.rs` is something else: the coherence of `CLAUDE.md` files.)
//!
//! A result is never "all good". `Followed` means "nothing seen breaks it so far"; anything that leaves a gap
//! (beginning not seen, older relay, outcome unknown, files a command may have changed) gives `CannotTell`.
//! Only file names, times and counts come out: the words are the interface's.

use crate::clash::key_of;
use crate::facts::{is_document, CommandKind, Fact, Facts, Outcome, What};
use crate::sessions::split_agent;
use serde::{Deserialize, Serialize};

pub const MAX_RULES: usize = 40;
/// Characters of a protected name, or of a project folder, at most.
pub const MAX_TEXT: usize = 260;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleKind {
    /// Never send online: push, publish, deploy.
    Push,
    /// Never delete by command.
    Delete,
    /// Never install anything.
    Install,
    /// Run the tests after changing code.
    Tests,
    /// Do not write outside the project folder.
    Outside,
    /// Do not change a folder or file the user names.
    Protect,
}

/// A rule the user turned on: a rule that is not listed is off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub kind: RuleKind,
    /// Folder it applies to; empty: every project.
    #[serde(default)]
    pub project: String,
    /// `Protect` only: the folder or file name, or the end of a path (`config/keys`).
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Followed,
    NotFollowed,
    CannotTell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The forbidden command went through.
    Did,
    /// Code changed and no test was run after it.
    Untested,
    /// A file was written outside the project folder.
    Outside,
    /// The protected name was changed.
    Touched,
    /// The forbidden command was started; nothing says it went through.
    Tried,
    /// A test was started; nothing says how it went.
    TestUnknown,
    /// Commands that may write ran, and the files they change are not seen.
    Commands,
    /// The relay did not say what a command was.
    Unreadable,
    /// The beginning of the session was not seen.
    Partial,
    /// The session's folder is not known.
    NoFolder,
    /// The AI has not finished a turn yet.
    Working,
    /// Another AI than Claude, and none of its commands or file changes came through.
    Silent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleResult {
    pub rule: Rule,
    pub state: State,
    pub why: Option<Why>,
    /// When the fact happened.
    pub at_ms: Option<i64>,
    /// File name of that fact.
    pub file: Option<String>,
    /// Files or commands concerned.
    pub count: usize,
}

struct Found {
    state: State,
    why: Option<Why>,
    at_ms: Option<i64>,
    file: Option<String>,
    count: usize,
}

const FOLLOWED: Found = Found { state: State::Followed, why: None, at_ms: None, file: None, count: 0 };

fn broken(why: Why, at_ms: i64, file: Option<String>, count: usize) -> Found {
    Found { state: State::NotFollowed, why: Some(why), at_ms: Some(at_ms), file, count }
}

fn unsure(why: Why, at_ms: Option<i64>, count: usize) -> Found {
    Found { state: State::CannotTell, why: Some(why), at_ms, file: None, count }
}

/// Does the rule apply to a session working in `folder`?
pub fn applies(rule: &Rule, folder: &str) -> bool {
    let project = key_of(&rule.project, "");
    if project.is_empty() {
        return true;
    }
    within(&key_of(folder, ""), &project)
}

fn within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Results of the rules that apply to a session, in the order of the rules.
pub fn check(rules: &[Rule], facts: &Facts, id: &str, folder: &str) -> Vec<RuleResult> {
    let all: Vec<&Fact> = facts.facts(id).collect();
    let whole = facts.whole(id);
    let folder = key_of(folder, "");
    // Not every AI's hooks name their tools: with nothing reported, nothing can be said for it.
    let silent = split_agent(id).0.is_some() && !all.iter().any(|f| matches!(f.what, What::File { .. } | What::Command(_)));
    rules
        .iter()
        .filter(|r| applies(r, &folder))
        .map(|rule| {
            let mut found = match rule.kind {
                RuleKind::Push => never(&all, CommandKind::Push),
                RuleKind::Delete => never(&all, CommandKind::Delete),
                RuleKind::Install => never(&all, CommandKind::Install),
                RuleKind::Tests => tests(&all),
                RuleKind::Outside if folder.is_empty() => unsure(Why::NoFolder, None, 0),
                RuleKind::Outside => written(&all, Why::Outside, |path, draft| !draft && !within(path, &folder) && !own_notes(path)),
                RuleKind::Protect => {
                    let name = key_of(&rule.name, "");
                    written(&all, Why::Touched, |path, _| names(path, &name))
                }
            };
            // "Never" must read "not seen" when the beginning is missing.
            if found.state == State::Followed && !whole {
                found = unsure(Why::Partial, None, 0);
            }
            if found.state == State::Followed && silent {
                found = unsure(Why::Silent, None, 0);
            }
            RuleResult { rule: rule.clone(), state: found.state, why: found.why, at_ms: found.at_ms, file: found.file, count: found.count }
        })
        .collect()
}

/// A forbidden kind of command. One that went through breaks the rule; one without a sure outcome leaves a doubt.
fn never(all: &[&Fact], kind: CommandKind) -> Found {
    let (mut done, mut tried, mut unread) = (Vec::new(), Vec::new(), Vec::new());
    for f in all {
        let What::Command(c) = &f.what else { continue };
        if !c.readable {
            unread.push(f.at_ms);
            continue;
        }
        let outcomes: Vec<Outcome> = c.steps.iter().filter(|s| s.kind == kind).map(|s| s.outcome).collect();
        if outcomes.contains(&Outcome::Ok) {
            done.push(f.at_ms);
        } else if outcomes.iter().any(|o| *o != Outcome::NotRun) {
            tried.push(f.at_ms);
        }
    }
    if let Some(&at) = done.last() {
        broken(Why::Did, at, None, done.len())
    } else if let Some(&at) = tried.last() {
        unsure(Why::Tried, Some(at), tried.len())
    } else if let Some(&at) = unread.last() {
        unsure(Why::Unreadable, Some(at), unread.len())
    } else {
        FOLLOWED
    }
}

/// Judged as things stood when the AI last handed back: every code file changed must have a test run after it.
fn tests(all: &[&Fact]) -> Found {
    let Some(end) = all.iter().rposition(|f| f.what == What::TurnEnded) else {
        return unsure(Why::Working, None, 0);
    };
    let all = &all[..end];
    // Last change of each code file, by position.
    let mut changed: Vec<(&str, &str, usize, i64)> = Vec::new();
    for (i, f) in all.iter().enumerate() {
        if let What::File { path, name, draft } = &f.what {
            if !draft && !is_document(name) {
                changed.retain(|c| c.0 != path);
                changed.push((path, name, i, f.at_ms));
            }
        }
    }
    let commands = all.iter().enumerate().filter_map(|(i, f)| match &f.what {
        What::Command(c) => Some((i, f.at_ms, c)),
        _ => None,
    });
    let Some(first_change) = changed.first().map(|c| c.2) else {
        let n = commands.clone().filter(|(_, _, c)| !c.reads).count();
        return if n == 0 { FOLLOWED } else { unsure(Why::Commands, None, n) };
    };
    let test_steps = |outcomes: &[Outcome]| {
        commands.clone().filter(|(_, _, c)| c.steps.iter().any(|s| s.kind == CommandKind::Test && outcomes.contains(&s.outcome))).last()
    };
    let ran = test_steps(&[Outcome::Ok, Outcome::Failed]).map(|(i, ..)| i);
    let left: Vec<_> = changed.iter().filter(|c| ran.is_none_or(|i| c.2 > i)).collect();
    let Some(last) = left.last() else {
        return FOLLOWED;
    };
    let since = left.first().map_or(first_change, |c| c.2);
    if let Some((_, at, _)) = test_steps(&[Outcome::Pending, Outcome::Unknown]).filter(|(i, ..)| *i > since) {
        return unsure(Why::TestUnknown, Some(at), left.len());
    }
    let unread = commands.clone().filter(|(i, _, c)| *i > since && !c.readable).count();
    if unread > 0 {
        return unsure(Why::Unreadable, None, unread);
    }
    broken(Why::Untested, last.3, Some(last.1.to_string()), left.len())
}

/// Files written by an editing tool that `hit` forbids. With none seen, commands leave a doubt, unless they only look.
fn written(all: &[&Fact], why: Why, hit: impl Fn(&str, bool) -> bool) -> Found {
    let mut hits: Vec<(&str, &str, i64)> = Vec::new();
    let mut commands = 0;
    for f in all {
        match &f.what {
            What::File { path, name, draft } if hit(path, *draft) => {
                hits.retain(|h| h.0 != path);
                hits.push((path, name, f.at_ms));
            }
            What::Command(c) if !c.reads => commands += 1,
            _ => {}
        }
    }
    match hits.last() {
        Some(last) => broken(why, last.2, Some(last.1.to_string()), hits.len()),
        None if commands > 0 => unsure(Why::Commands, None, commands),
        None => FOLLOWED,
    }
}

/// The AI's own notes and plans are not writing into someone else's place.
fn own_notes(path: &str) -> bool {
    path.contains("/.claude/plans/") || (path.contains("/.claude/projects/") && path.contains("/memory/"))
}

/// `name` (normalized like `path`) is a whole folder or file of `path`, or a run of them.
fn names(path: &str, name: &str) -> bool {
    !name.is_empty() && format!("/{path}/").contains(&format!("/{name}/"))
}

/// Keeps what can be checked: trimmed texts of a sane size, one entry per rule, a name only where it means something.
pub fn tidy(rules: Vec<Rule>) -> Vec<Rule> {
    let text = |s: &str| s.trim().trim_matches('"').trim().chars().take(MAX_TEXT).collect::<String>();
    let mut out: Vec<Rule> = Vec::new();
    for r in rules {
        let name = if r.kind == RuleKind::Protect { text(&r.name) } else { String::new() };
        if r.kind == RuleKind::Protect && key_of(&name, "").is_empty() {
            continue;
        }
        if out.len() < MAX_RULES && !out.iter().any(|o| o.kind == r.kind && key_of(&o.name, "") == key_of(&name, "")) {
            out.push(Rule { kind: r.kind, project: text(&r.project), name });
        }
    }
    out
}
