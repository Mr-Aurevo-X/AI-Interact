//! Faces as a control post: what the UI may ask the backend to do for one live session.

use crate::commands::FacesDto;
use std::path::{Path, PathBuf};

/// Told to the UI when the Claude app does not know the session (it runs in a terminal or an editor).
pub const NOT_IN_APP: &str = "not_in_app";
/// Name of the folder where the Claude app keeps one small file per Code session.
const APP_SESSIONS: &str = "claude-code-sessions";
const MAX_SESSION_FILE: u64 = 8 * 1024 * 1024;

/// Folder of the live session `id`. Refused when the session is unknown or has no folder, so the UI can never
/// make the backend open a path it chose itself.
pub fn folder_of(faces: &FacesDto, id: &str) -> Result<String, String> {
    let s = faces.sessions.iter().find(|s| s.id == id).ok_or_else(|| format!("unknown session: {id}"))?;
    if s.folder.trim().is_empty() {
        return Err("this session has no project folder".into());
    }
    Ok(s.folder.clone())
}

/// The only fields read from a session file of the Claude app.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppSession {
    session_id: String,
    cli_session_id: Option<String>,
    #[serde(default)]
    last_activity_at: Option<f64>,
}

fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// Where the Claude app may keep its Code sessions, from the two Windows application folders.
pub fn app_session_roots(local: Option<&Path>, roaming: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = local.map(|l| subfolders(&l.join("Claude-Data"))).unwrap_or_default();
    out.extend(roaming.map(|r| r.join("Claude")));
    out.into_iter().map(|p| p.join(APP_SESSIONS)).filter(|p| p.is_dir()).collect()
}

/// `local_` followed by letters, digits and dashes: nothing else may enter the link.
fn is_app_id(id: &str) -> bool {
    id.strip_prefix("local_")
        .is_some_and(|r| !r.is_empty() && r.len() <= 64 && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Link that opens the live Claude session `id` in the Claude app. Read-only. The app does not document its
/// session files: anything unexpected ends as `NOT_IN_APP`, never as a guess.
pub fn session_link(faces: &FacesDto, roots: &[PathBuf], id: &str) -> Result<String, String> {
    if !faces.sessions.iter().any(|s| s.id == id) {
        return Err(format!("unknown session: {id}"));
    }
    app_link(roots, id)
}

/// The same for a session the caller already knows about, running or not (the "Where was I?" records).
pub fn app_link(roots: &[PathBuf], id: &str) -> Result<String, String> {
    let mut best: Option<(f64, String)> = None;
    let folders = roots.iter().flat_map(|r| subfolders(r)).flat_map(|a| subfolders(&a));
    for file in folders.flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
        let path = file.path();
        if path.extension().is_none_or(|e| e != "json") || file.metadata().map_or(true, |m| m.len() > MAX_SESSION_FILE) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        if !text.contains(id) {
            continue;
        }
        let Ok(s) = serde_json::from_str::<AppSession>(&text) else { continue };
        if s.cli_session_id.as_deref() != Some(id) || !is_app_id(&s.session_id) {
            continue;
        }
        let at = s.last_activity_at.unwrap_or(0.0);
        if best.as_ref().is_none_or(|(b, _)| at > *b) {
            best = Some((at, s.session_id));
        }
    }
    best.map(|(_, app)| format!("claude://claude.ai/epitaxy/{app}")).ok_or_else(|| NOT_IN_APP.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::FaceDto;

    fn face(id: &str, folder: &str) -> FaceDto {
        FaceDto { id: id.into(), folder: folder.into(), name: "n".into(), state: "wait".into(), detail: String::new(), subagents: 0, last_ms: 0, since_ms: 7, clashes: Vec::new(), verdict: None, looping: None, danger: Vec::new() }
    }

    #[test]
    fn folder_comes_from_the_live_session() {
        let f = FacesDto { sessions: vec![face("a", "C:\\P\\x"), face("b", "")] };
        assert_eq!(folder_of(&f, "a").unwrap(), "C:\\P\\x");
        assert_eq!(folder_of(&f, "b").unwrap_err(), "this session has no project folder");
        assert_eq!(folder_of(&f, "zzz").unwrap_err(), "unknown session: zzz");
    }

    #[test]
    fn session_link_comes_from_the_file_of_that_very_session() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Claude-Data").join("app").join(APP_SESSIONS).join("acc").join("org");
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, body: &str| std::fs::write(dir.join(name), body).unwrap();
        put("1.json", r#"{"sessionId":"local_old-1","cliSessionId":"a","lastActivityAt":5,"title":"x"}"#);
        put("2.json", r#"{"sessionId":"local_new-2","cliSessionId":"a","lastActivityAt":9}"#);
        put("3.json", r#"{"sessionId":"local_z","cliSessionId":"other","title":"talks about a"}"#);
        put("4.json", r#"{"sessionId":"local_x/../?q=1","cliSessionId":"evil","lastActivityAt":9}"#);
        put("5.json", "{ cut");
        let roots = app_session_roots(Some(tmp.path()), Some(&tmp.path().join("nowhere")));
        assert_eq!(roots.len(), 1);
        let f = FacesDto { sessions: vec![face("a", ""), face("evil", ""), face("codex:a", ""), face("terminal", "")] };
        assert_eq!(session_link(&f, &roots, "a").unwrap(), "claude://claude.ai/epitaxy/local_new-2");
        for id in ["evil", "codex:a", "terminal"] {
            assert_eq!(session_link(&f, &roots, id).unwrap_err(), NOT_IN_APP, "{id}");
        }
        assert_eq!(session_link(&f, &roots, "zzz").unwrap_err(), "unknown session: zzz");
        assert_eq!(session_link(&f, &[], "a").unwrap_err(), NOT_IN_APP);
    }

    #[test]
    fn face_dto_carries_since_ms_in_camel_case() {
        let json = serde_json::to_value(face("a", "C:\\P")).unwrap();
        assert_eq!(json["sinceMs"], 7);
        assert_eq!(json["lastMs"], 0);
    }

    #[test]
    fn notify_on_wait_is_off_by_default_and_round_trips() {
        let d = crate::commands::SettingsDto::default();
        assert!(!d.notify_on_wait);
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), r#"{"notifyOnWait":true}"#).unwrap();
        assert!(crate::commands::SettingsDto::load(tmp.path()).notify_on_wait);
        assert_eq!(serde_json::to_value(d).unwrap()["notifyOnWait"], false);
    }

    #[test]
    fn notify_on_context_is_off_by_default_and_round_trips() {
        let d = crate::commands::SettingsDto::default();
        assert!(!d.notify_on_context);
        assert_eq!(serde_json::to_value(d).unwrap()["notifyOnContext"], false);
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), r#"{"notifyOnContext":true}"#).unwrap();
        let s = crate::commands::SettingsDto::load(tmp.path());
        assert!(s.notify_on_context && !s.notify_on_wait);
    }
}
