//! "Undo what the AI did": lists the files whose earlier version the relay kept (`memcore_hook::backup`) and puts them back,
//! one by one or for a whole session, on a click only. Application-only (never served in browser mode).
//!
//! This is the one place that writes in the user's project folders. The page names a session, a file or a replaced version by
//! an identifier, never by a path. Before anything is written: the place is checked again (local disk, no link, no secret),
//! the file must still be as the page showed it, and what is there now is saved, so that every restore can be undone.
//! A file made by the AI goes to the Recycle Bin, never away for good.

use crate::live::{log, now_ms, Live};
use memcore_hook::backup::{self, After, Before, Limits, Record, Store, LIMITS, LOOK_MAX, MISSING};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};
use tauri::State;

/// Old copies are removed even when no AI writes any more.
const SWEEP_EVERY: Duration = Duration::from_secs(6 * 3600);
/// One restore at a time.
static BUSY: Mutex<()> = Mutex::new(());

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoDto {
    pub on: bool,
    pub bytes: u64,
    pub max_bytes: u64,
    pub max_file_bytes: u64,
    pub days: i64,
    /// Newest first.
    pub sessions: Vec<SessionDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    pub key: String,
    /// Id of the session in the app (`codex:…` for another AI than Claude).
    pub session: String,
    pub folder: String,
    pub files: usize,
    pub last_ms: i64,
    /// Some files are not followed: there were too many.
    pub more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Side {
    pub bytes: u64,
    /// `None` for anything but text.
    pub lines: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    pub id: String,
    /// For the eye only: the page never sends it back.
    pub path: String,
    /// changed | created | deleted (by the AI) | same (as before) | back (put back from here) | none (no copy, see `why`)
    pub state: &'static str,
    pub why: Option<String>,
    /// Why the file may hold more than the AI's work: since | between | unknown
    pub doubt: Option<&'static str>,
    /// `None`: no file.
    pub before: Option<Side>,
    pub now: Option<Side>,
    pub kept_ms: i64,
    pub after_ms: Option<i64>,
    /// The file as shown here: a restore is refused when it is no longer so.
    pub seen: String,
    /// The version replaced by the last "Put back", when it can be taken back.
    pub revert: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pick {
    pub id: String,
    pub seen: String,
    /// The user was warned that the file changed since, and confirmed.
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub id: String,
    /// unknown | no_copy | damaged | changed | confirm | no_bin | in_use | not_saved | not_written | not_checked, or one of
    /// the reasons of `backup::Why`
    pub error: Option<&'static str>,
}

/// Sends a file to the Recycle Bin.
type Bin<'a> = &'a dyn Fn(&Path) -> Result<(), &'static str>;

fn side(data: &[u8]) -> Side {
    let text = !data.contains(&0);
    let lines = data.iter().filter(|b| **b == b'\n').count() + usize::from(data.last().is_some_and(|b| *b != b'\n'));
    Side { bytes: data.len() as u64, lines: text.then_some(lines) }
}

// ---------------------------------------------------------------- what can be undone

fn sessions(store: &Store) -> Vec<SessionDto> {
    let mut out: Vec<SessionDto> = fs::read_dir(store.sessions()).into_iter().flatten().flatten().filter_map(|e| session(store, &e.file_name().to_string_lossy())).collect();
    out.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then_with(|| a.key.cmp(&b.key)));
    out
}

fn session(store: &Store, key: &str) -> Option<SessionDto> {
    if !backup::is_key(key) {
        return None;
    }
    let dir = store.sessions().join(key);
    let info: Value = serde_json::from_slice(&fs::read(dir.join("session.json")).ok()?).ok()?;
    let (mut files, mut last_ms) = (0, 0);
    for f in fs::read_dir(&dir).ok()?.flatten() {
        files += usize::from(f.path().extension().is_some_and(|x| x == "v0"));
        let at = f.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        last_ms = last_ms.max(at.map_or(0, |d| d.as_millis() as i64));
    }
    (files > 0).then(|| SessionDto {
        key: key.into(),
        session: info["session"].as_str().unwrap_or_default().into(),
        folder: info["folder"].as_str().unwrap_or_default().into(),
        files,
        last_ms,
        more: dir.join("more").exists(),
    })
}

/// A version replaced from here: `restores/<id>.v0`. `action`: `back` (the AI's version was replaced by the one from before)
/// or `revert` (the other way round).
struct Restore {
    id: String,
    rec: Record,
}

impl Restore {
    fn text(&self, key: &str) -> &str {
        self.rec.head.get(key).and_then(Value::as_str).unwrap_or_default()
    }
}

fn restores_of(store: &Store, session: &str) -> HashMap<String, Restore> {
    let mut last: HashMap<String, Restore> = HashMap::new();
    for e in fs::read_dir(store.restores()).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".v0") else { continue };
        let Some(rec) = backup::read_head(&e.path()) else { continue };
        let r = Restore { id: id.into(), rec };
        if r.text("session") != session {
            continue;
        }
        let file = r.text("file").to_string();
        // Ids start with their date, and two are never the same.
        if last.get(&file).is_none_or(|o| o.id < r.id) {
            last.insert(file, r);
        }
    }
    last
}

fn view(store: &Store, session: &str, id: &str, last: Option<&Restore>) -> Option<FileDto> {
    let rec = backup::read_head(&store.v0(session, id))?;
    let mut dto = FileDto {
        id: id.into(),
        path: rec.path.to_string_lossy().into_owned(),
        state: "none",
        why: None,
        doubt: None,
        before: None,
        now: None,
        kept_ms: rec.ts_ms,
        after_ms: None,
        seen: String::new(),
        revert: None,
    };
    let after = store.after(session, id);
    dto.after_ms = after.as_ref().map(|a| a.ts_ms);
    let Some(before) = rec.before.fingerprint() else {
        if let Before::Skipped(why) = &rec.before {
            dto.why = Some(why.clone());
        }
        return Some(dto);
    };
    // The place first: a folder turned into a link, or an unplugged disk, is said, and nothing is read through it.
    let now = match place(&rec.path, id).and_then(|p| backup::read_file(&p, LOOK_MAX, None)) {
        Ok(d) => d,
        Err(why) => {
            dto.why = Some(why.into());
            return Some(dto);
        }
    };
    dto.now = now.as_deref().map(side);
    dto.seen = now.as_deref().map_or(MISSING.into(), backup::fingerprint);
    if let Before::Copied { .. } = rec.before {
        match backup::read_record(&store.v0(session, id)) {
            Some((_, data)) => dto.before = Some(side(&data)),
            None => {
                dto.why = Some("damaged".into());
                return Some(dto);
            }
        }
    }
    let put_here = last.filter(|r| r.text("action") == "back" && r.text("put") == dto.seen);
    if let Some(r) = put_here {
        dto.state = "back";
        dto.revert = Some(r.id.clone());
        return Some(dto);
    }
    if dto.seen == before {
        dto.state = "same";
        return Some(dto);
    }
    dto.state = match (&dto.before, &dto.now) {
        (None, _) => "created",
        (_, None) => "deleted",
        _ => "changed",
    };
    dto.doubt = match after {
        None => Some("unknown"),
        Some(a) if a.fingerprint.starts_with('?') => Some("unknown"),
        Some(a) if a.fingerprint != dto.seen => Some("since"),
        Some(_) if store.is_mixed(session, id) => Some("between"),
        Some(_) => None,
    };
    Some(dto)
}

fn files(store: &Store, session: &str) -> Vec<FileDto> {
    if !backup::is_key(session) {
        return Vec::new();
    }
    let last = restores_of(store, session);
    let mut out: Vec<FileDto> = fs::read_dir(store.sessions().join(session))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".v0")?;
            view(store, session, id, last.get(id))
        })
        .collect();
    out.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase()));
    out
}

// ---------------------------------------------------------------- putting back

/// The path of a copy, only if it is still an ordinary place that leads nowhere else.
fn place(path: &Path, id: &str) -> Result<PathBuf, &'static str> {
    let real = backup::locate(&path.to_string_lossy(), "").map_err(|(_, why)| why)?;
    // A folder of the path became a link: the file would be written somewhere else.
    if backup::file_key(&real) == id { Ok(real) } else { Err("link") }
}

/// What to put in place of a file, and what to remember about it.
struct Change<'a> {
    session: &'a str,
    file: &'a str,
    path: &'a Path,
    /// `None`: no file.
    put: Option<&'a [u8]>,
    seen: &'a str,
    action: &'static str,
    /// What is replaced may hold more than the AI's work: said again if it comes back.
    doubt: bool,
    /// The "something else changed it too" mark, once done.
    mixed: bool,
}

fn new_id() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!("{:013}-{:010}-{:06}", now_ms(), std::process::id(), N.fetch_add(1, Ordering::Relaxed) % 1_000_000)
}

fn is_restore_id(s: &str) -> bool {
    s.len() == 31 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// Next to the file, so that the last step is a rename on the same disk.
fn write_beside(path: &Path, data: &[u8]) -> io::Result<PathBuf> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".ai-interact-{}.tmp", new_id()));
    let done = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()
    })();
    match done {
        Ok(()) => Ok(tmp),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn apply(store: &Store, c: &Change, bin: Bin) -> Result<(), &'static str> {
    let path = place(c.path, c.file)?;
    let current = backup::read_file(&path, LOOK_MAX, None)?;
    let now = current.as_deref().map_or(MISSING.into(), backup::fingerprint);
    if now != c.seen {
        return Err("changed");
    }
    let put = c.put.map_or(MISSING.into(), backup::fingerprint);
    // 1. What is there now, saved and read back.
    let before = match &current {
        Some(d) => Before::Copied { size: d.len() as u64, sha256: now.clone() },
        None => Before::Created,
    };
    let mut head = backup::head(&path, &before, now_ms());
    for (k, v) in [("session", c.session), ("file", c.file), ("action", c.action), ("put", &put)] {
        head.insert(k.into(), v.into());
    }
    head.insert("mixed".into(), c.doubt.into());
    fs::create_dir_all(store.restores()).map_err(|_| "not_saved")?;
    let saved = store.restores().join(format!("{}.v0", new_id()));
    let ok = store.write_record(&saved, &head, current.as_deref().unwrap_or_default()).unwrap_or(false);
    if !ok || backup::read_record(&saved).is_none() {
        let _ = fs::remove_file(&saved);
        return Err("not_saved");
    }
    // 2. The change itself. When it fails the file is as it was: the saved version is of no use.
    let changed = match c.put {
        None => bin(&path),
        Some(data) => swap(&path, data, c.seen),
    };
    if let Err(e) = changed {
        let _ = fs::remove_file(&saved);
        return Err(e);
    }
    // 3. Read again. From here on the saved version stays, whatever happens.
    let after = After { fingerprint: put.clone(), ts_ms: now_ms() };
    let _ = store.set_after(c.session, c.file, &after);
    store.set_mixed(c.session, c.file, c.mixed);
    match backup::fingerprint_of(&path, None) {
        Ok(f) if f == put => Ok(()),
        _ => Err("not_checked"),
    }
}

fn swap(path: &Path, data: &[u8], seen: &str) -> Result<(), &'static str> {
    let failed = |e: io::Error| match e.raw_os_error() {
        Some(32 | 33) => "in_use",
        _ => "not_written",
    };
    if fs::symlink_metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err("not_written");
    }
    let tmp = write_beside(path, data).map_err(failed)?;
    // Last look: writing the new content took a moment.
    let done = match backup::fingerprint_of(path, None) {
        Ok(f) if f == seen => fs::rename(&tmp, path).map_err(|e| if e.kind() == io::ErrorKind::PermissionDenied { "in_use" } else { failed(e) }),
        _ => Err("changed"),
    };
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

fn put_back(store: &Store, session: &str, p: &Pick, bin: Bin) -> Result<(), &'static str> {
    if !backup::is_key(session) || !backup::is_key(&p.id) {
        return Err("unknown");
    }
    let last = restores_of(store, session);
    let shown = view(store, session, &p.id, last.get(&p.id)).ok_or("unknown")?;
    match shown.state {
        "none" => return Err(if shown.why.as_deref() == Some("damaged") { "damaged" } else { "no_copy" }),
        _ if shown.seen != p.seen => return Err("changed"),
        "same" | "back" => return Ok(()),   // already as before: nothing to write
        _ if shown.doubt.is_some() && !p.force => return Err("confirm"),
        _ => {}
    }
    let (rec, data) = backup::read_record(&store.v0(session, &p.id)).ok_or("damaged")?;
    let put = matches!(rec.before, Before::Copied { .. }).then_some(data.as_slice());
    apply(store, &Change { session, file: &p.id, path: &rec.path, put, seen: &p.seen, action: "back", doubt: shown.doubt.is_some(), mixed: false }, bin)
}

/// Takes back the version that a "Put back" replaced.
fn revert(store: &Store, p: &Pick, bin: Bin) -> Result<(), &'static str> {
    if !is_restore_id(&p.id) {
        return Err("unknown");
    }
    let (rec, data) = backup::read_record(&store.restores().join(format!("{}.v0", p.id))).ok_or("no_copy")?;
    let r = Restore { id: p.id.clone(), rec };
    let (session, file) = (r.text("session").to_string(), r.text("file").to_string());
    // Only the last one, and only while the file is still what was put there.
    let is_last = restores_of(store, &session).get(&file).is_some_and(|l| l.id == p.id);
    if !backup::is_key(&session) || !backup::is_key(&file) || !is_last || r.text("action") != "back" || r.text("put") != p.seen {
        return Err("changed");
    }
    let put = matches!(r.rec.before, Before::Copied { .. }).then_some(data.as_slice());
    let mixed = r.rec.head.get("mixed").and_then(Value::as_bool).unwrap_or(false);
    apply(store, &Change { session: &session, file: &file, path: &r.rec.path, put, seen: &p.seen, action: "revert", doubt: false, mixed }, bin)
}

/// Each file on its own: one that fails does not stop the others, and is named.
fn each(picks: &[Pick], one: impl Fn(&Pick) -> Result<(), &'static str>) -> Vec<Outcome> {
    let _one_at_a_time = BUSY.lock().unwrap_or_else(|p| p.into_inner());
    picks.iter().map(|p| Outcome { id: p.id.clone(), error: one(p).err() }).collect()
}

// ---------------------------------------------------------------- Recycle Bin

pub(crate) fn recycle(path: &Path) -> Result<(), &'static str> {
    if !recycled(path)? {
        log("a file made by an AI was removed, but the Recycle Bin did not grow (its copy is kept)");
    }
    Ok(())
}

/// `false`: the file is gone, but the Recycle Bin did not grow.
#[cfg(windows)]
pub(crate) fn recycled(path: &Path) -> Result<bool, &'static str> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, SHQueryRecycleBinW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW, SHQUERYRBINFO,
    };
    let letter = path.to_string_lossy().chars().next().unwrap_or('?');
    // Without a Recycle Bin (a USB stick), Windows would delete the file for good, in silence.
    if crate::live::drive_is_removable(letter) || path.as_os_str().encode_wide().count() >= 260 {
        return Err("no_bin");
    }
    let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
    // SAFETY: a plain structure of numbers, for which zero is valid.
    let mut info: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
    // SAFETY: a NUL-terminated string and a structure of the announced size, both outliving the call.
    if unsafe { SHQueryRecycleBinW(root.as_ptr(), &mut info) } != 0 {
        return Err("no_bin");
    }
    let held = info.i64NumItems;
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    // SAFETY: as above; null pointers mean "none" here.
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    // The last one: Windows asks first when the file would go away for good (the Recycle Bin is turned off on that disk).
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    // SAFETY: `op` is complete, its list of paths ends with two NULs, and both outlive the call.
    let code = unsafe { SHFileOperationW(&mut op) };
    if op.fAnyOperationsAborted != 0 {
        return Err("no_bin");
    }
    if code != 0 || fs::symlink_metadata(path).is_ok() {
        return Err("in_use");
    }
    // SAFETY: as above.
    Ok(unsafe { SHQueryRecycleBinW(root.as_ptr(), &mut info) } != 0 || info.i64NumItems > held)
}

#[cfg(not(windows))]
pub(crate) fn recycled(_path: &Path) -> Result<bool, &'static str> {
    Err("no_bin")
}

// ---------------------------------------------------------------- commands

fn store_of(live: &Live) -> Store {
    Store::at(&live.lock().paths.data)
}

fn state(store: &Store, limits: &Limits) -> UndoDto {
    UndoDto {
        on: store.is_on(),
        bytes: store.bytes(),
        max_bytes: limits.total,
        max_file_bytes: limits.file,
        days: limits.age_ms / 86_400_000,
        sessions: sessions(store),
    }
}

/// Removes the copies that are too old, at the start and then now and again.
pub fn start(live: &Live) {
    let store = store_of(live);
    std::thread::spawn(move || loop {
        store.sweep(&LIMITS, 0, now_ms());
        std::thread::sleep(SWEEP_EVERY);
    });
}

async fn run<T: Send + 'static>(live: &Live, f: impl FnOnce(&Store) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let store = store_of(live);
    tauri::async_runtime::spawn_blocking(move || f(&store)).await.map_err(|e| format!("undo interrupted: {e}"))?
}

#[tauri::command]
pub async fn get_undo(live: State<'_, Live>) -> Result<UndoDto, String> {
    run(live.inner(), |s| Ok(state(s, &LIMITS))).await
}

#[tauri::command]
pub async fn set_undo(live: State<'_, Live>, on: bool) -> Result<UndoDto, String> {
    run(live.inner(), move |s| s.set_on(on).map(|()| state(s, &LIMITS)).map_err(|e| format!("settings not saved: {e}"))).await
}

#[tauri::command]
pub async fn clear_undo(live: State<'_, Live>) -> Result<UndoDto, String> {
    run(live.inner(), |s| {
        let _one_at_a_time = BUSY.lock().unwrap_or_else(|p| p.into_inner());
        s.clear().map(|()| state(s, &LIMITS)).map_err(|e| format!("copies not deleted: {e}"))
    })
    .await
}

#[tauri::command]
pub async fn undo_files(live: State<'_, Live>, session: String) -> Result<Vec<FileDto>, String> {
    run(live.inner(), move |s| Ok(files(s, &session))).await
}

#[tauri::command]
pub async fn undo_put_back(live: State<'_, Live>, session: String, files: Vec<Pick>) -> Result<Vec<Outcome>, String> {
    run(live.inner(), move |s| Ok(each(&files, |p| put_back(s, &session, p, &recycle)))).await
}

#[tauri::command]
pub async fn undo_revert(live: State<'_, Live>, files: Vec<Pick>) -> Result<Vec<Outcome>, String> {
    run(live.inner(), move |s| Ok(each(&files, |p| revert(s, p, &recycle)))).await
}

#[cfg(test)]
mod tests;
