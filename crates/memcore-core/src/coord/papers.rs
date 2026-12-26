//! What may be written in, or taken out of, a coordination folder on the user's click. Pure: names and texts in, an opinion out.
//! The disk is handled by `src-tauri/src/coord_papers.rs`. An opinion is never an agreement: only the user decides what leaves.
use super::folder::{self, of_one};

/// `-20261226-1542` at the end of a name: a takeover written after a first one, which is never overwritten.
pub fn stamp(stem: &str) -> Option<&str> {
    let cut = stem.len().checked_sub(14)?;
    let s = stem.get(cut..)?.strip_prefix('-')?;
    let (day, time) = s.split_once('-')?;
    let digits = |x: &str, n: usize| x.len() == n && x.bytes().all(|b| b.is_ascii_digit());
    (digits(day, 8) && digits(time, 4)).then_some(s)
}

/// The documents the app may create: how to go on with a mission, for whoever comes or for one AI.
pub fn is_resume(name: &str) -> bool {
    folder::is_expected(name) && name.starts_with("REPRISE")
}

/// One document of a finished mission: would it be missed? `why` is a reason the page puts into words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Advice {
    pub keep: bool,
    pub why: &'static str,
}

/// The lead wrote what came out of the mission: in its own document, or in the only one of a simple mission.
pub fn summed_up<'a>(mut names: impl Iterator<Item = &'a str>, level: Option<&str>) -> bool {
    names.any(|n| n == "BILAN.md" || (n == "MISSION.md" && level == Some("simple")))
}

/// Some of these documents may be suggested for the Recycle Bin.
pub fn has_useless(names: &[&str], level: Option<&str>) -> bool {
    let done = summed_up(names.iter().copied(), level);
    names.iter().any(|n| !advice(n, done).keep)
}

/// `summed_up`: the lead wrote the result of the mission somewhere else than in the reports.
pub fn advice(name: &str, summed_up: bool) -> Advice {
    let keep = |why| Advice { keep: true, why };
    let drop = |why| Advice { keep: false, why };
    match name {
        "BILAN.md" => keep("result"),
        "DECISIONS.md" => keep("decisions"),
        "REGLES.md" => keep("rules"),
        "MISSION.md" | "TASKS.md" => keep("state"),
        "LOCKS.json" => drop("locks"),
        _ if is_resume(name) => drop("resume"),
        _ => match of_one(name) {
            Some(("MISSION", _)) => drop("orders"),
            Some(("RETOUR", _)) if summed_up => drop("report"),
            Some(("RETOUR", _)) => keep("only"),
            _ => keep("work"),
        },
    }
}

/// Some files are still reserved in this `LOCKS.json`. A text that is not understood counts as yes.
pub fn still_reserved(text: &str) -> bool {
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str(text.trim_start_matches('\u{feff}')) else { return true };
    o.iter().any(|(k, v)| k != "mode" && k != "version" && v.as_array().map_or(!v.is_null(), |a| !a.is_empty()))
}

/// A text names one of these paths (compared in lower case with `\`). Too much is better than too little: it only keeps a file.
pub fn names_any(text: &str, paths: &[String]) -> bool {
    let t = text.to_lowercase().replace('/', "\\").replace("\\\\", "\\");
    paths.iter().any(|p| {
        let p = p.to_lowercase().replace('/', "\\");
        t.match_indices(&p).any(|(i, _)| !t[i + p.len()..].starts_with(|c: char| c.is_alphanumeric()) && (p.contains(':') || !t[..i].ends_with(|c: char| c.is_alphanumeric())))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dated_name_is_told_from_the_number_of_a_session() {
        assert_eq!(stamp("REPRISE-CODEX-20261226-1542"), Some("20261226-1542"));
        assert_eq!(stamp("REPRISE-20261226-1542"), Some("20261226-1542"));
        for s in ["REPRISE-CODEX-2", "REPRISE", "", "REPRISE-20261226", "REPRISE20261226-1542", "é0261226-1542"] {
            assert_eq!(stamp(s), None, "{s}");
        }
        assert_eq!(of_one("REPRISE-CODEX-20261226-1542.md"), Some(("REPRISE", "CODEX")));
        assert_eq!(of_one("REPRISE-CLAUDE-2-20261226-1542.md"), Some(("REPRISE", "CLAUDE-2")));
        assert_eq!(of_one("REPRISE-20261226-1542.md"), None);
        assert_eq!(of_one("RETOUR-CODEX-20261226-1542.md"), Some(("RETOUR", "CODEX-20261226-1542")));
    }

    #[test]
    fn only_takeover_documents_may_be_created() {
        for n in ["REPRISE.md", "REPRISE-CODEX.md", "REPRISE-20261226-1542.md", "REPRISE-CODEX-20261226-1542.md"] {
            assert!(is_resume(n), "{n}");
        }
        for n in ["TASKS.md", "MISSION-CODEX.md", "REPRISE-codex.md", "REPRISE-../X.md", "REPRISE-A/B.md", "REPRISE.md:x", "REPRISE", "CLAUDE.md", "REPRISE-.md", "REPRISE-A\\B.md"] {
            assert!(!is_resume(n), "{n}");
        }
    }

    #[test]
    fn what_tells_the_result_is_kept() {
        for n in ["BILAN.md", "DECISIONS.md", "REGLES.md", "MISSION.md", "TASKS.md", "TESTS.md", "RISQUES.md", "ARCHITECTURE.md"] {
            assert!(advice(n, true).keep, "{n}");
        }
        for n in ["MISSION-CODEX.md", "REPRISE.md", "REPRISE-CODEX.md", "LOCKS.json"] {
            assert!(!advice(n, false).keep, "{n}");
        }
        assert_eq!((advice("RETOUR-CODEX.md", true).keep, advice("RETOUR-CODEX.md", false)), (false, Advice { keep: true, why: "only" }));
    }

    #[test]
    fn a_path_is_found_however_it_is_written() {
        let p = vec!["D:\\Demo\\AI-Coordination\\A-1\\RETOUR-CODEX.md".to_string(), "AI-Coordination\\A-1\\RETOUR-CODEX.md".to_string()];
        for t in ["Lis `D:\\Demo\\AI-Coordination\\A-1\\RETOUR-CODEX.md`.", "d:/demo/ai-coordination/a-1/retour-codex.md", "see AI-Coordination/A-1/RETOUR-CODEX.md", "{\"a\":\"D:\\\\Demo\\\\AI-Coordination\\\\A-1\\\\RETOUR-CODEX.md\"}"] {
            assert!(names_any(t, &p), "{t}");
        }
        for t in ["RETOUR-CODEX.md", "AI-Coordination\\A-1\\RETOUR-CODEX.mdx", "MyAI-Coordination\\A-1\\RETOUR-CODEX.md", ""] {
            assert!(!names_any(t, &p), "{t}");
        }
    }

    #[test]
    fn a_reservation_left_in_place_is_seen() {
        for t in ["{}", r#"{ "mode": "manual" }"#, r#"{ "mode": "manual", "version": 2, "Codex": [] }"#] {
            assert!(!still_reserved(t), "{t}");
        }
        for t in ["", "{", "[]", r#"{ "Codex": ["src/"] }"#, r#"{ "Codex": [{ "include": ["src/"] }] }"#, r#"{ "Codex": "src/" }"#] {
            assert!(still_reserved(t), "{t}");
        }
    }
}
