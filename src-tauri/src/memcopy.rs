//! Copy of the whole memory into a folder of the user's choice (a USB stick, for instance), to take it to another PC:
//! every file of every `<projects>/<slug>/memory`, plus the instruction files (`CLAUDE.md`) read at session start.
//!
//! Claude's data is only read. The copy goes to a new folder each time, is read back, and only then gets its final
//! name: nothing is ever overwritten. Conversations are never copied. Application-only (never served in browser mode).

use crate::commands::{claude_md_list, is_local_disk_path};
use crate::live::{drive_is_local, drive_is_removable, now_ms, Live};
use memcore_core::codetree::is_link;
use memcore_core::events::norm_path;
use memcore_core::health::is_local_disk;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

/// Larger files are left out, and named in the result.
const MAX_FILE: u64 = 20 * 1024 * 1024;
const MAX_DEPTH: usize = 6;
const MAX_NOTE: usize = 20_000;
const FORMAT: &str = "aiinteract.memory/1";

/// The last finished copy (what "Open the folder" opens). Held during a copy: one at a time.
static LAST: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyDto {
    pub folder: String,
    pub memories: usize,
    pub projects: usize,
    pub instructions: usize,
    /// Projects whose memory lives in another folder, reached through a link.
    pub links: usize,
    pub bytes: u64,
    /// Files that could not be copied (too large or unreadable).
    pub skipped: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    file: String,
    source: String,
    bytes: u64,
    sha256: String,
}

/// A project whose memory folder is a link to the one of another project.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Alias {
    project: String,
    same_as: String,
}

/// A project whose memory folder is a link to a folder kept elsewhere (often inside the project itself).
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    project: String,
    target: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest<'a> {
    format: &'a str,
    created_ms: i64,
    projects_folder: String,
    files: &'a [Entry],
    aliases: &'a [Alias],
    links: &'a [Link],
    skipped: &'a [String],
}

#[derive(Default)]
struct Plan {
    /// (path in the copy, source)
    files: Vec<(PathBuf, PathBuf)>,
    aliases: Vec<Alias>,
    links: Vec<Link>,
    skipped: Vec<String>,
    projects: usize,
    memories: usize,
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A canonical path as people write it: `\\?\D:\x`.
fn plain(p: &Path) -> String {
    let s = text(p);
    match s.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s),
    }
}

/// Every plain file below `dir`; links inside a memory folder are not followed, but named.
fn walk(dir: &Path, rel: &Path, depth: usize, plan: &mut Plan) {
    let Ok(read) = fs::read_dir(dir) else {
        plan.skipped.push(text(dir));
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let (path, rel) = (e.path(), rel.join(e.file_name()));
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && !is_link(&m) && m.len() <= MAX_FILE => {
                plan.files.push((rel, path));
                plan.memories += 1;
            }
            Ok(m) if m.is_dir() && !is_link(&m) && depth < MAX_DEPTH => walk(&path, &rel, depth + 1, plan),
            _ => plan.skipped.push(text(&path)),
        }
    }
}

fn plan_memories(projects: &Path) -> Result<Plan, String> {
    let read = fs::read_dir(projects).map_err(|e| format!("cannot read the memory folder: {e}"))?;
    let mut dirs: Vec<(bool, String, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let dir = e.path().join("memory");
            if !dir.is_dir() {
                return None;
            }
            let link = [&e.path(), &dir].iter().any(|p| fs::symlink_metadata(p).is_ok_and(|m| is_link(&m)));
            Some((link, e.file_name().to_string_lossy().into_owned(), dir))
        })
        .collect();
    dirs.sort();   // real folders first: a link is then an alias of the project it points to
    let mut plan = Plan::default();
    let mut seen: BTreeMap<PathBuf, String> = BTreeMap::new();
    for (link, slug, dir) in dirs {
        let real = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if let Some(first) = seen.get(&real) {
            plan.aliases.push(Alias { project: slug, same_as: first.clone() });
            continue;
        }
        if link {
            plan.links.push(Link { project: slug.clone(), target: plain(&real) });
        }
        seen.insert(real, slug.clone());
        let before = plan.memories;
        walk(&dir, &Path::new("projects").join(&slug).join("memory"), 0, &mut plan);
        plan.projects += usize::from(plan.memories > before);
    }
    Ok(plan)
}

/// `D:\Work\CLAUDE.md` -> `instructions/D/Work/CLAUDE.md`.
fn instruction_path(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::from("instructions");
    for c in p.components() {
        match c {
            Component::Prefix(d) => out.push(d.as_os_str().to_string_lossy().chars().filter(char::is_ascii_alphabetic).collect::<String>()),
            Component::RootDir => {}
            Component::Normal(n) => out.push(n),
            _ => return None,
        }
    }
    Some(out)
}

/// Adds the instruction files, once each; those that live in a memory folder are already in the copy.
fn add_instructions(plan: &mut Plan, projects: &Path, paths: impl IntoIterator<Item = PathBuf>) -> usize {
    let base = format!("{}/", norm_path(&text(projects)).trim_end_matches('/'));
    let mut seen = HashSet::new();
    let mut n = 0;
    for p in paths {
        let key = norm_path(&text(&p));
        if key.starts_with(&base) || !is_local_disk_path(&p) || !seen.insert(key) {
            continue;
        }
        match fs::metadata(&p) {
            Ok(m) if m.is_file() && m.len() <= MAX_FILE => {
                if let Some(rel) = instruction_path(&p) {
                    plan.files.push((rel, p));
                    n += 1;
                }
            }
            Ok(_) => plan.skipped.push(text(&p)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => plan.skipped.push(text(&p)),
        }
    }
    n
}

/// The chosen folder: it exists, on a local drive, and is not inside Claude's own folder.
fn vet_target(raw: &str, claude: &Path, is_local: impl Fn(char) -> bool) -> Result<PathBuf, String> {
    let s = raw.trim();
    let s = if s.len() == 2 && s.ends_with(':') { format!("{s}\\") } else { s.to_string() };
    let p = PathBuf::from(&s);
    if !is_local_disk_path(&p) || p.components().any(|c| c == Component::ParentDir) || !is_local_disk(&p, is_local) {
        return Err(format!("not a folder on this PC or a USB stick: {s}"));
    }
    if !p.is_dir() {
        return Err(format!("folder not found: {s}"));
    }
    let real = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if real(&p).starts_with(real(claude)) {
        return Err("choose a folder outside Claude's own folder".into());
    }
    Ok(p)
}

/// `2026-12-25_2130`, given by the page (local time of the user).
fn vet_stamp(s: &str) -> Result<&str, String> {
    let ok = (1..=32).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_');
    if ok { Ok(s) } else { Err("invalid date".into()) }
}

/// A folder name nobody uses yet, neither finished nor being written.
fn free_name(target: &Path, stamp: &str) -> Result<(PathBuf, PathBuf), String> {
    (1..100)
        .map(|n| if n == 1 { format!("AI-memory-{stamp}") } else { format!("AI-memory-{stamp}-{n}") })
        .map(|name| (target.join(&name), target.join(format!("{name}.unfinished"))))
        .find(|(done, part)| fs::symlink_metadata(done).is_err() && fs::symlink_metadata(part).is_err())
        .ok_or_else(|| "too many copies with this date".into())
}

fn put(path: &Path, data: &[u8]) -> Result<(), String> {
    let fail = |e: io::Error| format!("cannot write {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    fs::write(path, data).map_err(fail)?;
    if fs::read(path).map_err(fail)? != data {
        return Err(format!("the copy differs from the original: {}", path.display()));
    }
    Ok(())
}

fn write_copy(plan: Plan, instructions: usize, projects: &Path, part: &Path, done: &Path, note: &str) -> Result<CopyDto, String> {
    let Plan { files, aliases, links, mut skipped, projects: count, memories } = plan;
    let mut entries = Vec::with_capacity(files.len());
    let (mut lost_memories, mut lost_instructions) = (0, 0);
    for (rel, source) in files {
        let Ok(data) = fs::read(&source) else {
            if rel.starts_with("projects") { lost_memories += 1 } else { lost_instructions += 1 }
            skipped.push(text(&source));
            continue;
        };
        put(&part.join(&rel), &data)?;
        let sha256 = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        entries.push(Entry { file: text(&rel).replace('\\', "/"), source: text(&source), bytes: data.len() as u64, sha256 });
    }
    let manifest = Manifest { format: FORMAT, created_ms: now_ms(), projects_folder: text(projects), files: &entries, aliases: &aliases, links: &links, skipped: &skipped };
    put(&part.join("contents.json"), &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?)?;
    put(&part.join("READ-ME-FIRST.md"), note.as_bytes())?;
    fs::rename(part, done).map_err(|e| format!("cannot finish {}: {e}", done.display()))?;
    Ok(CopyDto {
        folder: text(done),
        memories: memories - lost_memories,
        projects: count,
        instructions: instructions - lost_instructions,
        links: links.len(),
        bytes: entries.iter().map(|e| e.bytes).sum(),
        skipped,
    })
}

/// The whole copy. A failure removes the unfinished folder, which this call created.
fn copy_to(projects: &Path, rules: Vec<PathBuf>, folder: &str, stamp: &str, note: &str, is_local: impl Fn(char) -> bool) -> Result<CopyDto, String> {
    if note.len() > MAX_NOTE {
        return Err("note too long".into());
    }
    let claude = projects.parent().ok_or("no Claude folder")?;
    let target = vet_target(folder, claude, is_local)?;
    let mut plan = plan_memories(projects)?;
    let instructions = add_instructions(&mut plan, projects, rules);
    if plan.files.is_empty() {
        return Err("no memory to copy".into());
    }
    let (done, part) = free_name(&target, vet_stamp(stamp)?)?;
    fs::create_dir(&part).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    write_copy(plan, instructions, projects, &part, &done, note).inspect_err(|_| {
        let _ = fs::remove_dir_all(&part);
    })
}

fn copy_now(live: &Live, folder: &str, stamp: &str, note: &str) -> Result<CopyDto, String> {
    let mut last = LAST.try_lock().map_err(|_| "a copy is already running")?;
    let (projects, mut rules) = {
        let core = live.lock();
        (core.paths.projects.clone(), claude_md_list(&core).into_iter().map(PathBuf::from).collect::<Vec<_>>())
    };
    rules.extend(crate::inspect::instruction_files(live));
    let dto = copy_to(&projects, rules, folder, stamp, note, drive_is_local)?;
    *last = Some(PathBuf::from(&dto.folder));
    Ok(dto)
}

#[tauri::command]
pub async fn copy_memory(live: State<'_, Live>, folder: String, stamp: String, note: String) -> Result<CopyDto, String> {
    let l = live.inner().clone();
    tauri::async_runtime::spawn_blocking(move || copy_now(&l, &folder, &stamp, &note))
        .await
        .map_err(|e| format!("copy interrupted: {e}"))?
}

/// USB sticks plugged in now, as `E:\`.
#[tauri::command]
pub fn list_usb() -> Vec<String> {
    ('A'..='Z').filter(|d| drive_is_removable(*d)).map(|d| format!("{d}:\\")).collect()
}

/// Opens the last copy made since the start; the path never comes from the page.
#[tauri::command]
pub fn open_memory_copy(app: AppHandle) -> Result<(), String> {
    let last = LAST.try_lock().map_err(|_| "a copy is running")?.clone().ok_or("no copy yet")?;
    app.opener().open_path(text(&last), None::<&str>).map_err(|e| format!("cannot open: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: PathBuf, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    fn sample() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let projects = tmp.path().join("home").join(".claude").join("projects");
        write(projects.join("D--a/memory/MEMORY.md"), "- index\n");
        write(projects.join("D--a/memory/one.md"), "one \u{e9}");
        write(projects.join("D--a/memory/sub/two.md"), "two");
        write(projects.join("D--a/session.jsonl"), "a conversation");
        write(projects.join("D--b/memory/three.md"), "three");
        fs::create_dir_all(projects.join("D--empty/memory")).unwrap();
        let usb = tmp.path().join("usb");
        fs::create_dir_all(&usb).unwrap();
        (tmp, projects, usb)
    }

    #[test]
    fn copies_every_memory_and_the_instructions_never_a_conversation() {
        let (tmp, projects, usb) = sample();
        let rule = tmp.path().join("work/CLAUDE.md");
        write(rule.clone(), "be brief");
        let rules = vec![rule.clone(), rule, projects.join("D--a/memory/MEMORY.md"), tmp.path().join("gone/CLAUDE.md")];
        let d = copy_to(&projects, rules, &text(&usb), "2026-12-25_2130", "read me", |_| true).unwrap();
        assert_eq!((d.memories, d.projects, d.instructions, d.skipped.len()), (4, 2, 1, 0));
        let out = usb.join("AI-memory-2026-12-25_2130");
        assert_eq!(PathBuf::from(&d.folder), out);
        assert_eq!(fs::read_to_string(out.join("projects/D--a/memory/one.md")).unwrap(), "one \u{e9}");
        assert_eq!(fs::read_to_string(out.join("projects/D--a/memory/sub/two.md")).unwrap(), "two");
        assert_eq!(fs::read_to_string(out.join("READ-ME-FIRST.md")).unwrap(), "read me");
        assert!(!out.join("projects/D--a/session.jsonl").exists());
        let m: serde_json::Value = serde_json::from_slice(&fs::read(out.join("contents.json")).unwrap()).unwrap();
        assert_eq!(m["format"], FORMAT);
        let files = m["files"].as_array().unwrap();
        assert_eq!(files.len(), 5);
        let two = files.iter().find(|f| f["file"] == "projects/D--a/memory/sub/two.md").unwrap();
        assert_eq!(two["sha256"], "3fc4ccfe745870e2c0d99f71f30ff0656c8dedd41cc1d7d3d376b0dbe685e2f3");
        assert_eq!(fs::read_dir(&usb).unwrap().count(), 1, "no unfinished folder left");
    }

    #[test]
    fn a_second_copy_never_overwrites_the_first() {
        let (_tmp, projects, usb) = sample();
        let go = || copy_to(&projects, vec![], &text(&usb), "2026-12-25", "", |_| true).unwrap().folder;
        let (a, b) = (go(), go());
        assert_ne!(a, b);
        assert!(Path::new(&a).is_dir() && Path::new(&b).is_dir());
    }

    #[test]
    fn refuses_bad_targets() {
        let (tmp, projects, usb) = sample();
        let go = |folder: &str, stamp: &str, local: bool| copy_to(&projects, vec![], folder, stamp, "", |_| local);
        assert!(go(r"\\server\share", "1", true).is_err());
        assert!(go("relative", "1", true).is_err());
        assert!(go(&text(&tmp.path().join("nope")), "1", true).unwrap_err().contains("not found"));
        assert!(go(&text(&usb), "1", false).is_err(), "network drive");
        assert!(go(&text(&projects), "1", true).unwrap_err().contains("outside"));
        assert!(go(&text(&usb), "../x", true).is_err());
        assert_eq!(fs::read_dir(&usb).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_linked_memory_folder_is_named_not_copied_twice() {
        let (_tmp, projects, usb) = sample();
        fs::create_dir_all(projects.join("A--link")).unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(projects.join("A--link").join("memory"))
            .arg(projects.join("D--b").join("memory"))
            .output()
            .unwrap();
        assert!(ok.status.success(), "{ok:?}");
        let d = copy_to(&projects, vec![], &text(&usb), "1", "", |_| true).unwrap();
        assert_eq!((d.memories, d.projects), (4, 2));
        let m: serde_json::Value = serde_json::from_slice(&fs::read(Path::new(&d.folder).join("contents.json")).unwrap()).unwrap();
        assert_eq!(m["aliases"], serde_json::json!([{ "project": "A--link", "sameAs": "D--b" }]));
        assert_eq!((d.links, &m["links"]), (0, &serde_json::json!([])));
    }

    #[cfg(windows)]
    #[test]
    fn a_memory_kept_in_the_project_folder_is_copied_with_the_place_it_links_to() {
        let (tmp, projects, usb) = sample();
        let kept = tmp.path().join("work").join("app").join("Memory");
        write(kept.join("four.md"), "four");
        fs::create_dir_all(projects.join("W--app")).unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(projects.join("W--app").join("memory"))
            .arg(&kept)
            .output()
            .unwrap();
        assert!(ok.status.success(), "{ok:?}");
        let d = copy_to(&projects, vec![], &text(&usb), "1", "", |_| true).unwrap();
        assert_eq!((d.memories, d.projects, d.links), (5, 3, 1));
        let out = PathBuf::from(&d.folder);
        assert_eq!(fs::read_to_string(out.join("projects/W--app/memory/four.md")).unwrap(), "four");
        let m: serde_json::Value = serde_json::from_slice(&fs::read(out.join("contents.json")).unwrap()).unwrap();
        let target = plain(&fs::canonicalize(&kept).unwrap());
        assert!(!target.starts_with(r"\\?"), "{target}");
        assert_eq!(m["links"], serde_json::json!([{ "project": "W--app", "target": target }]));
    }

    #[test]
    fn instruction_paths_keep_their_place() {
        assert_eq!(instruction_path(Path::new(r"D:\Work\app\CLAUDE.md")).unwrap(), Path::new("instructions").join("D").join("Work").join("app").join("CLAUDE.md"));
    }
}
