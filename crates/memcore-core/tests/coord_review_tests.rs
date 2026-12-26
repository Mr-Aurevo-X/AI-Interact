//! Eight cases found by a review, with the documents that showed them.
use memcore_core::coord::alerts::{find, Card, Input};
use memcore_core::coord::folder::{parse, Coordination};
use memcore_core::coord::privacy::Privacy;

const NOW: i64 = 1_798_300_000_000; // 2026-12-26
const LOT: &str = "| 1 | Codex | En cours |";

fn mission(status: &str, row: &str) -> String {
    format!("<!-- mission id=\"HUB-1\" status=\"{status}\" owner=\"claude\" title=\"Essai\" updated=\"2026-12-25T10:00+01:00\" -->\n| Lot | Responsable | État |\n|---|---|---|\n{row}\n")
}
fn report(attrs: &str, at: &str) -> String {
    format!("<!-- report {attrs} updated=\"2026-12-25T{at}+01:00\" -->\n")
}
fn read(files: &[(&str, &str)]) -> Coordination {
    let d: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
    let n: Vec<String> = files.iter().map(|(n, _)| n.to_string()).collect();
    parse(&d, &n, "Sam", &Privacy::default(), NOW).remove(0)
}
fn kinds(c: &Coordination) -> Vec<(&'static str, Option<String>)> {
    let cards = vec![Card { key: "k", project: None, in_project: false, files_ms: None, tidy: false, info: c }];
    find(&Input { cards, lines: vec![], reservations: &[], changes: &[], now: NOW, days: 90, pr: &Privacy::default(), place: &|_| None }).into_iter().map(|a| (a.kind, a.doc.or(a.lot))).collect()
}
fn codex(c: &Coordination) -> (&'static str, &'static str, Option<&str>) {
    let m = c.members.iter().find(|m| m.key == "CODEX").unwrap();
    (m.state, m.from, m.report.as_deref())
}

#[test]
fn case_1_waiting_is_not_delivered() {
    let c = read(&[("MISSION.md", &mission("in_progress", LOT)), ("RETOUR-CODEX.md", &report("mission=\"HUB-1\" agent=\"codex\" status=\"planned\" step=\"waiting\" rev=\"2\"", "10:05"))]);
    assert_eq!((codex(&c).0, c.to_check, kinds(&c)), ("waiting", 0, vec![]));
}

#[test]
fn case_2_a_decision_of_the_owner_is_told_and_the_owner_is_not_an_ai() {
    let c = read(&[("MISSION.md", &mission("in_progress", "| 1 | Sam | Décision nécessaire |"))]);
    assert!(c.members.iter().all(|m| m.key != "SAM"));
    assert_eq!(kinds(&c), [("decision", Some("1".to_string()))]);
}

#[test]
fn case_3_the_report_of_another_mission_is_not_offered() {
    let c = read(&[("MISSION.md", &mission("in_progress", LOT)), ("RETOUR-CODEX.md", &report("mission=\"HUB-2\" agent=\"codex\" status=\"waiting_review\" step=\"delivered\" rev=\"2\"", "10:05"))]);
    assert_eq!(codex(&c), ("doing", "lots", None));
    assert_eq!(kinds(&c), [("mismatch", Some("RETOUR-CODEX.md".to_string()))]);
}

#[test]
fn case_4_the_report_of_another_ai_changes_nothing() {
    let with = |agent: &str| read(&[("MISSION.md", &mission("in_progress", LOT)), ("RETOUR-CODEX.md", &report(&format!("mission=\"HUB-1\" agent=\"{agent}\" status=\"blocked\" rev=\"2\""), "10:05"))]);
    let c = with("gemini");
    assert_eq!((codex(&c), c.lots[0].state), (("doing", "lots", None), "doing"));
    assert_eq!(kinds(&c), [("mismatch", Some("RETOUR-CODEX.md".to_string()))]);
    // One session of an AI may sign with the bare name, and the name may be left out.
    for a in ["codex", "Codex", "codex-1", ""] {
        assert_eq!(codex(&with(a)).0, "blocked", "{a}");
    }
}

#[test]
fn case_5_the_same_minute_does_not_prove_that_the_work_came_after_the_correction() {
    let r = |s: &str, at: &str| report(&format!("mission=\"HUB-1\" agent=\"codex\" {s} rev=\"2\""), at);
    let delivered = "status=\"waiting_review\" step=\"delivered\"";
    let with = |row: &str, r: &str| codex(&read(&[("MISSION.md", &mission("in_progress", row)), ("RETOUR-CODEX.md", r)])).0;
    let asked = "| 1 | Codex | Corrections demandées |";
    assert_eq!(with(asked, &r(delivered, "10:00")), "changes");
    assert_eq!(with(asked, &r(delivered, "10:01")), "delivered");
    assert_eq!(with("| 1 | Codex | Validée |", &r(delivered, "10:00")), "validated");
    assert_eq!(with(LOT, &r(delivered, "10:00")), "delivered");
    assert_eq!(with(asked, &r("status=\"blocked\"", "10:00")), "blocked");
}

#[test]
fn case_6_the_last_blocker_written_counts() {
    let r = report("mission=\"HUB-1\" agent=\"codex\" status=\"blocked\" rev=\"3\"", "10:05");
    let note = |rest: &str| read(&[("MISSION.md", &mission("in_progress", LOT)), ("RETOUR-CODEX.md", &format!("{r}- Blocages et décisions nécessaires : accès manquant\n## Correction du 25 décembre\n{rest}"))]).members.iter().find(|m| m.key == "CODEX").unwrap().note.clone();
    assert_eq!(note("- Blocages et décisions nécessaires : attendre le fichier de Claude\n").as_deref(), Some("attendre le fichier de Claude"));
    assert_eq!(note("- Blocages et décisions nécessaires : aucun\n"), None);
    assert_eq!(note("").as_deref(), Some("accès manquant"));
}

#[test]
fn case_7_nothing_is_to_close_while_an_approval_is_awaited() {
    let c = read(&[("MISSION.md", &mission("waiting_approval", "| 1 | Codex | Validée |"))]);
    assert_eq!((c.to_close, c.progress.as_ref().unwrap().percent), (false, 100));
    assert!(!read(&[("MISSION.md", &mission("blocked", "| 1 | Codex | Validée |"))]).to_close);
    assert!(read(&[("MISSION.md", &mission("in_progress", "| 1 | Codex | Validée |"))]).to_close);
}

#[test]
fn case_8_a_list_cut_short_gives_no_figure() {
    let rows = |n: usize| (1..=n).map(|n| format!("| {n} | Codex | Validée |\n")).collect::<String>();
    let c = read(&[("MISSION.md", &mission("in_progress", &format!("{}| 201 | Codex | Bloquée |", rows(200))))]);
    assert_eq!((c.progress.is_none(), c.to_close), (true, false));
    let c = read(&[("MISSION.md", &mission("in_progress", &rows(200)))]);
    assert_eq!((c.progress.unwrap().percent, c.to_close), (100, true));
}
