//! What each session did, in order, and what its last turn proves. Pure: no I/O and no clock.
//!
//! # Contract, for whatever is built on it
//!
//! **Where it lives.** `Faces` owns the only `Facts` and feeds it every hook it accepts (`Faces::facts()` to read it), so a
//! late hook of an ended session never gets here. Keys are the scoped session ids (`<id>` for Claude, `codex:<id>`…).
//!
//! **What a fact is.** A `Fact` has a `seq` (order within its session, only ever grows), a time, and one `What`:
//! * `Prompt`: the user spoke, after a turn that had ended. A message sent while the AI works does not open a new turn.
//! * `File`: a file-editing tool went through (`PostToolUse`). `path` compares two facts; only `name` may be shown.
//!   `draft`: in a temporary folder, outside the project; not part of the work.
//!   A file changed by a shell command is not seen.
//! * `Command`: placed where it **started**; its outcome is filled in when it reports back. So a file saved while the
//!   tests run comes after them. `steps` are its parts worth telling apart; `key` recognises the same command line in the
//!   same folder of the same session, `Step::key` the same part of it. Keys are opaque: compare them, nothing else.
//!   `reads`: it only looked, no file changed; false when that is not sure.
//!   `readable: false`: the relay did not say what it was (older relay): it may have been anything.
//! * `TurnEnded`: the AI handed back (`Stop`).
//! * `Helper`: a sub-agent started or stopped. What a sub-agent does is in the log of the session that started it, not
//!   told apart. Codex does not announce them.
//!
//! **Outcomes.** `Ok` and `Failed` are only used when something says so. Claude Code sends `PostToolUse` for a success and
//! `PostToolUseFailure` for a failure, which is enough. Codex sends `PostToolUse` for both, without an exit code: its
//! commands are `Unknown`, always. So is any other AI's, unless its hook carries an exit code. `Pending` may last for ever
//! (refused permission, background command, interrupted turn): treat it as unknown once the turn has ended.
//!
//! **Bounds.** `MAX_FACTS` per session and `MAX_SESSIONS` sessions, the oldest leave first; nothing is written to disk.
//! `whole(id)` is false when the beginning was not seen (app started later, resumed session, oldest facts gone): then
//! "never" must read "not seen".
//!
//! **Nothing private.** No command, prompt, answer or error text: the relay does not send any. Do not add some here.
//!
//! **For the loop alert**: `turn(id)`, commands with the same `key`, their `outcome` and the `File` facts between them.
//! **For the danger alert**: `Step::kind` (`Delete`, `Push`) as soon as the outcome is `Pending`: it is on its way.
//! **For the hand-over**: `facts(id)` for the files, and `verdict(id)` for what is left to check.

use crate::events::WRITE_TOOLS;
use crate::sessions::split_agent;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

pub const MAX_FACTS: usize = 2_000;
pub const MAX_SESSIONS: usize = 64;
/// File names given with a reason at most; its `count` tells the rest.
pub const MAX_NAMES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandKind {
    Test,
    Build,
    Lint,
    Install,
    Delete,
    Push,
    Network,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// Started, has not reported back.
    Pending,
    Ok,
    Failed,
    /// The program or its folder was not found.
    NotRun,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub kind: CommandKind,
    pub key: Option<String>,
    /// Opaque scopes: a run that passes answers the failures that lie `within` what it `covers`.
    pub covers: Option<String>,
    pub within: Vec<String>,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub steps: Vec<Step>,
    pub key: Option<String>,
    pub outcome: Outcome,
    pub readable: bool,
    /// The relay is sure that it only looked (`ls`, `git status`…): it changed no file.
    pub reads: bool,
    tool_use: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Prompt,
    File { path: String, name: String, draft: bool },
    Command(Command),
    TurnEnded,
    Helper { started: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub seq: u64,
    pub at_ms: i64,
    pub what: What,
}

/// Never "all good": `Checked` only says that a test passed after the last change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerdictState {
    Checked,
    ToCheck,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReasonKind {
    /// Failed in this turn, not seen passing since. `kinds`: what failed; several when it is not known which part did.
    Failed,
    /// Files changed after the last test that passed.
    ChangedAfterTest,
    /// The same for the last build, when no test passed.
    ChangedAfterBuild,
    /// No test was recognised in this session.
    TestsNotSeen,
    /// Tests were started, nothing says how they went.
    TestsUnknown,
    /// Sub-agents had not finished when the turn ended.
    HelpersRunning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reason {
    pub kind: ReasonKind,
    pub count: usize,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub kinds: Vec<CommandKind>,
}

/// What the last turn proves. Counts and file names only: the words are the interface's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub state: VerdictState,
    pub reasons: Vec<Reason>,
    /// Files changed in this turn that a test could cover, and the others (documentation, pictures).
    pub files: usize,
    pub docs: usize,
    /// The last test, build and code check of the session; `None`: none was seen.
    pub test: Option<Outcome>,
    pub build: Option<Outcome>,
    pub lint: Option<Outcome>,
    /// The beginning of the session was not seen.
    pub partial: bool,
}

#[derive(Debug, Default)]
struct Log {
    facts: VecDeque<Fact>,
    next: u64,
    last_ms: i64,
    /// Seen from its start, and nothing dropped since.
    whole: bool,
    /// First fact of the current turn.
    turn: u64,
    /// The turn has ended and nothing began since.
    rests: bool,
    helpers: usize,
    /// Folder the session started in.
    root: String,
}

impl Log {
    fn add(&mut self, at_ms: i64, what: What) {
        if self.facts.len() >= MAX_FACTS {
            self.facts.pop_front();
            self.whole = false;
        }
        self.facts.push_back(Fact { seq: self.next, at_ms, what });
        self.next += 1;
    }

    fn commands(&self) -> impl DoubleEndedIterator<Item = (u64, &Command)> {
        self.facts.iter().filter_map(|f| match &f.what {
            What::Command(c) => Some((f.seq, c)),
            _ => None,
        })
    }

    fn command_mut(&mut self, tool_use: &str) -> Option<&mut Command> {
        if tool_use.is_empty() {
            return None;
        }
        self.facts.iter_mut().rev().find_map(|f| match &mut f.what {
            What::Command(c) if c.tool_use == tool_use => Some(c),
            _ => None,
        })
    }
}

#[derive(Debug, Default)]
pub struct Facts {
    logs: HashMap<String, Log>,
}

fn kind_of(word: &str) -> CommandKind {
    match word {
        "test" => CommandKind::Test,
        "build" => CommandKind::Build,
        "lint" => CommandKind::Lint,
        "install" => CommandKind::Install,
        "delete" => CommandKind::Delete,
        "push" => CommandKind::Push,
        "network" => CommandKind::Network,
        _ => CommandKind::Other,
    }
}

/// `done` = reported back without a result. Only Claude Code (a session key without an AI's name) keeps that for successes.
fn outcome_of(word: &str, claude: bool) -> Outcome {
    match word {
        "pending" => Outcome::Pending,
        "ok" => Outcome::Ok,
        "done" if claude => Outcome::Ok,
        "failed" => Outcome::Failed,
        "not_run" => Outcome::NotRun,
        _ => Outcome::Unknown,
    }
}

/// Keys come from outside: only the shape the relay gives them is kept.
fn key(v: &Value) -> Option<String> {
    v.as_str().filter(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_string)
}

fn command_of(v: &Value, tool_use: &str, claude: bool) -> Command {
    let c = &v["command"];
    if !c.is_object() {
        let outcome = match v["hook_event_name"].as_str() {
            Some("PreToolUse") => Outcome::Pending,
            Some("PostToolUseFailure") => Outcome::Failed,
            _ => outcome_of("done", claude),
        };
        return Command { steps: Vec::new(), key: None, outcome, readable: false, reads: false, tool_use: tool_use.into() };
    }
    let word = |v: &Value| outcome_of(v.as_str().unwrap_or(""), claude);
    let steps = c["steps"].as_array().into_iter().flatten().take(12);
    Command {
        steps: steps
            .map(|s| Step {
                kind: kind_of(s["kind"].as_str().unwrap_or("")),
                key: key(&s["key"]),
                covers: key(&s["covers"]),
                within: s["within"].as_array().into_iter().flatten().take(8).filter_map(key).collect(),
                outcome: word(&s["outcome"]),
            })
            .collect(),
        key: key(&c["key"]),
        outcome: word(&c["outcome"]),
        readable: true,
        reads: c["reads"].as_bool() == Some(true),
        tool_use: tool_use.into(),
    }
}

/// Documentation, notes and pictures: no test can say anything about them.
pub fn is_document(name: &str) -> bool {
    let low = name.to_lowercase();
    if matches!(low.as_str(), "cmakelists.txt" | "requirements.txt" | "constraints.txt" | "robots.txt") {
        return false;
    }
    match low.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => matches!(
            ext,
            "md" | "mdx" | "markdown" | "txt" | "rst" | "adoc" | "pdf" | "doc" | "docx" | "odt" | "rtf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "log"
        ),
        _ => matches!(low.as_str(), "license" | "licence" | "copying" | "readme" | "changelog" | "authors" | "notice" | ".gitignore" | ".gitattributes" | ".editorconfig"),
    }
}

/// A draft in a temporary folder is not part of the work, unless the session works there (`D:/temp/app`).
fn is_draft(path: &str, root: &str) -> bool {
    let inside = path.strip_prefix(root).filter(|r| !root.is_empty() && r.starts_with('/'));
    match inside {
        Some(rest) => rest.contains("/appdata/local/temp/"),
        None => path.split('/').any(|p| matches!(p, "temp" | "tmp" | "scratchpad")),
    }
}

impl Facts {
    /// Notes one relayed hook payload. Returns true when a fact was added or completed.
    pub fn on_hook(&mut self, v: &Value, now_ms: i64) -> bool {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
        let id = s("session_id");
        let event = s("hook_event_name");
        if id.is_empty() {
            return false;
        }
        if event == "SessionEnd" {
            return self.logs.remove(id).is_some();
        }
        if !self.logs.contains_key(id) && self.logs.len() >= MAX_SESSIONS {
            if let Some(oldest) = self.logs.iter().min_by_key(|(_, l)| l.last_ms).map(|(k, _)| k.clone()) {
                self.logs.remove(&oldest);
            }
        }
        let log = self.logs.entry(id.to_string()).or_default();
        log.last_ms = now_ms;
        if log.root.is_empty() {
            log.root = crate::clash::key_of(s("cwd"), "");
        }
        let tool = s("tool_name");
        let shell = matches!(tool, "Bash" | "PowerShell");
        let claude = split_agent(id).0.is_none();
        match event {
            "SessionStart" => {
                log.rests = false;
                if matches!(s("source"), "startup" | "clear") && log.facts.is_empty() {
                    log.whole = true;
                }
                false
            }
            "UserPromptSubmit" => {
                // Said while the AI works, or after an interrupted turn: the same work goes on.
                let opens = std::mem::take(&mut log.rests) || log.facts.is_empty();
                if opens {
                    log.turn = log.next;
                    log.helpers = 0;
                    log.add(now_ms, What::Prompt);
                }
                opens
            }
            "PreToolUse" => {
                log.rests = false;
                // Hooks run in parallel: the end may have been told before the start.
                if !shell || log.command_mut(s("tool_use_id")).is_some() {
                    return false;
                }
                log.add(now_ms, What::Command(command_of(v, s("tool_use_id"), claude)));
                true
            }
            "PostToolUse" | "PostToolUseFailure" if shell => {
                let command = command_of(v, s("tool_use_id"), claude);
                match log.command_mut(s("tool_use_id")) {
                    Some(known) => *known = command,
                    None => log.add(now_ms, What::Command(command)),
                }
                true
            }
            "PostToolUse" if WRITE_TOOLS.contains(&tool) => {
                let many = v["files"].as_array().into_iter().flatten().filter_map(Value::as_str).take(50);
                let files: Vec<&str> = Some(s("file")).filter(|f| !f.is_empty()).into_iter().chain(many).collect();
                for f in &files {
                    let path = crate::clash::key_of(f, s("cwd"));
                    if !path.is_empty() {
                        let name = f.rsplit(['/', '\\']).next().unwrap_or(f).to_string();
                        let draft = is_draft(&path, &log.root);
                        log.add(now_ms, What::File { path, name, draft });
                    }
                }
                !files.is_empty()
            }
            "Stop" => {
                log.rests = true;
                log.add(now_ms, What::TurnEnded);
                true
            }
            "SubagentStart" | "SubagentStop" => {
                let started = event == "SubagentStart";
                log.helpers = if started { log.helpers + 1 } else { log.helpers.saturating_sub(1) };
                log.add(now_ms, What::Helper { started });
                true
            }
            _ => false,
        }
    }

    pub fn forget(&mut self, id: &str) {
        self.logs.remove(id);
    }

    /// Everything known of a session, oldest first.
    pub fn facts(&self, id: &str) -> impl DoubleEndedIterator<Item = &Fact> {
        self.logs.get(id).into_iter().flat_map(|l| l.facts.iter())
    }

    /// The same since the user last spoke to a session at rest.
    pub fn turn(&self, id: &str) -> impl DoubleEndedIterator<Item = &Fact> {
        let from = self.logs.get(id).map_or(0, |l| l.turn);
        self.facts(id).filter(move |f| f.seq >= from)
    }

    /// The whole session was seen: "never" can be said.
    pub fn whole(&self, id: &str) -> bool {
        self.logs.get(id).is_some_and(|l| l.whole)
    }

    /// Sub-agents started in this turn and not stopped.
    pub fn helpers(&self, id: &str) -> usize {
        self.logs.get(id).map_or(0, |l| l.helpers)
    }

    /// What the turn that just ended proves. `None` while the AI works, and when there is nothing to prove: no file that a
    /// test could cover, no test, nothing that failed.
    pub fn verdict(&self, id: &str) -> Option<Verdict> {
        let log = self.logs.get(id).filter(|l| l.rests)?;
        // Last change of each file; only those of this turn are counted, all of them must be covered by a test.
        let mut changed: Vec<(&str, &str, u64)> = Vec::new();
        for f in &log.facts {
            if let What::File { path, name, draft } = &f.what {
                if !draft {
                    changed.retain(|c| c.0 != path);
                    changed.push((path, name, f.seq));
                }
            }
        }
        let docs = changed.iter().filter(|c| c.2 >= log.turn && is_document(c.1)).count();
        changed.retain(|c| !is_document(c.1));
        let files = changed.iter().filter(|c| c.2 >= log.turn).count();

        let last = |kind: CommandKind, good: bool| {
            log.commands().rev().find_map(|(seq, c)| {
                let ran = c.steps.iter().rev().find(|s| s.kind == kind && if good { s.outcome == Outcome::Ok } else { s.outcome != Outcome::NotRun })?;
                Some((seq, ran.outcome))
            })
        };
        let shown = |kind| last(kind, false).map(|(_, o)| if o == Outcome::Pending { Outcome::Unknown } else { o });
        let (test, build, lint) = (shown(CommandKind::Test), shown(CommandKind::Build), shown(CommandKind::Lint));

        let mut reasons = failures(log);
        let tested_now = log.commands().any(|(seq, c)| seq >= log.turn && c.steps.iter().any(|s| s.kind == CommandKind::Test && s.outcome != Outcome::NotRun));
        if files == 0 && !tested_now && reasons.is_empty() {
            return None;
        }
        // The last test failed in an earlier turn: nothing answered it since.
        if test == Some(Outcome::Failed) && !reasons.iter().any(|r| r.kinds.contains(&CommandKind::Test)) {
            reasons.push(Reason { kind: ReasonKind::Failed, count: 1, files: Vec::new(), kinds: vec![CommandKind::Test] });
        }
        let since = |seq: u64| changed.iter().rev().filter(|c| c.2 > seq).map(|c| c.1.to_string()).collect::<Vec<_>>();
        let mut stale = |kind, names: Vec<String>| {
            if !names.is_empty() {
                reasons.push(Reason { kind, count: names.len(), files: names.into_iter().take(MAX_NAMES).collect(), kinds: Vec::new() });
            }
        };
        let plain = |kind, count| Reason { kind, count, files: Vec::new(), kinds: Vec::new() };
        if let Some((seq, _)) = last(CommandKind::Test, true) {
            stale(ReasonKind::ChangedAfterTest, since(seq));
        } else {
            if let Some((seq, _)) = last(CommandKind::Build, true) {
                stale(ReasonKind::ChangedAfterBuild, since(seq));
            }
            let unread = log.commands().any(|(_, c)| !c.readable);
            match test {
                Some(Outcome::Failed) => {}
                None if !unread => reasons.push(plain(ReasonKind::TestsNotSeen, 0)),
                _ => reasons.push(plain(ReasonKind::TestsUnknown, 0)),
            }
        }
        if log.helpers > 0 {
            reasons.push(plain(ReasonKind::HelpersRunning, log.helpers));
        }
        let told = |o: Option<Outcome>| matches!(o, Some(Outcome::Ok | Outcome::Failed));
        let state = if reasons.is_empty() {
            VerdictState::Checked
        } else if told(test) || told(build) || told(lint) || last(CommandKind::Test, true).is_some() || reasons.iter().any(|r| r.kind == ReasonKind::Failed) {
            VerdictState::ToCheck
        } else {
            VerdictState::NotVerified
        };
        Some(Verdict { state, reasons, files, docs, test, build, lint, partial: !log.whole })
    }
}

/// Commands of this turn that failed and were not seen passing since, by what they were for. Searches, downloads,
/// deletions and unknown commands are left out: their failing is part of ordinary work.
fn failures(log: &Log) -> Vec<Reason> {
    use CommandKind::*;
    let mut out: Vec<Reason> = Vec::new();
    let mut seen: Vec<&Option<String>> = Vec::new();
    for (seq, c) in log.commands().rev().filter(|(seq, c)| *seq >= log.turn && c.outcome == Outcome::Failed) {
        if c.steps.iter().any(|s| s.outcome == Outcome::NotRun) {
            continue;
        }
        let sure = c.steps.iter().any(|s| s.outcome == Outcome::Failed);
        let mut kinds: Vec<CommandKind> = Vec::new();
        for s in c.steps.iter().filter(|s| if sure { s.outcome == Outcome::Failed } else { s.outcome == Outcome::Unknown }) {
            if matches!(s.kind, Test | Build | Lint | Install | Push) && !kinds.contains(&s.kind) && !passed_since(log, seq, s) {
                kinds.push(s.kind);
            }
        }
        // The same command failing five times is one reason.
        if kinds.is_empty() || (c.key.is_some() && seen.contains(&&c.key)) {
            continue;
        }
        seen.push(&c.key);
        match out.iter_mut().find(|r| r.kinds == kinds) {
            Some(r) => r.count += 1,
            None => out.push(Reason { kind: ReasonKind::Failed, count: 1, files: Vec::new(), kinds }),
        }
    }
    out.reverse();
    out
}

fn passed_since(log: &Log, seq: u64, failed: &Step) -> bool {
    log.commands().filter(|(at, _)| *at > seq).flat_map(|(_, c)| &c.steps).any(|s| {
        s.outcome == Outcome::Ok
            && s.kind == failed.kind
            && (matches!(s.kind, CommandKind::Install | CommandKind::Push)
                || (s.key.is_some() && s.key == failed.key)
                || s.covers.as_ref().is_some_and(|c| failed.within.contains(c)))
    })
}
