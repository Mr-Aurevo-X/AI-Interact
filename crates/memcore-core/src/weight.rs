//! Weight of a project's memory: the instruction files Claude Code loads before the first message of a session, and
//! how much text each one brings. Follows the documented loading rules (code.claude.com/docs/en/memory):
//! - the user-wide `CLAUDE.md` and `rules/`;
//! - `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md` and `.claude/rules/` of the folder and of every folder above
//!   it, the drive root excluded; `AGENTS.md` instead when none of the three `CLAUDE.md` files exists there;
//! - their `@path` imports, four hops at most; block-level HTML comments are left out;
//! - the first 200 lines or 25 KB of the project's `MEMORY.md`.
//!
//! Not known here, so not counted: managed instructions, `claudeMdExcludes`, a changed "Project instructions" setting,
//! imports the user declined. Read-only, and only sizes leave this module, never the text.
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// Bigger files are skipped (not instructions).
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_HOPS: usize = 4;
/// Files listed at most for one project, and rule files or folders visited in one `rules/` folder.
const MAX_FILES: usize = 200;
/// What Claude Code reads of a `MEMORY.md`: whichever limit comes first.
const INDEX_LINES: usize = 200;
const INDEX_BYTES: usize = 25_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// User-wide: loaded by every session.
    Global,
    /// A folder above the project.
    Parent,
    /// The project's own folder.
    Project,
    /// The project's `MEMORY.md`.
    Memory,
}

impl Part {
    pub fn as_str(self) -> &'static str {
        match self {
            Part::Global => "global",
            Part::Parent => "parent",
            Part::Project => "project",
            Part::Memory => "memory",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFile {
    pub path: PathBuf,
    pub part: Part,
    /// Characters loaded.
    pub chars: usize,
    /// Lines of the file.
    pub lines: usize,
    /// Lines of a `MEMORY.md` past the limit: never loaded at startup.
    pub cut_lines: usize,
}

/// Rough token count of a text: about 3.5 characters per token (an estimate, the real count depends on the model
/// and the language).
pub fn tokens_of(chars: usize) -> usize {
    (chars * 2).div_ceil(7)
}

/// Reads each file once, however many projects load it. `allowed` is asked before any disk access.
pub struct Scale<'a> {
    allowed: &'a dyn Fn(&Path) -> bool,
    texts: HashMap<String, Option<String>>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// `.` and `..` resolved without touching the disk.
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

impl<'a> Scale<'a> {
    pub fn new(allowed: &'a dyn Fn(&Path) -> bool) -> Self {
        Self { allowed, texts: HashMap::new() }
    }

    fn text(&mut self, p: &Path) -> Option<String> {
        if !(self.allowed)(p) {
            return None;
        }
        self.texts
            .entry(key(p))
            .or_insert_with(|| {
                std::fs::metadata(p).ok().filter(|m| m.is_file() && m.len() <= MAX_FILE_BYTES)?;
                String::from_utf8(std::fs::read(p).ok()?).ok().filter(|t| !t.contains('\0'))
            })
            .clone()
    }

    /// The files a session started in `folder` loads, in loading order. `claude_home` = `~/.claude`, `index` = the
    /// project's `MEMORY.md`.
    pub fn weigh(&mut self, folder: &Path, claude_home: &Path, index: &Path) -> Vec<LoadedFile> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        self.add(&claude_home.join("CLAUDE.md"), Part::Global, 0, claude_home, &mut seen, &mut out);
        self.add_rules(&claude_home.join("rules"), Part::Global, claude_home, &mut seen, &mut out);

        // highest folder first; the drive root (no parent) is skipped
        let mut dirs: Vec<&Path> = folder.ancestors().filter(|d| d.parent().is_some()).collect();
        dirs.reverse();
        let own = [PathBuf::from("CLAUDE.md"), Path::new(".claude").join("CLAUDE.md"), PathBuf::from("CLAUDE.local.md")];
        let agents = [PathBuf::from("AGENTS.md"), Path::new(".claude").join("AGENTS.md")];
        let user_wide = key(&claude_home.join("CLAUDE.md"));
        let has_claude_md = dirs.iter().any(|d| {
            own.iter().map(|n| d.join(n)).any(|p| key(&p) != user_wide && self.text(&p).is_some())
        });
        let names: &[PathBuf] = if has_claude_md { &own } else { &agents };
        for d in dirs {
            let part = if d == folder { Part::Project } else { Part::Parent };
            for n in names {
                self.add(&d.join(n), part, 0, claude_home, &mut seen, &mut out);
            }
            self.add_rules(&d.join(".claude").join("rules"), part, claude_home, &mut seen, &mut out);
        }
        if let Some(t) = self.text(index) {
            if seen.insert(key(index)) {
                let (chars, kept) = index_part(&t);
                let lines = t.lines().count();
                out.push(LoadedFile { path: index.to_path_buf(), part: Part::Memory, chars, lines, cut_lines: lines - kept });
            }
        }
        out
    }

    fn add(&mut self, p: &Path, part: Part, hop: usize, home: &Path, seen: &mut HashSet<String>, out: &mut Vec<LoadedFile>) {
        if out.len() >= MAX_FILES || seen.contains(&key(p)) {
            return;
        }
        let Some(raw) = self.text(p) else { return };
        seen.insert(key(p));
        let (text, imports) = loaded_text(&raw);
        out.push(LoadedFile {
            path: p.to_path_buf(),
            part,
            chars: text.chars().count(),
            lines: raw.lines().count(),
            cut_lines: 0,
        });
        if hop >= MAX_HOPS {
            return;
        }
        for i in imports {
            if let Some(target) = import_path(&i, p, home) {
                self.add(&target, part, hop + 1, home, seen, out);
            }
        }
    }

    /// Every `.md` of a `rules/` folder that is not reserved to some paths (`paths:` in its header).
    fn add_rules(&mut self, dir: &Path, part: Part, home: &Path, seen: &mut HashSet<String>, out: &mut Vec<LoadedFile>) {
        let mut todo = vec![dir.to_path_buf()];
        let mut files = Vec::new();
        let mut visited = 0;
        while let Some(d) = todo.pop() {
            if visited >= MAX_FILES || !(self.allowed)(&d) {
                break;
            }
            visited += 1;
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let Ok(t) = e.file_type() else { continue };
                if t.is_dir() {
                    todo.push(e.path());
                } else if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) {
                    files.push(e.path());
                }
            }
        }
        files.sort();
        for f in files {
            if self.text(&f).is_some_and(|t| !has_paths(&t)) {
                self.add(&f, part, 0, home, seen, out);
            }
        }
    }
}

/// A rule file whose header has a `paths` field: loaded later, with a matching file.
fn has_paths(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next().is_some_and(|l| l.trim_end() == "---")
        && lines.take_while(|l| l.trim_end() != "---").any(|l| l.starts_with("paths:"))
}

/// What is loaded of a `MEMORY.md`: characters and lines (whole lines only).
fn index_part(text: &str) -> (usize, usize) {
    let (mut bytes, mut chars, mut lines) = (0, 0, 0);
    for l in text.split_inclusive('\n').take(INDEX_LINES) {
        bytes += l.len();
        if bytes > INDEX_BYTES {
            break;
        }
        chars += l.chars().count();
        lines += 1;
    }
    (chars, lines)
}

/// The text without its block-level HTML comments, and the `@path` imports outside code.
fn loaded_text(raw: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(raw.len());
    let mut imports = Vec::new();
    let mut fence: Option<&str> = None;
    let mut comment = false;
    for line in raw.split_inclusive('\n') {
        let l = line.trim();
        if comment {
            comment = !l.contains("-->");
            continue;
        }
        if let Some(f) = fence {
            if l.starts_with(f) {
                fence = None;
            }
        } else if l.starts_with("```") || l.starts_with("~~~") {
            fence = Some(&l[..3]);
        } else if l.starts_with("<!--") {
            comment = !l.contains("-->");
            continue;
        } else {
            imports_in(line, &mut imports);
        }
        out.push_str(line);
    }
    (out, imports)
}

/// `@path` after a space or at the start of the line; code spans are skipped, `\ ` is a space of the path.
fn imports_in(line: &str, out: &mut Vec<String>) {
    let mut code = false;
    let mut prev = ' ';
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c == '`' {
            code = !code;
        } else if c == '@' && !code && prev.is_whitespace() {
            let mut p = String::new();
            while let Some(&n) = it.peek() {
                if n.is_whitespace() || n == '`' {
                    break;
                }
                it.next();
                if n == '\\' {
                    if it.peek() != Some(&' ') {
                        break;
                    }
                    it.next();
                    p.push(' ');
                } else {
                    p.push(n);
                }
            }
            if !p.is_empty() {
                out.push(p);
            }
        }
        prev = c;
    }
}

/// Where an import points: `~/` is the user folder (above `~/.claude`), a relative path starts from the file.
fn import_path(import: &str, from: &Path, claude_home: &Path) -> Option<PathBuf> {
    let p = match import.strip_prefix("~/") {
        Some(rest) => claude_home.parent()?.join(rest),
        None => from.parent()?.join(import),
    };
    Some(clean(&p))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Pc {
        tmp: tempfile::TempDir,
    }
    impl Pc {
        fn new(files: &[(&str, &str)]) -> Self {
            let pc = Pc { tmp: tempfile::tempdir().unwrap() };
            for (p, text) in files {
                let f = pc.at(p);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, text).unwrap();
            }
            pc
        }
        fn at(&self, p: &str) -> PathBuf {
            p.split('/').fold(self.tmp.path().to_path_buf(), |d, s| d.join(s))
        }
        /// (path inside the test folder, part, characters), for the project `code/app`.
        fn weigh(&self) -> Vec<(String, &'static str, usize)> {
            let root = key(self.tmp.path());
            let inside = |p: &Path| key(p).starts_with(&root);
            Scale::new(&inside)
                .weigh(&self.at("code/app"), &self.at("home/.claude"), &self.at("home/.claude/projects/app/memory/MEMORY.md"))
                .into_iter()
                .map(|f| (key(&f.path)[root.len() + 1..].to_string(), f.part.as_str(), f.chars))
                .collect()
        }
        fn names(&self) -> Vec<String> {
            self.weigh().into_iter().map(|f| f.0).collect()
        }
    }

    #[test]
    fn loads_user_parents_project_then_memory() {
        let pc = Pc::new(&[
            ("home/.claude/CLAUDE.md", "12345"),
            ("code/CLAUDE.md", "123"),
            ("code/app/CLAUDE.md", "été"),
            ("code/app/CLAUDE.local.md", "1"),
            ("code/app/src/CLAUDE.md", "loaded later"),
            ("code/other/CLAUDE.md", "another project"),
            ("home/.claude/projects/app/memory/MEMORY.md", "- one\n"),
            ("home/.claude/projects/app/memory/one.md", "read on demand"),
        ]);
        let s = String::from;
        assert_eq!(
            pc.weigh(),
            vec![
                (s("home/.claude/claude.md"), "global", 5),
                (s("code/claude.md"), "parent", 3),
                (s("code/app/claude.md"), "project", 3),
                (s("code/app/claude.local.md"), "project", 1),
                (s("home/.claude/projects/app/memory/memory.md"), "memory", 6),
            ]
        );
    }

    #[test]
    fn imports_are_followed_once_and_four_hops_at_most() {
        let pc = Pc::new(&[
            ("home/.claude/CLAUDE.md", "@~/notes/my\\ rules.md\n"),
            ("home/notes/my rules.md", "x"),
            ("code/app/CLAUDE.md", "See @../a.md and `@skip.md`, mail me@skip.md\n```\n@skip.md\n```\n@missing.md"),
            ("code/app/skip.md", "no"),
            ("code/a.md", "@b.md @app/CLAUDE.md"),
            ("code/b.md", "@c.md"),
            ("code/c.md", "@d.md"),
            ("code/d.md", "@e.md"),
            ("code/e.md", "fifth hop"),
        ]);
        assert_eq!(
            pc.names(),
            ["home/.claude/claude.md", "home/notes/my rules.md", "code/app/claude.md", "code/a.md", "code/b.md", "code/c.md", "code/d.md"]
        );
    }

    #[test]
    fn rules_without_paths_are_loaded() {
        let pc = Pc::new(&[
            ("home/.claude/rules/me.md", "a"),
            ("code/app/.claude/rules/web/ui.md", "b"),
            ("code/app/.claude/rules/api.md", "---\npaths:\n  - src/**\n---\nc"),
            ("code/app/.claude/rules/notes.txt", "d"),
        ]);
        assert_eq!(pc.names(), ["home/.claude/rules/me.md", "code/app/.claude/rules/web/ui.md"]);
    }

    #[test]
    fn agents_md_only_without_a_claude_md() {
        let files = [("home/.claude/CLAUDE.md", "u"), ("code/AGENTS.md", "a"), ("code/app/AGENTS.md", "b")];
        assert_eq!(Pc::new(&files).names(), ["home/.claude/claude.md", "code/agents.md", "code/app/agents.md"]);
        let mut with = files.to_vec();
        with.push(("code/CLAUDE.md", "c"));
        assert_eq!(Pc::new(&with).names(), ["home/.claude/claude.md", "code/claude.md"]);
    }

    #[test]
    fn html_comments_do_not_count_outside_code() {
        let (text, imports) = loaded_text("a\n<!-- note\n@x.md\n-->\nb\n```\n<!-- kept -->\n```\n");
        assert_eq!(text, "a\nb\n```\n<!-- kept -->\n```\n");
        assert!(imports.is_empty());
    }

    #[test]
    fn a_long_memory_index_is_cut() {
        assert_eq!(index_part("a\nb"), (3, 2));
        assert_eq!(index_part(&"x\n".repeat(250)), (400, 200));
        let wide = format!("{}\n", "y".repeat(9_999));
        assert_eq!(index_part(&wide.repeat(4)), (20_000, 2));
        let pc = Pc::new(&[("home/.claude/projects/app/memory/MEMORY.md", &"x\n".repeat(250))]);
        let f = Scale::new(&|_| true).weigh(&pc.at("code/app"), &pc.at("home/.claude"), &pc.at("home/.claude/projects/app/memory/MEMORY.md"));
        let index = f.last().unwrap();
        assert_eq!((index.part, index.lines, index.cut_lines), (Part::Memory, 250, 50));
    }

    #[test]
    fn refused_binary_and_missing_files_are_skipped() {
        let pc = Pc::new(&[("code/app/CLAUDE.md", "@pic.png @ok.md"), ("code/app/pic.png", "a\0b"), ("code/app/ok.md", "k")]);
        assert_eq!(pc.names(), ["code/app/claude.md", "code/app/ok.md"]);
        assert!(Scale::new(&|_| false).weigh(&pc.at("code/app"), &pc.at("home/.claude"), &pc.at("none")).is_empty());
    }

    #[test]
    fn token_estimate() {
        assert_eq!((tokens_of(0), tokens_of(7), tokens_of(3500)), (0, 2, 1000));
    }
}
