//! "Where was I?": the saved records (`<data>/resume.json`) and the commands of its page. What a record holds is
//! decided by `memcore_core::resume`. Written when a turn ends, never at each hook. Application only: the page shows
//! full folder paths.

use crate::live::{drive_is_local, log, now_ms, Live};
use memcore_core::graph::folder_label;
use memcore_core::resume::{merge, project_folder, prune, record, Record};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

const FILE: &str = "resume.json";
/// Far above what the bounds allow: anything bigger is not this app's file.
const MAX_FILE: u64 = 4 << 20;

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    sessions: Vec<Record>,
}

pub struct ResumeStore {
    data: PathBuf,
    records: Mutex<Vec<Record>>,
}

impl ResumeStore {
    /// Reads the saved records. A damaged file is renamed aside, and the app starts with none.
    pub fn open(data: &Path, now: i64) -> ResumeStore {
        let file = data.join(FILE);
        let mut records = Vec::new();
        if let Ok(meta) = std::fs::metadata(&file) {
            let read = (meta.len() <= MAX_FILE).then(|| std::fs::read(&file).ok()).flatten();
            match read.and_then(|b| serde_json::from_slice::<Saved>(&b).ok()) {
                Some(s) => records = s.sessions,
                None => {
                    let aside = data.join(format!("{FILE}.invalid-{now}"));
                    match std::fs::rename(&file, &aside) {
                        Ok(()) => log(&format!("invalid resume file set aside: {}", aside.display())),
                        Err(e) => log(&format!("invalid resume file not set aside: {e}")),
                    }
                }
            }
        }
        prune(&mut records, now);
        ResumeStore { data: data.to_path_buf(), records: Mutex::new(records) }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Record>> {
        self.records.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn save(&self, records: &[Record]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data)?;
        let text = serde_json::to_vec(&Saved { sessions: records.to_vec() }).map_err(std::io::Error::other)?;
        let tmp = self.data.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, self.data.join(FILE))
    }

    /// Changes the records, applies the bounds and writes the file.
    fn change(&self, now: i64, change: impl FnOnce(&mut Vec<Record>)) -> Result<(), String> {
        let mut records = self.lock();
        change(&mut records);
        prune(&mut records, now);
        self.save(&records).map_err(|e| format!("not saved: {e}"))
    }

    /// When the session was put away (0: never).
    fn done_ms(&self, session: &str) -> i64 {
        self.lock().iter().find(|r| r.session == session).and_then(|r| r.done_ms).unwrap_or(0)
    }

    pub fn put(&self, new: Record, now: i64) -> Result<(), String> {
        self.change(now, |all| {
            let old = all.iter().position(|r| r.session == new.session).map(|i| all.remove(i));
            all.push(merge(old.as_ref(), new));
        })
    }

    pub fn set_done(&self, sessions: &[String], done: bool, now: i64) -> Result<(), String> {
        self.change(now, |all| {
            for r in all.iter_mut().filter(|r| sessions.contains(&r.session)) {
                r.done_ms = done.then_some(now);
            }
        })
    }

    /// Empties the file, and removes the damaged copies set aside: they hold the same things.
    pub fn clear(&self, now: i64) -> Result<(), String> {
        self.change(now, Vec::clear)?;
        for e in std::fs::read_dir(&self.data).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(&format!("{FILE}.invalid-")) {
                std::fs::remove_file(e.path()).map_err(|e| format!("not removed: {e}"))?;
            }
        }
        Ok(())
    }

    /// Latest first, without the ones put away.
    pub fn shown(&self) -> Vec<Record> {
        self.lock().iter().filter(|r| !r.put_away()).cloned().collect()
    }

    fn get(&self, session: &str) -> Result<Record, String> {
        self.lock().iter().find(|r| r.session == session).cloned().ok_or_else(|| format!("unknown session: {session}"))
    }
}

/// Saves what a session leaves behind. Called when a turn ends, and when a session ends (before its facts are
/// forgotten). `cwd`: the folder the hook gave, for a session with no face yet.
pub fn note(live: &Live, session: &str, cwd: &str, now: i64) {
    if session.is_empty() {
        return;
    }
    let after = live.resume.done_ms(session);
    let found = {
        let core = live.lock();
        if !core.settings.resume_memory {
            return;
        }
        let folder = core.faces.snapshot(now).into_iter().find(|s| s.id == session).map(|s| s.folder);
        let folder = folder.filter(|f| !f.is_empty()).unwrap_or_else(|| cwd.to_string());
        record(core.faces.facts(), session, &folder, after)
    };
    if let Some(r) = found {
        if let Err(e) = live.resume.put(r, now) {
            log(&format!("resume: {e}"));
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDto {
    #[serde(flatten)]
    pub record: Record,
    /// Folder of the project (a worktree counts with its project) and the name the app gives it.
    pub project: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeDto {
    pub enabled: bool,
    pub sessions: Vec<EntryDto>,
}

pub fn dto(live: &Live) -> ResumeDto {
    let records = live.resume.shown();
    let core = live.lock();
    let labels = core.project_labels.lock().unwrap_or_else(|p| p.into_inner());
    let sessions = records
        .into_iter()
        .map(|record| {
            let project = project_folder(&record.folder).to_string();
            let slug = memcore_core::faces::project_slug(&project).to_lowercase();
            let name = labels.get(&slug).cloned().unwrap_or_else(|| folder_label(&project, &core.settings.nicknames));
            EntryDto { record, project, name }
        })
        .collect();
    ResumeDto { enabled: core.settings.resume_memory, sessions }
}

/// The folder to open for a record: the one of the session, else its project (a worktree may be gone). Only a folder
/// on a local disk: never a file, so nothing can be run by opening it.
pub fn folder_to_open(store: &ResumeStore, session: &str, is_local: impl Fn(char) -> bool) -> Result<String, String> {
    let r = store.get(session)?;
    let found = [r.folder.as_str(), project_folder(&r.folder)]
        .into_iter()
        .find(|f| memcore_core::health::is_local_disk(Path::new(f), &is_local) && Path::new(f).is_dir())
        .map(str::to_string)
        .ok_or_else(|| "folder_gone".to_string());
    found
}

#[tauri::command]
pub fn get_resume(live: State<'_, Live>) -> ResumeDto {
    dto(&live)
}

#[tauri::command]
pub fn resume_done(live: State<'_, Live>, sessions: Vec<String>, done: bool) -> Result<ResumeDto, String> {
    live.resume.set_done(&sessions, done, now_ms())?;
    Ok(dto(&live))
}

#[tauri::command]
pub fn clear_resume(live: State<'_, Live>) -> Result<ResumeDto, String> {
    live.resume.clear(now_ms())?;
    Ok(dto(&live))
}

#[tauri::command]
pub fn set_resume_memory(live: State<'_, Live>, on: bool) -> Result<ResumeDto, String> {
    crate::commands::update_settings(&live, |s| s.resume_memory = on)?;
    Ok(dto(&live))
}

#[tauri::command]
pub fn open_resume_folder(app: AppHandle, live: State<'_, Live>, session: String) -> Result<(), String> {
    let folder = folder_to_open(&live.resume, &session, drive_is_local)?;
    app.opener().open_path(folder, None::<&str>).map_err(|e| format!("cannot open: {e}"))
}

/// Shows a saved session in the Claude app, running or not. `not_in_app` when the app does not know it.
#[tauri::command]
pub async fn open_resume_session(app: AppHandle, live: State<'_, Live>, session: String) -> Result<(), String> {
    let id = live.resume.get(&session)?.session;
    let dir = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let roots = crate::control::app_session_roots(dir("LOCALAPPDATA").as_deref(), dir("APPDATA").as_deref());
    let link = crate::control::app_link(&roots, &id)?;
    app.opener().open_url(link, None::<&str>).map_err(|e| format!("cannot open: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{FacesDto, SettingsDto, TreeDiffDto, TreeDto};
    use memcore_core::resume::{MAX_AGE_MS, MAX_RECORDS};
    use serde_json::{json, Value};
    use std::sync::Arc;

    fn rec(id: &str, at_ms: i64, folder: &str) -> Record {
        Record { session: id.into(), folder: folder.into(), at_ms, files: vec!["a.rs".into()], ..Record::default() }
    }

    #[test]
    fn kept_across_a_restart_and_put_away() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();
        let store = ResumeStore::open(tmp.path(), now);
        store.put(rec("a", now - 10, "C:\\p"), now).unwrap();
        store.put(rec("codex:b", now - 5, "C:\\q"), now).unwrap();
        assert!(!tmp.path().join("resume.json.tmp").exists(), "written aside, then renamed");

        let again = ResumeStore::open(tmp.path(), now);
        assert_eq!(again.shown().iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["codex:b", "a"]);
        again.set_done(&["a".into()], true, now).unwrap();
        assert_eq!(ResumeStore::open(tmp.path(), now).shown().len(), 1);
        assert_eq!(ResumeStore::open(tmp.path(), now).done_ms("a"), now);
        again.set_done(&["a".into()], false, now).unwrap();
        assert_eq!(again.shown().len(), 2);

        again.clear(now).unwrap();
        assert!(ResumeStore::open(tmp.path(), now).shown().is_empty());
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_cleared_with_the_rest() {
        let tmp = tempfile::tempdir().unwrap();
        for (now, body) in [(1, "{ cut".to_string()), (2, "[]".into()), (3, "x".repeat(MAX_FILE as usize + 1))] {
            std::fs::write(tmp.path().join(FILE), body).unwrap();
            assert!(ResumeStore::open(tmp.path(), now).shown().is_empty());
            assert!(!tmp.path().join(FILE).exists());
            assert!(tmp.path().join(format!("{FILE}.invalid-{now}")).exists());
        }
        let store = ResumeStore::open(tmp.path(), 4);
        store.put(rec("a", 4, "C:\\p"), 4).unwrap();
        store.clear(4).unwrap();
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1, "only the emptied file");
    }

    #[test]
    fn old_and_extra_records_leave() {
        let tmp = tempfile::tempdir().unwrap();
        let now = now_ms();
        let store = ResumeStore::open(tmp.path(), now);
        store.put(rec("old", now - MAX_AGE_MS - 1, "C:\\p"), now).unwrap();
        assert!(store.shown().is_empty());
        for i in 0..MAX_RECORDS as i64 + 5 {
            store.put(rec(&format!("s{i}"), now - 1_000 + i, "C:\\p"), now).unwrap();
        }
        let got = ResumeStore::open(tmp.path(), now).shown();
        assert_eq!(got.len(), MAX_RECORDS);
        assert_eq!(got[0].session, format!("s{}", MAX_RECORDS + 4));
    }

    #[test]
    fn only_an_existing_local_folder_is_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("p");
        std::fs::create_dir_all(&project).unwrap();
        let file = project.join("run.exe");
        std::fs::write(&file, b"x").unwrap();
        let store = ResumeStore::open(tmp.path(), 1);
        let gone = project.join(".claude").join("worktrees").join("w");
        store.put(rec("wt", 1, &gone.to_string_lossy()), 1).unwrap();
        store.put(rec("exe", 1, &file.to_string_lossy()), 1).unwrap();
        store.put(rec("unc", 1, "\\\\server\\share"), 1).unwrap();
        assert_eq!(folder_to_open(&store, "wt", |_| true).unwrap(), project.to_string_lossy());
        assert_eq!(folder_to_open(&store, "wt", |_| false).unwrap_err(), "folder_gone");
        assert_eq!(folder_to_open(&store, "exe", |_| true).unwrap_err(), "folder_gone");
        assert_eq!(folder_to_open(&store, "unc", |_| true).unwrap_err(), "folder_gone");
        assert_eq!(folder_to_open(&store, "nobody", |_| true).unwrap_err(), "unknown session: nobody");
    }

    struct Quiet;
    impl crate::live::Emit for Quiet {
        fn graph(&self, _: &crate::commands::GraphDto) {}
        fn event(&self, _: &memcore_core::events::MemEvent) {}
        fn brain(&self, _: bool) {}
        fn health(&self, _: &crate::commands::HealthDto) {}
        fn tree(&self, _: &TreeDto) {}
        fn tree_diff(&self, _: &TreeDiffDto) {}
        fn code(&self, _: &crate::commands::CodeEventDto) {}
        fn faces(&self, _: &FacesDto) {}
    }

    fn live_in(tmp: &Path) -> Live {
        let paths = crate::live::Paths {
            projects: tmp.join("projects"),
            settings: tmp.join("settings.json"),
            data: tmp.join("data"),
            hook_exe: tmp.join("hook.exe"),
            port: 0,
            import_from: None,
        };
        std::fs::create_dir_all(&paths.projects).unwrap();
        Live::new(crate::live::Core::open(paths).unwrap().0, Arc::new(Quiet))
    }

    fn send(live: &Live, id: &str, event: &str, extra: Value) {
        let mut v = json!({"hook_event_name": event, "session_id": id, "cwd": "C:\\Code\\api"});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        live.on_hook_faces(&v, now_ms());
    }

    #[test]
    fn written_when_a_turn_or_a_session_ends_unless_turned_off() {
        let tmp = tempfile::tempdir().unwrap();
        let live = live_in(tmp.path());
        let edit = || json!({"tool_name": "Edit", "file": "C:\\Code\\api\\a.rs"});
        send(&live, "a", "UserPromptSubmit", json!({}));
        send(&live, "a", "PostToolUse", edit());
        assert!(!tmp.path().join("data").join(FILE).exists(), "not at each hook");
        send(&live, "a", "Stop", json!({}));
        let got = dto(&live);
        assert_eq!((got.sessions.len(), got.sessions[0].name.as_str()), (1, "api"));
        assert_eq!(got.sessions[0].record.files, ["a.rs"]);
        assert!(got.sessions[0].record.verdict.is_some());

        // Closed in the middle of a turn: saved all the same.
        send(&live, "cut", "UserPromptSubmit", json!({}));
        send(&live, "cut", "PostToolUse", edit());
        send(&live, "cut", "SessionEnd", json!({}));
        assert_eq!(dto(&live).sessions.len(), 2);

        crate::commands::update_settings(&live, |s| s.resume_memory = false).unwrap();
        send(&live, "off", "PostToolUse", edit());
        send(&live, "off", "Stop", json!({}));
        assert_eq!(dto(&live).sessions.len(), 2);
        assert!(!dto(&live).enabled);
        assert!(SettingsDto::default().resume_memory, "on unless turned off");
        assert_eq!(live_in(tmp.path()).resume.shown().len(), 2, "still there after a restart");
    }
}
