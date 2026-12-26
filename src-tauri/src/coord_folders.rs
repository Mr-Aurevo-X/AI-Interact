//! Coordination view, folder side: finds the coordination folders of the projects the user added (`<project>\AI-Coordination` and
//! the folders right inside it) and those right inside the coordination root, reads the few documents that tell the state of a
//! mission, and lists the others. Read-only (`coord_papers.rs` writes, on the user's click only). A folder is never found through a path written in a document, no link is followed,
//! only the expected names are looked at, and nothing is read while the view is closed, unless the user asked for alerts.
//! The meaning of the documents is in `memcore_core::coord::folder`.
use super::*;
use memcore_core::coord::folder::Coordination;
use memcore_core::coord::privacy::Found;

pub const FOLDER: &str = "AI-Coordination";
/// Folders looked at in one place, entries listed in one folder, bytes read for one folder.
const MAX_FOLDERS: usize = 60;
const MAX_ENTRIES: usize = 3_000;
const MAX_FOLDER_READ: u64 = 4 << 20;
/// How often git is asked whether a coordination folder would leave with the project.
const EXPOSED_EVERY_MS: i64 = 60_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    pub name: String,
    /// ok | too_big | unreadable | invalid | waiting
    pub state: &'static str,
    pub size: u64,
    pub ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDto {
    /// What the page sends back to name this folder: never a path.
    pub key: String,
    pub project: Option<String>,
    /// Where `sub` starts: `project` (its folder) or `coordination` (the root).
    pub base: &'static str,
    pub sub: String,
    pub files: Vec<FileDto>,
    #[serde(flatten)]
    pub info: Coordination,
}

/// One place where coordinations are looked for.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceDto {
    /// `None`: the coordination root.
    pub project: Option<String>,
    /// ok | none (no coordination folder) | missing | refused
    pub state: &'static str,
    /// git would take the folder along with the project; `None` when it cannot tell.
    pub exposed: Option<bool>,
    /// There were more folders than are read.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocText {
    pub name: String,
    pub text: String,
    pub found: Vec<Found>,
}

/// Where a folder of the snapshot is: kept here, never sent.
#[derive(Debug, Clone)]
pub(super) struct Spot {
    pub base: PathBuf,
    pub dir: PathBuf,
    /// The mission of the documents, and whether they are in a project (or in the root).
    pub id: String,
    pub project: bool,
}
pub(super) type Spots = HashMap<String, Spot>;

pub(super) type Sig = Vec<(String, u64, i64)>;
pub(super) struct Known {
    sig: Sig,
    pub parsed: Vec<Coordination>,
    pub files: Vec<FileDto>,
    /// The documents said less than before: looked at once more before it is believed (a file being rewritten).
    waited: bool,
}

impl Known {
    /// A document was being written, or could not be read.
    pub fn unsure(&self) -> bool {
        self.sig.is_empty() && !self.files.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Folders {
    known: HashMap<PathBuf, Known>,
    exposed: HashMap<PathBuf, (i64, Option<bool>)>,
    pub list: Vec<FolderDto>,
    pub places: Vec<PlaceDto>,
    pub spots: Spots,
}

/// The expected files and the folders of `dir`. On Windows the sizes and dates come with the listing: no file is opened.
pub(super) fn listing(dir: &Path) -> Option<(Sig, Vec<PathBuf>, bool)> {
    let (mut files, mut dirs, mut more) = (Vec::new(), Vec::new(), false);
    for (n, e) in fs::read_dir(dir).ok()?.flatten().enumerate() {
        if n >= MAX_ENTRIES {
            more = true;
            break;
        }
        let Ok(m) = e.metadata() else { continue };
        if is_link(&m) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if m.is_dir() {
            if !name.starts_with('.') {
                dirs.push(e.path());
            }
        } else if folder::is_expected(&name) {
            files.push((name, m.len(), mtime_ms(&m)));
        }
    }
    files.sort();
    dirs.sort();
    Some((files, dirs, more))
}

pub(super) fn plain_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !is_link(&m))
}

/// git lists the folder, or would add it: it would leave with the project. `None` outside a repository.
pub(super) fn would_leave(project: &Path, stop: &dyn Fn() -> bool) -> Option<bool> {
    let mut cmd = Command::new("git");
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "ls-files", "--cached", "--others", "--exclude-standard", "--directory", "--", FOLDER]).current_dir(project);
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        cmd.env_remove(k);
    }
    match run_limited(cmd, GIT_TIMEOUT, stop) {
        Ok(out) => Some(!out.is_empty()),
        Err(RunErr::TooMuch) => Some(true),
        Err(_) => None,
    }
}

/// A new file of this folder would leave with a repository. Nothing sure from git, inside a repository, counts as yes.
pub(super) fn would_go_online(dir: &Path, name: &str) -> bool {
    if !dir.ancestors().any(|a| fs::symlink_metadata(a.join(".git")).is_ok()) {
        return false;
    }
    let mut cmd = Command::new("git");
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "check-ignore", "--", name]).current_dir(dir);
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        cmd.env_remove(k);
    }
    // It prints the name when an exclusion rule covers it, and nothing otherwise.
    !run_limited(cmd, GIT_TIMEOUT, &|| false).is_ok_and(|out| !out.is_empty())
}

impl Folders {
    #[allow(clippy::too_many_arguments)]
    pub fn scan(&mut self, now: i64, s: &Settings, c: &Checked, pr: &Privacy, projects: &[(ProjectCfg, Result<PathBuf, &'static str>)], ask_git: bool, stop: &dyn Fn() -> bool, beat: &dyn Fn()) {
        let before = std::mem::take(&mut self.known);
        let exposed_before = std::mem::take(&mut self.exposed);
        let (mut list, mut places, mut spots) = (Vec::new(), Vec::new(), Spots::new());
        let mut seen: HashSet<Vec<String>> = HashSet::from([comps(&c.root)]);
        let sources = std::iter::once((None, Ok(c.root.clone()))).chain(projects.iter().map(|(p, r)| (Some(p), r.clone())));
        for (project, at) in sources {
            if stop() {
                return;
            }
            let id = project.map(|p| p.id.clone());
            let mut place = PlaceDto { project: id.clone(), state: "ok", exposed: None, more: false };
            let base = match at {
                Ok(b) => b,
                Err(e) => {
                    place.state = if e == "missing" { "missing" } else { "refused" };
                    places.push(place);
                    continue;
                }
            };
            let top = if project.is_some() { base.join(FOLDER) } else { base.clone() };
            // The root may itself be the folder of a project: read once.
            if project.is_some() && !seen.insert(comps(&top)) {
                places.push(place);
                continue;
            }
            if !plain_dir(&top) {
                place.state = if fs::symlink_metadata(&top).is_ok() { "refused" } else { "none" };
                places.push(place);
                continue;
            }
            let Some((files, dirs, more)) = listing(&top).filter(|_| !hits_denied(&top, &c.denied)) else {
                place.state = "refused";
                places.push(place);
                continue;
            };
            place.more = more || dirs.len() > MAX_FOLDERS;
            let mut todo: Vec<(PathBuf, Sig)> = Vec::new();
            if project.is_some() {
                todo.push((top.clone(), files));
                let last = exposed_before.get(&base).copied().filter(|(t, _)| now - t < EXPOSED_EVERY_MS && now >= *t);
                // Behind a closed view, the last answer stays: git is not started for it.
                let got = last.or_else(|| ask_git.then(|| (now, would_leave(&base, stop)))).or_else(|| exposed_before.get(&base).copied());
                place.exposed = got.and_then(|g| g.1);
                if let Some(g) = got {
                    self.exposed.insert(base.clone(), g);
                }
                beat();
            }
            for d in dirs.into_iter().take(MAX_FOLDERS).filter(|d| !hits_denied(d, &c.denied)) {
                if let Some((f, _, _)) = listing(&d) {
                    todo.push((d, f));
                }
            }
            for (dir, sig) in todo {
                if sig.is_empty() {
                    continue;
                }
                let known = look(&dir, sig, before.get(&dir), s, pr, now);
                let sub = dir.strip_prefix(&base).unwrap_or(Path::new("")).to_string_lossy().into_owned();
                for info in &known.parsed {
                    let key = format!("{:016x}", hash_of(0, format!("{}\0{}\0{}", id.as_deref().unwrap_or(""), sub.to_lowercase(), info.id).as_bytes()));
                    // A mission kept in the root belongs to the project whose prefix its number has, or that it names.
                    let owner = id.clone().or_else(|| {
                        let prefix = info.id.split('-').next().unwrap_or("");
                        s.projects.iter().find(|p| p.prefixes.iter().any(|x| x == prefix)).or_else(|| info.project_name.as_deref().and_then(|n| project_named(&s.projects, n))).map(|p| p.id.clone())
                    });
                    spots.insert(key.clone(), Spot { base: base.clone(), dir: dir.clone(), id: info.id.clone(), project: id.is_some() });
                    list.push(FolderDto { key, project: owner, base: if id.is_some() { "project" } else { "coordination" }, sub: sub.clone(), files: known.files.clone(), info: info.clone() });
                }
                self.known.insert(dir, known);
            }
            places.push(place);
            beat();
        }
        (self.list, self.places, self.spots) = (list, places, spots);
    }
}

pub(super) fn look(dir: &Path, sig: Sig, old: Option<&Known>, s: &Settings, pr: &Privacy, now: i64) -> Known {
    let keep = |o: &Known| (o.parsed.clone(), o.files.clone());
    if let Some(o) = old.filter(|o| o.sig == sig) {
        let (parsed, files) = keep(o);
        return Known { sig, parsed, files, waited: o.waited };
    }
    let mut left = MAX_FOLDER_READ;
    let mut docs: Vec<(String, String)> = Vec::new();
    let mut again = false;
    let files: Vec<FileDto> = sig
        .iter()
        .map(|(name, size, ms)| {
            let mut state = "ok";
            if folder::is_read(name) {
                match read_limited(&dir.join(name), MAX_DOC.min(left)) {
                    Ok(g) => {
                        left -= g.size.min(left);
                        docs.push((name.clone(), String::from_utf8_lossy(&g.bytes).trim_start_matches('\u{feff}').to_string()));
                    }
                    Err(e) => {
                        state = match e {
                            DocErr::TooBig => "too_big",
                            DocErr::Invalid => "invalid",
                            DocErr::Unreadable => "unreadable",
                            DocErr::Waiting | DocErr::Missing => "waiting",
                        };
                        again |= matches!(state, "waiting" | "unreadable");
                    }
                }
            } else if *size > MAX_DOC {
                state = "too_big";
            }
            FileDto { name: name.clone(), state, size: *size, ms: *ms }
        })
        .collect();
    let names: Vec<String> = sig.iter().map(|f| f.0.clone()).collect();
    let parsed = folder::parse(&docs, &names, &s.owner_name, pr, now);
    if let Some(o) = old {
        let less = o.parsed.iter().any(|p| !p.id.is_empty() && !parsed.iter().any(|n| n.id == p.id && (n.lots.len() >= p.lots.len() || !n.lots.is_empty())));
        if again || (less && !o.waited) {
            // The last good reading stays, and the next round looks again.
            return Known { sig: Vec::new(), parsed: o.parsed.clone(), files, waited: less };
        }
    }
    Known { sig: if again { Vec::new() } else { sig }, parsed, files, waited: false }
}

impl Coord {
    /// The file or folder the page names by the key of a snapshot, checked again now.
    pub(super) fn spot(&self, key: &str, name: Option<&str>) -> Result<(PathBuf, Settings), &'static str> {
        let (spot, settings) = {
            let st = self.0.st();
            (st.spots.get(key).cloned().ok_or("gone")?, st.settings.clone())
        };
        if !settings.enabled || name.is_some_and(|n| !folder::is_expected(n)) {
            return Err("refused");
        }
        let denied = denied_comps(&settings.denied);
        if !spot.dir.is_dir() {
            return Err("gone");
        }
        // The folder may have become a link since it was listed.
        let inside = plain_dir(&spot.dir) && stays_inside(&spot.base, &spot.dir.join("x"), &mut HashMap::new());
        if !inside || hits_denied(&spot.dir, &denied) {
            return Err("refused");
        }
        Ok((name.map_or(spot.dir.clone(), |n| spot.dir.join(n)), settings))
    }

    /// The text of one document, on the user's click, with what it would give away.
    pub fn document(&self, key: &str, name: &str) -> Result<DocText, &'static str> {
        let (path, settings) = self.spot(key, Some(name))?;
        let got = read_limited(&path, MAX_DOC).map_err(|e| match e {
            DocErr::Missing => "gone",
            DocErr::TooBig => "too_big",
            DocErr::Unreadable | DocErr::Waiting => "busy",
            DocErr::Invalid => "refused",
        })?;
        let text = String::from_utf8_lossy(&got.bytes).trim_start_matches('\u{feff}').to_string();
        let found = Privacy::new(&private_words(&settings)).found(&text);
        Ok(DocText { name: name.to_string(), text, found })
    }

    /// The path to show in the file explorer: the document when it is there, its folder otherwise.
    pub fn place_of(&self, key: &str, name: Option<&str>) -> Result<PathBuf, &'static str> {
        let (path, _) = self.spot(key, name)?;
        if name.is_some() && stat_file(&path).is_none() {
            return Err("gone");
        }
        Ok(path)
    }
}

/// One document of a coordination folder, named by the key of the snapshot.
#[tauri::command]
pub async fn read_coordination_doc(coord: tauri::State<'_, Coord>, key: String, name: String) -> Result<DocText, String> {
    let c = coord.inner().clone();
    tauri::async_runtime::spawn_blocking(move || c.document(&key, &name)).await.map_err(|_| "busy".to_string())?.map_err(String::from)
}

/// Shows a document in the file explorer (it is selected, not opened).
#[tauri::command]
pub async fn show_coordination_doc(app: tauri::AppHandle, coord: tauri::State<'_, Coord>, key: String, name: Option<String>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let c = coord.inner().clone();
    let path = tauri::async_runtime::spawn_blocking(move || c.place_of(&key, name.as_deref())).await.map_err(|_| "busy".to_string())?.map_err(String::from)?;
    app.opener().reveal_item_in_dir(path).map_err(|_| "failed".into())
}
