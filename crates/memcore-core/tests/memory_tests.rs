use memcore_core::memory::{parse_memory, MemType};
use std::path::Path;

const FIXTURE: &str = include_str!("fixtures/private-repo-never-public.md");

#[test]
fn parses_typed_memory() {
    let m = parse_memory(Path::new("x/private-repo-never-public.md"), "C--Projects", FIXTURE);
    assert_eq!(m.mtype, MemType::Feedback);
    assert_eq!(m.name, "private-repo-never-public");
    assert_eq!(m.links, vec!["private-repos-stay-local", "cleanup-rule"]);
    assert_eq!(m.origin_session.as_deref(), Some("11111111-2222-4333-8444-555555555555"));
    assert_eq!(m.modified.as_deref(), Some("2026-01-02T03:04:05.678Z"));
    assert!(m.description.starts_with("C:\\Projects"));
    assert!(!m.is_index);
}

#[test]
fn bom_and_crlf() {
    let text = format!("\u{feff}{}", FIXTURE.replace("\r\n", "\n").replace('\n', "\r\n"));
    let m = parse_memory(Path::new("x/private-repo-never-public.md"), "C--Projects", &text);
    assert_eq!(m.mtype, MemType::Feedback);
    assert_eq!(m.links, vec!["private-repos-stay-local", "cleanup-rule"]);
}

#[test]
fn missing_frontmatter_is_unknown() {
    let m = parse_memory(Path::new("x/note.md"), "p", "just some text [[a]]");
    assert_eq!(m.mtype, MemType::Unknown);
    assert_eq!(m.name, "note");
    assert_eq!(m.links, vec!["a"]);
}

#[test]
fn broken_yaml_is_unknown() {
    let m = parse_memory(Path::new("x/bad.md"), "p", "---\nname: [\n---\n");
    assert_eq!(m.mtype, MemType::Unknown);
    assert_eq!(m.name, "bad");
}

#[test]
fn index_file() {
    let m = parse_memory(Path::new("x/memory/MEMORY.md"), "p", "- [a](a.md)");
    assert!(m.is_index);
}
