//! Faces as a control post: what the UI may ask the backend to do for one live session.

use crate::commands::FacesDto;

/// Folder of the live session `id`. Refused when the session is unknown or has no folder, so the UI can never
/// make the backend open a path it chose itself.
pub fn folder_of(faces: &FacesDto, id: &str) -> Result<String, String> {
    let s = faces.sessions.iter().find(|s| s.id == id).ok_or_else(|| format!("unknown session: {id}"))?;
    if s.folder.trim().is_empty() {
        return Err("this session has no project folder".into());
    }
    Ok(s.folder.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::FaceDto;

    fn face(id: &str, folder: &str) -> FaceDto {
        FaceDto { id: id.into(), folder: folder.into(), name: "n".into(), state: "wait".into(), detail: String::new(), subagents: 0, last_ms: 0, since_ms: 7 }
    }

    #[test]
    fn folder_comes_from_the_live_session() {
        let f = FacesDto { sessions: vec![face("a", "C:\\P\\x"), face("b", "")] };
        assert_eq!(folder_of(&f, "a").unwrap(), "C:\\P\\x");
        assert_eq!(folder_of(&f, "b").unwrap_err(), "this session has no project folder");
        assert_eq!(folder_of(&f, "zzz").unwrap_err(), "unknown session: zzz");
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
}
