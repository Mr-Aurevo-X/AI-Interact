//! Claude's project folders as a folder tree: every `~/.claude/projects/<slug>` that holds sessions or memories,
//! placed by its real folder. The main root (the drive folder holding most projects, `D:\Code` here) is the trunk;
//! everything else hangs under an "Outside <root>" node, grouped by its nearest meaningful ancestor (Desktop,
//! Documents, a drive root folder). Read-only: transcripts are read for their first lines only, and the slug
//! fallback only lists folders.

use crate::faces::project_slug;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Label of the node that holds the temporary session folders of the desktop app.
pub const SCRATCH_LABEL: &str = "Sessions without folder";
/// Separator between the folders of a collapsed chain ("Documents › Unreal Projects › Drivers").
pub const CHAIN_SEP: &str = " › ";
/// Folder levels kept under the main root (deeper folders are merged into their ancestor at this level).
pub const MAX_LEVELS: usize = 3;
/// Folders listed at most while decoding one slug.
const DECODE_BUDGET: usize = 400;

/// One `~/.claude/projects/<slug>` folder: its real folder (when known), memory and session counts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectFolder {
    pub slug: String,
    pub folder: Option<String>,
    pub memories: usize,
    pub sessions: usize,
    pub last_session_ms: Option<i64>,
    /// Its real folder is gone from disk, or could not be resolved (set by `scan`). Such a folder is left out of
    /// the tree when it has no memories; with memories it is kept and flagged.
    pub missing: bool,
}

/// A node of the folder tree. Top-level nodes (`parent: None`) are the main root, "Outside <root>" and the
/// "Sessions without folder" project. `project` = index into `ProjectTree::projects` when the folder holds data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    pub label: String,
    pub path: String,
    pub parent: Option<usize>,
    pub depth: usize,
    pub project: Option<usize>,
    pub children: Vec<usize>,
}

/// A project of the tree: one or more slugs merged (worktrees, deeper folders, temporary session folders).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeProject {
    /// Slug kept for the project (its memories' `project`); the others are `aliases`.
    pub slug: String,
    pub aliases: Vec<String>,
    /// Folder of the merged project (an ancestor of every merged folder).
    pub folder: String,
    pub memories: usize,
    pub sessions: usize,
    pub last_session_ms: Option<i64>,
    pub node: usize,
    pub scratch: bool,
    /// Every merged folder is gone from disk (kept only because it has memories).
    pub missing: bool,
}

/// Nodes and projects, both in depth-first order (children sorted by name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectTree {
    pub nodes: Vec<TreeNode>,
    pub projects: Vec<TreeProject>,
}

/// Temporary session folder of the Claude desktop app (`…\scratch-workspaces\…`).
pub fn is_scratch(slug_or_path: &str) -> bool {
    slug_or_path.to_ascii_lowercase().contains("scratch-workspaces")
}

// ---------------------------------------------------------------- reading the disk (read-only)

/// `*.jsonl` transcripts directly in `dir`: how many, and the newest modification time (ms since the epoch).
pub fn session_stats(dir: &Path) -> (usize, Option<i64>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, None) };
    let mut n = 0;
    let mut last = None;
    for e in rd.flatten() {
        let p = e.path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jsonl")) {
            continue;
        }
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() {
            continue;
        }
        n += 1;
        let ms = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
        last = last.max(ms);
    }
    (n, last)
}

/// Slug of a folder name, compared without case.
fn same_slug(name: &str, part: &str) -> bool {
    project_slug(name).eq_ignore_ascii_case(part)
}

/// Best-effort real folder of a slug (`D--Code-Work-Space-Games-Decomp` -> `D:\Code\Work Space Games\Decomp`)
/// by matching the folders that exist on disk, one level at a time (a `-` may stand for `\`, `:`, a space, `_`, or
/// a real dash). Only lists folders. When the rest no longer exists, the deepest folder found plus the rest of the
/// slug as one name. `None` when the slug does not start with a drive (`X--`).
pub fn decode_slug(slug: &str) -> Option<String> {
    let b = slug.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b'-' || b[2] != b'-' {
        return None;
    }
    let drive = PathBuf::from(format!("{}:\\", (b[0] as char).to_ascii_uppercase()));
    let rest = &slug[3..];
    if rest.is_empty() {
        return Some(drive.to_string_lossy().into_owned());
    }
    let mut budget = DECODE_BUDGET;
    let mut best = (usize::MAX, drive.clone(), rest.to_string());
    if let Some(p) = walk(&drive, rest, 1, &mut budget, &mut best) {
        return Some(p.to_string_lossy().into_owned());
    }
    let (_, dir, rest) = best;
    Some(dir.join(rest).to_string_lossy().into_owned())
}

fn walk(dir: &Path, rest: &str, depth: usize, budget: &mut usize, best: &mut (usize, PathBuf, String)) -> Option<PathBuf> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let Ok(rd) = std::fs::read_dir(dir) else { return None };
    let mut names: Vec<String> =
        rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    // Exact match first, then the longest names (fewer wrong turns).
    if let Some(n) = names.iter().find(|n| same_slug(n, rest)) {
        return Some(dir.join(n));
    }
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for n in &names {
        let s = project_slug(n);
        if rest.len() > s.len() + 1 && rest.as_bytes()[s.len()] == b'-' && rest[..s.len()].eq_ignore_ascii_case(&s) {
            let sub = &rest[s.len() + 1..];
            // the partial match that consumed the most of the slug (then the fewest folders)
            if sub.len() < best.2.len() || (sub.len() == best.2.len() && depth + 1 < best.0) {
                *best = (depth + 1, dir.join(n), sub.to_string());
            }
            if let Some(p) = walk(&dir.join(n), sub, depth + 1, budget, best) {
                return Some(p);
            }
        }
    }
    None
}

/// The folder a project's sessions ran in: the `cwd` of the first entries of its newest transcripts (at most three
/// files, 64 KB each), when it maps back to `slug`. Read-only.
pub fn transcript_cwd(projects: &Path, slug: &str) -> Option<String> {
    use std::io::Read;
    let dir = projects.join(slug);
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("jsonl")))
        .filter_map(|e| {
            let md = e.metadata().ok().filter(|m| m.is_file())?;
            Some((md.modified().unwrap_or(std::time::UNIX_EPOCH), e.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (_, f) in files.iter().take(3) {
        let mut buf = Vec::new();
        let Ok(file) = std::fs::File::open(f) else { continue };
        if file.take(64 * 1024).read_to_end(&mut buf).is_err() {
            continue;
        }
        for line in buf.split(|&b| b == b'\n') {
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
            if let Some(cwd) = v.get("cwd").and_then(serde_json::Value::as_str) {
                if project_slug(cwd).eq_ignore_ascii_case(slug) {
                    return Some(cwd.to_string());
                }
            }
        }
    }
    None
}

/// Real folder of a slug: from its transcripts, else decoded from the disk.
pub fn real_folder(projects: &Path, slug: &str) -> Option<String> {
    transcript_cwd(projects, slug).or_else(|| decode_slug(slug))
}

/// Whether a project folder is gone: unresolved, or not on disk (a git worktree counts by its owner folder, so a
/// removed worktree stays merged into a project that still exists). Temporary session folders are never missing.
/// Read-only (`std::fs::metadata`).
pub fn folder_missing(slug: &str, folder: Option<&str>) -> bool {
    if is_scratch(slug) || folder.is_some_and(is_scratch) {
        return false;
    }
    let Some(folder) = folder else { return true };
    let target = worktree_owner(folder).unwrap_or_else(|| folder.to_string());
    std::fs::metadata(&target).is_err()
}

/// Every folder of `projects` (`~/.claude/projects`): its session counts, its memory count (from `memories`, by
/// slug, case ignored) and its real folder. `folders` caches the real folders between calls (a slug's folder never
/// changes): only new slugs read their transcripts or the disk. Memory slugs with no folder are added too.
/// `missing` is checked on every call (a folder can be deleted while the app runs).
pub fn scan(projects: &Path, memories: &HashMap<String, usize>, folders: &mut HashMap<String, Option<String>>) -> Vec<ProjectFolder> {
    let mut out: Vec<ProjectFolder> = Vec::new();
    let mut dirs: Vec<String> = std::fs::read_dir(projects)
        .map(|rd| rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    for slug in memories.keys() {
        if !dirs.iter().any(|d| d.eq_ignore_ascii_case(slug)) {
            dirs.push(slug.clone());
        }
    }
    dirs.sort();
    let mems: HashMap<String, usize> = memories.iter().map(|(k, v)| (k.to_lowercase(), *v)).collect();
    for slug in dirs {
        let (sessions, last) = session_stats(&projects.join(&slug));
        let memories = mems.get(&slug.to_lowercase()).copied().unwrap_or(0);
        if sessions == 0 && memories == 0 {
            continue;
        }
        let folder = folders.entry(slug.clone()).or_insert_with(|| real_folder(projects, &slug)).clone();
        let missing = folder_missing(&slug, folder.as_deref());
        out.push(ProjectFolder { slug, folder, memories, sessions, last_session_ms: last, missing });
    }
    out
}

// ---------------------------------------------------------------- the tree (pure)

/// `D:\Code\x` -> ("D:", ["Dev", "x"]); `\\?\` is dropped; `/home/x` -> ("", ["home", "x"]).
fn split_path(p: &str) -> (String, Vec<String>) {
    let p = p.strip_prefix(r"\\?\").unwrap_or(p);
    let mut drive = String::new();
    let mut segs = Vec::new();
    for (i, s) in p.split(['\\', '/']).filter(|s| !s.is_empty()).enumerate() {
        if i == 0 && s.len() == 2 && s.ends_with(':') {
            drive = s.to_ascii_uppercase();
        } else {
            segs.push(s.to_string());
        }
    }
    (drive, segs)
}

fn join_path(drive: &str, segs: &[String]) -> String {
    let mut s = if drive.is_empty() { String::from("/") } else { format!("{drive}\\") };
    s.push_str(&segs.join(if drive.is_empty() { "/" } else { "\\" }));
    s
}

/// Owner folder of a git worktree folder (`…\X\.claude\worktrees\name` -> `…\X`), else `None`.
pub fn worktree_owner(path: &str) -> Option<String> {
    let (drive, segs) = split_path(path);
    let i = segs.windows(2).position(|w| w[0].eq_ignore_ascii_case(".claude") && w[1].eq_ignore_ascii_case("worktrees"))?;
    Some(join_path(&drive, &segs[..i]))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Root {
    Main,
    Outside,
}

/// A project before the tree: where it goes and what it holds.
struct Placed {
    root: Root,
    /// Folders above `rel` (the main root's own path, a home folder, or nothing).
    prefix: Vec<String>,
    drive: String,
    rel: Vec<String>,
    slugs: Vec<(String, usize, bool)>, // slug, memories, own folder == merged folder
    memories: usize,
    sessions: usize,
    last: Option<i64>,
    missing: bool,
}

#[derive(Default)]
struct Build {
    label: String,
    path: String,
    project: Option<usize>,
    children: Vec<Build>,
}

impl Build {
    fn child(&mut self, key_path: &str, label: &str) -> &mut Build {
        let i = match self.children.iter().position(|c| c.path.eq_ignore_ascii_case(key_path)) {
            Some(i) => i,
            None => {
                self.children.push(Build { label: label.to_string(), path: key_path.to_string(), ..Default::default() });
                self.children.len() - 1
            }
        };
        &mut self.children[i]
    }
    /// Folds a folder with no data and a single child into that child ("A › B").
    fn collapse(&mut self) {
        for c in &mut self.children {
            c.collapse();
            while c.project.is_none() && c.children.len() == 1 {
                let only = c.children.pop().unwrap_or_default();
                c.label = format!("{}{CHAIN_SEP}{}", c.label, only.label);
                c.path = only.path;
                c.project = only.project;
                c.children = only.children;
            }
        }
        self.children.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()).then_with(|| a.path.cmp(&b.path)));
    }
}

/// The folder tree of these project folders. Folders with neither sessions nor memories are left out, and so are
/// `missing` folders (gone from disk) without memories (a missing folder with memories is kept, flagged); git
/// worktrees are merged into their owner, folders deeper than `MAX_LEVELS` under the main root into their ancestor
/// at that level, temporary session folders into one "Sessions without folder" project; a folder with no data and a single
/// child is folded into it. A folder that holds data and has children carries its own project and its children.
pub fn build_tree(folders: &[ProjectFolder]) -> ProjectTree {
    let live: Vec<&ProjectFolder> =
        folders.iter().filter(|f| (f.memories > 0 || f.sessions > 0) && !(f.missing && f.memories == 0)).collect();
    let (scratch, rest): (Vec<&ProjectFolder>, Vec<&ProjectFolder>) =
        live.into_iter().partition(|f| is_scratch(&f.slug) || f.folder.as_deref().is_some_and(is_scratch));

    // real folders, worktrees cut off
    let located: Vec<(&ProjectFolder, String, Vec<String>, bool)> = rest
        .iter()
        .map(|f| {
            let (drive, segs) = match &f.folder {
                Some(p) => split_path(p),
                None => (String::new(), vec![crate::graph::pretty_slug(&f.slug, &HashMap::new())]),
            };
            let cut = segs.windows(2).position(|w| w[0].eq_ignore_ascii_case(".claude") && w[1].eq_ignore_ascii_case("worktrees"));
            let segs = match cut {
                Some(i) => segs[..i].to_vec(),
                None => segs,
            };
            (*f, drive, segs, cut.is_none())
        })
        .collect();

    // the main root: the drive folder that holds the most memories, then the most projects (at least two
    // projects; not the users folder)
    let mut count: HashMap<(String, String), (usize, usize, String)> = HashMap::new();
    for (f, drive, segs, _) in &located {
        if f.folder.is_some() && !drive.is_empty() {
            if let Some(s0) = segs.first().filter(|s| !s.eq_ignore_ascii_case("users")) {
                let e = count.entry((drive.clone(), s0.to_lowercase())).or_insert((0, 0, s0.clone()));
                e.0 += f.memories;
                e.1 += 1;
            }
        }
    }
    let main = count
        .into_iter()
        .filter(|(_, (_, n, _))| *n >= 2)
        .max_by(|a, b| (a.1 .0, a.1 .1).cmp(&(b.1 .0, b.1 .1)).then_with(|| b.0.cmp(&a.0)))
        .map(|((drive, _), (_, _, name))| (drive, name));

    // where each project goes, merged by folder
    let mut placed: Vec<Placed> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for (f, drive, segs, own) in located {
        let in_main = main.as_ref().is_some_and(|(d, n)| *d == drive && segs.first().is_some_and(|s| s.eq_ignore_ascii_case(n)));
        let (root, prefix, mut rel) = if in_main {
            (Root::Main, segs[..1].to_vec(), segs[1..].to_vec())
        } else if segs.len() >= 2 && segs[0].eq_ignore_ascii_case("users") && !drive.is_empty() {
            if segs.len() == 2 {
                (Root::Outside, segs[..1].to_vec(), segs[1..].to_vec())
            } else {
                (Root::Outside, segs[..2].to_vec(), segs[2..].to_vec())
            }
        } else if segs.is_empty() {
            (Root::Outside, Vec::new(), vec![if drive.is_empty() { "/".to_string() } else { drive.clone() }])
        } else {
            (Root::Outside, Vec::new(), segs)
        };
        // under the main root, deeper folders merge into their ancestor; outside it, paths of any depth are kept
        // (their empty chains collapse)
        let capped = root == Root::Main && rel.len() > MAX_LEVELS;
        if capped {
            rel.truncate(MAX_LEVELS);
        }
        let key = format!("{}|{}|{}|{}", root as u8, drive, prefix.join("\\"), rel.join("\\")).to_lowercase();
        let i = *by_key.entry(key).or_insert_with(|| {
            placed.push(Placed { root, prefix, drive, rel, slugs: Vec::new(), memories: 0, sessions: 0, last: None, missing: true });
            placed.len() - 1
        });
        let p = &mut placed[i];
        p.slugs.push((f.slug.clone(), f.memories, own && !capped));
        p.memories += f.memories;
        p.sessions += f.sessions;
        p.last = p.last.max(f.last_session_ms);
        p.missing &= f.missing;
    }

    // the tree
    let mut top_main = Build::default();
    let mut top_out = Build::default();
    let mut projects: Vec<TreeProject> = Vec::new();
    let mut push_project = |slugs: &mut Vec<(String, usize, bool)>, folder: String, memories, sessions, last, scratch, missing| {
        // kept slug: the folder's own slug, else the one with the most memories, else the first by name
        slugs.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)).then_with(|| a.0.cmp(&b.0)));
        let slug = slugs[0].0.clone();
        let mut aliases: Vec<String> = slugs[1..].iter().map(|s| s.0.clone()).collect();
        aliases.sort();
        projects.push(TreeProject { slug, aliases, folder, memories, sessions, last_session_ms: last, node: 0, scratch, missing });
        projects.len() - 1
    };
    if let Some((drive, name)) = &main {
        top_main.label = name.clone();
        top_main.path = join_path(drive, std::slice::from_ref(name));
    }
    let outside_label = match &main {
        Some((_, name)) => format!("Outside {name}"),
        None => "Outside".to_string(),
    };
    top_out.label = outside_label;
    let mut any_main = false;
    let mut any_out = false;
    for p in &mut placed {
        let mut all = p.prefix.clone();
        all.extend(p.rel.iter().cloned());
        let folder = join_path(&p.drive, &all);
        let pi = push_project(&mut p.slugs, folder, p.memories, p.sessions, p.last, false, p.missing);
        let mut node = match p.root {
            Root::Main => {
                any_main = true;
                &mut top_main
            }
            Root::Outside => {
                any_out = true;
                &mut top_out
            }
        };
        for k in 0..p.rel.len() {
            let mut up = p.prefix.clone();
            up.extend(p.rel[..=k].iter().cloned());
            let path = if p.drive.is_empty() && up.len() == 1 && up[0] == "/" { "/".to_string() } else { join_path(&p.drive, &up) };
            node = node.child(&path, &p.rel[k]);
        }
        node.project = Some(pi);
    }
    top_main.collapse();
    top_out.collapse();
    let mut tops: Vec<Build> = Vec::new();
    if any_main {
        tops.push(top_main);
    }
    if any_out {
        tops.push(top_out);
    }
    if !scratch.is_empty() {
        let mut slugs: Vec<(String, usize, bool)> = scratch.iter().map(|f| (f.slug.clone(), f.memories, false)).collect();
        let (m, s) = scratch.iter().fold((0, 0), |a, f| (a.0 + f.memories, a.1 + f.sessions));
        let last = scratch.iter().filter_map(|f| f.last_session_ms).max();
        let folder = scratch.iter().find_map(|f| f.folder.clone()).map(|p| parent_of(&p)).unwrap_or_default();
        let pi = push_project(&mut slugs, folder.clone(), m, s, last, true, false);
        tops.push(Build { label: SCRATCH_LABEL.to_string(), path: folder, project: Some(pi), children: Vec::new() });
    }

    // flatten, depth-first; projects renumbered in the same order
    let mut out = ProjectTree::default();
    let mut order: Vec<usize> = Vec::new();
    fn flat(b: Build, parent: Option<usize>, depth: usize, out: &mut ProjectTree, order: &mut Vec<usize>) {
        let id = out.nodes.len();
        let project = b.project.map(|pi| {
            order.push(pi);
            order.len() - 1
        });
        out.nodes.push(TreeNode { label: b.label, path: b.path, parent, depth, project, children: Vec::new() });
        if let Some(p) = parent {
            out.nodes[p].children.push(id);
        }
        for c in b.children {
            flat(c, Some(id), depth + 1, out, order);
        }
    }
    for t in tops {
        flat(t, None, 0, &mut out, &mut order);
    }
    for &pi in &order {
        out.projects.push(projects[pi].clone());
    }
    for (id, n) in out.nodes.iter().enumerate() {
        if let Some(pi) = n.project {
            out.projects[pi].node = id;
        }
    }
    out
}

fn parent_of(p: &str) -> String {
    let (drive, segs) = split_path(p);
    let i = segs.iter().position(|s| s.eq_ignore_ascii_case("scratch-workspaces")).map(|i| i + 1).unwrap_or(segs.len().saturating_sub(1));
    join_path(&drive, &segs[..i])
}

impl ProjectTree {
    /// Index of the project holding this slug (its own or a merged one), case ignored.
    pub fn project_of_slug(&self, slug: &str) -> Option<usize> {
        self.projects
            .iter()
            .position(|p| p.slug.eq_ignore_ascii_case(slug) || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(slug)))
    }

    /// The project a file belongs to: the deepest project whose folder holds it (so a file of a folder without data
    /// goes to its nearest ancestor that has some). `None` outside every project.
    pub fn route_file(&self, file: &str) -> Option<&TreeProject> {
        let f = crate::events::norm_path(file);
        self.projects
            .iter()
            .filter(|p| !p.folder.is_empty())
            .filter(|p| {
                let d = crate::events::norm_path(&p.folder);
                let d = d.trim_end_matches('/');
                f == d || f.starts_with(&format!("{d}/"))
            })
            .max_by_key(|p| p.folder.len())
    }

    /// Display name of every project, in `projects` order: a nickname (by any of its slugs) wins; otherwise its
    /// folder's name (the node keeps the whole collapsed chain), and for projects sharing a name the first parent
    /// folder that tells them apart ("Dashboard · WorkSpacePrePublic", "Amnesia · Script").
    pub fn labels(&self, nicknames: &HashMap<String, String>) -> Vec<String> {
        let nick = |p: &TreeProject| {
            std::iter::once(&p.slug).chain(p.aliases.iter()).find_map(|s| nicknames.get(s).cloned())
        };
        let own = |p: &TreeProject| {
            let name = split_path(&p.folder).1.pop();
            match name {
                Some(n) if !p.scratch => n,
                _ => self.nodes[p.node].label.clone(),
            }
        };
        let mut out: Vec<String> = self.projects.iter().map(|p| nick(p).unwrap_or_else(|| own(p))).collect();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, p) in self.projects.iter().enumerate() {
            if nick(p).is_none() {
                by_name.entry(out[i].to_lowercase()).or_default().push(i);
            }
        }
        for same in by_name.into_values().filter(|v| v.len() > 1) {
            let anc: Vec<Vec<String>> = same.iter().map(|&i| split_path(&self.projects[i].folder).1.into_iter().rev().skip(1).collect()).collect();
            for (k, &i) in same.iter().enumerate() {
                let unique_at = (0..anc[k].len()).find(|&d| {
                    let mine = anc[k][d].to_lowercase();
                    anc.iter().enumerate().all(|(j, a)| j == k || a.get(d).is_none_or(|x| x.to_lowercase() != mine))
                });
                if let Some(parent) = unique_at.map(|d| &anc[k][d]).or(anc[k].first()) {
                    out[i] = format!("{}{}{parent}", out[i], crate::graph::LABEL_SEP);
                }
            }
        }
        out
    }
}
