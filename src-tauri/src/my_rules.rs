//! "Are my rules followed?": keeps the rules the user turned on (`rules.json` in the app's data folder) and sets
//! them against the facts of the sessions open now. The checks are `memcore_core::user_rules`. No instruction file
//! is read or written.

use crate::live::Live;
use memcore_core::user_rules::{self, Rule, RuleResult};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;

const MAX_FILE: u64 = 64 << 10;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    rules: Vec<Rule>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRules {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub results: Vec<RuleResult>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesDto {
    pub rules: Vec<Rule>,
    /// `file_invalid`: the file cannot be read; it is left as it is until the user changes a rule.
    pub problem: Option<&'static str>,
    pub sessions: Vec<SessionRules>,
}

fn file(live: &Live) -> PathBuf {
    live.lock().paths.data.join("rules.json")
}

/// Missing = no rule; unreadable or invalid = `None`.
fn load(path: &Path) -> Option<Vec<Rule>> {
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Ok(m) if m.is_file() && m.len() <= MAX_FILE => {}
        _ => return None,
    }
    let text = fs::read_to_string(path).ok()?;
    let stored: Stored = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    Some(user_rules::tidy(stored.rules))
}

fn save(path: &Path, rules: Vec<Rule>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&Stored { rules }).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

pub fn get(live: &Live) -> RulesDto {
    let loaded = load(&file(live));
    let problem = loaded.is_none().then_some("file_invalid");
    let rules = loaded.unwrap_or_default();
    let faces = live.faces().sessions;
    let sessions = live.facts_view(|facts| {
        faces
            .into_iter()
            .map(|s| {
                let results = user_rules::check(&rules, facts, &s.id, &s.folder);
                SessionRules { id: s.id, name: s.name, folder: s.folder, results }
            })
            .collect()
    });
    RulesDto { rules, problem, sessions }
}

/// Replaces the whole list.
pub fn set(live: &Live, rules: Vec<Rule>) -> Result<RulesDto, String> {
    save(&file(live), user_rules::tidy(rules))?;
    Ok(get(live))
}

#[tauri::command]
pub fn get_rules(live: State<'_, Live>) -> RulesDto {
    get(&live)
}

#[tauri::command]
pub fn set_rules(live: State<'_, Live>, rules: Vec<Rule>) -> Result<RulesDto, String> {
    set(&live, rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use memcore_core::user_rules::RuleKind;

    #[test]
    fn rules_are_kept_and_a_broken_file_is_said() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("data").join("rules.json");
        assert_eq!(load(&path), Some(Vec::new()));
        let push = Rule { kind: RuleKind::Push, project: "D:\\p".into(), name: String::new() };
        save(&path, vec![push.clone()]).unwrap();
        assert_eq!(load(&path), Some(vec![push]));
        fs::write(&path, "not json").unwrap();
        assert_eq!(load(&path), None);
    }
}
