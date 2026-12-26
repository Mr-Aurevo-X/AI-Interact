use memcore_core::coord::changes::{key, Change, ChangedFile, Engine, Round, Near::{Around, Here}, MAX_RECENT};
use memcore_core::coord::docs::{self, parse_instant, DocIn, DocsCfg};
use memcore_core::coord::locks::{self, holder};
use memcore_core::coord::porcelain::{self, Kind};
use memcore_core::coord::privacy::Privacy;
use memcore_core::coord::{Origin, ProjectCfg};
use std::collections::{HashMap, HashSet};

// ---------- privacy ----------

fn priv_with(words: &[&str]) -> Privacy {
    Privacy::new(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn privacy_removes_profile_paths_emails_ids_and_tokens() {
    let p = priv_with(&[]);
    let t = p.clean(r"see C:\Users\jdoe\Desktop\x.txt and /c/Users/jdoe/y, mail jane.doe@mail.example, id 3f2504e0-4f89-11d3-9a0c-0305e82c3301, commit deadbeef12, PID 4242");
    for bad in ["jdoe", "example.org", "3f2504e0", "deadbeef12", "4242"] {
        assert!(!t.contains(bad), "{bad} left in {t}");
    }
    let tok = p.clean("key ghp_abcdefghijklmnopqrstuvwxyz0123456789 and 0123456789abcdef0123456789abcdef0123");
    assert!(!tok.contains("ghp_abc") && !tok.contains("0123456789abcdef0123"), "{tok}");
}

#[test]
fn privacy_keeps_plain_numbers_and_dates() {
    let p = priv_with(&[]);
    assert_eq!(p.clean("20261222 and 429 tests, 2026-12-22T09:17+01:00"), "20261222 and 429 tests, 2026-12-22T09:17+01:00");
}

#[test]
fn privacy_drops_hidden_characters_and_cuts_at_500() {
    let p = priv_with(&[]);
    assert_eq!(p.clean("a\u{200b}b\u{202e}c\u{fe0f}d\u{e000}e\u{0007}f"), "abcdef");
    assert_eq!(p.clean("one\ntwo\tthree"), "one two three");
    assert_eq!(p.clean(&"word ".repeat(1000)).chars().count(), 500);
}

#[test]
fn a_private_name_of_several_words_is_hidden_whatever_the_space_between_them() {
    let p = priv_with(&["Hush Lab"]);
    for s in ["Hush Lab", "hush  lab", "Hush\u{a0}Lab", "Hush\tLab", "Hush\u{202f} LAB"] {
        assert_eq!(p.clean(&format!("see {s} now")), "see [private] now", "{s:?}");
    }
    assert_eq!(p.clean_path("a/Hush\u{a0}Lab/b.rs"), "a/[private]/b.rs");
    assert_eq!(p.clean("hush, a lab"), "hush, a lab");
}

#[test]
fn a_private_name_after_the_cut_is_still_told() {
    // The hand-off does not quote a text with this mark: the path before it is about the same project.
    let p = priv_with(&["Vault"]);
    for before in [470, 480, 485, 488, 491, 492, 495, 499, 500, 501, 900] {
        for path in [false, true] {
            let s = format!("src/a.rs {}Vault/x and more words after it", "-".repeat(before - 9));
            let out = if path { p.clean_path(&s) } else { p.clean(&s) };
            assert!(out.contains("[private]") && !out.to_lowercase().contains("vau"), "{before} {path}: {out}");
            assert!(out.chars().count() <= 500 && out.starts_with("src/a.rs -"), "{before} {path}");
        }
    }
    assert!(p.clean(&format!("{} C:\\Users\\sam\\x.rs", "-".repeat(600))).ends_with("-[path]"));
    assert_eq!(p.clean(&"é".repeat(900)), "é".repeat(500));
}

#[test]
fn privacy_hides_private_words_even_when_hidden_characters_split_them() {
    let p = priv_with(&["Secretplace", "nope"]);
    let t = p.clean("work in secretplace and Secret\u{200b}place, NOPE");
    assert!(!t.to_lowercase().contains("secretplace") && !t.to_lowercase().contains("nope"), "{t}");
}

// ---------- dates and mission lines ----------

#[test]
fn instants_are_read_with_zone_and_date_only_stays_a_date() {
    let (a, d1) = parse_instant("2027-03-12T09:30+01:00").unwrap();
    let (b, _) = parse_instant("2027-03-12T08:30Z").unwrap();
    assert_eq!(a, b);
    assert!(!d1);
    assert_eq!(parse_instant("2027-03-12").map(|x| x.1), Some(true));
    assert_eq!(parse_instant("1970-01-02").unwrap().0, 86_400_000);
    assert_eq!(parse_instant("2027-03-12T08:30:00.123Z").unwrap().0, b);
    assert_eq!(parse_instant("2027-03-12T09:30:00.123456+01:00").unwrap().0, b);
    assert!(parse_instant("2027-03-12T08:30:00.Z").is_none());
    for bad in ["", "2027-13-01", "2027-02-30", "yesterday", "2027-03-12T25:00Z", "2027-03-12T09:30+zz"] {
        assert!(parse_instant(bad).is_none(), "{bad}");
    }
}

const NOW: i64 = 1_800_000_000_000; // 2027-01-15

fn parse_one(text: &str) -> docs::Parsed {
    docs::parse(&[DocIn { name: "TASKS.md", text }], &DocsCfg::new("Aurore", NOW))
}

#[test]
fn a_mission_line_gives_declared_values_with_their_source() {
    let t = "# Missions\n<!-- mission id=\"ATL-20\" status=\"waiting_approval\" owner=\"claude\" next=\"Aurore\" project=\"atlas\" priority=\"high\" title=\"Import old settings\" needs=\"Install 2.4?\" depends=\"ATL-18, ATL-19\" updated=\"2027-01-12T09:30+01:00\" extra=\"x\" -->\n";
    let p = parse_one(t);
    assert_eq!(p.skipped, 0);
    let m = p.missions.iter().find(|m| m.id == "ATL-20").unwrap();
    assert_eq!(m.status.value, "waiting_approval");
    assert_eq!(m.status.origin, Origin::Declared);
    assert_eq!(m.status.source, "TASKS.md:2");
    assert_eq!(m.next.as_ref().unwrap().value, "owner");
    assert_eq!(m.depends.as_ref().unwrap().value, vec!["ATL-18", "ATL-19"]);
    assert_eq!(m.title.as_ref().unwrap().value, "Import old settings");
    assert!(m.status_text.is_none());
}

#[test]
fn malformed_mission_lines_are_counted_not_guessed() {
    let t = "<!-- mission id=\"ATL-1\" status=\"nonsense\" updated=\"2027-01-01\" -->\n<!-- mission id=\"x\" status=\"ready\" updated=\"2027-01-01\" -->\n<!-- mission id=\"ATL-3\" status=\"ready\" -->\n<!-- mission id=\"ATL-4\" status=\"ready\" updated=\"2027-01-01\" -->\n";
    let p = parse_one(t);
    assert_eq!(p.skipped, 3);
    assert_eq!(p.missions.len(), 1);
    assert_eq!(p.missions[0].id, "ATL-4");
}

#[test]
fn the_newest_dated_line_wins_and_an_equal_instant_is_a_disagreement() {
    let t = "<!-- mission id=\"ATL-5\" status=\"in_progress\" updated=\"2027-01-10T10:00Z\" -->\n<!-- mission id=\"ATL-5\" status=\"completed\" updated=\"2027-01-11T10:00Z\" -->\n<!-- mission id=\"ATL-6\" status=\"ready\" updated=\"2027-01-10T10:00Z\" -->\n<!-- mission id=\"ATL-6\" status=\"blocked\" updated=\"2027-01-10T10:00Z\" -->\n";
    let p = parse_one(t);
    let m5 = p.missions.iter().find(|m| m.id == "ATL-5").unwrap();
    assert_eq!(m5.status.value, "completed");
    assert!(m5.disagreements.is_empty());
    let m6 = p.missions.iter().find(|m| m.id == "ATL-6").unwrap();
    assert_eq!(m6.disagreements.len(), 1);
    assert_eq!(m6.disagreements[0].kind, "status");
    assert_eq!(m6.disagreements[0].a.source, "TASKS.md:3");
    assert_eq!(m6.disagreements[0].b.source, "TASKS.md:4");
}

#[test]
fn a_future_or_invalid_date_is_ignored_and_counted() {
    let t = "<!-- mission id=\"ATL-7\" status=\"ready\" updated=\"2031-01-01T00:00Z\" -->\n<!-- mission id=\"ATL-8\" status=\"ready\" updated=\"soon\" -->\n";
    let p = parse_one(t);
    assert_eq!(p.skipped, 2);
    assert_eq!(p.missions.len(), 2);
}

#[test]
fn other_documents_give_headings_and_mission_lines_only() {
    let tasks = "- ATL-1 | en cours.\n";
    let review = "# ATL-9 review\nplain text about ATL-1 terminé\n<!-- mission id=\"ATL-1\" status=\"completed\" updated=\"2027-01-10T10:00Z\" -->\n";
    let p = docs::parse(&[DocIn { name: "REVIEW.md", text: review }, DocIn { name: "TASKS.md", text: tasks }], &DocsCfg::new("", NOW));
    assert!(p.missions.iter().any(|m| m.id == "ATL-9"));
    let m = p.missions.iter().find(|m| m.id == "ATL-1").unwrap();
    assert_eq!(m.status.value, "completed");
    assert_eq!(m.status.source, "REVIEW.md:3");
}

#[test]
fn installed_in_two_documents_with_different_answers_is_a_disagreement() {
    let tasks = "- BOU-3 | paquet relu. Non installé.\n";
    let progress = "- BOU-3 : installé le 3 mars.\n";
    let p = docs::parse(&[DocIn { name: "TASKS.md", text: tasks }, DocIn { name: "PROGRESS.md", text: progress }], &DocsCfg::new("", NOW));
    let m = p.missions.iter().find(|m| m.id == "BOU-3").unwrap();
    assert_eq!(m.installed.as_ref().unwrap().value, "no");
    assert_eq!(m.disagreements.len(), 1);
    assert_eq!(m.disagreements[0].kind, "installed");
    assert_eq!(m.disagreements[0].b.text, "yes");
}

#[test]
fn an_installation_that_is_only_allowed_makes_no_disagreement_and_no_closed_mission() {
    let cfg = DocsCfg::new("Aurore", 1_800_000_000_000);
    let one = |tasks: &str, codex: &str| {
        let p = docs::parse(&[DocIn { name: "TASKS.md", text: tasks }, DocIn { name: "CODEX.md", text: codex }], &cfg);
        p.missions.into_iter().find(|m| m.id == "ATL-7").unwrap()
    };
    let m = one("- ATL-7 | paquet prêt, non installé.\n", "## ATL-7 | Installation autorisée par Aurore\n");
    assert!(m.disagreements.is_empty(), "{:?}", m.disagreements);
    assert_eq!((m.installed.unwrap().value.as_str(), m.status.value.as_str()), ("no", "ready"));
    let m = one("- ATL-7 | installation autorisée.\n", "");
    assert_eq!((m.installed.is_none(), m.status.value.as_str(), m.status_text.as_deref()), (true, "unknown", Some("installation autorisée.")));
    let m = one("- ATL-7 | attend l'autorisation d'installer.\n", "");
    assert_eq!((m.installed.is_none(), m.status.value.as_str()), (true, "waiting_approval"));
    // A real contradiction is still told.
    let m = one("- ATL-7 | non installé.\n", "## ATL-7 | Installation autorisée et faite\n");
    assert_eq!(m.disagreements.len(), 1);
}

#[test]
fn a_backup_folder_with_only_a_no_is_a_disagreement() {
    let mut cfg = DocsCfg::new("", NOW);
    cfg.backups = vec!["BOU-4".into()];
    let p = docs::parse(&[DocIn { name: "TASKS.md", text: "- BOU-4 | prêt, non installé.\n" }], &cfg);
    assert_eq!(p.missions[0].disagreements[0].kind, "backup");
}

#[test]
fn private_words_never_reach_the_missions() {
    let mut cfg = DocsCfg::new("", NOW);
    cfg.privacy = priv_with(&["Hidden Place"]);
    let t = "<!-- mission id=\"ATL-2\" status=\"ready\" title=\"Visit hidden place now\" updated=\"2027-01-10\" -->\n";
    let p = docs::parse(&[DocIn { name: "TASKS.md", text: t }], &cfg);
    let json = serde_json::to_string(&p.missions).unwrap().to_lowercase();
    assert!(!json.contains("hidden place"));
}

#[test]
fn a_huge_line_and_many_missions_stay_bounded() {
    let mut t = String::from("- ATL-1 | ");
    t.push_str(&"installé ".repeat(150_000)); // more than 1 MB on one line
    t.push('\n');
    for i in 0..800 {
        t.push_str(&format!("<!-- mission id=\"ATL-{}\" status=\"ready\" updated=\"2027-01-10\" -->\n", i + 1));
    }
    let start = std::time::Instant::now();
    let p = parse_one(&t);
    assert!(p.missions.len() <= 500);
    assert!(start.elapsed().as_secs() < 5, "slow: {:?}", start.elapsed());
}

// ---------- reservations ----------

fn parse_locks(json: &str) -> locks::LockParse {
    locks::parse(json, "Aurore", &Privacy::default())
}

fn resolve(json: &str, exists: &dyn Fn(Option<&str>, &str) -> bool) -> Vec<locks::Reservation> {
    let l = parse_locks(json);
    locks::resolve(l.entries, &["atlas".to_string(), "boussole".to_string()], exists)
}

#[test]
fn the_plain_form_and_the_except_form_are_read() {
    let r = resolve(r#"{"mode":"manual","Claude":["TASKS.md","ui/ except ui/vendor/"],"Codex":["CODEX.md"],"Aurore":["CLAUDE.md"]}"#, &|_, _| false);
    assert_eq!(r.len(), 4);
    assert_eq!(r[1].include, vec!["ui/"]);
    assert_eq!(r[1].exclude, vec!["ui/vendor/"]);
    assert_eq!(r[3].owner, "owner");
}

#[test]
fn refused_forms_reserve_nothing_and_say_why() {
    let bad = ["C:/x", "/x", "\\\\host\\share", "../x", "a/../b", "a:b", "CON", "nul.txt", "docs/PROGRA~1", "dir./", "dir /", "", "a\u{7}b"];
    for b in bad {
        let json = serde_json::json!({ "Claude": [b] }).to_string();
        let l = parse_locks(&json);
        assert!(l.entries[0].bad.is_some(), "{b:?} accepted");
        assert_eq!(l.skipped, 1);
    }
    let r = resolve(r#"{"Claude":["../x"]}"#, &|_, _| true);
    assert_eq!(r[0].state, "not_understood");
    assert!(holder(&r, None, "../x").is_none());
}

#[test]
fn more_than_200_entries_are_cut() {
    let list: Vec<String> = (0..250).map(|i| format!("d{i}/")).collect();
    let l = parse_locks(&serde_json::json!({ "Claude": list }).to_string());
    assert_eq!(l.entries.len(), 200);
    assert_eq!(l.skipped, 50);
}

#[test]
fn the_base_is_found_by_looking_and_found_twice_is_ambiguous() {
    let ex = |p: Option<&str>, path: &str| match (p, path) {
        (None, "TASKS.md") => true,
        (Some("atlas"), "src/") => true,
        (Some("boussole"), "src/") => true,
        (Some("atlas"), "only-atlas/") => true,
        _ => false,
    };
    let r = resolve(r#"{"Claude":["TASKS.md","src/","only-atlas/","nowhere/"]}"#, &ex);
    assert_eq!((r[0].state.as_str(), r[0].base.as_deref()), ("ok", Some("coordination")));
    assert_eq!(r[1].state, "ambiguous");
    assert_eq!((r[2].state.as_str(), r[2].project.as_deref()), ("ok", Some("atlas")));
    assert_eq!(r[3].state, "not_found");
    assert!(holder(&r, Some("atlas"), "src/a.rs").is_none(), "an ambiguous entry reserves nothing");
}

#[test]
fn files_without_a_declared_place_are_looked_for_up_to_a_limit_and_the_rest_is_told() {
    let many = |n: usize, more: serde_json::Value| -> Vec<serde_json::Value> {
        (0..n).map(|i| { let mut o = serde_json::json!({ "include": (0..50).map(|j| format!("d{i}/{j}")).collect::<Vec<_>>() }); o.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); o }).collect()
    };
    let read = |l: Vec<serde_json::Value>| { let p = parse_locks(&serde_json::json!({ "Claude": l }).to_string()); (p.entries.len(), p.skipped) };
    assert_eq!(read(many(8, serde_json::json!({}))), (8, 0), "400 files");
    assert_eq!(read(many(20, serde_json::json!({ "base": "project" }))), (8, 12));
    for declared in [serde_json::json!({ "project": "atlas" }), serde_json::json!({ "base": "coordination" })] {
        assert_eq!(read(many(20, declared)), (20, 0), "these say where they are: the limit is not about them");
    }
    let mut mixed = many(9, serde_json::json!({}));
    mixed.push(serde_json::json!("TASKS.md"));
    assert_eq!(read(mixed), (8, 2), "nothing after the limit is half read");
}

/// `src/a.rs` only in Atlas, `secret/b.rs` only in Boussole, `README.md` in both, `TASKS.md` in the coordination folder.
fn two_projects(p: Option<&str>, path: &str) -> bool {
    matches!((p, path), (Some("atlas"), "src/" | "src/a.rs" | "README.md") | (Some("boussole"), "secret/" | "secret/b.rs" | "README.md") | (None, "TASKS.md"))
}
type Placed = (String, Option<String>, Vec<String>, Vec<String>);
fn placed(include: &[&str], exclude: &[&str], more: serde_json::Value) -> Vec<Placed> {
    let mut o = serde_json::json!({ "include": include, "exclude": exclude, "mission": "ATL-5" });
    o.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let r = resolve(&serde_json::json!({ "Claude": [o] }).to_string(), &two_projects);
    assert!(r.iter().all(|x| x.owner == "claude" && x.mission.as_deref() == Some("ATL-5")));
    let ids: HashSet<&str> = r.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(ids.len(), r.len(), "each one has its own id");
    r.into_iter().map(|x| (x.state, x.project.or(x.base), x.include, x.exclude)).collect()
}
fn at(state: &str, place: Option<&str>, include: &[&str], exclude: &[&str]) -> Placed {
    let v = |l: &[&str]| l.iter().map(|x| x.to_string()).collect();
    (state.into(), place.map(String::from), v(include), v(exclude))
}

#[test]
fn an_entry_about_two_projects_is_one_reservation_in_each() {
    let none = serde_json::json!({});
    // In both orders: no path is ever said to be in the project of another one, nor its exceptions.
    let (a, b) = (at("ok", Some("atlas"), &["src/a.rs"], &[]), at("ok", Some("boussole"), &["secret/b.rs"], &[]));
    assert_eq!(placed(&["src/a.rs", "secret/b.rs"], &[], none.clone()), [a.clone(), b.clone()]);
    assert_eq!(placed(&["secret/b.rs", "src/a.rs"], &[], none.clone()), [b, a]);
    let (a, b) = (at("ok", Some("atlas"), &["src/"], &["src/gen/"]), at("ok", Some("boussole"), &["secret/"], &["secret/x/", "Secret/y/"]));
    assert_eq!(placed(&["src/", "secret/"], &["secret/x/", "src/gen/", "Secret/y/"], none.clone()), [a.clone(), b.clone()]);
    assert_eq!(placed(&["secret/", "src/"], &["secret/x/", "src/gen/", "Secret/y/"], none.clone()), [b, a]);
    assert_eq!(placed(&["TASKS.md", "src/a.rs"], &[], none), [at("ok", Some("coordination"), &["TASKS.md"], &[]), at("ok", Some("atlas"), &["src/a.rs"], &[])]);
    // Each one covers its own files only.
    let r = resolve(r#"{"Claude":[{"include":["src/","secret/"],"exclude":["secret/x/"]}]}"#, &two_projects);
    assert!(holder(&r, Some("atlas"), "src/z.rs").is_some() && holder(&r, Some("boussole"), "secret/z.rs").is_some());
    assert!(holder(&r, Some("atlas"), "secret/z.rs").is_none() && holder(&r, Some("boussole"), "src/z.rs").is_none() && holder(&r, Some("boussole"), "secret/x/z.rs").is_none());
}

#[test]
fn an_exception_wider_than_a_file_stays_with_it_when_the_entry_is_split() {
    let r = placed(&["src/a.rs", "secret/b.rs"], &["src/"], serde_json::json!({}));
    assert_eq!(r, [at("ok", Some("atlas"), &["src/a.rs"], &["src/"]), at("ok", Some("boussole"), &["secret/b.rs"], &[])]);
    let r = resolve(r#"{"Claude":[{"include":["secret/b.rs","src/a.rs"],"exclude":["src/"]}]}"#, &two_projects);
    assert!(holder(&r, Some("atlas"), "src/a.rs").is_none(), "excluded, like in an entry about one project");
    assert!(holder(&r, Some("boussole"), "secret/b.rs").is_some());
}

#[test]
fn no_two_reservations_have_the_same_id() {
    let r = resolve(r#"{"Claude":["TASKS.md","TASKS.md#2","TASKS.md","TASKS.md","TASKS.md"]}"#, &|p, _| p.is_none());
    let ids: HashSet<&str> = r.iter().map(|x| x.id.as_str()).collect();
    assert_eq!((r.len(), ids.len()), (5, 5), "{ids:?}");
}

#[test]
fn what_is_found_nowhere_or_twice_is_told_apart_and_reserves_nothing() {
    let none = serde_json::json!({});
    // A path that is in both follows the others when they are all in one project, whatever the order.
    assert_eq!(placed(&["README.md", "src/a.rs"], &["docs/"], none.clone()), [at("ok", Some("atlas"), &["README.md", "src/a.rs"], &["docs/"])]);
    assert_eq!(placed(&["secret/b.rs", "README.md"], &[], none.clone()), [at("ok", Some("boussole"), &["secret/b.rs", "README.md"], &[])]);
    assert_eq!(placed(&["README.md"], &[], none.clone()), [at("ambiguous", None, &["README.md"], &[])]);
    assert_eq!(placed(&["src/a.rs", "README.md", "secret/b.rs"], &[], none.clone()),
        [at("ok", Some("atlas"), &["src/a.rs"], &[]), at("ambiguous", None, &["README.md"], &[]), at("ok", Some("boussole"), &["secret/b.rs"], &[])]);
    // One that is found nowhere is never given to the project of the others: it may be a file of a private one.
    let (a, gone) = (at("ok", Some("atlas"), &["src/a.rs"], &[]), at("not_found", None, &["secret/gone.rs"], &[]));
    assert_eq!(placed(&["src/a.rs", "secret/gone.rs"], &[], none.clone()), [a.clone(), gone.clone()]);
    assert_eq!(placed(&["secret/gone.rs", "src/a.rs"], &[], none.clone()), [gone, a]);
    assert_eq!(placed(&["x", "y"], &["x/z"], none.clone()), [at("not_found", None, &["x", "y"], &["x/z"])]);
    // An exception that is about none of the parts is told as well, not given to one of them.
    assert_eq!(placed(&["src/", "secret/"], &["other/"], none), [at("ok", Some("atlas"), &["src/"], &[]), at("ok", Some("boussole"), &["secret/"], &[]), at("ambiguous", None, &[], &["other/"])]);
}

#[test]
fn a_declared_place_is_the_only_one_that_is_looked_at() {
    let whole = |place: &str, state: &str, inc: &[&str]| [at(state, Some(place), inc, &["src/gen/"])];
    // With the project alone, or with its base: the files are in that project or nowhere.
    for more in [serde_json::json!({ "project": "atlas" }), serde_json::json!({ "base": "project", "project": "atlas" })] {
        assert_eq!(placed(&["src/", "new/"], &["src/gen/"], more.clone()), whole("atlas", "ok", &["src/", "new/"]));
        assert_eq!(placed(&["secret/b.rs"], &["src/gen/"], more.clone()), whole("atlas", "ok", &["secret/b.rs"]), "said to be in this project: never given to the one where it is");
    }
    assert_eq!(placed(&["src/", "secret/"], &["src/gen/"], serde_json::json!({ "base": "project" })), [at("ok", Some("atlas"), &["src/"], &["src/gen/"]), at("ok", Some("boussole"), &["secret/"], &[])]);
}

#[test]
fn a_declared_file_that_is_not_there_is_reserved_and_told_as_not_checked_whatever_the_order() {
    let one = |include: &[&str], exclude: &[&str], more: serde_json::Value| {
        let mut o = serde_json::json!({ "include": include, "exclude": exclude });
        o.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let r = resolve(&serde_json::json!({ "Claude": [o] }).to_string(), &two_projects);
        assert_eq!((r.len(), r[0].state.as_str()), (1, "ok"), "{include:?}");
        r
    };
    let atlas = serde_json::json!({ "project": "atlas" });
    // The file of another project written by mistake, or one still to be created: first or last, the other one stays reserved.
    for include in [["src/a.rs", "secret/b.rs"], ["secret/b.rs", "src/a.rs"]] {
        let r = one(&include, &[], atlas.clone());
        assert_eq!(r[0].unseen, ["secret/b.rs"]);
        assert!(holder(&r, Some("atlas"), "src/a.rs").is_some() && holder(&r, Some("boussole"), "secret/b.rs").is_none());
    }
    // A file to create, alone: reserved where it is declared.
    let r = one(&["src/new.rs"], &[], atlas.clone());
    assert_eq!(r[0].unseen, ["src/new.rs"]);
    assert!(holder(&r, Some("atlas"), "src/new.rs").is_some());
    let r = one(&["NEW.md", "TASKS.md"], &[], serde_json::json!({ "base": "coordination" }));
    assert_eq!(r[0].unseen, ["NEW.md"]);
    assert!(holder(&r, None, "NEW.md").is_some() && holder(&r, None, "TASKS.md").is_some());
    // The exceptions too, with a declared place or not.
    for more in [atlas, serde_json::json!({})] {
        let r = one(&["src/"], &["src/a.rs", "src/gen/"], more);
        assert_eq!((r[0].project.as_deref(), &r[0].unseen[..]), (Some("atlas"), &["src/gen/".to_string()][..]));
        assert!(holder(&r, Some("atlas"), "src/gen/x.rs").is_none(), "an exception to come still counts");
    }
    // A project that is not in the settings is no place.
    let r = resolve(r#"{"Claude":[{"project":"nope","include":["src/a.rs"]}]}"#, &|_, _| true);
    assert_eq!((r[0].state.as_str(), r[0].unseen.len()), ("not_found", 0));
}

#[test]
fn a_huge_list_is_not_looked_for_without_end_and_what_was_not_is_told_as_not_checked() {
    let list: Vec<_> = (0..200).map(|i| serde_json::json!({ "project": "atlas", "include": (0..50).map(|j| format!("d{i}/{j}")).collect::<Vec<_>>(), "exclude": (0..50).map(|j| format!("d{i}/{j}/x")).collect::<Vec<_>>() })).collect();
    let calls = std::cell::Cell::new(0);
    let r = resolve(&serde_json::json!({ "Claude": list }).to_string(), &|_, _| { calls.set(calls.get() + 1); true });
    assert_eq!((r.len(), calls.get()), (200, 2000));
    assert_eq!(r.iter().map(|x| x.unseen.len()).sum::<usize>(), 20_000 - 2000);
    assert!(holder(&r, Some("atlas"), "d199/49").is_some(), "reserved all the same");
}

#[test]
fn a_declared_project_stays_known_when_the_entry_has_no_effect() {
    let r = resolve(r#"{"Claude":[{"base":"project","project":"atlas","include":["gone/"]},{"base":"project","project":"atlas","include":["../x"]},{"project":"atlas","include":["gone/"]},{"base":"coordination","project":"atlas","include":["gone.md"]},"gone/"]}"#, &|_, _| false);
    let seen: Vec<_> = r.iter().map(|x| (x.state.as_str(), x.base.as_deref(), x.project.as_deref())).collect();
    assert_eq!(seen, [("ok", Some("project"), Some("atlas")), ("not_understood", Some("project"), Some("atlas")), ("ok", Some("project"), Some("atlas")), ("ok", Some("coordination"), None), ("not_found", None, None)]);
    assert!(holder(&r[1..2], Some("atlas"), "x").is_none() && holder(&r[4..], Some("atlas"), "gone/a.rs").is_none(), "these reserve nothing");
}

#[test]
fn matching_goes_folder_by_folder_ignores_case_and_exclusion_wins() {
    let r = resolve(r#"{"Claude":["crates/ except crates/vendor/"],"Codex":["crates/core/"]}"#, &|_, _| true);
    // exists() answers yes for the coordination folder and every project: both entries are ambiguous, so use explicit objects instead
    assert!(r.iter().all(|x| x.state == "ambiguous"));
    let json = r#"{"Claude":[{"base":"project","project":"atlas","include":["crates/"],"exclude":["crates/vendor/"]}],"Codex":[{"base":"project","project":"atlas","include":["crates/core/"]}]}"#;
    let r = resolve(json, &|p, _| p == Some("atlas"));
    assert_eq!(holder(&r, Some("atlas"), "Crates/Util/x.rs").unwrap().owner, "claude");
    assert_eq!(holder(&r, Some("atlas"), "crates/core/a.rs").unwrap().owner, "codex", "the most precise entry wins");
    assert!(holder(&r, Some("atlas"), "crates/vendor/a.rs").is_none(), "exclusion wins");
    assert!(holder(&r, Some("atlas"), "crates-old/a.rs").is_none(), "crates does not cover crates-old");
    assert!(holder(&r, Some("boussole"), "crates/a.rs").is_none());
    assert!(holder(&r, None, "crates/a.rs").is_none());
}

#[test]
fn reservation_text_never_carries_a_private_word() {
    let p = priv_with(&["Secretplace"]);
    let l = locks::parse(r#"{"Claude":["Secretplace/ except Secretplace/x/"]}"#, "", &p);
    let r = locks::resolve(l.entries, &[], &|_, _| true);
    assert_eq!(r[0].include, ["Secretplace/"], "kept as written: files are compared with it");
    let shown: Vec<_> = r.iter().map(|x| x.shown(&p)).collect();
    let json = serde_json::to_string(&shown).unwrap().to_lowercase();
    assert!(!json.contains("secretplace"), "{json}");
}

#[test]
fn a_json_of_ten_thousand_keys_and_garbage_do_not_hurt() {
    let mut o = serde_json::Map::new();
    for i in 0..10_000 {
        o.insert(format!("k{i}"), serde_json::json!(["a"]));
    }
    let l = parse_locks(&serde_json::Value::Object(o).to_string());
    assert_eq!(l.entries.len(), 0);
    assert_eq!(l.skipped, 10_000);
    for g in ["", "[]", "null", "{\"Claude\":5}", "{\"Claude\":[1,null,[]]}", "\u{feff}{\"Claude\":[\"a\"]}"] {
        let _ = parse_locks(g);
    }
    assert_eq!(parse_locks("{\"Claude\":[1,null,[]]}").skipped, 3);
    assert_eq!(parse_locks("\u{feff}{\"Claude\":[\"a\"]}").entries.len(), 1);
}

// ---------- porcelain ----------

#[test]
fn porcelain_reads_every_kind_of_record() {
    let mut b: Vec<u8> = Vec::new();
    let add = |b: &mut Vec<u8>, s: &str| {
        b.extend_from_slice(s.as_bytes());
        b.push(0);
    };
    add(&mut b, "# branch.oid 0123456789abcdef0123456789abcdef01234567");
    add(&mut b, "# branch.head main");
    add(&mut b, "# branch.upstream origin/main");
    add(&mut b, "1 .M N... 100644 100644 100644 aaaa bbbb src/a b.rs");
    add(&mut b, "2 R. N... 100644 100644 100644 aaaa bbbb R100 new/été.rs");
    add(&mut b, "old/été.rs");
    add(&mut b, "u UU N... 100644 100644 100644 100644 aaaa bbbb cccc merge me.txt");
    add(&mut b, "? untracked/ünï.txt");
    add(&mut b, "! ignored.o");
    let s = porcelain::parse(&b);
    assert_eq!(s.branch.as_deref(), Some("main"));
    assert!(s.oid.unwrap().starts_with("0123"));
    assert_eq!(s.entries.len(), 4);
    assert_eq!((s.entries[0].kind, s.entries[0].path.as_str()), (Kind::Ordinary, "src/a b.rs"));
    assert_eq!((s.entries[1].kind, s.entries[1].path.as_str(), s.entries[1].from.as_deref()), (Kind::Renamed, "new/été.rs", Some("old/été.rs")));
    assert_eq!((s.entries[2].kind, s.entries[2].path.as_str()), (Kind::Unmerged, "merge me.txt"));
    assert_eq!(s.entries[3].path, "untracked/ünï.txt");
}

#[test]
fn porcelain_never_panics_on_garbage() {
    for g in [&b""[..], b"\0\0\0", b"1", b"1 ", b"2 R.\0", b"u UU x", b"# ", b"\xff\xfe\0? \xff", b"1 a b c d e f g"] {
        let _ = porcelain::parse(g);
    }
    let mut x: u32 = 7;
    let junk: Vec<u8> = (0..20_000).map(|_| { x = x.wrapping_mul(1_103_515_245).wrapping_add(12345); (x >> 16) as u8 }).collect();
    let _ = porcelain::parse(&junk);
}

// ---------- judge of changes: the twenty lines of the trial ----------

const MIN: f64 = 60_000.0;
fn ms(x: f64) -> i64 {
    (x * MIN) as i64
}

struct Sim {
    e: Engine,
    holders: HashMap<String, String>,
    /// `None` = the coordination folder, outside git.
    project: Option<String>,
}

impl Sim {
    fn new(holders: &[(&str, &str)]) -> Sim {
        Sim { e: Engine::new(), holders: holders.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), project: None }
    }
    /// A simulation after a first look with nothing changed (the usual start).
    fn started(holders: &[(&str, &str)]) -> Sim {
        let mut s = Sim::new(holders);
        s.look(0.0, &[]);
        s
    }
    /// The same in a git project.
    fn git(holders: &[(&str, &str)]) -> Sim {
        let mut s = Sim::new(holders);
        s.project = Some("atlas".into());
        s.look(0.0, &[]);
        s
    }
    fn announce(&mut self, t: f64, agent: &str, file: &str) {
        self.wrote(t, None, agent, file);
    }
    /// A write tool that ended at `done`.
    fn wrote(&mut self, t: f64, done: Option<f64>, agent: &str, file: &str) {
        let p = self.project.clone();
        self.e.announce(ms(t), done.map(ms), agent, Some(key(p.as_deref(), file)), &[(p, Here)]);
    }
    fn active(&mut self, agent: &str, a: f64, b: f64) {
        self.e.add_activity(agent, &self.project.clone(), Here, ms(a), ms(b));
    }
    fn around(&mut self, agent: &str, a: f64, b: f64) {
        self.e.add_activity(agent, &self.project.clone(), Around, ms(a), ms(b));
    }
    fn look(&mut self, t: f64, files: &[(&str, u64, Option<f64>)]) -> Vec<Change> {
        let files = files
            .iter()
            .map(|(n, fp, d)| ChangedFile { project: self.project.clone(), path: n.to_string(), fp: *fp, date_ms: d.map(ms), holder: self.holders.get(*n).cloned(), conflict: false, git_moved: false, was_dirty: false, seen_ms: 0 })
            .collect();
        self.e.round(Round { now: ms(t), files, projects_ok: vec![self.project.clone()], absent: vec![] });
        self.e.changes().0
    }
}

fn one<'a>(v: &'a [Change], f: &str) -> &'a Change {
    v.iter().find(|c| c.path == f).unwrap_or_else(|| panic!("no change for {f}: {v:?}"))
}
fn kind(v: &[Change], f: &str) -> String {
    one(v, f).kind.clone()
}

const C: &[(&str, &str)] = &[("f", "claude"), ("g", "claude")];

#[test]
fn case_01_claude_announced_the_write() {
    let mut s = Sim::started(C);
    s.announce(5.0, "claude", "f");
    let v = s.look(5.1, &[("f", 1, Some(5.0))]);
    assert_eq!(kind(&v, "f"), "announced_by_holder");
    assert!(!one(&v, "f").alert);
    let v = s.look(200.0, &[("f", 1, Some(5.0))]);
    assert_eq!(kind(&v, "f"), "announced_by_holder", "3 hours later nothing changed, nothing is re-judged");
}

#[test]
fn case_02_restart_means_known_before() {
    let mut s = Sim::new(&[("f", "claude")]);
    let v = s.look(0.0, &[("f", 1, Some(-50.0))]);
    assert_eq!(kind(&v, "f"), "known_before");
    assert!(!one(&v, "f").alert);
}

#[test]
fn case_03_view_closed_for_two_hours() {
    let mut s = Sim::started(C);
    s.active("claude", 10.0, 20.0);
    let v = s.look(120.0, &[("f", 1, Some(60.0))]);
    assert_eq!(kind(&v, "f"), "unexplained");
    assert!(one(&v, "f").alert);
    let mut s = Sim::started(C);
    s.active("claude", 10.0, 20.0);
    let v = s.look(120.0, &[("f", 1, Some(15.0))]);
    assert_eq!(kind(&v, "f"), "holder_active");
}

#[test]
fn case_04_05_codex_by_terminal() {
    let mut s = Sim::started(C);
    s.active("codex", 5.0, 6.0);
    assert_eq!(kind(&s.look(6.0, &[("f", 1, Some(5.5))]), "f"), "unexplained");
    let mut s = Sim::started(C);
    s.active("codex", 5.0, 6.0);
    s.active("claude", 4.0, 7.0);
    assert_eq!(kind(&s.look(6.0, &[("f", 1, Some(5.5))]), "f"), "holder_active");
}

#[test]
fn case_06_07_nobody_and_a_checkout_of_sixty_files() {
    let mut s = Sim::started(C);
    let v = s.look(6.0, &[("f", 1, Some(5.5))]);
    assert_eq!(kind(&v, "f"), "unexplained");
    let many: Vec<(String, &str)> = (0..60).map(|i| (format!("r{i}"), "claude")).collect();
    let mut s = Sim::started(&many.iter().map(|(a, b)| (a.as_str(), *b)).collect::<Vec<_>>());
    let names: Vec<String> = (0..60).map(|i| format!("r{i}")).collect();
    let files: Vec<(&str, u64, Option<f64>)> = names.iter().map(|n| (n.as_str(), 9, Some(5.5))).collect();
    let v = s.look(6.0, &files);
    assert_eq!(v.len(), 60);
    assert!(v.iter().all(|c| c.alert && c.alert_ms == ms(6.0)), "same round, same alert time: the page groups them");
}

#[test]
fn case_08_the_most_serious_verdict_stays() {
    let mut s = Sim::started(C);
    assert_eq!(kind(&s.look(6.0, &[("f", 1, Some(5.5))]), "f"), "unexplained");
    s.announce(10.0, "claude", "f");
    let v = s.look(10.1, &[("f", 2, Some(10.0))]);
    assert_eq!(kind(&v, "f"), "unexplained");
}

#[test]
fn case_09_saved_again_with_the_same_content_is_no_change() {
    let mut s = Sim::started(C);
    s.announce(5.0, "claude", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    let v = s.look(60.0, &[("f", 1, Some(59.0))]);
    assert_eq!(kind(&v, "f"), "announced_by_holder");
    assert_eq!(one(&v, "f").at_ms, ms(5.1));
}

#[test]
fn case_10_two_agents_near_in_time_or_far() {
    let mut s = Sim::git(&[]);
    s.announce(5.0, "claude", "f");
    assert_eq!(kind(&s.look(5.1, &[("f", 1, Some(5.0))]), "f"), "unreserved");
    s.announce(15.0, "codex", "f");
    let v = s.look(15.1, &[("f", 2, Some(15.0))]);
    assert_eq!(kind(&v, "f"), "two_agents");
    assert_eq!(one(&v, "f").level, 3);
    let mut s = Sim::git(&[]);
    s.announce(5.0, "claude", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    s.announce(200.0, "codex", "f");
    assert_eq!(kind(&s.look(200.1, &[("f", 2, Some(200.0))]), "f"), "unreserved");
}

#[test]
fn case_11_partial_commit_drops_only_the_committed_file() {
    let mut s = Sim::started(C);
    s.announce(5.0, "claude", "f");
    s.announce(5.0, "claude", "g");
    let v = s.look(5.1, &[("f", 1, Some(5.0)), ("g", 1, Some(5.0))]);
    assert_eq!(v.len(), 2);
    let v = s.look(9.0, &[("g", 1, Some(5.0))]);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].path, "g");
}

#[test]
fn case_12_13_an_agent_writes_the_file_of_another() {
    let mut s = Sim::started(&[("c", "codex")]);
    s.announce(5.0, "claude", "c");
    let v = s.look(5.1, &[("c", 1, Some(5.0))]);
    assert_eq!(kind(&v, "c"), "other_announced");
    assert!(one(&v, "c").alert);
    assert_eq!(one(&v, "c").by, vec!["claude"]);
    let mut s = Sim::started(C);
    s.announce(5.0, "codex", "f");
    assert_eq!(kind(&s.look(5.1, &[("f", 1, Some(5.0))]), "f"), "other_announced");
    assert!(s.look(9.0, &[]).is_empty(), "committed: the verdict goes away");
}

#[test]
fn case_14_16_17_old_date_unreserved_and_long_command() {
    let mut s = Sim::started(C);
    assert_eq!(kind(&s.look(6.0, &[("f", 1, Some(-900.0))]), "f"), "unexplained");
    let mut s = Sim::started(&[]);
    let v = s.look(6.0, &[("z", 1, Some(5.0))]);
    assert_eq!((kind(&v, "z").as_str(), one(&v, "z").alert, one(&v, "z").level), ("unreserved", false, 2));
    let mut s = Sim::started(C);
    s.active("claude", 5.0, 40.0);
    assert_eq!(kind(&s.look(30.0, &[("f", 1, Some(29.0))]), "f"), "holder_active");
}

#[test]
fn an_unnamed_announcement_is_information_and_never_raises_a_level() {
    let mut s = Sim::started(C);
    s.e.announce(ms(5.0), None, "codex", None, &[(None, Here)]);
    let v = s.look(5.1, &[("f", 1, Some(5.0))]);
    assert_eq!(one(&v, "f").unnamed_by, vec!["codex"]);
    assert_eq!(kind(&v, "f"), "unexplained");
}

#[test]
fn an_unmerged_file_is_a_conflict_and_a_project_that_failed_keeps_its_verdicts() {
    let mut e = Engine::new();
    let mk = |p: &str, path: &str, conflict: bool| ChangedFile { project: Some(p.into()), path: path.into(), fp: 1, date_ms: None, holder: Some("claude".into()), conflict, git_moved: false, was_dirty: false, seen_ms: 0 };
    e.round(Round { now: 1000, files: vec![mk("atlas", "a.rs", false), mk("boussole", "b.rs", false)], projects_ok: vec![Some("atlas".into()), Some("boussole".into())], absent: vec![] });
    e.round(Round { now: 2000, files: vec![mk("atlas", "a.rs", true)], projects_ok: vec![Some("atlas".into())], absent: vec![] });
    let (v, total) = e.changes();
    assert_eq!(total, 2, "boussole was not read this round: its verdict stays");
    assert_eq!((v[0].kind.as_str(), v[0].level), ("conflict", 4));
    assert_eq!(v[1].kind, "known_before");
}

#[test]
fn a_conflict_keeps_its_time_and_goes_once_git_no_longer_reports_it() {
    let mut e = Engine::new();
    let round = |e: &mut Engine, now: i64, conflict: bool| {
        let f = ChangedFile { project: Some("atlas".into()), path: "a.rs".into(), fp: 1, date_ms: Some(500), holder: Some("claude".into()), conflict, git_moved: false, was_dirty: true, seen_ms: 0 };
        e.round(Round { now, files: vec![f], projects_ok: vec![Some("atlas".into())], absent: vec![] });
        e.changes().0[0].clone()
    };
    round(&mut e, 1_000, false);
    let first = round(&mut e, 2_000, true);
    assert_eq!(first.kind, "conflict");
    assert_eq!(round(&mut e, 40_000, true), first, "the same conflict: nothing moves");
    let after = round(&mut e, 80_000, false);
    assert_ne!(after.kind, "conflict", "git no longer says so");
}

#[test]
fn two_agents_are_both_named_even_when_one_wrote_before_the_last_look() {
    let mut s = Sim::git(&[]);
    s.announce(10.0, "claude", "a.rs");
    s.look(11.0, &[("a.rs", 2, Some(10.0))]);
    s.announce(20.0, "codex", "a.rs");
    let v = s.look(21.0, &[("a.rs", 3, Some(20.0))]);
    let c = one(&v, "a.rs");
    assert_eq!((c.kind.as_str(), c.by.clone()), ("two_agents", vec!["claude".to_string(), "codex".to_string()]));
}

#[test]
fn a_file_changed_before_it_was_reserved_is_known_but_a_new_write_is_judged() {
    let mk = |date: i64| ChangedFile { project: None, path: "a.md".into(), fp: 1, date_ms: Some(date), holder: Some("claude".into()), conflict: false, git_moved: false, was_dirty: true, seen_ms: 0 };
    let look = |date: i64| {
        let mut e = Engine::new();
        e.round(Round { now: 1_000_000, files: vec![], projects_ok: vec![None], absent: vec![] });
        e.round(Round { now: 2_000_000, files: vec![mk(date)], projects_ok: vec![None], absent: vec![] });
        e.changes().0[0].kind.clone()
    };
    assert_eq!(look(900_000), "known_before");
    assert_eq!(look(1_500_000), "unexplained");
}

#[test]
fn a_project_is_named_by_its_id_before_any_label() {
    let project = |id: &str, label: &str| ProjectCfg { id: id.into(), label: label.into(), path: String::new(), prefixes: vec![], private: false };
    let mut cfg = DocsCfg::new("Aurore", 1_800_000_000_000);
    cfg.projects = vec![project("atlas", "Boussole"), project("boussole", "Cadran"), project("x1", "Twin"), project("x2", "Twin")];
    let of = |name: &str| {
        let text = format!("<!-- mission id=\"ATL-1\" status=\"ready\" project=\"{name}\" updated=\"2027-01-10\" -->\n");
        docs::parse(&[DocIn { name: "TASKS.md", text: &text }], &cfg).missions[0].project.as_ref().unwrap().value.clone()
    };
    assert_eq!(of("boussole"), "boussole", "its id, not the label of another one");
    assert_eq!(of("Boussole"), "boussole");
    assert_eq!(of("Cadran"), "boussole", "its label, when no id answers");
    assert_eq!(of("Twin"), "Twin", "two projects answer: as written");
    assert_eq!(of("nowhere"), "nowhere");
}

#[test]
fn a_heading_gives_its_title_to_the_missions_it_names_unless_a_mission_line_has_one() {
    let cfg = DocsCfg::new("Aurore", 1_800_000_000_000);
    let p = docs::parse(
        &[
            DocIn { name: "TASKS.md", text: "- ATL-1 Claude | en cours.\n<!-- mission id=\"ATL-2\" status=\"ready\" updated=\"2027-01-10\" title=\"From the line\" -->\n" },
            DocIn { name: "HANDOFF.md", text: "## ATL-1 | Review asked\n## ATL-2 | From a heading\n## ATL-4 follows ATL-5\n" },
            DocIn { name: "REVIEW.md", text: "# ATL-1 — Export of the maps\n# ATL-3 A et C | Diagnoses\n" },
        ],
        &cfg,
    );
    let title = |id: &str| p.missions.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("no {id}")).title.as_ref().map(|t| (t.value.as_str(), t.source.as_str()));
    assert_eq!(title("ATL-1"), Some(("Export of the maps", "REVIEW.md:1")), "the highest level wins");
    assert_eq!(title("ATL-2"), Some(("From the line", "TASKS.md:2")));
    assert_eq!(title("ATL-3 A"), Some(("Diagnoses", "REVIEW.md:2")));
    assert_eq!(title("ATL-3 C"), Some(("Diagnoses", "REVIEW.md:2")));
    assert_eq!(title("ATL-4"), None, "a sentence is not a title");
    assert!(!p.missions.iter().any(|m| m.id == "ATL-5"));
}

#[test]
fn an_agent_busy_in_another_project_explains_nothing_here() {
    let atlas = Some("atlas".to_string());
    let look = |place: Option<String>| {
        let mut e = Engine::new();
        let f = |fp| ChangedFile { project: Some("atlas".into()), path: "a.rs".into(), fp, date_ms: Some(ms(5.0)), holder: Some("claude".into()), conflict: false, git_moved: false, was_dirty: false, seen_ms: 0 };
        e.round(Round { now: ms(1.0), files: vec![], projects_ok: vec![Some("atlas".into())], absent: vec![] });
        e.activity(ms(5.0), &[("claude".into(), place.clone(), Here)]);
        e.announce(ms(5.0), None, "codex", None, &[(place, Here)]);
        e.round(Round { now: ms(6.0), files: vec![f(1)], projects_ok: vec![Some("atlas".into())], absent: vec![] });
        let c = e.changes().0[0].clone();
        (c.kind, c.unnamed_by)
    };
    assert_eq!(look(atlas), ("holder_active".to_string(), vec!["codex".to_string()]));
    assert_eq!(look(Some("boussole".into())), ("unexplained".to_string(), vec![]));
    assert_eq!(look(None), ("unexplained".to_string(), vec![]));
}

#[test]
fn every_modified_file_is_at_level_two_or_more_and_an_alert_outlives_a_quiet_verdict() {
    let mut s = Sim::new(&[("a", "claude"), ("b", "claude"), ("c", "claude")]);
    s.look(0.0, &[("a", 1, None)]);
    s.announce(5.0, "claude", "b");
    let v = s.look(6.0, &[("a", 1, None), ("b", 1, Some(5.0)), ("c", 1, Some(5.5))]);
    assert_eq!((kind(&v, "a"), kind(&v, "b"), kind(&v, "c")), ("known_before".into(), "announced_by_holder".into(), "holder_active".into()));
    assert!(v.iter().all(|c| c.level == 2), "the page knows levels 1 to 4 only");
    let v = s.look(60.0, &[("b", 2, Some(50.0))]);
    assert_eq!(kind(&v, "b"), "unexplained");
    s.announce(70.0, "claude", "b");
    assert_eq!(kind(&s.look(71.0, &[("b", 3, Some(70.0))]), "b"), "unexplained", "nobody checked it yet");
}

#[test]
fn an_announcement_of_the_holder_explains_only_the_write_made_around_it() {
    // The view stays closed from minute 0 to minute 120; Claude announced the file at minute 10.
    let verdict = |date: Option<f64>| {
        let mut s = Sim::started(C);
        s.announce(10.0, "claude", "f");
        let v = s.look(120.0, &[("f", 1, date)]);
        (kind(&v, "f"), one(&v, "f").by.clone())
    };
    let own = ("announced_by_holder".to_string(), vec!["claude".to_string()]);
    let none = ("unexplained".to_string(), Vec::<String>::new());
    assert_eq!(verdict(Some(10.0)), own);
    assert_eq!(verdict(Some(11.5)), own);
    assert_eq!(verdict(Some(9.9)), own, "announced again once written, a few seconds later");
    assert_eq!(verdict(Some(60.0)), none, "somebody wrote it long after");
    assert_eq!(verdict(Some(5.0)), none, "somebody wrote it before");
    assert_eq!(verdict(None), own, "time unknown: the whole interval counts");
    // Another agent's announcement keeps asking for a check, whatever the time.
    let mut s = Sim::started(C);
    s.announce(10.0, "codex", "f");
    assert_eq!(kind(&s.look(120.0, &[("f", 1, Some(60.0))]), "f"), "other_announced");
}

#[test]
fn a_project_not_read_for_a_while_is_judged_on_the_whole_while() {
    let atlas = Some("atlas".to_string());
    let f = |fp| ChangedFile { project: Some("atlas".into()), path: "a.rs".into(), fp, date_ms: Some(ms(3.0)), holder: Some("claude".into()), conflict: false, git_moved: false, was_dirty: false, seen_ms: 0 };
    let mut e = Engine::new();
    e.round(Round { now: 0, files: vec![], projects_ok: vec![None, atlas.clone()], absent: vec![] });
    e.announce(ms(3.0), None, "claude", Some(key(Some("atlas"), "a.rs")), &[(atlas.clone(), Here)]);
    for m in 1..20 {
        e.round(Round { now: ms(m as f64), files: vec![], projects_ok: vec![None], absent: vec![] }); // git does not answer
    }
    e.round(Round { now: ms(20.0), files: vec![f(1)], projects_ok: vec![None, atlas], absent: vec![] });
    assert_eq!(e.changes().0[0].kind, "announced_by_holder");
}

// ---- one announcement, one change

#[test]
fn a_pair_from_before_a_commit_is_not_used_again() {
    // Claude wrote, the file was committed, then Codex wrote: ten minutes apart, yet nothing was written at the same time.
    let mut s = Sim::git(&[]);
    s.announce(5.0, "claude", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    assert!(s.look(6.0, &[]).is_empty(), "committed");
    s.announce(15.0, "codex", "f");
    assert_eq!(kind(&s.look(15.1, &[("f", 2, Some(15.0))]), "f"), "unreserved");
    // Both wrote, committed; an hour later somebody else changes the file without saying so.
    let mut s = Sim::git(&[]);
    s.announce(5.0, "claude", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    s.announce(8.0, "codex", "f");
    assert_eq!(kind(&s.look(8.1, &[("f", 2, Some(8.0))]), "f"), "two_agents");
    s.look(9.0, &[]);
    let v = s.look(70.0, &[("f", 3, Some(69.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("unreserved", false));
    // The other agent wrote a reserved file, it was committed: the holder is back at work, nothing to say.
    let mut s = Sim::git(C);
    s.announce(5.0, "codex", "f");
    assert_eq!(kind(&s.look(5.1, &[("f", 1, Some(5.0))]), "f"), "other_announced");
    s.look(6.0, &[]);
    s.announce(15.0, "claude", "f");
    let v = s.look(15.1, &[("f", 2, Some(15.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("announced_by_holder", false));
}

#[test]
fn a_commit_a_moment_ago_uses_up_the_announcements_made_before() {
    let mut s = Sim::git(&[]);
    s.announce(10.0, "claude", "f");
    s.look(10.1, &[("f", 1, Some(10.0))]);
    s.look(10.2, &[]);
    s.announce(11.0, "codex", "f");
    assert_eq!(kind(&s.look(11.1, &[("f", 2, Some(11.0))]), "f"), "unreserved");
}

#[test]
fn a_pair_is_told_once_not_at_each_later_change() {
    // Still not committed: the verdict stays, but a change that nobody announced is not a new meeting of the two agents.
    let mut s = Sim::git(&[]);
    s.announce(5.0, "claude", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    s.announce(15.0, "codex", "f");
    let told = one(&s.look(15.1, &[("f", 2, Some(15.0))]), "f").clone();
    assert_eq!((told.kind.as_str(), told.alert_ms), ("two_agents", ms(15.1)));
    let v = s.look(200.0, &[("f", 3, Some(199.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("two_agents", ms(15.1)));
    // Both at work on it again: that is new.
    s.announce(300.0, "claude", "f");
    s.look(300.1, &[("f", 4, Some(300.0))]);
    s.announce(301.0, "codex", "f");
    assert_eq!(one(&s.look(301.1, &[("f", 5, Some(301.0))]), "f").alert_ms, ms(301.1));
}

#[test]
fn a_document_outside_git_is_not_told_again_when_its_holder_writes_after_another_agent() {
    let mut s = Sim::started(C);
    s.announce(5.0, "codex", "f");
    let v = s.look(5.1, &[("f", 1, Some(5.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(5.1)));
    for (t, fp) in [(6.0, 2), (15.0, 3)] {
        s.announce(t, "claude", "f");
        let v = s.look(t + 0.1, &[("f", fp, Some(t))]);
        assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(5.1)), "checked once is enough");
    }
    s.announce(20.0, "codex", "f");
    assert_eq!(one(&s.look(20.1, &[("f", 4, Some(20.0))]), "f").alert_ms, ms(20.1), "written again by the other agent");
}

#[test]
fn a_new_unexplained_change_is_told_even_under_a_more_serious_verdict() {
    let mut s = Sim::started(C);
    s.announce(5.0, "codex", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    let v = s.look(60.0, &[("f", 2, Some(59.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(60.0)), "the first one may have been checked");
}

#[test]
fn a_reservation_made_after_the_change_keeps_what_is_known_of_the_file() {
    // Claude changes a free file, then it is reserved to Codex, who changes it: both wrote it and it was not committed.
    let run = |committed: bool| {
        let mut s = Sim::git(&[]);
        s.announce(5.0, "claude", "f");
        assert_eq!(kind(&s.look(5.1, &[("f", 1, Some(5.0))]), "f"), "unreserved");
        s.holders.insert("f".into(), "codex".into());
        if committed {
            s.look(10.0, &[]);
        }
        s.announce(20.0, "codex", "f");
        kind(&s.look(20.1, &[("f", 2, Some(20.0))]), "f")
    };
    assert_eq!(run(false), "two_agents");
    assert_eq!(run(true), "announced_by_holder");
}

#[test]
fn a_view_closed_for_long_still_tells_two_agents_that_met_meanwhile() {
    let run = |a: f64, b: f64| {
        let mut s = Sim::git(&[]);
        s.announce(a, "claude", "f");
        s.announce(b, "codex", "f");
        kind(&s.look(300.0, &[("f", 1, Some(b))]), "f")
    };
    assert_eq!(run(100.0, 120.0), "two_agents");
    assert_eq!(run(100.0, 160.0), "unreserved");
    // The delay itself, to the millisecond.
    assert_eq!(run(100.0, 130.0), "two_agents");
    assert_eq!(run(100.0, 130.0 + 1.5 / 60_000.0), "unreserved");
}

#[test]
fn an_announcement_made_just_before_a_look_explains_the_write_made_just_after() {
    for (agent, want) in [("claude", "announced_by_holder"), ("codex", "other_announced")] {
        let mut s = Sim::git(C);
        s.announce(10.0, agent, "f");
        s.look(10.05, &[]);
        assert_eq!(kind(&s.look(10.6, &[("f", 1, Some(10.5))]), "f"), want);
        // At the limit of the delay, then past it.
        let mut s = Sim::git(&[("f", "claude")]);
        s.announce(10.0, "claude", "f");
        s.look(11.9, &[]);
        assert_eq!(kind(&s.look(12.1, &[("f", 1, Some(12.0))]), "f"), "announced_by_holder");
        let mut s = Sim::git(&[("f", "claude")]);
        s.announce(10.0, "claude", "f");
        s.look(11.9, &[]);
        assert_eq!(kind(&s.look(12.2, &[("f", 1, Some(12.1))]), "f"), "unexplained");
    }
    // A tool that waited long for an answer: it wrote when it ended.
    let mut s = Sim::git(C);
    s.wrote(10.0, Some(15.0), "claude", "f");
    s.look(14.9, &[]);
    assert_eq!(kind(&s.look(15.1, &[("f", 1, Some(15.0))]), "f"), "announced_by_holder");
    // Two agents: the first one began before the last commit and wrote after it.
    let mut s = Sim::git(&[]);
    s.wrote(10.0, Some(15.0), "claude", "f");
    s.look(14.0, &[]);
    s.announce(16.0, "codex", "f");
    assert_eq!(kind(&s.look(16.1, &[("f", 1, Some(16.0))]), "f"), "two_agents");
    // The same, but it had ended before that commit.
    let mut s = Sim::git(&[]);
    s.wrote(13.9, Some(13.95), "claude", "f");
    s.look(14.0, &[]);
    s.announce(16.0, "codex", "f");
    assert_eq!(kind(&s.look(16.1, &[("f", 1, Some(16.0))]), "f"), "unreserved");
}

// ---- an announcement handled late

#[test]
fn whatever_the_order_the_verdict_ends_up_the_same_and_is_told_once() {
    // The write is announced at 10.00 and made at 10.05. The announcement may be handled before the look, after it, or
    // only after the next one; its end likewise, or never. The look itself may read the file before or after the write.
    for (agent, want, alert) in [("claude", "announced_by_holder", false), ("codex", "other_announced", true)] {
        for heard in 0..3 {
            for ended in 1..4 {
                for read in [10.02, 10.10] {
                    let ctx = format!("{agent}, heard {heard}, ended {ended}, read {read}");
                    let mut s = Sim::new(C);
                    s.look(9.0, &[("f", 1, Some(-10.0))]);
                    let k = Some(key(None, "f"));
                    let tell = |s: &mut Sim, step: i32| {
                        if heard == step {
                            s.e.announce(ms(10.0), None, agent, k.clone(), &[(None, Here)]);
                        }
                        if ended == step {
                            s.e.announce(ms(10.0), Some(ms(10.07)), agent, k.clone(), &[(None, Here)]);
                        }
                        s.e.review(ms(10.2 + step as f64 / 10.0));
                    };
                    tell(&mut s, 0);
                    let file = |t: f64| if t < 10.05 { ("f", 1, Some(-10.0)) } else { ("f", 2, Some(10.05)) };
                    s.look(read, &[file(read)]);
                    tell(&mut s, 1);
                    s.look(10.35, &[file(10.35)]);
                    tell(&mut s, 2);
                    let v = s.e.changes().0;
                    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), (want, alert), "{ctx}");
                    let told = one(&v, "f").alert_ms;
                    s.look(10.6, &[file(10.6)]);
                    s.e.review(ms(10.7));
                    assert_eq!(one(&s.e.changes().0, "f").alert_ms, told, "{ctx}: one alert");
                }
            }
        }
    }
}

#[test]
fn a_later_announcement_does_not_excuse_a_change_already_seen() {
    let mut s = Sim::started(C);
    let v = s.look(10.1, &[("f", 1, Some(10.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("unexplained", ms(10.1)));
    // The holder starts writing the same file two seconds after it was read.
    s.announce(10.13, "claude", "f");
    s.e.review(ms(10.14));
    assert_eq!(kind(&s.e.changes().0, "f"), "unexplained");
    s.wrote(10.13, Some(10.16), "claude", "f");
    s.e.review(ms(10.17));
    let v = s.look(10.3, &[("f", 2, Some(10.15))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("unexplained", ms(10.1)));
    // Of a write, only the end was announced, just after the file was read: it was made before.
    let run = |date: f64, end: f64| {
        let mut s = Sim::started(C);
        s.look(10.1, &[("f", 1, Some(date))]);
        s.wrote(end, Some(end), "claude", "f");
        s.e.review(ms(end + 0.01));
        kind(&s.e.changes().0, "f")
    };
    assert_eq!(run(10.0, 10.2), "announced_by_holder");
    assert_eq!(run(10.0, 10.3), "unexplained", "too long after the write");
}

#[test]
fn the_end_of_a_write_heard_late_counts_even_when_the_other_agent_was_heard_in_time() {
    // Claude announced; Codex wrote too, and only the end of its write was announced, just after the file was read.
    let mut s = Sim::git(C);
    s.announce(10.0, "claude", "f");
    let v = s.look(10.2, &[("f", 1, Some(10.19))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("announced_by_holder", false));
    s.wrote(10.21, Some(10.21), "codex", "f");
    s.e.review(ms(10.22));
    let v = s.e.changes().0;
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(10.22)));
    // On a file that nobody reserved: the two agents met there.
    let mut s = Sim::git(&[]);
    s.announce(10.0, "claude", "f");
    s.look(10.2, &[("f", 1, Some(10.19))]);
    s.wrote(10.21, Some(10.21), "codex", "f");
    s.e.review(ms(10.22));
    let v = s.e.changes().0;
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("two_agents", ms(10.22)));
    assert_eq!(one(&s.look(10.4, &[("f", 2, Some(10.205))]), "f").alert_ms, ms(10.22), "told once");
}

#[test]
fn an_announcement_that_a_correction_no_longer_needs_is_free_for_the_next_change() {
    // The end of a write of Codex, taken for the first change; the holder is heard after that.
    let mut s = Sim::git(C);
    assert_eq!(kind(&s.look(10.35, &[("f", 1, Some(10.33))]), "f"), "unexplained");
    s.wrote(10.42, Some(10.42), "codex", "f");
    s.e.review(ms(10.43));
    s.announce(10.33, "claude", "f");
    s.e.review(ms(10.45));
    let v = s.look(10.5, &[("f", 2, Some(10.42))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("other_announced", true), "Codex wrote a file reserved to Claude");
    // It was not about the first change: that one had its own announcement, heard later. The second change is told as well.
    let mut s = Sim::git(C);
    s.active("claude", 9.0, 10.5);
    s.look(10.1, &[("f", 1, Some(10.0))]);
    s.wrote(10.2, Some(10.2), "codex", "f");
    s.e.review(ms(10.21));
    assert_eq!(kind(&s.e.changes().0, "f"), "other_announced");
    s.announce(9.99, "codex", "f");
    s.e.review(ms(10.22));
    let v = s.look(10.3, &[("f", 2, Some(10.19))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(10.3)));
}

#[test]
fn the_end_of_one_write_uses_up_no_other_announcement() {
    // Claude wrote twice in a few seconds, only the two ends were announced, the second one heard first.
    let mut s = Sim::git(C);
    s.look(10.2, &[("f", 1, Some(10.19))]);
    s.wrote(10.4, Some(10.4), "claude", "f");
    s.e.review(ms(10.41));
    s.wrote(10.3, Some(10.3), "claude", "f");
    s.e.review(ms(10.42));
    let v = s.look(10.6, &[("f", 2, Some(10.38))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("announced_by_holder", false), "each change has its own");
    // The end of a write of the holder explains the first change; Codex had begun just before that, and wrote after it.
    let mut s = Sim::git(C);
    s.active("claude", 10.0, 10.6);
    s.look(10.2, &[("f", 1, Some(10.19))]);
    s.announce(10.28, "codex", "f");
    s.wrote(10.3, Some(10.3), "claude", "f");
    s.e.review(ms(10.42));
    assert_eq!(kind(&s.e.changes().0, "f"), "announced_by_holder");
    let v = s.look(10.6, &[("f", 2, Some(10.35))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("other_announced", true));
}

#[test]
fn two_ends_heard_after_the_reading_still_make_a_pair() {
    // Whether the end of the write of Claude was heard before the file was read or after it, the two agents met.
    for before in [true, false] {
        let mut s = Sim::git(&[]);
        if before {
            s.wrote(10.17, Some(10.17), "claude", "f");
        }
        s.look(10.2, &[("f", 1, Some(10.17))]);
        if !before {
            s.wrote(10.21, Some(10.21), "claude", "f");
            s.e.review(ms(10.22));
        }
        s.wrote(10.3, Some(10.3), "codex", "f");
        s.e.review(ms(10.31));
        let v = s.look(11.0, &[("f", 2, Some(10.29))]);
        assert_eq!((kind(&v, "f").as_str(), one(&v, "f").by.len()), ("two_agents", 2), "heard before: {before}");
    }
}

#[test]
fn a_write_that_was_over_at_the_last_look_is_not_about_what_changed_since() {
    // Codex wrote twice, the second end was heard just after the reading; committed. Then the holder writes alone.
    let mut s = Sim::git(C);
    s.wrote(10.0, Some(10.0), "codex", "f");
    assert_eq!(kind(&s.look(10.2, &[("f", 1, Some(10.19))]), "f"), "other_announced");
    s.wrote(10.21, Some(10.21), "codex", "f");
    s.e.review(ms(10.22));
    assert!(s.look(10.3, &[]).is_empty(), "committed");
    s.wrote(10.4, Some(10.41), "claude", "f");
    let v = s.look(10.5, &[("f", 2, Some(10.41))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("announced_by_holder", false));
    // The same with a file that was already changed at the very first look.
    let mut s = Sim::new(C);
    s.wrote(10.0, Some(10.01), "codex", "f");
    assert_eq!(kind(&s.look(10.1, &[("f", 1, Some(10.0))]), "f"), "known_before");
    s.wrote(10.4, Some(10.41), "claude", "f");
    let v = s.look(10.5, &[("f", 2, Some(10.41))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("announced_by_holder", false));
    // Begun before that look and not known to be over: it may have been written after.
    let mut s = Sim::new(C);
    s.announce(10.09, "codex", "f");
    s.look(10.1, &[("f", 1, Some(9.0))]);
    assert_eq!(kind(&s.look(10.5, &[("f", 2, Some(10.11))]), "f"), "other_announced");
}

#[test]
fn what_was_written_before_the_first_look_is_not_charged_to_the_next_change_in_git_either() {
    // Codex wrote just before the project was read for the first time; the holder writes alone afterwards.
    for holders in [C, &[]] {
        let mut s = Sim::new(holders);
        s.project = Some("atlas".into());
        s.wrote(10.0, Some(10.01), "codex", "f");
        assert_eq!(kind(&s.look(10.1, &[("f", 1, Some(10.0))]), "f"), "known_before");
        s.wrote(10.4, Some(10.41), "claude", "f");
        let v = s.look(10.5, &[("f", 2, Some(10.41))]);
        let c = one(&v, "f");
        assert_eq!((c.alert, &c.by[..]), (false, &["claude".to_string()][..]), "{c:?}");
        // From then on two agents are told as usual.
        s.wrote(11.0, Some(11.01), "codex", "f");
        assert!(one(&s.look(11.1, &[("f", 3, Some(11.01))]), "f").alert);
    }
}

fn changed(n: usize, fp: u64, t: f64) -> Vec<ChangedFile> {
    (0..n).map(|i| ChangedFile { project: Some("atlas".into()), path: format!("f{i}"), fp, date_ms: Some(ms(t)), holder: Some("claude".into()), conflict: false, git_moved: false, was_dirty: false, seen_ms: ms(t) }).collect()
}
fn look_at(e: &mut Engine, t: f64, files: Vec<ChangedFile>) {
    e.round(Round { now: ms(t), files, projects_ok: vec![Some("atlas".into())], absent: vec![] });
}

#[test]
fn recent_judgements_that_cannot_be_corrected_any_more_are_counted_apart() {
    let late = |e: &mut Engine| {
        e.announce(ms(10.0), Some(ms(10.0)), "codex", Some(key(Some("atlas"), "f0")), &[(Some("atlas".into()), Here)]);
        e.review(ms(10.1));
        e.changes().0.iter().any(|c| c.kind == "other_announced")
    };
    for (n, lost, corrected) in [(MAX_RECENT, 0, true), (MAX_RECENT + 1, 1, false), (MAX_RECENT + 30, 30, false)] {
        let mut e = Engine::new();
        look_at(&mut e, 0.0, vec![]);
        look_at(&mut e, 10.0, changed(n, 1, 10.0));
        assert_eq!(e.settled_early(ms(10.0)), lost, "{n}");
        assert_eq!(e.lost(ms(10.0)), 0, "no event was lost: another count");
        assert_eq!(late(&mut e), corrected, "{n}: an end heard late is still for the oldest one, or not any more");
        assert_eq!(e.settled_early(ms(10.0) + 24 * 3_600_000 + 1), 0, "a day later it says nothing more");
    }
    // What announcements do not change is not counted: known at the first look, or old enough to be final.
    let mut e = Engine::new();
    look_at(&mut e, 0.0, changed(MAX_RECENT + 5, 1, 0.0));
    assert_eq!(e.settled_early(ms(0.0)), 0, "first look");
    look_at(&mut e, 0.1, changed(5, 2, 0.1));
    assert_eq!(e.settled_early(ms(0.1)), 0, "those that left were final");
    let mut e = Engine::new();
    look_at(&mut e, 0.0, vec![]);
    look_at(&mut e, 10.0, changed(MAX_RECENT, 1, 10.0));
    look_at(&mut e, 11.5, changed(MAX_RECENT, 2, 11.5));
    assert_eq!(e.settled_early(ms(11.5)), 0, "more than a minute later the first ones had left by themselves");
}

#[test]
fn a_correction_never_goes_below_the_verdict_that_was_there_before() {
    let mut s = Sim::started(C);
    s.announce(5.0, "codex", "f");
    s.look(5.1, &[("f", 1, Some(5.0))]);
    // An hour later the holder writes; its announcement is handled after the look.
    let v = s.look(60.1, &[("f", 2, Some(60.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(60.1)));
    s.announce(59.99, "claude", "f");
    s.e.review(ms(60.2));
    let v = s.e.changes().0;
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("other_announced", ms(5.1)), "as if it had been handled in time");
    // Two changes in a minute, the first one explained late: the second one still counts.
    let mut s = Sim::started(C);
    s.look(10.1, &[("f", 1, Some(10.0))]);
    s.look(10.6, &[("f", 2, Some(10.5))]);
    s.wrote(9.99, Some(10.0), "claude", "f");
    s.e.review(ms(10.7));
    let v = s.e.changes().0;
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert_ms), ("holder_active", 0), "the holder was at work there");
    // And a quiet verdict becomes an alert when the other agent is heard late.
    let mut s = Sim::started(C);
    s.active("claude", 9.0, 10.0);
    assert_eq!(kind(&s.look(10.1, &[("f", 1, Some(10.0))]), "f"), "holder_active");
    s.announce(9.99, "codex", "f");
    s.e.review(ms(10.4));
    let v = s.e.changes().0;
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert, one(&v, "f").alert_ms), ("other_announced", true, ms(10.4)));
}

#[test]
fn a_file_committed_meanwhile_is_not_brought_back_by_a_late_announcement() {
    let mut s = Sim::git(C);
    s.look(10.1, &[("f", 1, Some(10.0))]);
    s.look(10.3, &[]);
    s.announce(9.99, "codex", "f");
    s.e.review(ms(10.4));
    assert!(s.e.changes().0.is_empty());
}

// ---- where the agents were

#[test]
fn an_activity_around_the_place_is_not_an_activity_in_it() {
    let run = |holder: Option<bool>, other: Option<bool>| {
        let mut s = Sim::started(C);
        for (agent, here) in [("claude", holder), ("codex", other)] {
            match here {
                Some(true) => s.active(agent, 5.0, 5.2),
                Some(false) => s.around(agent, 5.0, 5.2),
                None => {}
            }
        }
        let v = s.look(6.0, &[("f", 1, Some(5.5))]);
        let c = one(&v, "f");
        assert_eq!(c.level, 2, "a modified file is never below level 2, and an activity is never a proof");
        assert!(c.by.is_empty(), "nobody is named as the author");
        (c.kind.clone(), c.alert, c.active.clone())
    };
    let q = |k: &str, alert: bool, active: &[&str]| (k.to_string(), alert, active.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    let (here, around) = (Some(true), Some(false));
    assert_eq!(run(here, None), q("holder_active", false, &[]));
    assert_eq!(run(here, here), q("holder_active", false, &["codex"]));
    assert_eq!(run(here, around), q("holder_active", false, &[]));
    assert_eq!(run(around, None), q("holder_indirect", false, &[]));
    assert_eq!(run(around, around), q("holder_indirect", false, &[]));
    assert_eq!(run(around, here), q("unexplained", true, &["codex"]));
    assert_eq!(run(None, here), q("unexplained", true, &["codex"]));
    assert_eq!(run(None, around), q("unexplained", true, &[]));
    assert_eq!(run(None, None), q("unexplained", true, &[]));
}

#[test]
fn a_proof_goes_before_any_activity_and_a_doubt_stays_until_something_worse() {
    let mut s = Sim::started(C);
    s.around("claude", 5.0, 5.2);
    s.active("codex", 5.0, 5.2);
    s.announce(5.4, "claude", "f");
    assert_eq!(kind(&s.look(6.0, &[("f", 1, Some(5.5))]), "f"), "announced_by_holder");
    s.around("claude", 20.0, 20.0);
    assert_eq!(kind(&s.look(20.1, &[("f", 2, Some(20.0))]), "f"), "holder_indirect");
    s.announce(30.0, "claude", "f");
    let v = s.look(30.1, &[("f", 3, Some(30.0))]);
    assert_eq!((kind(&v, "f").as_str(), one(&v, "f").alert), ("holder_indirect", false), "the doubt about the write before is still there");
    s.around("claude", 40.0, 40.0);
    s.announce(40.0, "codex", "f");
    assert_eq!(kind(&s.look(40.1, &[("f", 4, Some(40.0))]), "f"), "other_announced");
}

// ---- bounded

#[test]
fn thousands_of_events_stay_bounded_the_loss_is_told_and_all_is_well_a_day_later() {
    let t = std::time::Instant::now();
    let mut s = Sim::started(C);
    for i in 0..60_000 {
        s.announce(1.0 + i as f64 / 1_000.0, if i % 2 == 0 { "claude" } else { "codex" }, &format!("x{i}"));
    }
    for i in 0..20_000 {
        s.e.add_activity("claude", &Some(format!("p{i}")), Here, ms(62.0), ms(62.0));
    }
    assert_eq!(s.e.announced().len(), 5_000);
    assert_eq!(s.e.lost(ms(62.0)), 55_000 + 15_002, "the announcements also showed each agent at work, once");
    assert!(t.elapsed().as_secs() < 20, "no costly clean-up: {:?}", t.elapsed());
    // What is kept is the most recent: judged as usual.
    s.announce(63.0, "codex", "f");
    assert_eq!(kind(&s.look(63.1, &[("f", 1, Some(63.0))]), "f"), "other_announced");
    // A quiet day later nothing is missing any more, and the count starts from zero.
    let day = 63.0 + 24.0 * 60.0 + 1.0;
    s.look(day, &[("f", 1, Some(63.0))]);
    assert_eq!((s.e.lost(ms(day)), s.e.announced().len()), (0, 0));
    s.e.forget(3, ms(day));
    assert_eq!(s.e.lost(ms(day)), 3);
}

#[test]
fn close_activities_are_one_and_nothing_is_lost_by_it() {
    // One event a minute for ten hours, in the same place: far below the bound, and every moment is still covered.
    let mut s = Sim::started(C);
    for i in 0..600 {
        s.active("claude", i as f64, i as f64);
    }
    for i in 0..4_999 {
        s.e.add_activity("codex", &Some(format!("p{i}")), Here, ms(600.0), ms(600.0));
    }
    assert_eq!(s.e.lost(ms(601.0)), 0);
    assert_eq!(kind(&s.look(601.0, &[("f", 1, Some(0.5))]), "f"), "holder_active");
}

#[test]
fn more_changes_at_once_than_can_be_corrected_later_stay_judged() {
    let mut s = Sim::git(C);
    let names: Vec<String> = (0..2_500).map(|i| format!("n{i}")).collect();
    for n in &names {
        s.holders.insert(n.clone(), "claude".into());
    }
    let files: Vec<(&str, u64, Option<f64>)> = names.iter().map(|n| (n.as_str(), 1, Some(5.0))).collect();
    s.look(5.1, &files);
    for n in ["n0", "n2499"] {
        s.wrote(4.99, Some(5.0), "claude", n);
    }
    s.e.review(ms(5.2));
    let (v, total) = s.e.changes();
    assert_eq!((v.len(), total), (200, 2_500), "the page gets 200 of them and the number of all");
}

#[test]
fn the_date_of_a_file_may_be_a_tick_before_the_command_that_wrote_it() {
    // Windows dates files with a clock that moves every 16 ms or so: the event received first can bear the later time.
    let run = |ahead: i64| {
        let mut e = Engine::new();
        let at = Some("atlas".to_string());
        let look = |now: i64, files: Vec<ChangedFile>, e: &mut Engine| e.round(Round { now, files, projects_ok: vec![at.clone()], absent: vec![] });
        look(0, vec![], &mut e);
        e.add_activity("claude", &at, Around, 1_000_000, 1_000_000);
        e.add_activity("codex", &at, Here, 1_000_000 + ahead, 1_000_000 + ahead);
        look(1_020_000, vec![ChangedFile { project: at.clone(), path: "f".into(), fp: 1, date_ms: Some(1_000_000), holder: Some("claude".into()), conflict: false, git_moved: false, was_dirty: false, seen_ms: 0 }], &mut e);
        let c = e.changes().0.remove(0);
        (c.kind, c.alert, c.active)
    };
    let seen = |kind: &str, alert, who: &[&str]| (kind.to_string(), alert, who.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    for ahead in [0, 1, 16, 50] {
        assert_eq!(run(ahead), seen("unexplained", true, &["codex"]), "{ahead} ms");
    }
    assert_eq!(run(1_000), seen("holder_indirect", false, &[]), "a command begun a second later wrote nothing");
}
