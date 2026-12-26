//! What a shell command was for, worked out here so that its text never leaves the relay.
//!
//! `summary` gives a small JSON object and nothing else of the command:
//!
//! ```json
//! {"steps": [{"kind": "test", "key": "9f2c…", "covers": "07be…", "within": ["07be…"], "outcome": "done"}], "key": "51aa…", "outcome": "done"}
//! ```
//!
//! * `kind`: one of `test`, `build`, `lint`, `install`, `delete`, `push`, `network`, `other`. A form that is not
//!   recognised is `other`: never a guess. `cd`, `echo` and the like are not steps.
//! * `key`: 16 hex digits of an HMAC-SHA-256 under a random secret of this installation (`relay.salt`), session
//!   included. Equal keys = same command, same folder, same session. Missing when the secret cannot be read or created.
//! * `covers` and `within`, for well-known tests, builds and checks: opaque names of scopes. A run that passes answers the
//!   earlier failures whose `within` holds what it `covers`: `npm test` covers `npm test a.js`, `cargo test --workspace`
//!   covers `cargo test -p core`, which `cargo test` alone does not.
//! * `wide`: only on a `delete` step, and only when true: it can take many things at once (recursive, wildcard, piped list,
//!   `git reset --hard`, `git clean -f`…) and is not limited to folders that are rebuilt or temporary. Nothing says what.
//! * `reads`: on the line, and only when true: every part of it is a well-known command that only looks (`ls`, `git status`…),
//!   with no redirection to a file. Missing means that it may have changed files.
//! * `outcome` of the line, and of each step when the exit code of the line speaks for it (`npm test | tail` says nothing
//!   about the tests): `pending` (not finished), `ok` / `failed` (an exit code or the tool said so), `done` (the tool
//!   reported back, without saying how it went: only the AI's own rules tell what that means), `not_run` (the program
//!   or its folder was not found), `unknown`.

use crate::reads::{only_reads, reads_anything};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A longer command is not taken apart: one `other` step.
const MAX_TEXT: usize = 64 * 1024;
const MAX_STEPS: usize = 12;
const MAX_ITEMS: usize = 200;
const MAX_DEPTH: usize = 5;
const SALT_LEN: usize = 32;
const SALT_FILE: &str = "relay.salt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Test,
    Build,
    Lint,
    Install,
    Delete,
    Push,
    Network,
    Other,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Test => "test",
            Kind::Build => "build",
            Kind::Lint => "lint",
            Kind::Install => "install",
            Kind::Delete => "delete",
            Kind::Push => "push",
            Kind::Network => "network",
            Kind::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shell {
    Posix,
    Power,
    Cmd,
}

/// What links a command to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    And,
    Or,
    Seq,
    Pipe,
    Background,
}

#[derive(Debug, Clone, Default)]
struct Word {
    text: String,
    quoted: bool,
}

#[derive(Debug)]
struct Seg {
    words: Vec<Word>,
    op: Op,
    /// Here-documents given to it.
    body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Prepares or prints: not a step.
    Neutral,
    /// Looks for something: exit code 1 means "nothing found".
    Search,
    Is(Kind),
}

/// One simple command of the line, wrappers removed.
#[derive(Debug)]
struct Item {
    class: Class,
    words: Vec<String>,
    folder: String,
    op: Op,
}

#[derive(Debug, Default)]
struct Line {
    items: Vec<Item>,
    /// Loops, conditions or an unreadable part: the exit code speaks for no step.
    control: bool,
    /// Some part may change files, or is not known well enough to say that it only looks.
    may_write: bool,
    /// `cd x; if ($?) { … }`: when the first part fails, PowerShell may skip the rest and still end well.
    skippable: bool,
}

// ---------------------------------------------------------------- reading the text

/// Copies a bracketed part, brackets included, with what it holds left as it is. `i` is on the opening one.
fn copy_group(ch: &[char], mut i: usize, sh: Shell, out: &mut String, depth: usize) -> Option<usize> {
    let (open, close) = match ch[i] {
        '{' => ('{', '}'),
        _ => ('(', ')'),
    };
    if depth > 40 {
        return None;
    }
    let mut level = 0usize;
    let mut docs: Vec<String> = Vec::new();
    while i < ch.len() {
        let c = ch[i];
        match c {
            '\'' | '"' => {
                i = copy_quoted(ch, i, sh, out, depth + 1, true)?;
                continue;
            }
            '\\' if sh == Shell::Posix => {
                out.push(c);
                i += 1;
                if let Some(n) = ch.get(i) {
                    out.push(*n);
                }
            }
            '<' if sh == Shell::Posix && ch.get(i + 1) == Some(&'<') && ch.get(i + 2) != Some(&'<') => {
                let (delim, next) = heredoc_word(ch, i + 2);
                docs.push(delim);
                out.extend(&ch[i..next]);
                i = next;
                continue;
            }
            '\n' if !docs.is_empty() => {
                let end = skip_heredocs(ch, i + 1, &mut docs)?;
                out.extend(&ch[i..end]);
                i = end;
                continue;
            }
            _ => {
                out.push(c);
                if c == open {
                    level += 1;
                } else if c == close {
                    level -= 1;
                    if level == 0 {
                        return Some(i + 1);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Copies a quoted text; `i` is on the quote. With `raw`, the quotes and escapes are kept.
fn copy_quoted(ch: &[char], mut i: usize, sh: Shell, out: &mut String, depth: usize, raw: bool) -> Option<usize> {
    let q = ch[i];
    if raw {
        out.push(q);
    }
    i += 1;
    while i < ch.len() {
        let c = ch[i];
        if c == q {
            if sh == Shell::Power && ch.get(i + 1) == Some(&q) {
                out.push(q);
                if raw {
                    out.push(q);
                }
                i += 2;
                continue;
            }
            if raw {
                out.push(q);
            }
            return Some(i + 1);
        }
        let escape = (sh == Shell::Posix && c == '\\') || (sh == Shell::Power && c == '`');
        if q == '"' && escape {
            let n = *ch.get(i + 1)?;
            // In POSIX double quotes, a backslash only escapes these; elsewhere it is a plain character.
            if raw || (sh == Shell::Posix && !matches!(n, '"' | '\\' | '$' | '`' | '\n')) {
                out.push(c);
            }
            out.push(n);
            i += 2;
            continue;
        }
        if q == '"' && c == '$' && ch.get(i + 1) == Some(&'(') && sh != Shell::Cmd {
            out.push('$');
            i = copy_group(ch, i + 1, sh, out, depth + 1)?;
            continue;
        }
        out.push(c);
        i += 1;
    }
    None
}

/// The end word of a here-document, `i` being just after `<<`.
fn heredoc_word(ch: &[char], mut i: usize) -> (String, usize) {
    if ch.get(i) == Some(&'-') {
        i += 1;
    }
    while matches!(ch.get(i), Some(' ' | '\t')) {
        i += 1;
    }
    let mut delim = String::new();
    while let Some(c) = ch.get(i).filter(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | ')' | '>' | '<')) {
        if !matches!(c, '\'' | '"' | '\\') {
            delim.push(*c);
        }
        i += 1;
    }
    (delim, i)
}

/// `i` is at the start of a line: goes past every waiting here-document.
fn skip_heredocs(ch: &[char], mut i: usize, docs: &mut Vec<String>) -> Option<usize> {
    for delim in docs.drain(..) {
        loop {
            if i >= ch.len() {
                return None;
            }
            let end = ch[i..].iter().position(|c| *c == '\n').map_or(ch.len(), |p| i + p);
            let line: String = ch[i..end].iter().collect();
            i = (end + 1).min(ch.len());
            if line.trim() == delim {
                break;
            }
        }
    }
    Some(i)
}

#[derive(Default)]
struct Reader {
    segs: Vec<Seg>,
    words: Vec<Word>,
    cur: Word,
    has: bool,
    drop_next: bool,
    /// The word to drop is a file written to.
    out_next: bool,
    writes: bool,
    /// PowerShell or `cmd`: the names that mean "nowhere" are not the same.
    power: bool,
    cmd: bool,
    parens: bool,
}

impl Reader {
    fn word(&mut self) {
        if std::mem::take(&mut self.has) {
            let w = std::mem::take(&mut self.cur);
            if !std::mem::take(&mut self.drop_next) {
                self.words.push(w);
            } else {
                // `< "$(touch a)"` runs something too.
                self.writes |= has_inner_command(&w.text) || !w.quoted && w.text.contains('(');
                if std::mem::take(&mut self.out_next) {
                    // In a POSIX shell `NUL` and `'$null'` are ordinary file names.
                    let nowhere = match (self.power, self.cmd) {
                        (true, _) => !w.quoted && w.text.eq_ignore_ascii_case("$null"),
                        (_, true) => w.text.eq_ignore_ascii_case("nul"),
                        _ => w.text == "/dev/null",
                    };
                    self.writes |= !nowhere;
                }
            }
        }
    }

    fn end(&mut self, op: Op) {
        self.word();
        self.drop_next = false;
        self.out_next = false;
        if !self.words.is_empty() {
            self.segs.push(Seg { words: std::mem::take(&mut self.words), op, body: String::new() });
        }
    }
}

/// Splits a line into simple commands. Redirections, comments and here-documents are dropped.
/// `None`: a quote or a bracket never closes.
fn split(text: &str, sh: Shell) -> Option<Reader> {
    let ch: Vec<char> = text.chars().collect();
    let mut r = Reader { power: sh == Shell::Power, cmd: sh == Shell::Cmd, ..Reader::default() };
    let mut docs: Vec<String> = Vec::new();
    // The command each waiting here-document is for.
    let mut readers: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        let next = ch.get(i + 1).copied();
        match c {
            '\n' => {
                r.end(Op::Seq);
                i += 1;
                if !docs.is_empty() {
                    let start = i;
                    i = skip_heredocs(&ch, i, &mut docs)?;
                    for at in readers.drain(..) {
                        if let Some(seg) = r.segs.get_mut(at) {
                            seg.body.extend(&ch[start..i]);
                        }
                    }
                }
                continue;
            }
            c if c.is_whitespace() => r.word(),
            '\\' if sh == Shell::Posix => match next {
                Some('\n') => i += 1,
                Some('\r') if ch.get(i + 2) == Some(&'\n') => i += 2,
                Some(n) => {
                    // `.\venv\Scripts\python`: a Windows path given to a POSIX tool.
                    if n.is_alphanumeric() || matches!(n, '.' | '_') {
                        r.cur.text.push('\\');
                    }
                    r.cur.text.push(n);
                    r.has = true;
                    i += 1;
                }
                None => {}
            },
            '`' if sh == Shell::Power => match next {
                Some('\n') => i += 1,
                Some('\r') => i += 2,
                Some(n) => {
                    r.cur.text.push(n);
                    r.has = true;
                    i += 1;
                }
                None => {}
            },
            '^' if sh == Shell::Cmd => {
                if let Some(n) = next.filter(|n| *n != '\n') {
                    r.cur.text.push(n);
                    r.has = true;
                }
                i += 1;
            }
            '@' if sh == Shell::Power && matches!(next, Some('\'' | '"')) && !r.has => {
                let end: Vec<char> = vec!['\n', next?, '@'];
                let at = ch[i..].windows(3).position(|w| w == end)?;
                r.cur = Word { text: ch[i..i + at + 3].iter().collect(), quoted: true };
                r.has = true;
                i += at + 3;
                continue;
            }
            '\'' if sh == Shell::Cmd => {
                r.cur.text.push(c);
                r.has = true;
            }
            '\'' | '"' => {
                if !r.has {
                    r.cur.quoted = true;
                }
                r.has = true;
                i = copy_quoted(&ch, i, sh, &mut r.cur.text, 0, false)?;
                continue;
            }
            '`' if sh == Shell::Posix => {
                let end = ch[i + 1..].iter().position(|c| *c == '`')?;
                r.cur.text.extend(&ch[i..i + end + 2]);
                r.has = true;
                i += end + 2;
                continue;
            }
            '$' if matches!(next, Some('(' | '{')) && sh != Shell::Cmd => {
                r.cur.text.push('$');
                r.has = true;
                i = copy_group(&ch, i + 1, sh, &mut r.cur.text, 0)?;
                continue;
            }
            '(' if sh == Shell::Power || (sh == Shell::Posix && r.has) => {
                if sh == Shell::Power && ["if", "elseif", "while", "for", "foreach", "catch"].iter().any(|k| r.cur.text.eq_ignore_ascii_case(k)) {
                    r.word();
                }
                r.has = true;
                i = copy_group(&ch, i, sh, &mut r.cur.text, 0)?;
                continue;
            }
            '{' if sh == Shell::Power => {
                // `@{…}` stays one word; a block after a word is a word of its own.
                if r.has && !r.cur.text.ends_with(['@', '$']) {
                    r.word();
                }
                r.has = true;
                i = copy_group(&ch, i, sh, &mut r.cur.text, 0)?;
                continue;
            }
            '(' | ')' => {
                r.parens = true;
                r.word();
            }
            '#' if !r.has && sh != Shell::Cmd => {
                while i < ch.len() && ch[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '&' if next == Some('&') => {
                r.end(Op::And);
                i += 1;
            }
            '|' if next == Some('|') => {
                r.end(Op::Or);
                i += 1;
            }
            '|' => {
                r.end(Op::Pipe);
                if next == Some('&') {
                    i += 1;
                }
            }
            ';' if sh != Shell::Cmd => r.end(Op::Seq),
            '&' if next == Some('>') && sh == Shell::Posix => r.word(),
            '&' if sh == Shell::Power && r.words.is_empty() && !r.has => {} // call operator
            '&' => r.end(if sh == Shell::Cmd { Op::Seq } else { Op::Background }),
            '<' if sh == Shell::Posix && next == Some('<') && ch.get(i + 2) != Some(&'<') => {
                r.word();
                let (delim, at) = heredoc_word(&ch, i + 2);
                docs.push(delim);
                readers.push(r.segs.len());
                // Its text may hold commands to run: not looked at.
                r.writes = true;
                i = at;
                continue;
            }
            '<' | '>' if sh == Shell::Posix && next == Some('(') => {
                r.has = true;
                i = copy_group(&ch, i + 1, sh, &mut r.cur.text, 0)?;
                continue;
            }
            '<' | '>' => {
                let stream = r.has && !r.cur.quoted && r.cur.text.chars().all(|c| c.is_ascii_digit() || c == '*');
                if stream {
                    r.cur = Word::default();
                    r.has = false;
                } else {
                    r.word();
                }
                let mut out = c == '>';
                while let Some(n) = ch.get(i + 1).filter(|n| matches!(n, '>' | '<' | '|')) {
                    out |= *n == '>';
                    i += 1;
                }
                if ch.get(i + 1) == Some(&'&') {
                    i += 1;
                    // `>&2` joins two streams; `>& file` writes.
                    r.writes |= !ch.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '-');
                    while ch.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '-') {
                        i += 1;
                    }
                } else {
                    r.drop_next = true;
                    r.out_next = out;
                }
            }
            _ => {
                r.cur.text.push(c);
                r.has = true;
            }
        }
        i += 1;
        if r.segs.len() > MAX_ITEMS {
            return None;
        }
    }
    r.end(Op::Seq);
    Some(r)
}

// ---------------------------------------------------------------- what each command is

/// File name without folder nor the endings a shell adds by itself, lowercase.
fn program(word: &str) -> String {
    let base = word.rsplit(['/', '\\']).next().unwrap_or(word).to_lowercase();
    for ext in [".exe", ".cmd", ".bat"] {
        if let Some(s) = base.strip_suffix(ext) {
            return s.to_string();
        }
    }
    base
}

fn is_assignment(w: &Word) -> bool {
    !w.quoted
        && w.text.split_once('=').is_some_and(|(k, _)| {
            k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// Runs something hidden inside: its text is not looked at.
fn has_inner_command(s: &str) -> bool {
    s.contains("$(") || s.contains('`')
}

/// Position of the first argument that is not an option. `valued`: options followed by their value.
pub(crate) fn first_plain(args: &[String], valued: &[&str]) -> Option<usize> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if valued.contains(&a) {
            i += 2;
        } else if a.starts_with('-') && a.len() > 1 || a.starts_with('+') {
            i += 1;
        } else {
            return Some(i);
        }
    }
    None
}

/// Name of a script of a project (`npm run <name>`, `make <name>`): by convention its first word says what it does.
fn script_kind(name: &str) -> Kind {
    let low = name.to_lowercase();
    let words: Vec<&str> = low.split([':', '-', '_', '.', '/']).filter(|w| !w.is_empty()).collect();
    const NOT_A_CHECK: [&str; 11] = ["watch", "server", "serve", "dev", "start", "data", "db", "update", "clean", "debug", "ui"];
    if words.iter().any(|w| NOT_A_CHECK.contains(w)) {
        return Kind::Other;
    }
    match words.iter().find(|w| !matches!(**w, "run" | "ci" | "all")).copied().unwrap_or("") {
        "test" | "tests" | "spec" | "specs" | "e2e" | "unittest" | "unittests" | "pytest" | "jest" | "vitest" => Kind::Test,
        "build" | "compile" | "bundle" => Kind::Build,
        "lint" | "eslint" | "typecheck" | "tsc" | "format" | "fmt" | "prettier" | "clippy" => Kind::Lint,
        "deploy" | "publish" => Kind::Push,
        "install" => Kind::Install,
        _ => Kind::Other,
    }
}

/// A script file run directly: only names that leave no doubt.
fn file_kind(path: &str) -> Kind {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    let stem = base.rsplit_once('.').map_or(base.as_str(), |(s, _)| s);
    match stem {
        "test" | "tests" | "run-tests" | "run_tests" | "runtests" | "run-test" | "run_test" | "test-all" | "test_all" | "all-tests" => Kind::Test,
        "build" | "build-all" | "build_all" => Kind::Build,
        "lint" => Kind::Lint,
        "deploy" | "publish" => Kind::Push,
        _ => Kind::Other,
    }
}

fn is_script_file(path: &str) -> bool {
    let low = path.to_lowercase();
    [".sh", ".ps1", ".cmd", ".bat", ".py", ".js", ".mjs", ".cjs", ".ts", ".rb"].iter().any(|e| low.ends_with(e))
        || path.starts_with("./")
        || path.starts_with(".\\")
}

const FILTERS: [&str; 34] = [
    "tail", "head", "grep", "egrep", "fgrep", "rg", "sed", "awk", "tee", "cat", "sort", "uniq", "wc", "cut", "tr", "less", "more", "findstr",
    "find", "jq", "column", "select-object", "select", "select-string", "sls", "out-string", "out-host", "out-null", "out-file", "tee-object",
    "where-object", "measure-object", "format-table", "format-list",
];
const SEARCHES: [&str; 12] = ["grep", "egrep", "fgrep", "rg", "ag", "diff", "cmp", "test", "[", "[[", "findstr", "find"];
pub(crate) const NEUTRAL: [&str; 29] = [
    "cd", "pushd", "popd", "chdir", "set-location", "sl", "push-location", "pop-location", "echo", "printf", "write-host", "write-output",
    "export", "set", "unset", "setlocal", "endlocal", "true", ":", "sleep", "start-sleep", "exit", "pwd", "wait", "chcp", "shopt", "local",
    "@echo", "rem",
];
const FOLDER_MOVES: [&str; 6] = ["cd", "pushd", "chdir", "set-location", "sl", "push-location"];
const INSTALL_SUBS: [&str; 16] = [
    "install", "i", "ci", "add", "update", "up", "upgrade", "uninstall", "remove", "un", "sync", "require", "restore", "get", "reinstall", "link",
];

/// A known tool that only shows its version, its help or a list does nothing else.
fn only_informs(p: &str, args: &[String]) -> bool {
    args.iter().any(|a| {
        let a = a.as_str();
        let common = matches!(
            a,
            "--version" | "--help" | "-h" | "/?" | "-?" | "-help" | "--list" | "--listTests" | "--collect-only" | "--co" | "--list-tests" | "--dry-run" | "--showConfig"
                | "--show-config" | "--fixtures" | "--markers" | "--setup-plan" | "--setup-only"
        ) || matches!(a.to_lowercase().as_str(), "-whatif" | "-whatif:$true");
        common
            || match p {
                "make" | "gmake" | "mingw32-make" => matches!(a, "-n" | "--just-print" | "--recon" | "-q" | "--question"),
                "nmake" => a.eq_ignore_ascii_case("/n"),
                "ctest" => a == "-N" || a.starts_with("--show-only"),
                "go" => a == "-n" || a.trim_start_matches('-').split('=').next() == Some("list") && a.starts_with('-'),
                "jest" | "vitest" => a == "-v",
                "pytest" | "py.test" | "mocha" => a == "-V",
                "tox" | "nox" => matches!(a, "-l" | "--listenvs" | "--list-sessions"),
                "gradle" | "gradlew" => a == "-m",
                "dotnet" => a == "-t",
                "phpunit" => a.starts_with("--list-"),
                _ => false,
            }
    })
}

fn classify(p: &str, args: &[String], after_pipe: bool) -> Class {
    use Kind::*;
    if after_pipe && FILTERS.contains(&p) {
        return Class::Neutral;
    }
    if NEUTRAL.contains(&p) {
        return if args.iter().any(|a| has_inner_command(a)) { Class::Is(Other) } else { Class::Neutral };
    }
    // `-name rm` only looks for that name.
    let mut runs = false;
    if p == "find"
        && args.iter().any(|a| {
            match a.as_str() {
                "-exec" | "-execdir" | "-ok" | "-okdir" => runs = true,
                ";" | "\\;" | "+" => runs = false,
                _ => {}
            }
            a == "-delete" || runs && matches!(program(a).as_str(), "rm" | "unlink")
        })
    {
        return Class::Is(Delete);
    }
    if SEARCHES.contains(&p) || (p == "git" && matches!(git_sub(args), "diff" | "grep")) {
        return Class::Search;
    }
    let kind = known(p, args);
    if kind != Other && only_informs(p, args) {
        return Class::Is(Other);
    }
    Class::Is(kind)
}

fn git_sub(args: &[String]) -> &str {
    first_plain(args, &["-C", "-c", "--git-dir", "--work-tree"]).map_or("", |i| args[i].as_str())
}

/// `git checkout -- x`, `git restore x`, `git switch -f`: what was not committed is lost. `git checkout x` alone is not told
/// apart: `x` may be a branch.
fn throws_work_away(args: &[String]) -> bool {
    let sub = git_sub(args);
    let rest = args.iter().position(|a| a == sub).map_or(&[][..], |i| &args[i + 1..]);
    let any = |l: &[&str]| rest.iter().any(|a| l.contains(&a.as_str()));
    match sub {
        "checkout" if any(&["-f", "--force", "--ours", "--theirs", "-p", "--patch"]) => true,
        "checkout" if any(&["-b", "-B", "--orphan", "-t", "--track"]) => false,
        "checkout" => {
            let names: Vec<&String> = rest.iter().filter(|a| *a == "--" || !a.starts_with('-')).collect();
            match names.iter().position(|a| *a == "--") {
                Some(i) => i + 1 < names.len(),
                None => names.len() > 1 || names.iter().any(|a| everything(a)),
            }
        }
        "restore" => {
            let short = |c: char| rest.iter().any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(c));
            !(any(&["--staged"]) || short('S')) || any(&["--worktree"]) || short('W')
        }
        "switch" => any(&["-f", "--force", "--discard-changes"]),
        _ => false,
    }
}

fn everything(path: &str) -> bool {
    matches!(path, "." | "./" | ":/") || path.contains('*')
}

/// The last name of `scp` or `rsync` is where the files go: `host:folder` is another machine, `D:/x` is not.
fn to_remote(p: &str, args: &[String]) -> bool {
    if p == "rsync" && args.iter().any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('n')) {
        return false;
    }
    let valued = |a: &str| matches!(a, "-e" | "--rsh" | "--exclude" | "--include" | "-f" | "--filter");
    let last = args.iter().enumerate().filter(|(i, a)| !a.starts_with('-') && !(p == "rsync" && *i > 0 && valued(&args[i - 1]))).last();
    last.is_some_and(|(_, a)| a.split_once(':').is_some_and(|(host, _)| host.chars().count() > 1 && !host.contains(['/', '\\'])))
}

/// The request goes to this computer itself, or to one of its files: nothing goes online.
fn stays_here(args: &[String]) -> bool {
    // `None`: not an address.
    let here = |a: &str| -> Option<bool> {
        let low = a.to_lowercase();
        let low = low.strip_prefix("--url=").unwrap_or(&low);
        let (scheme, rest) = low.split_once("://").unwrap_or(("", low));
        if scheme == "file" {
            return Some(true);
        }
        let host = rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
        let host = if host.starts_with('[') { host.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
        let local = matches!(host, "localhost" | "127.0.0.1" | "[::1") || host.ends_with(".localhost");
        (local || matches!(scheme, "http" | "https" | "ftp" | "ftps" | "sftp" | "scp")).then_some(local)
    };
    // What follows these is a file, a text or a relay, not where the request goes.
    let valued = |a: &str| {
        matches!(
            a,
            "-T" | "--upload-file" | "-F" | "--form" | "--form-string" | "-d" | "--data" | "--data-binary" | "--data-raw" | "--data-urlencode" | "-H" | "--header"
                | "-o" | "--output" | "-u" | "--user" | "-x" | "--proxy" | "-e" | "--referer" | "-A" | "--user-agent" | "-b" | "-c" | "-X" | "--request"
        ) || matches!(a.to_lowercase().as_str(), "-infile" | "-outfile" | "-body" | "-headers" | "-proxy")
    };
    let seen: Vec<bool> = args.iter().enumerate().filter(|(i, _)| *i == 0 || !valued(&args[i - 1])).filter_map(|(_, a)| here(a)).collect();
    !seen.is_empty() && seen.iter().all(|h| *h)
}

/// A file of this computer goes out with the request.
fn sends_file(p: &str, args: &[String]) -> bool {
    if stays_here(args) {
        return false;
    }
    let given = |names: &[&str], is_file: &dyn Fn(&str) -> bool| {
        args.iter().enumerate().any(|(i, a)| {
            let value = names.iter().find_map(|n| {
                let glued = a.strip_prefix(n)?;
                if glued.is_empty() { args.get(i + 1).map(String::as_str) } else if n.starts_with("--") { glued.strip_prefix('=') } else { Some(glued) }
            });
            value.is_some_and(is_file)
        })
    };
    // `@-` is what the command before gives, not a file. `mail=a@b.c` is a text.
    let named = |v: &str| v.len() > 1 && v.starts_with(['@', '<']) && &v[1..] != "-";
    match p {
        "curl" => {
            given(&["-T", "--upload-file"], &|_| true)
                || given(&["-F", "--form"], &|v| v.split_once('=').is_some_and(|(_, v)| named(v)))
                || given(&["-d", "--data", "--data-binary", "--data-urlencode"], &|v| v.starts_with('@') && named(v))
        }
        "wget" => given(&["--post-file", "--body-file"], &|_| true),
        _ => args.iter().any(|a| a.to_lowercase().starts_with("-inf")),
    }
}

/// Code without its comments and without what its quotes hold: `print('os.remove(')` removes nothing.
fn bare_code(code: &str, python: bool) -> String {
    let ch: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if python && c == '#' || !python && c == '/' && ch.get(i + 1) == Some(&'/') {
            while i < ch.len() && ch[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if !matches!(c, '\'' | '"') && (python || c != '`') {
            out.push(c);
            i += 1;
            continue;
        }
        let long = python && ch.get(i + 1) == Some(&c) && ch.get(i + 2) == Some(&c);
        let marks = if long { 3 } else { 1 };
        i += marks;
        while i < ch.len() {
            if ch[i] == '\\' {
                i += 2;
            } else if ch[i..].iter().take(marks).filter(|x| **x == c).count() == marks {
                i += marks;
                break;
            } else if ch[i] == '\n' && !long && c != '`' {
                // It never closed: a quote in a regular expression, for example.
                break;
            } else {
                i += 1;
            }
        }
    }
    out
}

/// A few lines of Python or JavaScript given to the interpreter: only calls that leave no doubt.
fn inline_kind(code: &str, python: bool) -> Kind {
    const DELETES: [&str; 16] = [
        "rmtree(", "os.remove(", "os.unlink(", ".unlink(", "os.rmdir(", ".rmdir(", "send2trash(", "os.removedirs(",
        "rmSync(", "unlinkSync(", "rmdirSync(", "fs.rm(", "fsp.rm(", "promises.rm(", "fs.unlink(", "rimraf(",
    ];
    let code = bare_code(code, python);
    if DELETES.iter().any(|d| code.contains(d)) { Kind::Delete } else { Kind::Other }
}

fn known(p: &str, args: &[String]) -> Kind {
    use Kind::*;
    let has = |x: &str| args.iter().any(|a| a == x);
    let at = |valued: &[&str]| first_plain(args, valued).map_or("", |i| args[i].as_str());
    let after = |valued: &[&str]| -> &str {
        first_plain(args, valued).and_then(|i| first_plain(&args[i + 1..], valued).map(|j| args[i + 1 + j].as_str())).unwrap_or("")
    };
    match p {
        "vitest" if matches!(at(&[]), "list" | "init" | "bench") => Other,
        "pytest" | "py.test" | "jest" | "vitest" | "mocha" | "ava" | "jasmine" | "karma" | "tox" | "nox" | "rspec" | "phpunit" | "pest" | "ctest"
        | "busted" | "bats" | "gotestsum" | "invoke-pester" | "unittest" => Test,
        "cypress" if at(&[]) == "run" => Test,
        "playwright" if at(&[]) == "test" => Test,
        "playwright" if matches!(at(&[]), "install" | "install-deps" | "uninstall") => Install,
        "puppeteer" if at(&[]) == "browsers" && after(&[]) == "install" => Install,
        "code" | "cursor" if has("--install-extension") || has("--uninstall-extension") => Install,
        "msiexec" if args.iter().any(|a| matches!(a.to_lowercase().as_str(), "/i" | "/x" | "/package" | "/uninstall")) => Install,
        "eslint" | "prettier" | "flake8" | "pylint" | "mypy" | "pyright" | "black" | "isort" | "stylelint" | "biome" | "oxlint" | "shellcheck"
        | "golangci-lint" | "rubocop" | "ktlint" | "hadolint" | "yamllint" | "markdownlint" | "svelte-check" | "vue-tsc" | "invoke-scriptanalyzer" => Lint,
        "ruff" if matches!(at(&[]), "check" | "format" | "") => Lint,
        "tsc" => if has("--noEmit") { Lint } else { Build },
        "webpack" if !has("serve") => Build,
        "rollup" | "esbuild" | "msbuild" | "gcc" | "g++" | "clang" | "clang++" | "cl" | "rustc" | "javac" | "kotlinc" | "swiftc" | "csc" | "ninja"
        | "pyinstaller" | "iscc" | "makensis" => Build,
        "vite" | "next" | "nuxt" | "astro" | "parcel" | "tauri" | "electron-builder" if at(&[]) == "build" => Build,
        "cmake" if has("--build") => Build,
        "meson" => match at(&[]) { "compile" => Build, "test" => Test, _ => Other },
        "cargo" => match at(&["--manifest-path", "--config"]) {
            "test" | "t" => if has("--no-run") { Build } else { Test },
            "nextest" if after(&[]) == "run" || after(&[]) == "r" => if has("--no-run") { Build } else { Test },
            "build" | "b" | "check" | "c" | "doc" | "rustc" => Build,
            "clippy" | "fmt" => Lint,
            "install" | "add" | "remove" | "update" => Install,
            "publish" => Push,
            "tauri" if after(&[]) == "build" => Build,
            "xtask" => script_kind(after(&[])),
            _ => Other,
        },
        "go" => match at(&[]) {
            "test" => if has("-c") { Build } else { Test },
            "build" => Build,
            "vet" | "fmt" => Lint,
            "install" | "get" => Install,
            "mod" if after(&[]) == "download" => Install,
            _ => Other,
        },
        "gofmt" | "rustfmt" | "clang-format" => Lint,
        "dotnet" => match at(&[]) {
            "test" => Test,
            "build" | "publish" | "pack" | "msbuild" => Build,
            "format" => Lint,
            "restore" | "add" | "remove" => Install,
            "tool" if INSTALL_SUBS.contains(&after(&[])) => Install,
            "nuget" if after(&[]) == "push" => Push,
            _ => Other,
        },
        "mvn" | "mvnw" | "gradle" | "gradlew" => {
            // `-x test`: this one is left out.
            let left_out = |i: usize| i > 0 && matches!(args[i - 1].as_str(), "-x" | "--exclude-task");
            let goals: Vec<&str> =
                args.iter().enumerate().filter(|(i, a)| !a.starts_with('-') && !left_out(*i)).map(|(_, a)| a.rsplit(':').next().unwrap_or(a)).collect();
            let any = |l: &[&str]| goals.iter().any(|g| l.contains(g));
            let skips = args.iter().enumerate().any(|(i, a)| a.starts_with("-DskipTests") || a.starts_with("-Dmaven.test.skip") || a.starts_with("-DskipITs") || (left_out(i) && matches!(a.rsplit(':').next(), Some("test" | "check"))));
            if any(&["deploy", "publish"]) { Push }
            else if skips { if any(&["package", "verify", "compile", "assemble", "build", "install"]) { Build } else { Other } }
            else if any(&["test", "verify", "check", "connectedAndroidTest", "testDebugUnitTest", "integrationTest"]) { Test }
            else if any(&["package", "compile", "assemble", "build", "install", "assembleDebug", "assembleRelease", "bundleRelease"]) { Build }
            else { Other }
        }
        "deno" => match at(&[]) { "test" => Test, "lint" | "fmt" | "check" => Lint, "compile" => Build, "task" => script_kind(after(&[])), "install" | "add" => Install, _ => Other },
        "swift" | "zig" | "bazel" | "flutter" | "dart" | "mix" => match at(&[]) {
            "test" => Test,
            "build" | "compile" => Build,
            "analyze" | "format" => Lint,
            "pub" | "deps.get" => Install,
            _ => Other,
        },
        "rake" | "just" | "task" | "turbo" | "nx" | "invoke" => {
            let name = if at(&[]) == "run" { after(&[]) } else { at(&[]) };
            script_kind(name.rsplit(':').next().filter(|_| p == "nx").unwrap_or(name))
        }
        "make" | "gmake" | "mingw32-make" | "nmake" => {
            let valued = ["-C", "-f", "-j", "-I"];
            let Some(i) = first_plain(args, &valued) else { return Build };
            let mut goals = args[i..].iter().filter(|a| !a.starts_with('-') && !a.contains('=') && !a.chars().all(|c| c.is_ascii_digit())).peekable();
            if goals.peek().is_none() {
                return Build;
            }
            goals
                .map(|g| match g.as_str() { "all" => Build, "check" => Test, g => script_kind(g) })
                .find(|k| *k != Other)
                .unwrap_or(Other)
        }
        "npm" | "pnpm" | "yarn" | "bun" => {
            let valued = ["--prefix", "-C", "-w", "--workspace", "--filter", "-F", "--dir", "--cwd"];
            let Some(i) = first_plain(args, &valued) else { return if p == "yarn" && args.is_empty() { Install } else { Other } };
            let rest = &args[i + 1..];
            let name = first_plain(rest, &valued).map_or("", |j| rest[j].as_str());
            match args[i].as_str() {
                "test" | "t" | "tst" => Test,
                "run" | "run-script" => script_kind(name),
                "publish" => Push,
                "workspace" if p == "yarn" => script_kind(rest.get(1).map_or("", String::as_str)),
                "build" if p == "bun" => Build,
                "rm" => Install,
                s if INSTALL_SUBS.contains(&s) => Install,
                s if p == "pnpm" || p == "yarn" => script_kind(s),
                _ => Other,
            }
        }
        "pip" | "pip3" | "pipx" | "poetry" | "pdm" | "rye" | "pipenv" | "conda" | "mamba" | "apt" | "apt-get" | "dnf" | "yum" | "brew" | "choco"
        | "scoop" | "winget" | "gem" | "bundle" | "composer" | "apk" | "snap" | "flatpak" => {
            if p == "poetry" && matches!(at(&[]), "build" | "publish") {
                return if at(&[]) == "build" { Build } else { Push };
            }
            if INSTALL_SUBS.contains(&at(&["-n", "--name", "-r"])) { Install } else { Other }
        }
        "uv" => match at(&[]) {
            "add" | "sync" | "remove" => Install,
            "pip" | "tool" | "python" if INSTALL_SUBS.contains(&after(&[])) => Install,
            "build" => Build,
            "publish" => Push,
            _ => Other,
        },
        "pacman" if args.first().is_some_and(|a| a.starts_with("-S") || a.starts_with("-U") || a.starts_with("-R")) => Install,
        "rustup" if matches!(at(&[]), "update" | "install" | "component" | "target" | "toolchain") => Install,
        "install-module" | "install-package" | "install-script" | "update-module" | "uninstall-module" | "uninstall-package" | "add-appxpackage"
        | "remove-appxpackage" => Install,
        "rm" | "rmdir" | "rd" | "del" | "erase" | "unlink" | "shred" | "trash" | "remove-item" | "ri" | "mkfs" | "format-volume" | "dropdb" | "clear-recyclebin" => Delete,
        "git" => match git_sub(args) {
            "push" => Push,
            "clone" | "fetch" | "pull" | "ls-remote" => Network,
            "rm" | "clean" => Delete,
            "reset" if has("--hard") => Delete,
            "branch" if has("-D") || has("-d") || has("--delete") => Delete,
            "stash" if has("drop") || has("clear") => Delete,
            "worktree" if has("remove") => Delete,
            "checkout" | "restore" | "switch" if throws_work_away(args) => Delete,
            _ => Other,
        },
        "docker" | "podman" => match at(&["--context", "-H"]) {
            "build" | "buildx" => Build,
            "push" => Push,
            "pull" | "login" => Network,
            "rm" | "rmi" => Delete,
            "compose" if after(&["-f", "-p"]) == "build" => Build,
            "system" | "volume" | "image" | "container" if has("prune") || has("rm") => Delete,
            _ => Other,
        },
        "twine" if at(&[]) == "upload" => Push,
        "vercel" | "netlify" | "firebase" | "fly" | "flyctl" | "wrangler" if at(&[]) == "deploy" || (p == "vercel" && (args.is_empty() || has("--prod"))) => Push,
        "gh" => match (at(&[]), after(&[])) {
            ("pr", "create" | "merge") | ("release", "create" | "upload") | ("repo" | "issue" | "gist", "create") => Push,
            _ => Network,
        },
        "scp" | "rsync" if to_remote(p, args) => Push,
        "curl" | "wget" | "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" if sends_file(p, args) => Push,
        "aws" if at(&[]) == "s3" && matches!(after(&[]), "cp" | "mv" | "sync") && args.iter().rfind(|a| !a.starts_with('-')).is_some_and(|a| a.starts_with("s3://")) => Push,
        "curl" | "wget" | "ssh" | "scp" | "sftp" | "rsync" | "ftp" | "telnet" | "nc" | "ping" | "nslookup" | "dig" | "invoke-webrequest" | "iwr"
        | "invoke-restmethod" | "irm" | "start-bitstransfer" | "aws" | "gcloud" | "az" => Network,
        _ => Other,
    }
}

// ---------------------------------------------------------------- how much a deletion can take

/// Folders that a build or a tool makes again, and temporary ones: clearing them is ordinary work.
const REBUILT: [&str; 17] = [
    "node_modules", "target", "dist", "build", "out", "coverage", "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache",
    ".next", ".nuxt", ".turbo", ".cache", ".parcel-cache", "tmp", "temp",
];

/// One target of a deletion: a rebuilt folder itself (or all it holds), or anything under a temporary folder.
fn throwaway(target: &str) -> bool {
    let t = target.to_lowercase().replace('\\', "/");
    let parts: Vec<&str> = t.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    // `/tmp` itself is everything that is there.
    if parts.contains(&"..") || (t.starts_with('/') && parts.len() < 2) {
        return false;
    }
    if t.starts_with("$tmpdir") || t.starts_with("$env:temp") || t.starts_with("%temp%") {
        return true;
    }
    // Under a temporary folder, not the temporary folder's whole drive or nothing at all.
    if parts.iter().enumerate().any(|(i, p)| matches!(*p, "tmp" | "temp" | "scratchpad") && i + 1 < parts.len()) {
        return true;
    }
    parts.iter().rev().find(|p| **p != "*").is_some_and(|p| REBUILT.contains(p))
}

/// True when a deletion can take many things at once. `piped`: what it removes comes from the command before.
fn wide(words: &[String], piped: bool) -> bool {
    let Some((program, args)) = words.split_first() else { return false };
    let low: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
    let has = |x: &str| low.iter().any(|a| a == x);
    // `-rf` holds r. Only a bundle of one-letter flags: PowerShell's `-Force` is a word, not r among others.
    let short = |c: char| args.iter().any(|a| a.strip_prefix('-').is_some_and(|f| f.contains(c) && f.chars().all(|l| "rRfvdiIxXqn".contains(l))));
    let cmd_style = matches!(program.as_str(), "del" | "erase" | "rd" | "rmdir");
    let flag = |a: &str| a.starts_with('-') || (cmd_style && a.len() == 2 && a.starts_with('/'));
    // `-ErrorAction SilentlyContinue`: the word after it is no target.
    let targets: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !flag(a) && !a.contains('>') && !(*i > 0 && matches!(low[i - 1].as_str(), "-erroraction" | "-ea")))
        .flat_map(|(_, a)| a.split(','))
        .filter(|a| !a.is_empty())
        .collect();
    let limited = !piped && !targets.is_empty() && targets.iter().all(|t| throwaway(t));
    let wildcard = targets.iter().any(|t| t.contains(['*', '?']));
    match program.as_str() {
        "rm" | "rmdir" | "rd" | "del" | "erase" | "remove-item" | "ri" | "unlink" | "shred" | "trash" => {
            let recursive = short('r') || short('R') || has("--recursive") || has("/s") || low.iter().any(|a| a.len() > 1 && "-recurse".starts_with(a.as_str()));
            (recursive || wildcard || piped) && !limited
        }
        // Its first words are where it looks; none means the current folder.
        "find" => {
            let places: Vec<&String> = args.iter().take_while(|a| !a.starts_with('-')).collect();
            places.is_empty() || !places.iter().all(|t| throwaway(t))
        }
        "mkfs" | "format-volume" | "dropdb" | "clear-recyclebin" => true,
        "git" => match git_sub(args) {
            "clean" => !has("-n") && !has("--dry-run") && (short('f') || has("--force")),
            "reset" => has("--hard"),
            "rm" => short('r') && !has("--cached") && !has("--dry-run"),
            "stash" => has("clear"),
            "checkout" | "restore" | "switch" => has("-f") || has("--force") || has("--discard-changes") || args.iter().any(|a| everything(a)),
            _ => false,
        },
        "docker" | "podman" => has("prune"),
        _ => false,
    }
}

// ---------------------------------------------------------------- wrappers and nested shells

/// Drops `n` words, then any option; `valued` options take their value along.
fn drop_options(words: &mut Vec<Word>, n: usize, valued: &[&str]) {
    let mut n = n;
    while let Some(w) = words.get(n) {
        if valued.contains(&w.text.as_str()) {
            n += 2;
        } else if w.text.starts_with('-') && w.text.len() > 1 {
            n += 1;
        } else {
            break;
        }
    }
    words.drain(..n.min(words.len()));
}

/// What was in front of a command, for "it only looks".
#[derive(Default)]
struct Front {
    /// It may write by itself (`nohup`, `time -o f`, `npx`), or change what the command does (`PAGER=… git log`).
    unsure: bool,
    /// `xargs`: some of the arguments are not in the line.
    more_args: bool,
}

/// Removes what only starts another command: `sudo`, `npx`, `uv run`, `timeout 60`, `NAME=value`…
fn unwrap(words: &mut Vec<Word>) -> Front {
    let mut front = Front::default();
    for _ in 0..12 {
        let set = words.iter().take_while(|w| is_assignment(w) && !has_inner_command(&w.text)).count();
        let set = set.min(words.len().saturating_sub(1));
        let harmless = |w: &Word| ["LC_", "LANG=", "TZ=", "NO_COLOR=", "TERM=", "COLUMNS="].iter().any(|n| w.text.starts_with(n));
        front.unsure |= !words[..set].iter().all(harmless);
        words.drain(..set);
        let Some(first) = words.first() else { return front };
        let p = program(&first.text);
        let second = words.get(1).map_or(String::new(), |w| w.text.clone());
        match (p.as_str(), second.as_str()) {
            // Only says where a program is.
            ("command", "-v" | "-V") => return front,
            ("sudo" | "doas", _) => drop_options(words, 1, &["-u", "-g"]),
            ("env" | "cross-env" | "nohup" | "time" | "command" | "exec" | "winpty" | "call" | "xvfb-run" | "stdbuf" | "nice", _) if words.len() > 1 => {
                drop_options(words, 1, &["-n", "-u"])
            }
            ("timeout" | "gtimeout", _) if words.len() > 2 => {
                drop_options(words, 1, &["-k", "-s"]);
                if !words.is_empty() {
                    words.remove(0);
                }
            }
            ("xargs", _) if words.len() > 1 => drop_options(words, 1, &["-n", "-I", "-P", "-L", "-d", "-s"]),
            ("npx" | "bunx" | "uvx" | "pnpx", _) if words.len() > 1 => drop_options(words, 1, &["-p", "--package", "--from", "--with"]),
            ("npm" | "pnpm", "exec" | "x" | "dlx") | ("yarn", "exec" | "dlx") | ("bun", "x") => drop_options(words, 2, &["-p", "--package"]),
            ("uv" | "poetry" | "pipenv" | "pdm" | "hatch" | "rye", "run") => drop_options(words, 2, &["--with", "--extra", "--group", "-p", "--python"]),
            ("bundle", "exec") => drop_options(words, 2, &[]),
            ("wsl", _) if words.len() > 1 => drop_options(words, 1, &["-d", "-u", "--cd"]),
            _ => return front,
        }
        match p.as_str() {
            "xargs" => front.more_args = true,
            "command" | "exec" | "sudo" | "doas" | "timeout" | "gtimeout" | "nice" | "stdbuf" | "winpty" | "call" => {}
            // `time -o f`, `env -S "…"`.
            "time" | "env" => front.unsure |= second.starts_with('-'),
            _ => front.unsure = true,
        }
    }
    front
}

/// What a shell started by the line runs.
enum Inner {
    Text(String, Shell),
    File(String),
    Hidden,
}

fn joined(words: &[Word]) -> String {
    match words {
        [one] => one.text.clone(),
        many => many
            .iter()
            .map(|w| if w.quoted && w.text.contains(char::is_whitespace) { format!("\"{}\"", w.text) } else { w.text.clone() })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn nested(p: &str, args: &[Word]) -> Option<Inner> {
    match p {
        "bash" | "sh" | "zsh" | "dash" => {
            for (i, a) in args.iter().enumerate() {
                // Reads the script without running it.
                if a.text == "--version" || a.text == "--help" || a.text.starts_with('-') && !a.text.starts_with("--") && a.text.contains('n') {
                    return Some(Inner::Hidden);
                }
                if a.text.starts_with('-') && !a.text.starts_with("--") && a.text.contains('c') {
                    return Some(args.get(i + 1).map_or(Inner::Hidden, |t| Inner::Text(t.text.clone(), Shell::Posix)));
                }
                if !a.text.starts_with('-') {
                    return Some(Inner::File(a.text.clone()));
                }
            }
            Some(Inner::Hidden)
        }
        "cmd" => {
            let at = args.iter().position(|a| matches!(a.text.to_lowercase().as_str(), "/c" | "//c" | "/k"));
            Some(at.filter(|i| i + 1 < args.len()).map_or(Inner::Hidden, |i| Inner::Text(joined(&args[i + 1..]), Shell::Cmd)))
        }
        "powershell" | "pwsh" => {
            let mut i = 0;
            while i < args.len() {
                match args[i].text.to_lowercase().as_str() {
                    "-command" | "-c" => return Some(args.get(i + 1).map_or(Inner::Hidden, |_| Inner::Text(joined(&args[i + 1..]), Shell::Power))),
                    "-file" | "-f" => return Some(args.get(i + 1).map_or(Inner::Hidden, |w| Inner::File(w.text.clone()))),
                    "-encodedcommand" | "-enc" | "-e" => return Some(Inner::Hidden),
                    "-executionpolicy" | "-ep" | "-ex" | "-windowstyle" | "-version" => i += 2,
                    a if a.starts_with('-') => i += 1,
                    _ => return Some(Inner::Text(joined(&args[i..]), Shell::Power)),
                }
            }
            Some(Inner::Hidden)
        }
        _ => None,
    }
}

/// `cd` target added to the folder. Lowercase, `/`, `/d/x` as `d:/x`.
fn move_to(folder: &str, target: &str) -> String {
    let clean = |s: &str| {
        let s = s.replace('\\', "/").to_lowercase();
        let b = s.as_bytes();
        if b.len() >= 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b.len() == 2 || b[2] == b'/') {
            format!("{}:{}", b[1] as char, &s[2..])
        } else {
            s
        }
    };
    let t = clean(target);
    let rooted = t.starts_with(['/', '~', '$', '%']) || t.as_bytes().get(1) == Some(&b':');
    let full = if rooted { t } else { format!("{}/{t}", clean(folder)) };
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

impl Line {
    fn push(&mut self, class: Class, words: Vec<String>, folder: &str, op: Op) {
        self.items.push(Item { class, words, folder: folder.to_string(), op });
    }

    /// Reads `text` as one more part of the line; what follows it is linked by `op`.
    fn read(&mut self, text: &str, sh: Shell, folder: &mut String, op: Op, depth: usize) {
        let start = self.items.len();
        let segs = if depth > MAX_DEPTH || self.items.len() > MAX_ITEMS { None } else { split(text, sh) };
        let Some(Reader { segs, parens, writes, .. }) = segs else {
            self.control = true;
            self.may_write = true;
            self.push(Class::Is(Kind::Other), vec![text.trim().to_string()], folder, op);
            return;
        };
        self.may_write |= writes;
        let (mut stop_on_error, mut pipe_fails) = (false, false);
        let mut after_pipe = false;
        let mut in_list = false;
        for seg in segs {
            let mut words = seg.words;
            // `set -e` lets the failure of `a` go in `a && b`.
            let listed = in_list;
            in_list = match seg.op {
                Op::And | Op::Or => true,
                Op::Pipe => in_list,
                _ => false,
            };
            let link = match seg.op {
                Op::Seq if stop_on_error && !listed => Op::And,
                Op::Pipe if pipe_fails => Op::And,
                o => o,
            };
            let piped = std::mem::replace(&mut after_pipe, seg.op == Op::Pipe);
            if sh == Shell::Posix && words[0].text == "set" {
                let mut on = true;
                for o in words[1..].iter().map(|w| w.text.as_str()) {
                    match o {
                        "errexit" => stop_on_error = on,
                        "pipefail" => pipe_fails = on,
                        _ if o.starts_with(['-', '+']) => {
                            on = o.starts_with('-');
                            if o.contains('e') {
                                stop_on_error = on;
                            }
                        }
                        _ => {}
                    }
                }
                // Inside parentheses it would only hold there: not followed that far.
                if parens {
                    (stop_on_error, pipe_fails) = (false, false);
                }
            }
            // Runs something that is not looked at.
            let hides = words.iter().any(|w| {
                has_inner_command(&w.text) || !w.quoted && (w.text.contains('(') || sh == Shell::Power && w.text.contains('{') && !only_compares(&w.text))
            });
            if sh == Shell::Power {
                if self.power_block(&words, folder, link, depth) {
                    continue;
                }
                // `$file.IsReadOnly = $true` changes the file.
                let first = &words[0];
                self.may_write |= !first.quoted
                    && first.text.starts_with('$')
                    && first.text.split_once('=').map_or(first.text.contains('.') && words.get(1).is_some_and(|w| w.text.ends_with('=')), |(name, _)| name.contains('.'));
                if !strip_power_assignment(&mut words) {
                    self.may_write |= hides || words.iter().any(|w| w.text.contains('('));
                    let hidden = words.iter().any(|w| !w.quoted && w.text.contains('('));
                    let low: String = words.iter().map(|w| w.text.to_lowercase()).collect();
                    let deletes = ["]::delete(", ").delete(", "]::deletefile(", "]::deletedirectory("].iter().any(|d| low.contains(d));
                    let class = if deletes {
                        Class::Is(Kind::Delete)
                    } else if hidden { Class::Is(Kind::Other) } else { Class::Neutral };
                    self.push(class, words.into_iter().map(|w| w.text).collect(), folder, link);
                    continue;
                }
            }
            self.may_write |= hides;
            if sh == Shell::Posix {
                // `run() {`: only defined here. `{ … } &`, `{ … } || true`: what follows changes what the end tells.
                let defines = !words[0].quoted && (words[0].text.ends_with("()") || words.get(1).is_some_and(|w| w.text == "{" && !w.quoted));
                let closes = !words[0].quoted && words[0].text == "}" && !(seg.op == Op::Seq);
                self.control |= defines || closes;
                if self.strip_keywords(&mut words) {
                    continue;
                }
            }
            let front = unwrap(&mut words);
            self.may_write |= front.unsure || front.more_args && !words.first().is_some_and(|w| reads_anything(&program(&w.text)));
            self.command(words, &seg.body, piped, folder, link, depth);
        }
        // `a || (b && c)`: the parentheses are not kept, so what ran is not known.
        self.control |= parens && self.items[start..].iter().any(|i| i.op == Op::Or);
        self.trailing_exit(start);
        if let Some(last) = self.items[start..].last_mut() {
            // A part sent to the background stays there.
            if last.op != Op::Background {
                last.op = op;
            }
        }
    }

    /// `then`, `do`, `{`… in front of a command. True when nothing is left of it.
    fn strip_keywords(&mut self, words: &mut Vec<Word>) -> bool {
        let mut gone = 0;
        while let Some(w) = words.get(gone).filter(|w| !w.quoted) {
            match w.text.as_str() {
                "{" => {}
                "if" | "then" | "elif" | "else" | "do" | "while" | "until" | "!" => self.control = true,
                "}" | "fi" | "done" | "esac" => {
                    words.clear();
                    break;
                }
                "for" | "case" | "select" | "function" => {
                    self.control = true;
                    words.clear();
                    break;
                }
                _ => break,
            }
            gone += 1;
        }
        words.drain(..gone.min(words.len()));
        words.is_empty()
    }

    /// PowerShell `if (…) { … }`, `try { … }`, `ForEach-Object { … }`. True when the segment was one.
    fn power_block(&mut self, words: &[Word], folder: &mut String, link: Op, depth: usize) -> bool {
        let low = words[0].text.to_lowercase();
        if words[0].quoted || !matches!(low.as_str(), "if" | "else" | "elseif" | "try" | "catch" | "finally" | "foreach" | "for" | "while" | "do" | "foreach-object" | "%") {
            return false;
        }
        let blocks: Vec<&str> = words.iter().filter(|w| !w.quoted).filter_map(|w| w.text.strip_prefix('{')?.strip_suffix('}')).collect();
        let condition = words.get(1).map(|w| w.text.replace(' ', "").to_lowercase()).unwrap_or_default();
        let went_well = matches!(condition.as_str(), "($?)" | "($lastexitcode-eq0)");
        if low == "if" && went_well && words.len() == 3 && blocks.len() == 1 {
            // `a; if ($?) { b }` is how Windows PowerShell writes `a && b`.
            if let Some(prev) = self.items.last_mut().filter(|i| i.op == Op::Seq) {
                prev.op = Op::And;
                // Only a program leaves an exit code behind; `cd` or `Remove-Item` do not.
                self.skippable |= prev.class == Class::Neutral || prev.words.first().is_none_or(|w| w.contains('-') || FOLDER_MOVES.contains(&w.as_str()));
            } else {
                self.control = true;
            }
            self.read(blocks[0], Shell::Power, folder, link, depth + 1);
            return true;
        }
        self.control = true;
        self.may_write = true;
        for b in blocks {
            self.read(b, Shell::Power, folder, link, depth + 1);
        }
        true
    }

    /// One simple command, wrappers removed.
    fn command(&mut self, words: Vec<Word>, body: &str, piped: bool, folder: &mut String, op: Op, depth: usize) {
        let Some(first) = words.first() else { return };
        if words.len() == 1 && is_assignment(first) {
            let class = if has_inner_command(&first.text) { Class::Is(Kind::Other) } else { Class::Neutral };
            self.push(class, vec![first.text.clone()], folder, op);
            return;
        }
        let p = program(&first.text);
        let texts: Vec<String> = words.iter().map(|w| w.text.clone()).collect();
        let args = &texts[1..];
        match nested(&p, &words[1..]) {
            Some(Inner::Text(text, sh)) => return self.read(&text, sh, folder, op, depth + 1),
            Some(Inner::File(file)) => {
                self.may_write = true;
                let kind = if only_informs("", args) { Kind::Other } else { file_kind(&file) };
                return self.push(Class::Is(kind), texts, folder, op);
            }
            Some(Inner::Hidden) => {
                self.may_write = true;
                return self.push(Class::Is(Kind::Other), texts, folder, op);
            }
            None => {}
        }
        self.may_write |= is_script_file(&first.text) || !only_reads(&p, args);
        if FOLDER_MOVES.contains(&p.as_str()) {
            let target = args.iter().find(|a| !matches!(a.to_lowercase().as_str(), "/d" | "-path" | "-literalpath" | "--"));
            if let Some(t) = target {
                *folder = move_to(folder, t);
            }
        }
        let class = match p.as_str() {
            "." | "source" => {
                let venv = args.first().is_some_and(|a| program(a).starts_with("activate"));
                if venv { Class::Neutral } else { Class::Is(args.first().map_or(Kind::Other, |a| file_kind(a))) }
            }
            _ if p.starts_with("activate") => Class::Neutral,
            _ if p.starts_with("python") || p == "py" => Class::Is(python(args, body)),
            "node" | "tsx" | "ts-node" => Class::Is(node(args, body)),
            "ruby" | "perl" | "php" => Class::Is(first_plain(args, &[]).map_or(Kind::Other, |i| file_kind(&args[i]))),
            _ => match classify(&p, args, piped) {
                Class::Is(Kind::Other) if is_script_file(&first.text) && !matches!(p.as_str(), "gradlew" | "mvnw") => Class::Is(file_kind(&first.text)),
                c => c,
            },
        };
        let class = match class {
            Class::Is(k) if k != Kind::Other && only_informs(&p, args) => Class::Is(Kind::Other),
            c => c,
        };
        let mut texts = texts;
        texts[0] = p;
        // `python -m pytest` and `pytest` are the same command.
        if texts[0].starts_with("py") && texts.get(1).map(String::as_str) == Some("-m") && texts.len() > 2 {
            texts.drain(..2);
        }
        self.push(class, texts, folder, op);
    }

    /// `…; exit $LASTEXITCODE`: the line ends with the code of the command before.
    fn trailing_exit(&mut self, start: usize) {
        let Some(last) = self.items.last().filter(|_| self.items.len() > start + 1) else { return };
        if last.words.first().map(String::as_str) != Some("exit") {
            return;
        }
        let code = last.words.get(1).map(|s| s.to_lowercase());
        let through_pipe = matches!(code.as_deref(), Some("$lastexitcode" | "${pipestatus[0]}"));
        if through_pipe || matches!(code.as_deref(), None | Some("$?")) {
            self.items.pop();
            while through_pipe && self.items.len() > start + 1 && self.items[self.items.len() - 2].op == Op::Pipe && self.items[self.items.len() - 1].class == Class::Neutral {
                self.items.pop();
            }
        }
    }

    /// Commands whose result the exit code of the line gives, last one first. True: it is sure to have been started.
    fn deciders(&self) -> Vec<(usize, bool)> {
        let mut out = Vec::new();
        if self.control || self.items.last().is_none_or(|i| i.op == Op::Background) {
            return out;
        }
        let mut i = self.items.len() - 1;
        loop {
            let before = i.checked_sub(1).map(|b| self.items[b].op);
            out.push((i, before != Some(Op::Or)));
            // Behind a pipe, only the last command decides.
            while i > 0 && self.items[i - 1].op == Op::Pipe {
                i -= 1;
            }
            if i == 0 || self.items[i - 1].op != Op::And {
                return out;
            }
            i -= 1;
        }
    }
}

/// `{ $_.Name -match 'x' }`: a condition, nothing that runs.
fn only_compares(block: &str) -> bool {
    let inner = block.strip_prefix('{').and_then(|b| b.strip_suffix('}')).unwrap_or("").trim();
    inner.starts_with("$_") && !inner.contains(['(', '{', '=', ';', '|', '&', '>', '\n'])
}

/// `$x = npm test` runs `npm test`. False when the segment is only an expression.
fn strip_power_assignment(words: &mut Vec<Word>) -> bool {
    let first = &words[0];
    if first.quoted {
        // `"text"` alone is printed; `& "C:\tool.exe" args` runs.
        return words.len() > 1 || first.text.to_lowercase().ends_with(".exe") || is_script_file(&first.text);
    }
    if !first.text.starts_with(['$', '[', '(', '@']) {
        return true;
    }
    if first.text.starts_with('$') {
        if words.len() > 2 && words[1].text == "=" {
            words.drain(..2);
        } else if let Some((_, value)) = first.text.split_once('=').filter(|_| words.len() > 1) {
            words[0] = Word { text: value.to_string(), quoted: false };
        } else {
            return false;
        }
        let v = &words[0];
        return !v.quoted && v.text.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '.' | '/' | '\\')) || v.quoted && words.len() > 1;
    }
    false
}

fn python(args: &[String], body: &str) -> Kind {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-m" => {
                let Some(module) = args.get(i + 1) else { return Kind::Other };
                let rest = &args[i + 2..];
                return match module.as_str() {
                    _ if only_informs(module, rest) => Kind::Other,
                    "build" | "compileall" | "py_compile" | "PyInstaller" => Kind::Build,
                    m => known(m, rest),
                };
            }
            "-c" => return args.get(i + 1).map_or(Kind::Other, |code| inline_kind(code, true)),
            "-X" | "-W" => i += 2,
            a if a.starts_with('-') => i += 1,
            a if a.ends_with("manage.py") && args.get(i + 1).is_some_and(|s| s == "test") => return Kind::Test,
            a if a.ends_with("setup.py") => {
                return match args.get(i + 1).map(String::as_str) {
                    Some("build" | "bdist_wheel" | "sdist" | "build_ext") => Kind::Build,
                    Some("test") => Kind::Test,
                    Some("install" | "develop") => Kind::Install,
                    _ => Kind::Other,
                }
            }
            a => return file_kind(a),
        }
    }
    inline_kind(body, true)
}

fn node(args: &[String], body: &str) -> Kind {
    if args.iter().any(|a| a == "--test") {
        return Kind::Test;
    }
    if args.iter().any(|a| a == "--check" || a == "-c") {
        return Kind::Lint;
    }
    if args.iter().any(|a| matches!(a.as_str(), "-e" | "--eval" | "-p" | "--print")) {
        return args.iter().map(|a| inline_kind(a, false)).find(|k| *k != Kind::Other).unwrap_or(Kind::Other);
    }
    let Some(i) = first_plain(args, &["-r", "--require", "--import", "--loader"]).filter(|i| args[*i] != "-") else { return inline_kind(body, false) };
    let low = args[i].replace('\\', "/");
    if let Some((_, tool)) = low.rsplit_once("node_modules/.bin/") {
        return known(&program(tool), &args[i + 1..]);
    }
    file_kind(&low)
}

// ---------------------------------------------------------------- outcome

/// What the hook itself says of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Report {
    Pending,
    /// Reported back, without a word on how it went.
    Done,
    Code(i64),
    /// The tool failed without giving a code (too long, refused by the system…).
    Failed,
    Unknown,
}

fn report(input: &Value, event: &str) -> Report {
    let answer = &input["tool_response"];
    let yes = |v: &Value| v.as_bool() == Some(true);
    match event {
        "PreToolUse" => Report::Pending,
        "PostToolUseFailure" if yes(&input["is_interrupt"]) => Report::Unknown,
        "PostToolUseFailure" => {
            let text = input["error"].as_str().unwrap_or("").trim_start();
            let digits = text.strip_prefix("Exit code ").map(|r| r.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect::<String>());
            match digits.and_then(|d| d.parse().ok()) {
                Some(0) | None => Report::Failed,
                Some(n) => Report::Code(n),
            }
        }
        _ if yes(&input["tool_input"]["run_in_background"]) || !answer["backgroundTaskId"].is_null() || yes(&answer["interrupted"]) => Report::Unknown,
        _ => ["exit_code", "exitCode"].iter().find_map(|k| answer[*k].as_i64()).map_or(Report::Done, Report::Code),
    }
}

/// The folder or the program was not found: nothing was run.
fn never_started(input: &Value, code: Option<i64>) -> bool {
    let start: String = input["error"].as_str().unwrap_or("").chars().take(400).collect();
    code == Some(127) || start.contains(" cd: ") || start.contains("is not recognized as")
}

fn looks_for(item: &Item) -> bool {
    item.class == Class::Search || (item.class == Class::Neutral && SEARCHES.contains(&item.words[0].as_str()))
}

/// Outcome word of the line, and of each command.
fn outcomes(line: &Line, input: &Value, event: &str) -> (&'static str, Vec<&'static str>) {
    let mut each = vec!["unknown"; line.items.len()];
    let good = match report(input, event) {
        Report::Pending => return ("pending", vec!["pending"; line.items.len()]),
        Report::Unknown => return ("unknown", each),
        Report::Done => Some("done"),
        Report::Code(0) => Some("ok"),
        _ => None,
    };
    let deciders = line.deciders();
    if let Some(word) = good {
        if line.items.last().is_some_and(|i| i.op == Op::Background) {
            return ("unknown", each);
        }
        if line.skippable && word == "done" && input["tool_response"]["stderr"].as_str().is_none_or(|e| !e.trim().is_empty()) {
            return (word, each);
        }
        // Claude Code takes the code 1 of a search for "nothing found": in `npm test && grep x log`, it may come from the tests.
        let only_last = word == "done" && deciders.first().is_some_and(|(i, _)| looks_for(&line.items[*i]));
        for (i, ran) in deciders.into_iter().take(if only_last { 1 } else { usize::MAX }) {
            if ran {
                each[i] = word;
            }
        }
        return (word, each);
    }
    let code = match report(input, event) {
        Report::Code(n) => Some(n),
        _ => None,
    };
    // The end of the line only looked for something, and did not find it.
    if code == Some(1) {
        if let Some((i, _)) = deciders.first() {
            if looks_for(&line.items[*i]) {
                return ("unknown", each);
            }
        }
    }
    let real: Vec<usize> = deciders.iter().map(|d| d.0).filter(|i| line.items[*i].class != Class::Neutral).collect();
    if let [only] = real[..] {
        each[only] = if never_started(input, code) { "not_run" } else { "failed" };
    }
    ("failed", each)
}

// ---------------------------------------------------------------- keys

/// The secret that makes the keys impossible to guess. Created once, in the app's data folder.
pub fn install_salt() -> Option<[u8; SALT_LEN]> {
    let folder = match std::env::var_os("AIINTERACT_DATA").filter(|v| !v.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("AI-Interact"),
    };
    salt_in(&folder)
}

/// `None` when the folder is missing or cannot be written: then no key is sent.
pub fn salt_in(folder: &Path) -> Option<[u8; SALT_LEN]> {
    let file = folder.join(SALT_FILE);
    let read = || std::fs::read(&file).ok().and_then(|b| <[u8; SALT_LEN]>::try_from(b).ok());
    if let Some(salt) = read() {
        return Some(salt);
    }
    let damaged = file.is_file();
    let mut fresh = [0u8; SALT_LEN];
    getrandom::fill(&mut fresh).ok()?;
    // Relays run in parallel: the first complete file stays, and everyone reads that one.
    let temp = folder.join(format!("{SALT_FILE}.{}", std::process::id()));
    std::fs::write(&temp, fresh).ok()?;
    if damaged {
        let _ = std::fs::rename(&temp, &file);
    } else {
        let _ = std::fs::hard_link(&temp, &file);
    }
    let _ = std::fs::remove_file(&temp);
    read()
}

fn hmac(salt: &[u8; SALT_LEN], parts: &[&str]) -> String {
    let pad = |x: u8| {
        let mut block = [x; 64];
        block.iter_mut().zip(salt).for_each(|(b, s)| *b ^= s);
        block
    };
    let mut inner = Sha256::new();
    inner.update(pad(0x36));
    for p in parts {
        inner.update((p.len() as u64).to_le_bytes());
        inner.update(p.as_bytes());
    }
    let mut outer = Sha256::new();
    outer.update(pad(0x5c));
    outer.update(inner.finalize());
    outer.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Options that only change what is printed: the same command with or without them.
fn only_prints(w: &str) -> bool {
    matches!(w, "-v" | "-vv" | "--verbose" | "-q" | "--quiet" | "--silent" | "--nocapture" | "--no-color" | "--no-header")
        || w.starts_with("--color")
        || w.starts_with("--tb=")
}

fn material(item: &Item) -> Vec<&str> {
    let check = matches!(item.class, Class::Is(Kind::Test | Kind::Build | Kind::Lint));
    std::iter::once(item.folder.as_str())
        .chain(item.words.iter().map(String::as_str).filter(|w| !check || !only_prints(w)))
        .collect()
}

/// Scopes of a command whose way of choosing its work is known: those it lies within, and the one it covers entirely.
type Scopes = (Vec<Vec<String>>, Option<Vec<String>>);

fn scopes(item: &Item) -> Option<Scopes> {
    let Class::Is(kind @ (Kind::Test | Kind::Build | Kind::Lint)) = item.class else { return None };
    let w: Vec<&str> = item.words.iter().map(String::as_str).filter(|w| !only_prints(w)).collect();
    let named = |parts: &[&str]| -> Vec<String> { std::iter::once(item.folder.as_str()).chain(parts.iter().copied()).map(str::to_string).collect() };
    match *w.first()? {
        "cargo" => return cargo_scopes(&w[1..], &named),
        "node" if kind == Kind::Test => {
            // `node --test` finds the tests itself; a pattern covers the files it names.
            let files: Vec<&str> = w[1..].iter().copied().filter(|a| !a.starts_with('-')).collect();
            if w[1..].iter().any(|a| a.starts_with("--") && !matches!(*a, "--test") && !a.starts_with("--test-reporter")) {
                return None;
            }
            let all = named(&["node --test"]);
            let [file] = files[..] else { return Some((vec![all.clone()], files.is_empty().then_some(all))) };
            let file = file.replace('\\', "/");
            let mut within = vec![all, named(&["node --test", &file])];
            let (dir, base) = file.rsplit_once('/').map_or((String::new(), file.as_str()), |(d, b)| (format!("{d}/"), b));
            for (at, _) in base.match_indices('.').take(3) {
                within.push(named(&["node --test", &format!("{dir}*{}", &base[at..])]));
            }
            return Some((within, file.contains('*').then(|| named(&["node --test", &file]))));
        }
        _ => {}
    }
    let head = match w[0] {
        "npm" | "pnpm" | "yarn" | "bun" => if w.get(1) == Some(&"run") { 3 } else { 2 },
        "go" | "dotnet" | "deno" | "ruff" => 2,
        "pytest" | "jest" | "vitest" | "mocha" | "ctest" | "tox" | "eslint" | "tsc" | "mypy" | "prettier" => 1,
        _ => return None,
    };
    if w.len() < head || w[1..head].iter().any(|a| a.starts_with(['-', '+'])) {
        return None;
    }
    const WIDE: [&str; 9] = ["--no-fail-fast", "--ci", "--run", "--runInBand", "--coverage", "./...", "run", "--", "."];
    let family = named(&w[..head]);
    let mut whole = w[head..].iter().all(|a| WIDE.contains(a));
    if w[0] == "go" {
        // Without `./...`, only the package of the folder.
        whole &= w.contains(&"./...");
    }
    Some((vec![family.clone()], whole.then_some(family)))
}

fn cargo_scopes(args: &[&str], named: &dyn Fn(&[&str]) -> Vec<String>) -> Option<Scopes> {
    let sub = match *args.first()? {
        "test" | "t" => "test",
        "nextest" => "nextest",
        "build" | "b" => "build",
        "check" | "c" => "check",
        "clippy" => "clippy",
        _ => return None,
    };
    // What changes the code that is compiled must be the same on both sides; what picks a part of it makes it narrower.
    let (mut config, mut everything, mut package, mut narrow) = (Vec::new(), false, false, false);
    let mut i = 1;
    while i < args.len() {
        match args[i] {
            "--workspace" | "--all" => everything = true,
            "-p" | "--package" => {
                package = true;
                i += 1;
            }
            "--all-features" | "--no-default-features" | "--release" | "-r" => config.push(args[i].to_string()),
            "--features" | "-F" | "--target" | "--profile" | "--manifest-path" => {
                config.push(format!("{} {}", args[i], args.get(i + 1).unwrap_or(&"")));
                i += 1;
            }
            "--no-fail-fast" | "--offline" | "--locked" | "--all-targets" | "run" | "--" => {}
            _ => narrow = true,
        }
        i += 1;
    }
    config.sort();
    let config = config.join(" ");
    let scope = |sub: &str, wide: &str| named(&["cargo", sub, wide, &config]);
    // What builds has passed the check too.
    let subs: &[&str] = if sub == "check" { &["check", "build"] } else { &[sub] };
    let mut within: Vec<_> = subs.iter().map(|s| scope(s, "workspace")).collect();
    if !everything && !package {
        within.extend(subs.iter().map(|s| scope(s, "default")));
    }
    let covers = (!package && !narrow).then(|| scope(sub, if everything { "workspace" } else { "default" }));
    Some((within, covers))
}

// ---------------------------------------------------------------- what leaves the relay

/// PowerShell text may come under the name `Bash` (Codex on Windows does so).
fn shell_of(tool: &str, text: &str) -> Shell {
    let power = tool == "PowerShell"
        || ["$env:", "$LASTEXITCODE", "$ErrorActionPreference", "| Select-", "| Where-Object", "| ForEach-Object", "Get-ChildItem", "Get-Content", "Set-Location"]
            .iter()
            .any(|m| text.contains(m))
            && !text.to_lowercase().trim_start().starts_with("powershell")
            && !text.trim_start().starts_with("pwsh");
    if power { Shell::Power } else { Shell::Posix }
}

fn read_line(tool: &str, text: &str, cwd: &str) -> Line {
    let mut line = Line::default();
    let mut folder = move_to("", cwd);
    if text.len() > MAX_TEXT {
        line.control = true;
        line.may_write = true;
        line.push(Class::Is(Kind::Other), vec![text.to_string()], &folder, Op::Seq);
    } else {
        line.read(text, shell_of(tool, text), &mut folder, Op::Seq, 0);
    }
    line
}

/// The kinds of the steps of a command, in order. For tests, and for tools the user declared in the app.
pub fn kinds(tool: &str, text: &str) -> Vec<Kind> {
    read_line(tool, text, "").items.iter().filter_map(kind_of).collect()
}

fn kind_of(i: &Item) -> Option<Kind> {
    match i.class {
        Class::Neutral => None,
        Class::Search => Some(Kind::Other),
        Class::Is(k) => Some(k),
    }
}

/// Tells what the command of a tool hook was, without any of its text. `None` for anything but a finished or
/// starting shell command.
pub fn summary(input: &Value, salt: impl FnOnce() -> Option<[u8; SALT_LEN]>) -> Option<Value> {
    let event = input["hook_event_name"].as_str().filter(|e| matches!(*e, "PreToolUse" | "PostToolUse" | "PostToolUseFailure"))?;
    let tool = input["tool_name"].as_str().filter(|t| matches!(*t, "Bash" | "PowerShell"))?;
    let text = input["tool_input"]["command"].as_str()?;
    let session = input["session_id"].as_str().unwrap_or("");
    let line = read_line(tool, text, input["cwd"].as_str().unwrap_or(""));
    let (outcome, each) = outcomes(&line, input, event);
    let salt = salt();

    let mut steps: Vec<(Kind, Option<String>, &str, Option<(Vec<String>, Option<String>)>)> = Vec::new();
    // Keys of the deletions that can take many things; `None` when the secret is missing.
    let mut broad: Vec<Option<String>> = Vec::new();
    for (i, (item, outcome)) in line.items.iter().zip(each).enumerate() {
        let Some(kind) = kind_of(item) else { continue };
        let key = salt.as_ref().map(|s| hmac(s, &[&[session, "step"][..], &material(item)].concat()));
        if kind == Kind::Delete && wide(&item.words, i > 0 && line.items[i - 1].op == Op::Pipe) {
            broad.push(key.clone());
        }
        match steps.iter_mut().find(|s| s.0 == kind && s.1 == key) {
            // Run twice in one line: the last one counts.
            Some(same) => same.2 = outcome,
            None => {
                let wider = salt.as_ref().zip(scopes(item)).map(|(s, (within, covers))| {
                    let name = |scope: Vec<String>| {
                        let parts: Vec<&str> = [session, "scope", kind.word()].into_iter().chain(scope.iter().map(String::as_str)).collect();
                        hmac(s, &parts)
                    };
                    (within.into_iter().map(name).collect(), covers.map(name))
                });
                steps.push((kind, key, outcome, wider));
            }
        }
    }
    while steps.len() > MAX_STEPS {
        let at = steps.iter().rposition(|s| s.0 == Kind::Other).unwrap_or(steps.len() - 1);
        steps.remove(at);
    }
    let mut out = Map::new();
    let steps: Vec<Value> = steps
        .into_iter()
        .map(|(kind, key, outcome, wider)| {
            let mut step = json!({"kind": kind.word(), "outcome": outcome});
            if kind == Kind::Delete && broad.contains(&key) {
                step["wide"] = true.into();
            }
            if let Some(key) = key {
                step["key"] = key.into();
            }
            if let Some((within, covers)) = wider {
                step["within"] = within.into();
                if let Some(covers) = covers {
                    step["covers"] = covers.into();
                }
            }
            step
        })
        .collect();
    out.insert("steps".into(), Value::Array(steps));
    if let Some(s) = &salt {
        let mut all: Vec<&str> = vec![session, "line"];
        let real = line.items.iter().any(|i| i.class != Class::Neutral);
        for item in line.items.iter().filter(|i| !real || i.class != Class::Neutral) {
            all.push("\n");
            all.extend(material(item));
        }
        out.insert("key".into(), hmac(s, &all).into());
    }
    if !line.may_write {
        out.insert("reads".into(), true.into());
    }
    out.insert("outcome".into(), outcome.into());
    Some(Value::Object(out))
}

/// Files named by an `apply_patch` text: their paths only, never a line of the patch.
pub fn patched_files(input: &Value) -> Vec<String> {
    const MAX_FILES: usize = 50;
    if input["tool_name"].as_str() != Some("apply_patch") {
        return Vec::new();
    }
    let text = ["command", "input", "patch"].iter().find_map(|k| input["tool_input"][*k].as_str()).unwrap_or("");
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let path = ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "].iter().find_map(|m| line.strip_prefix(m));
        if let Some(p) = path.map(str::trim).filter(|p| !p.is_empty() && p.len() < 1_000) {
            if out.len() < MAX_FILES && !out.iter().any(|o| o == p) {
                out.push(p.to_string());
            }
        }
    }
    out
}
