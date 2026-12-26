//! Coordination view, the two things it does to a coordination folder, on the user's click only:
//! - it creates a `REPRISE*.md` document, never over a file that exists;
//! - it moves the documents the user ticked to the Recycle Bin, once the mission is closed.
//! The page sends the key of the snapshot, names and stamps, never a path. The folder and the state of the mission are read again
//! at that moment, and a file that changed since the list was shown stays where it is. No folder is ever removed.
use super::folders::{listing, look, plain_dir, would_go_online, Spot, FOLDER};
use super::*;
use memcore_core::coord::{folder, papers};
use serde::Deserialize;
use std::io::Write;

/// Longer than any takeover document.
const MAX_WRITE: usize = 64 << 10;
/// Read in the documents of the other missions, to know what they still use.
const MAX_OTHERS: u64 = 16 << 20;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paper {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub ms: i64,
    /// What the app would do, and why. Never done without the user.
    pub keep: bool,
    pub why: &'static str,
    /// Used by another mission, or not readable: it cannot be ticked.
    pub locked: bool,
    /// What the file was when it was listed. `None` when it could not be read.
    pub stamp: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Papers {
    pub folder: String,
    pub list: Vec<Paper>,
    /// Files and folders this module does not know: never touched, only counted.
    pub others: usize,
}
#[derive(Debug, Clone, Deserialize)]
pub struct Ticked {
    pub name: String,
    pub stamp: String,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    pub name: String,
    /// done | changed | locked | gone | no_bin | in_use | refused | unsure (gone, but not seen in the Recycle Bin)
    pub result: &'static str,
}

struct Now {
    spot: Spot,
    settings: Settings,
    dir: PathBuf,
    /// The mission, as its documents tell it now.
    state: &'static str,
    /// Other missions are written in the same documents.
    shared: bool,
    summed_up: bool,
    /// Documents that say they are about another mission, or from another AI.
    odd: Vec<String>,
    files: Vec<folders::FileDto>,
}

fn stamp_of(path: &Path) -> Option<String> {
    read_limited(path, MAX_DOC).ok().map(|g| format!("{:016x}{:x}", hash_of(g.size, &g.bytes), g.size))
}

impl Coord {
    fn now_at(&self, key: &str) -> Result<Now, &'static str> {
        let (dir, settings) = self.spot(key, None)?;
        let spot = self.0.st().spots.get(key).cloned().ok_or("gone")?;
        let (sig, _, more) = listing(&dir).ok_or("busy")?;
        let known = look(&dir, sig, None, &settings, &Privacy::new(&private_words(&settings)), now_ms());
        // A document being written, or a folder cut short: the state of the mission is not sure.
        if known.unsure() || more {
            return Err("busy");
        }
        let c = known.parsed.iter().find(|c| c.id == spot.id).ok_or("gone")?;
        let summed_up = papers::summed_up(known.files.iter().filter(|f| f.size > 0 && f.state == "ok").map(|f| f.name.as_str()), c.level);
        Ok(Now { state: c.state, shared: known.parsed.len() > 1, summed_up, odd: c.odd.clone(), files: known.files.clone(), spot, settings, dir })
    }

    /// Creates a takeover document. Its text was shown to the user, who asked for it.
    pub fn write_resume(&self, key: &str, name: &str, text: &str) -> Result<(), &'static str> {
        if !papers::is_resume(name) || text.trim().is_empty() {
            return Err("refused");
        }
        if text.len() > MAX_WRITE {
            return Err("too_big");
        }
        let n = self.now_at(key)?;
        if matches!(n.state, "closed" | "cancelled") {
            return Err("closed");
        }
        // A long folder name is not a key.
        if Privacy::new(&[]).found(&text.replace(&*n.dir.to_string_lossy(), "").replace(&n.settings.root, "")).iter().any(|f| f.kind == "secret") {
            return Err("secret");
        }
        // Same rule as for the AIs: nothing is written in a folder that would go online with the project.
        if would_go_online(&n.dir, name) {
            return Err("exposed");
        }
        let path = n.dir.join(name);
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => "exists",
            std::io::ErrorKind::PermissionDenied if fs::symlink_metadata(&path).is_ok() => "exists",
            _ => "not_written",
        })?;
        if f.write_all(text.as_bytes()).and_then(|()| f.sync_all()).is_err() {
            drop(f);
            // Half a document would mislead the AI that reads it. This file was created just above, by this very call.
            let _ = fs::remove_file(&path);
            return Err("not_written");
        }
        Ok(())
    }

    /// The documents of a closed mission, with an opinion on each.
    pub fn papers(&self, key: &str) -> Result<Papers, &'static str> {
        let n = self.now_at(key)?;
        if !matches!(n.state, "closed" | "cancelled") {
            return Err("open");
        }
        let used = self.used_elsewhere(&n)?;
        let list: Vec<Paper> = n.files.iter().map(|f| {
            let path = n.dir.join(&f.name);
            let (mut a, stamp) = (papers::advice(&f.name, n.summed_up), stamp_of(&path));
            if f.name == "LOCKS.json" && read_limited(&path, MAX_DOC).map_or(true, |g| papers::still_reserved(&String::from_utf8_lossy(&g.bytes))) {
                a = papers::Advice { keep: true, why: "reserved" };
            }
            let how = used.get(&f.name).copied();
            let lock = if n.shared || n.odd.contains(&f.name) { Some("shared") } else if how == Some("used") { how } else if stamp.is_none() { Some("unread") } else { None };
            Paper { name: f.name.clone(), path: path.to_string_lossy().into_owned(), size: f.size, ms: f.ms, keep: a.keep || how.is_some() || lock.is_some(), why: lock.unwrap_or(if a.keep { a.why } else { how.unwrap_or(a.why) }), locked: lock.is_some(), stamp }
        }).collect();
        let all = fs::read_dir(&n.dir).map_err(|_| "busy")?.flatten().count();
        Ok(Papers { folder: n.dir.to_string_lossy().into_owned(), others: all.saturating_sub(list.len()), list })
    }

    /// Documents of this folder that another mission names (`used`: they stay), or that the central follow-up names (`named`: a word
    /// of caution, since the mission's own line is there too).
    fn used_elsewhere(&self, n: &Now) -> Result<HashMap<String, &'static str>, &'static str> {
        let sub = n.dir.strip_prefix(&n.spot.base).ok().map(Path::to_path_buf).filter(|s| s.components().count() > 0);
        let paths: Vec<(String, Vec<String>)> = n.files.iter().map(|f| {
            let mut p = vec![n.dir.join(&f.name).to_string_lossy().into_owned()];
            p.extend(sub.as_ref().map(|s| s.join(&f.name).to_string_lossy().into_owned()));
            // From the folder beside, and from a folder inside.
            p.extend(n.dir.file_name().map(|d| format!("{}\\{}", d.to_string_lossy(), f.name)));
            p.push(format!("..\\{}", f.name));
            (f.name.clone(), p)
        }).collect();
        let (mut out, mut left) = (HashMap::new(), MAX_OTHERS);
        let denied = denied_comps(&n.settings.denied);
        // Every coordination folder, read again now: also those the view does not show.
        let mut dirs: Vec<PathBuf> = Vec::new();
        for top in std::iter::once(PathBuf::from(&n.settings.root)).chain(n.settings.projects.iter().map(|p| Path::new(&p.path).join(FOLDER))) {
            if hits_denied(&top, &denied) || !plain_dir(&top) {
                continue;
            }
            let (_, inside, more) = listing(&top).ok_or("busy")?;
            if more {
                return Err("too_many");
            }
            dirs.push(top);
            dirs.extend(inside);
        }
        dirs.retain(|d| comps(d) != comps(&n.dir));
        dirs.sort();
        dirs.dedup();
        let mut files: Vec<(PathBuf, &'static str)> = Vec::new();
        for d in dirs.iter().filter(|d| !hits_denied(d, &denied)) {
            let (f, _, more) = listing(d).ok_or("busy")?;
            if more {
                return Err("too_many");
            }
            // The central follow-up is read below: its lines about this very mission are no use by another one.
            files.extend(f.into_iter().map(|(name, _, _)| d.join(name)).filter(|p| !(comps(d) == comps(Path::new(&n.settings.root)) && DOCS.iter().any(|x| p.ends_with(x)))).map(|p| (p, "used")));
        }
        let root = PathBuf::from(&n.settings.root);
        files.extend(DOCS.iter().map(|d| (root.join(d), "named")));
        for (f, how) in files {
            let got = match read_limited(&f, MAX_DOC.max(4 << 20)) {
                Ok(g) => g,
                Err(DocErr::Missing | DocErr::Invalid) => continue,
                // What it says is not known: better not to offer anything yet.
                Err(DocErr::TooBig) => return Err("too_many"),
                Err(_) => return Err("busy"),
            };
            left = left.checked_sub(got.size).ok_or("too_many")?;
            let text = String::from_utf8_lossy(&got.bytes);
            for (name, _) in paths.iter().filter(|(_, p)| papers::names_any(&text, p)) {
                out.entry(name.clone()).or_insert(how); // the other missions are read first
            }
        }
        Ok(out)
    }

    /// Moves the ticked documents to the Recycle Bin, one by one. What changed since the list was shown stays.
    pub fn tidy(&self, key: &str, ticked: &[Ticked], bin: &dyn Fn(&Path) -> Result<(), &'static str>) -> Result<Vec<Outcome>, &'static str> {
        if ticked.is_empty() || ticked.len() > 200 {
            return Err("refused");
        }
        let list = self.papers(key)?.list;
        let mut out = Vec::new();
        for t in ticked {
            let result = match list.iter().find(|p| p.name == t.name) {
                None if !folder::is_expected(&t.name) => "refused",
                None => "gone",
                Some(p) if p.locked => "locked",
                Some(p) if p.stamp.as_deref() != Some(&t.stamp) => "changed",
                // Checked again at the last moment: the folder, then the file itself.
                Some(_) => match self.spot(key, Some(&t.name)) {
                    Err(_) => "refused",
                    Ok((path, _)) => match stamp_of(&path) {
                        None if fs::symlink_metadata(&path).is_err() => "gone",
                        Some(s) if s == t.stamp => bin(&path).map_or_else(|e| e, |()| "done"),
                        _ => "changed",
                    },
                },
            };
            out.push(Outcome { name: t.name.clone(), result });
        }
        Ok(out)
    }
}

async fn away<T: Send + 'static>(c: &Coord, f: impl FnOnce(&Coord) -> Result<T, &'static str> + Send + 'static) -> Result<T, String> {
    let c = c.clone();
    tauri::async_runtime::spawn_blocking(move || f(&c)).await.map_err(|_| "busy".to_string())?.map_err(String::from)
}

#[tauri::command]
pub async fn write_coordination_resume(coord: tauri::State<'_, Coord>, key: String, name: String, text: String) -> Result<(), String> {
    away(coord.inner(), move |c| c.write_resume(&key, &name, &text)).await
}
#[tauri::command]
pub async fn list_coordination_papers(coord: tauri::State<'_, Coord>, key: String) -> Result<Papers, String> {
    away(coord.inner(), move |c| c.papers(&key)).await
}
#[tauri::command]
pub async fn tidy_coordination_papers(coord: tauri::State<'_, Coord>, key: String, ticked: Vec<Ticked>) -> Result<Vec<Outcome>, String> {
    away(coord.inner(), move |c| c.tidy(&key, &ticked, &|p| crate::undo::recycled(p).and_then(|seen| if seen { Ok(()) } else { Err("unsure") }))).await
}
