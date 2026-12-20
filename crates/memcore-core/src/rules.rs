//! `CLAUDE.md` rule coherence: duplicated or contradicting rules across files that one Claude Code session
//! loads together (the user-wide file, plus a folder's file and those of its parent folders).
use crate::textsim::{jaccard, opposite, polarity, tokens};
use serde::Serialize;

const MAX_RULES: usize = 400;
const MAX_ISSUES: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rule {
    pub line: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleFile {
    pub path: String,
    pub rules: Vec<Rule>,
    /// The user-wide `~/.claude/CLAUDE.md`, loaded by every session.
    pub global: bool,
}

/// Folder a `CLAUDE.md` applies to, normalized for comparison: its parent folder, or the folder above a
/// `.claude` folder (`<dir>/.claude/CLAUDE.md` applies to `<dir>`). Case-insensitive, `/` separators.
fn scope_dir(path: &str) -> String {
    let p = path.replace('\\', "/").to_lowercase();
    let dir = p.rsplit_once('/').map_or("", |(d, _)| d);
    dir.strip_suffix("/.claude").unwrap_or(dir).trim_end_matches('/').to_string()
}

fn is_same_or_ancestor(dir: &str, of: &str) -> bool {
    of == dir || of.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// True when one session can load both files: one is user-wide, or one's folder contains the other's.
/// Two separate repositories (siblings) are never loaded together, so their shared rules are not issues.
pub fn loaded_together(a: &RuleFile, b: &RuleFile) -> bool {
    if a.global || b.global {
        return true;
    }
    let (da, db) = (scope_dir(&a.path), scope_dir(&b.path));
    is_same_or_ancestor(&da, &db) || is_same_or_ancestor(&db, &da)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleIssueKind {
    Duplicate,
    Contradiction,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleRef {
    pub path: String,
    pub line: u32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleIssue {
    pub kind: RuleIssueKind,
    pub a: RuleRef,
    pub b: RuleRef,
}

/// Bullets and plain sentences of at least 4 words; headings, fences, tables and blanks are skipped.
pub fn parse_rules(text: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut fenced = false;
    for (i, raw) in text.lines().enumerate() {
        let l = raw.trim();
        if l.starts_with("```") || l.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || l.is_empty() || l.starts_with('#') || l.starts_with('|') || l.starts_with('>') {
            continue;
        }
        let l = l.trim_start_matches(|c: char| matches!(c, '-' | '*' | '+')).trim();
        let l = match l.split_once(". ") {
            Some((n, rest)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => rest,
            _ => l,
        };
        if l.split_whitespace().count() < 4 {
            continue;
        }
        out.push(Rule { line: (i + 1) as u32, text: l.to_string() });
        if out.len() >= MAX_RULES {
            break;
        }
    }
    out
}

pub fn check(files: &[RuleFile]) -> Vec<RuleIssue> {
    let prepared: Vec<Vec<_>> = files
        .iter()
        .map(|f| f.rules.iter().map(|r| (tokens(&r.text), polarity(&r.text))).collect())
        .collect();
    let mut out = Vec::new();
    for fi in 0..files.len() {
        for fj in fi + 1..files.len() {
            if !loaded_together(&files[fi], &files[fj]) {
                continue;
            }
            for (i, ra) in files[fi].rules.iter().enumerate() {
                for (j, rb) in files[fj].rules.iter().enumerate() {
                    let (ta, pa) = &prepared[fi][i];
                    let (tb, pb) = &prepared[fj][j];
                    let sim = jaccard(ta, tb);
                    let kind = if opposite(*pa, *pb) {
                        if sim >= 0.5 { RuleIssueKind::Contradiction } else { continue }
                    } else if sim >= 0.8 {
                        RuleIssueKind::Duplicate
                    } else {
                        continue;
                    };
                    let rr = |f: &RuleFile, r: &Rule| RuleRef { path: f.path.clone(), line: r.line, text: r.text.clone() };
                    out.push(RuleIssue { kind, a: rr(&files[fi], ra), b: rr(&files[fj], rb) });
                    if out.len() >= MAX_ISSUES {
                        return out;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> RuleFile {
        RuleFile { path: path.into(), rules: parse_rules(text), global: false }
    }

    const RULE: &str = "- Always run the unit tests before committing code\n";

    #[test]
    fn sibling_repositories_are_not_compared() {
        let a = file("D:\\Code\\Tree\\Memory-Core\\CLAUDE.md", RULE);
        let b = file("D:\\Code\\Tree\\AI-Interact\\CLAUDE.md", RULE);
        assert!(check(&[a, b]).is_empty());
    }

    #[test]
    fn parent_folder_file_is_compared() {
        let a = file("D:\\Code\\CLAUDE.md", RULE);
        let b = file("d:/code/Tree/CLAUDE.md", RULE);
        assert_eq!(check(&[a, b]).len(), 1);
    }

    #[test]
    fn dot_claude_file_applies_to_its_folder() {
        let a = file("D:\\Code\\Tree\\App\\.claude\\CLAUDE.md", RULE);
        let b = file("D:\\Code\\Tree\\App\\CLAUDE.md", RULE);
        assert_eq!(check(&[a, b]).len(), 1);
    }

    #[test]
    fn global_file_is_compared_with_every_project() {
        let mut g = file("C:\\Users\\me\\.claude\\CLAUDE.md", RULE);
        g.global = true;
        let p = file("D:\\Code\\Tree\\App\\CLAUDE.md", RULE);
        assert_eq!(check(&[g, p]).len(), 1);
    }

    #[test]
    fn similar_folder_name_is_not_an_ancestor() {
        let a = file("D:\\Code\\App\\CLAUDE.md", RULE);
        let b = file("D:\\Code\\App-Two\\CLAUDE.md", RULE);
        assert!(check(&[a, b]).is_empty());
    }

    #[test]
    fn parse_rules_skips_headings_fences_and_short_lines() {
        let t = "# Title\n\n- Always run the unit tests first\n```\nnever parse this fenced line here\n```\n| a | b | c | d |\n- short rule\nPlain sentence that is a rule.\n";
        let r = parse_rules(t);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].text, "Always run the unit tests first");
        assert_eq!(r[1].text, "Plain sentence that is a rule.");
    }

    #[test]
    fn parse_rules_keeps_line_numbers() {
        let r = parse_rules("# T\n\n1. Always run the unit tests\n");
        assert_eq!((r[0].line, r[0].text.as_str()), (3, "Always run the unit tests"));
    }

    #[test]
    fn check_finds_duplicate_across_files() {
        let a = file("g", "- Always run the unit tests before committing code\n");
        let b = file("p", "- Always run the unit tests before committing code\n");
        let c = check(&[a, b]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, RuleIssueKind::Duplicate);
    }

    #[test]
    fn check_finds_contradiction_across_files() {
        let a = file("g", "- Always commit directly to the main branch\n");
        let b = file("p", "- Never commit directly to the main branch\n");
        let c = check(&[a, b]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, RuleIssueKind::Contradiction);
        assert_eq!((c[0].a.path.as_str(), c[0].b.path.as_str()), ("g", "p"));
    }

    #[test]
    fn check_ignores_same_file_repeats() {
        let a = file("g", "- Always run the unit tests before committing\n- Always run the unit tests before committing\n");
        assert!(check(&[a]).is_empty());
    }

    #[test]
    fn check_ignores_unrelated_rules() {
        let a = file("g", "- Always run the unit tests before committing\n");
        let b = file("p", "- Prefer tabs for the Makefile indentation\n");
        assert!(check(&[a, b]).is_empty());
    }
}
