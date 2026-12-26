//! What is told to need a look, and what the app remembers of it. Made-up documents only.
use memcore_core::coord::alerts::{find, group_of, Alert, Card, Input, Line, KINDS};
use memcore_core::coord::changes::Change;
use memcore_core::coord::folder::{parse, Coordination};
use memcore_core::coord::folder_words as w;
use memcore_core::coord::journal::{Journal, MAX_EVENTS};
use memcore_core::coord::locks::Reservation;
use memcore_core::coord::privacy::Privacy;

const NOW: i64 = 1_798_300_000_000; // 2026-12-26
const HOUR: i64 = 3_600_000;
const HEAD: &str = "| Lot | Responsable | Résultat | Fichiers | Dépend de | Vérification | État |\n|---|---|---|---|---|---|---|\n";

fn docs(id: &str, status: &str, at: &str, rows: &str) -> String {
    format!("<!-- mission id=\"{id}\" status=\"{status}\" owner=\"claude\" title=\"T\" updated=\"{at}\" -->\n\n{HEAD}{rows}\n")
}
fn read(files: &[(&str, &str)]) -> Coordination {
    let d: Vec<(String, String)> = files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
    let n: Vec<String> = files.iter().map(|(n, _)| n.to_string()).collect();
    parse(&d, &n, "Aurore", &Privacy::default(), NOW).remove(0)
}
fn today(rows: &str) -> Coordination {
    read(&[("TASKS.md", &docs("HUB-1", "in_progress", "2026-12-26T10:00+01:00", rows))])
}
fn card<'a>(key: &'a str, info: &'a Coordination) -> Card<'a> {
    Card { key, project: Some("hub"), in_project: true, files_ms: None, tidy: true, info }
}
struct More<'a> {
    lines: Vec<Line>,
    reservations: &'a [Reservation],
    changes: &'a [Change],
}
const NONE: More = More { lines: Vec::new(), reservations: &[], changes: &[] };
fn alerts(cards: Vec<Card>, m: More) -> Vec<Alert> {
    let place = |p: &str| p.replace('\\', "/").strip_prefix("D:/Hub/").map(|r| ("hub".to_string(), r.to_string()));
    find(&Input { cards, lines: m.lines, reservations: m.reservations, changes: m.changes, now: NOW, days: 3, pr: &Privacy::default(), place: &place })
}
fn of<'a>(list: &'a [Alert], kind: &str) -> Vec<&'a Alert> {
    list.iter().filter(|a| a.kind == kind).collect()
}
fn kinds(list: &[Alert]) -> Vec<&str> {
    list.iter().map(|a| a.kind).collect()
}
fn line(id: &str, state: &'static str, days: i64) -> Line {
    Line { id: id.into(), project: None, state, owner: Some("codex".into()), updated_ms: Some(NOW - days * 24 * HOUR), disagrees: false }
}
fn held(owner: &str, include: &[&str], since: Option<&str>) -> Reservation {
    Reservation { id: format!("{owner}:{include:?}"), owner: owner.into(), base: Some("project".into()), project: Some("hub".into()), include: include.iter().map(|s| s.to_string()).collect(), exclude: vec!["src/free/".into()], unseen: vec![], mission: None, since: since.map(String::from), state: "ok".into(), reason: None, raw: String::new() }
}

#[test]
fn every_kind_has_a_group() {
    for k in KINDS {
        assert!(group_of(k) != "report" || k == "report", "{k}");
    }
}

#[test]
fn a_quiet_mission_says_nothing() {
    let c = today("| 1 | Codex | Moteur | `src/a.rs` | - | ok | En cours |\n| 2 | Gemini | Écran | `ui/a.js` | 1 | ok | En attente |\n");
    assert_eq!(kinds(&alerts(vec![card("k", &c)], NONE)), Vec::<&str>::new());
}

#[test]
fn a_report_is_told_once_per_version() {
    let t = docs("HUB-1", "in_progress", "2026-12-26T08:00+01:00", "| 1 | Codex | a | `a.rs` | - | ok | En cours |\n");
    let r = |rev: &str, at: &str| format!("<!-- report mission=\"HUB-1\" agent=\"codex\" status=\"waiting_review\" step=\"delivered\" rev=\"{rev}\" updated=\"{at}\" -->\n");
    let (a, b) = (r("1", "2026-12-26T09:00+01:00"), r("2", "2026-12-26T10:00+01:00"));
    let id = |text: &str| { let c = read(&[("TASKS.md", &t), ("RETOUR-CODEX.md", text)]); let l = alerts(vec![card("k", &c)], NONE); let x = of(&l, "report"); assert_eq!((x.len(), x[0].doc.as_deref(), x[0].who[0].as_str(), x[0].sure), (1, Some("RETOUR-CODEX.md"), "Codex", true)); (x[0].id.clone(), x[0].rev.clone()) };
    assert_eq!(id(&a), id(&a));
    assert_ne!(id(&a).0, id(&b).0);
    assert_eq!(id(&b).1.as_deref(), Some("2"));
}

#[test]
fn a_decision_or_a_block_is_told_and_a_table_saved_again_is_not_news() {
    let rows = "| 1 | Codex | a | `a.rs` | - | ok | Bloquée |\n| 2 | Gemini | a | `b.rs` | - | ok | Décision nécessaire |\n";
    let (a, b) = (read(&[("TASKS.md", &docs("HUB-1", "in_progress", "2026-12-26T08:00+01:00", rows))]), today(rows));
    let ids = |c: &Coordination| alerts(vec![card("k", c)], NONE).iter().map(|a| (a.kind, a.id.clone())).collect::<Vec<_>>();
    assert_eq!(ids(&a), ids(&b));
    assert_eq!(ids(&a).iter().map(|x| x.0).collect::<Vec<_>>(), ["decision", "blocked"]);
}

#[test]
fn the_same_file_held_by_two_ais_is_certain_only_when_both_work_on_it() {
    let two = |a: &str, b: &str| today(&format!("| 1 | Codex | a | `src/a.rs` | - | ok | {a} |\n| 2 | Gemini | b | `SRC\\A.rs` | - | ok | {b} |\n"));
    let c = two("En cours", "En cours");
    let l = alerts(vec![card("k", &c)], NONE);
    assert_eq!((l.len(), l[0].kind, l[0].sure, l[0].files.clone()), (1, "clash", true, vec!["src/a.rs".to_string()]));
    assert_eq!(l[0].who.len(), 2);
    for (a, b, n) in [("En cours", "Attribuée", 1), ("En cours", "Validée", 0), ("Terminée", "En cours", 0), ("En attente", "En cours", 0)] {
        let c = two(a, b);
        let l = alerts(vec![card("k", &c)], NONE);
        assert_eq!((of(&l, "clash").len(), l.iter().any(|x| x.sure)), (n, false), "{a} / {b}");
    }
}

#[test]
fn one_after_the_other_or_the_same_ai_is_not_a_conflict() {
    for rows in [
        "| 1 | Codex | a | `src/a.rs` | - | ok | En cours |\n| 2 | Gemini | b | `src/a.rs` | 1 | ok | Attribuée |\n",
        "| 1 | Codex | a | `src/a.rs` | - | ok | En cours |\n| 2 | Claude | b | `x.rs` | 1 | ok | En attente |\n| 3 | Gemini | b | `src/a.rs` | 2 | ok | Attribuée |\n",
        "| 1 | Claude | a | `src/a.rs` | - | ok | En cours |\n| 2 | Claude 2 | b | `src/a.rs` | - | ok | En cours |\n",
        "| 1 | Codex, Gemini | a | `src/a.rs` | - | ok | En cours |\n",
        "| 1 | Codex | a | le moteur | - | ok | En cours |\n| 2 | Gemini | b | le moteur | - | ok | En cours |\n",
        "| 1 | Codex | a | `TASKS.md` | - | ok | En cours |\n",
    ] {
        let c = today(rows);
        assert!(of(&alerts(vec![card("k", &c)], NONE), "clash").is_empty(), "{rows}");
    }
    let c = today("| 1 | Claude 1 | a | `src/a.rs` | - | ok | En cours |\n| 2 | Claude 2 | b | `src/a.rs` | - | ok | En cours |\n");
    assert_eq!(of(&alerts(vec![card("k", &c)], NONE), "clash").len(), 1);
}

#[test]
fn a_file_in_the_folder_of_another_is_a_possible_risk_and_exceptions_count() {
    let c = today("| 1 | Codex | a | `src/ui/a.rs`, `src/free/b.rs`, `srcs/c.rs` | - | ok | En cours |\n");
    let r = [held("gemini", &["src/"], None)];
    let l = alerts(vec![card("k", &c)], More { reservations: &r, ..NONE });
    assert_eq!((l.len(), l[0].kind, l[0].sure, l[0].files.clone()), (1, "clash", false, vec!["src/ui/a.rs".to_string()]));
}

#[test]
fn two_missions_are_compared_in_one_project_and_by_full_path_only() {
    let (a, b) = (today("| 1 | Codex | a | `src/a.rs`, `TASKS.md` | - | ok | En cours |\n"), read(&[("TASKS.md", &docs("HUB-2", "in_progress", "2026-12-26T10:00+01:00", "| 1 | Gemini | a | `D:\\Hub\\src\\a.rs`, `TASKS.md` | - | ok | En cours |\n"))]));
    let l = alerts(vec![card("k", &a), card("l", &b)], NONE);
    let x = of(&l, "clash");
    assert_eq!((x.len(), x[0].sure, x[0].files.len()), (1, true, 1));
    let mut both = vec![x[0].mission.as_str(), x[0].also.as_deref().unwrap()];
    both.sort();
    assert_eq!(both, ["HUB-1", "HUB-2"]);
    let c = read(&[("TASKS.md", &docs("HUB-2", "in_progress", "2026-12-26T10:00+01:00", "| 1 | Gemini | a | `src/a.rs` | - | ok | En cours |\n"))]);
    let other = Card { project: Some("other"), ..card("l", &c) };
    assert!(of(&alerts(vec![card("k", &a), other], NONE), "clash").is_empty());
    let nowhere = Card { project: None, in_project: false, ..card("l", &c) };
    assert!(of(&alerts(vec![card("k", &a), nowhere], NONE), "clash").is_empty());
}

#[test]
fn locks_of_a_folder_take_any_ai_and_a_replaced_one_is_told() {
    let t = docs("HUB-1", "in_progress", "2026-12-26T10:00+01:00", "| 1 | Codex | a | `src/a.rs` | - | ok | En cours |\n");
    let c = read(&[("TASKS.md", &t), ("LOCKS.json", "{\"Gemini\":[\"src/a.rs\"]}"), ("REPRISE-CODEX.md", "# HUB-1 | Reprise par Codex, remplacement de Gemini\n")]);
    let l = alerts(vec![card("k", &c)], NONE);
    assert!(of(&l, "clash")[0].sure);
    let h = of(&l, "held");
    assert_eq!((h.len(), h[0].sure, h[0].files.clone()), (1, false, vec!["src/a.rs".to_string()]), "{:?}", c.members);
}

#[test]
fn work_started_too_early_and_work_going_on_during_an_integration_are_possible_risks() {
    let c = today("| 1 | Codex | a | `a.rs` | - | ok | En cours |\n| 2 | Gemini | b | `b.rs` | 1 | ok | En cours |\n| 3 | Claude | Intégration | `c.rs` | 2 | ok | En cours |\n| 10 | Muse | sans fusion | `d.rs` | 9 | ok | En cours |\n");
    let l = alerts(vec![card("k", &c)], NONE);
    let o = of(&l, "order");
    assert_eq!(o.iter().map(|a| (a.lot.as_deref().unwrap(), a.files.join(","))).collect::<std::collections::BTreeSet<_>>(), [("2", "1".to_string()), ("3", "2".to_string())].into());
    let j = of(&l, "joining");
    assert_eq!((j.len(), j[0].lot.as_deref(), j[0].files.join(",")), (1, Some("3"), "1,10".to_string()));
    assert!(o.iter().chain(&j).all(|a| !a.sure));
}

#[test]
fn builds_of_two_ais_are_a_possible_risk() {
    let c = today("| 1 | Codex | Compiler le moteur | `a.rs` | - | ok | En cours |\n| 2 | Gemini | b | `b.rs` | - | compilation ok | En cours |\n| 3 | Muse | c | `c.rs` | - | sans compilation | En cours |\n");
    let l = alerts(vec![card("k", &c)], NONE);
    let b = of(&l, "builds");
    assert_eq!((b.len(), b[0].sure, b[0].who.clone()), (1, false, vec!["Codex".to_string(), "Gemini".to_string()]));
}

#[test]
fn silence_is_only_told_after_the_delay_and_new_files_count_as_news() {
    let t = docs("HUB-1", "ready", "2026-12-20T10:00+01:00", "| 1 | Codex | a | `a.rs` | - | ok | Attribuée |\n");
    let c = read(&[("TASKS.md", &t), ("MISSION-CODEX.md", "")]);
    let l = alerts(vec![card("k", &c)], NONE);
    assert_eq!((kinds(&l), l[0].sure), (vec!["untaken"], false));
    assert!(alerts(vec![Card { files_ms: Some(NOW - HOUR), ..card("k", &c) }], NONE).is_empty());
    let c = read(&[("TASKS.md", &docs("HUB-1", "in_progress", "2026-12-20T10:00+01:00", ""))]);
    assert_eq!(kinds(&alerts(vec![card("k", &c)], NONE)), ["stalled"]);
    let c = read(&[("TASKS.md", &docs("HUB-1", "in_progress", "someday", ""))]);
    assert!(alerts(vec![card("k", &c)], NONE).is_empty(), "without a date nothing is known");
}

#[test]
fn a_finished_mission_is_news_for_a_while_and_asks_nothing() {
    let c = read(&[("TASKS.md", &docs("HUB-1", "completed", "2026-12-26T08:00+01:00", "| 1 | Codex | a | `a.rs` | - | ok | En cours |\n"))]);
    let l = alerts(vec![card("k", &c)], NONE);
    assert_eq!(kinds(&l), ["done", "cleanup"]);
    assert!(l.iter().all(|a| a.info));
    let c = read(&[("TASKS.md", &docs("HUB-1", "completed", "2026-12-10", ""))]);
    assert_eq!(kinds(&alerts(vec![card("k", &c)], NONE)), ["cleanup"]);
    // Nothing left to remove: nothing to say.
    assert!(alerts(vec![Card { tidy: false, ..card("k", &c) }], NONE).is_empty());
}

#[test]
fn the_root_and_the_folder_that_disagree_are_told() {
    let c = today("| 1 | Codex | a | `a.rs` | - | ok | En cours |\n");
    let l = alerts(vec![card("k", &c)], More { lines: vec![line("HUB-1", "closed", 0)], ..NONE });
    assert_eq!((kinds(&l), l[0].files.clone()), (vec!["mismatch"], vec!["closed".to_string(), "doing".to_string()]));
    assert!(alerts(vec![card("k", &c)], More { lines: vec![line("HUB-1", "doing", 9)], ..NONE }).is_empty());
}

#[test]
fn a_line_of_the_root_without_a_folder_counts_too() {
    let l = alerts(vec![], More { lines: vec![line("A-1", "decision", 0), line("A-2", "doing", 9), line("A-3", "assigned", 9), line("A-4", "waiting", 90), line("A-5", "closed", 90), line("A-6", "doing", 1)], ..NONE });
    assert_eq!(l.iter().map(|a| (a.kind, a.mission.as_str())).collect::<Vec<_>>(), [("decision", "A-1"), ("untaken", "A-3"), ("stalled", "A-2")]);
}

#[test]
fn an_old_reservation_and_a_file_changed_by_another_are_told() {
    let r = [held("codex", &["src/"], Some("2026-12-01")), held("codex", &["ui/"], Some("2026-12-26")), held("codex", &["x/"], None)];
    let ch = |id: &str, kind: &str, by: &[&str], alert: bool| Change { id: id.into(), project: Some("hub".into()), path: id.into(), holder: Some("codex".into()), by: by.iter().map(|s| s.to_string()).collect(), unnamed_by: vec![], active: vec![], kind: kind.into(), level: 3, alert, at_ms: NOW, alert_ms: NOW, git_moved: false };
    let c = [ch("a.rs", "other", &["claude"], true), ch("b.rs", "other", &["claude"], true), ch("c.rs", "conflict", &[], true), ch("d.rs", "known", &[], false), ch("e.rs", "other", &[], true)];
    let l = alerts(vec![], More { reservations: &r, changes: &c, ..NONE });
    assert_eq!(l.iter().map(|a| (a.kind, a.sure, a.files.join(","))).collect::<std::collections::BTreeSet<_>>(),
        [("clash", true, "c.rs".to_string()), ("touched", true, "a.rs,b.rs".into()), ("touched", false, "e.rs".into()), ("held", false, "src/".into())].into());
}

#[test]
fn documents_made_to_be_slow_stay_bounded() {
    let cell: String = (0..50).map(|n| format!("`a/b/c/{n}.rs` ")).collect();
    let rows: String = (0..300).map(|n| format!("| {n} | IA{n} | compil | {cell} | {} | ok | En cours |\n", (n + 1) % 300)).collect();
    let c = today(&rows);
    let t = std::time::Instant::now();
    let l = alerts(vec![card("k", &c)], NONE);
    assert!(l.len() <= 300 && t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
}

#[test]
fn paths_and_words_of_a_table_cell() {
    assert_eq!(w::paths("`src/a.rs`, `ui/`"), ["src/a.rs", "ui/"]);
    assert_eq!(w::paths("src/a.rs et b.js, le reste"), ["src/a.rs", "b.js"]);
    assert_eq!(w::paths("aucun, -, `*.rs`"), Vec::<String>::new());
    for (s, join, build) in [("Intégration et essais", true, false), ("Aucune fusion", false, false), ("tests, compilation", false, true), ("pas de compilation", false, false), ("cargo build", false, true)] {
        assert_eq!((w::is_join(s), w::is_build(s)), (join, build), "{s}");
    }
}

// ---- the journal
fn told(j: &mut Journal, list: &[Alert], tell: bool, now: i64) -> Vec<String> {
    j.alerts(&mut list.to_vec(), tell, now).0.iter().map(|a| a.id.clone()).collect()
}

#[test]
fn what_is_there_when_alerts_are_switched_on_is_not_news() {
    let mut j = Journal::default();
    let one = alerts(vec![], More { lines: vec![line("A-1", "decision", 0)], ..NONE });
    let two = alerts(vec![], More { lines: vec![line("A-1", "decision", 0), line("A-2", "blocked", 0)], ..NONE });
    assert!(told(&mut j, &one, true, NOW).is_empty());
    assert_eq!(told(&mut j, &two, true, NOW + 1).len(), 1);
    assert!(told(&mut j, &two, true, NOW + 2).is_empty());
    // After a restart too.
    let mut j: Journal = serde_json::from_str(&serde_json::to_string(&j).unwrap()).unwrap();
    assert!(told(&mut j, &two, true, NOW + 3).is_empty());
    // Off, then on again: still nothing old.
    let three = alerts(vec![], More { lines: vec![line("A-3", "decision", 0)], ..NONE });
    assert!(told(&mut j, &three, false, NOW + 4).is_empty());
    assert!(told(&mut j, &three, true, NOW + 5).is_empty());
}

#[test]
fn what_went_away_for_good_is_told_again_and_a_short_absence_is_not() {
    let mut j = Journal::default();
    let one = alerts(vec![], More { lines: vec![line("A-1", "decision", 0)], ..NONE });
    told(&mut j, &[], true, NOW);
    assert_eq!(told(&mut j, &one, true, NOW).len(), 1);
    told(&mut j, &[], true, NOW + 60_000);
    assert!(told(&mut j, &one, true, NOW + 120_000).is_empty());
    told(&mut j, &[], true, NOW + HOUR);
    told(&mut j, &[], true, NOW + 2 * HOUR);
    assert_eq!(told(&mut j, &one, true, NOW + 3 * HOUR).len(), 1);
}

#[test]
fn only_known_alerts_can_be_marked_and_it_can_be_taken_back() {
    let mut j = Journal::default();
    let mut one = alerts(vec![], More { lines: vec![line("A-1", "decision", 0)], ..NONE });
    j.alerts(&mut one, false, NOW);
    let id = one[0].id.clone();
    assert!(!j.mark(&["made-up".into()], true));
    assert!(j.mark(&[id.clone()], true));
    j.alerts(&mut one, false, NOW);
    assert!(one[0].seen);
    assert!(j.mark(&[id], false));
    j.alerts(&mut one, false, NOW);
    assert!(!one[0].seen);
}

#[test]
fn the_history_tells_changes_with_the_date_of_the_document_or_of_the_look() {
    let mut j = Journal::default();
    let at = |t: &str, state: &str| read(&[("TASKS.md", &docs("HUB-1", "in_progress", t, &format!("| 1 | Codex | a | `a.rs` | - | ok | {state} |\n")))]);
    let (a, b, c) = (at("2026-12-26T08:00+01:00", "Attribuée"), at("2026-12-26T09:00+01:00", "En cours"), at("2026-12-26T09:00+01:00", "Bloquée"));
    assert!(j.observe(&[card("k", &a)], NOW) && j.events.is_empty());
    assert!(!j.observe(&[card("k", &a)], NOW));
    j.observe(&[card("k", &b)], NOW);
    j.observe(&[card("k", &c)], NOW);
    assert_eq!(j.events.iter().map(|e| (e.who.as_deref(), e.state.as_str(), e.declared)).collect::<Vec<_>>(), [(Some("Codex"), "doing", true), (Some("Codex"), "blocked", false)]);
    assert_eq!(j.events[1].ms, NOW);
}

#[test]
fn the_history_of_a_mission_and_of_all_stays_small() {
    let mut j = Journal::default();
    for n in 0..400 {
        for key in 0..12 {
            let c = today(&format!("| 1 | Codex | a | `a.rs` | - | ok | {} |\n", if n % 2 == 0 { "En cours" } else { "Bloquée" }));
            j.observe(&[card(&format!("k{key}"), &c)], NOW + n);
        }
    }
    assert!(j.events.len() <= MAX_EVENTS && j.events.iter().filter(|e| e.card == "k3").count() <= 40);
    let mut big = j.clone();
    big.events = j.events.iter().cycle().take(5_000).cloned().collect();
    assert_eq!(big.bounded().events.len(), MAX_EVENTS);
}

#[test]
fn the_reservations_of_the_mission_are_given_and_a_doubt_is_told() {
    let t = docs("HUB-1", "in_progress", "2026-12-26T08:00+01:00", "");
    let with = |l: &str| read(&[("TASKS.md", &t), ("LOCKS.json", l)]);
    let c = with(r#"{ "mode": "manual", "Codex": [{ "base": "project", "include": ["src/a.ts"], "exclude": ["src/a.test.ts"] }] }"#);
    assert_eq!((c.held.len(), c.held[0].owner.as_str(), c.held[0].include.as_slice(), c.held_sure), (1, "codex", ["src/a.ts".to_string()].as_slice(), true));
    assert!(read(&[("TASKS.md", &t)]).held_sure);
    for l in ["{ broken", r#"{ "Codex": "src/" }"#] {
        assert!(!with(l).held_sure, "{l}");
    }
}
