//! Tests of `coord_folders.rs`: a child of `coord::tests`, for its helpers. Made-up projects in a temporary folder only.
use super::*;
use memcore_core::coord::folder::Coordination;

const T0: i64 = 1_798_300_000_000;
const TASKS: &str = "# HUB-1 | Lots\n<!-- mission id=\"HUB-1\" status=\"in_progress\" owner=\"claude\" title=\"Refonte\" updated=\"2026-12-26T10:00+01:00\" -->\n\n| Lot | Responsable | Résultat | Fichiers | État |\n|---|---|---|---|---|\n| 1 | Codex | Moteur | a | Validée |\n| 2 | Claude | Tests | b | En cours |\n";

fn put(p: PathBuf, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}
/// A project folder with a space and an accent, and its coordination in `sub` ("" = right in `AI-Coordination`).
fn project(e: &Env, name: &str, sub: &str) -> PathBuf {
    let d = e.tmp.path().join(name);
    put(d.join("AI-Coordination").join(sub).join("TASKS.md"), TASKS);
    put(d.join("AI-Coordination").join(sub).join("MISSION-CODEX.md"), "Read `D:\\Demo\\x` and write to a@unit.example.");
    d
}
fn on(e: &Env, dirs: &[&PathBuf]) -> Coord {
    let mut s = settings(e);
    s["projects"] = dirs.iter().enumerate().map(|(i, d)| serde_json::json!({ "id": format!("p{i}"), "label": format!("P{i}"), "path": d.to_string_lossy(), "prefixes": [], "private": false })).collect();
    let c = coord(e, s);
    c.0.st().open_until = i64::MAX;
    c
}
/// Rounds of one worker, so that what it remembers is tested too.
fn round(w: &mut Worker, c: &Coord, now: i64) -> Snapshot {
    w.last_docs = 0;
    w.step(0, now);
    let st = c.0.st();
    c.0.snapshot(&st, now)
}
fn infos(s: &Snapshot) -> Vec<&Coordination> {
    s.body.folders.iter().map(|f| &f.info).collect()
}

#[test]
fn several_projects_and_missions_are_read_and_left_untouched() {
    let e = env();
    let a = project(&e, "Projet démo été", "");
    put(a.join("AI-Coordination/HUB-2/TASKS.md"), &TASKS.replace("HUB-1", "HUB-2"));
    put(a.join("AI-Coordination/notes/readme.md"), "nothing");
    put(a.join("AI-Coordination/private notes.md"), "never listed");
    let b = project(&e, "Second", "HUB-3");
    put(e.root.join("OLD-1/MISSION.md"), &TASKS.replace("HUB-1", "OLD-1"));
    let before = hashes(&a.join("AI-Coordination"));
    let c = on(&e, &[&a, &b]);
    let s = step(&c, T0);
    let mut got: Vec<(Option<&str>, &str, &str)> = s.body.folders.iter().map(|f| (f.project.as_deref(), f.sub.as_str(), f.info.id.as_str())).collect();
    got.sort();
    assert_eq!(got, [(None, "OLD-1", "OLD-1"), (Some("p0"), "AI-Coordination", "HUB-1"), (Some("p0"), r"AI-Coordination\HUB-2", "HUB-2"), (Some("p1"), r"AI-Coordination\HUB-3", "HUB-1")]);
    let f = s.body.folders.iter().find(|f| f.sub == "AI-Coordination").unwrap();
    assert_eq!(f.files.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["MISSION-CODEX.md", "TASKS.md"]);
    assert_eq!(f.info.progress.as_ref().unwrap().percent, 50);
    assert_eq!(before, hashes(&a.join("AI-Coordination")));
    // No full path in what is sent, apart from the settings the page already has.
    assert!(!serde_json::to_string(&s.body).unwrap().contains(&*e.tmp.path().file_name().unwrap().to_string_lossy()));
}

#[test]
fn a_project_that_was_not_added_is_never_read() {
    let e = env();
    let other = project(&e, "Elsewhere", "");
    put(e.root.join("A-1/MISSION.md"), &format!("- Projet : Elsewhere, `{}`\n{}", other.display(), TASKS.replace("HUB-1", "A-1")));
    let c = on(&e, &[]);
    let s = step(&c, T0);
    assert_eq!(infos(&s).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["A-1"]);
    assert_eq!(s.body.folders[0].project, None);
}

#[test]
fn links_and_forbidden_folders_are_not_followed() {
    let e = env();
    let secret = denied_dir(&e);
    put(secret.join("AI-Coordination/TASKS.md"), TASKS);
    let outside = project(&e, "Outside", "");
    let linked = e.tmp.path().join("Linked");
    fs::create_dir_all(&linked).unwrap();
    let inner = project(&e, "Inner", "");
    let join = |link: PathBuf, to: PathBuf| {
        let ok = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&to).stdout(Stdio::null()).status().unwrap().success();
        assert!(ok);
    };
    join(linked.join("AI-Coordination"), outside.join("AI-Coordination"));
    join(inner.join("AI-Coordination").join("OUT"), outside.join("AI-Coordination"));
    let c = on(&e, &[&secret, &linked, &inner]);
    let s = step(&c, T0);
    assert_eq!(s.body.folders.iter().map(|f| f.project.as_deref().unwrap()).collect::<Vec<_>>(), ["p2"]);
    let states: Vec<&str> = s.body.places.iter().map(|p| p.state).collect();
    assert_eq!(states, ["ok", "refused", "refused", "ok"]);
}

#[test]
fn a_change_is_seen_and_a_document_being_rewritten_keeps_the_last_reading() {
    let e = env();
    let a = project(&e, "A", "");
    let c = on(&e, &[&a]);
    let mut w = Worker::new(c.0.clone());
    let file = a.join("AI-Coordination/TASKS.md");
    assert_eq!(infos(&round(&mut w, &c, T0))[0].progress.as_ref().unwrap().done, 1);
    put(file.clone(), &TASKS.replace("En cours", "Validée"));
    let s = round(&mut w, &c, T0 + 2000);
    assert_eq!(infos(&s)[0].progress.as_ref().unwrap().done, 2);
    // Half a document: the last good reading stays for one round, then the new one is believed.
    put(file.clone(), "# HUB-1 | Lots\n<!-- mission id=\"HUB-1\" status=\"in_progress\" updated=\"2026-12-26\" -->\n");
    assert_eq!(infos(&round(&mut w, &c, T0 + 4000))[0].lots.len(), 2);
    assert_eq!(infos(&round(&mut w, &c, T0 + 6000))[0].lots.len(), 0);
    fs::remove_dir_all(a.join("AI-Coordination")).unwrap();
    let s = round(&mut w, &c, T0 + 8000);
    assert!(s.body.folders.is_empty());
    assert_eq!(s.body.places[1].state, "none");
}

#[test]
fn a_quiet_round_changes_nothing_and_a_closed_view_reads_nothing() {
    let e = env();
    let a = project(&e, "A", "");
    let c = on(&e, &[&a]);
    let mut w = Worker::new(c.0.clone());
    let one = round(&mut w, &c, T0).revision;
    assert_eq!(round(&mut w, &c, T0 + 2000).revision, one);
    c.0.st().open_until = 0;
    put(a.join("AI-Coordination/NEW-1/TASKS.md"), TASKS);
    assert_eq!(round(&mut w, &c, T0 + 4000).body.folders.len(), 1);
}

#[test]
fn a_document_too_big_is_told_and_the_others_are_read() {
    let e = env();
    let a = project(&e, "A", "");
    put(a.join("AI-Coordination/RETOUR-CODEX.md"), &"x".repeat(MAX_DOC as usize + 1));
    let c = on(&e, &[&a]);
    let s = step(&c, T0);
    let f = &s.body.folders[0];
    assert_eq!(f.files.iter().find(|x| x.name == "RETOUR-CODEX.md").unwrap().state, "too_big");
    assert_eq!(f.info.id, "HUB-1");
    assert_eq!(c.document(&f.key, "RETOUR-CODEX.md"), Err("too_big"));
}

#[test]
fn a_document_is_given_by_its_key_and_never_by_a_path() {
    let e = env();
    let a = project(&e, "Projet démo été", "HUB-1");
    put(a.join("AI-Coordination/HUB-1/other.txt"), "no");
    put(a.join("secret.md"), "no");
    let c = on(&e, &[&a]);
    let s = step(&c, T0);
    let key = s.body.folders[0].key.clone();
    let d = c.document(&key, "MISSION-CODEX.md").unwrap();
    assert!(d.text.starts_with("Read"));
    assert_eq!(d.found.iter().map(|f| f.kind).collect::<Vec<_>>(), ["email", "path"]);
    for bad in ["other.txt", r"..\..\secret.md", "../TASKS.md", "", r"C:\Windows\win.ini"] {
        assert_eq!(c.document(&key, bad), Err("refused"), "{bad}");
    }
    assert_eq!(c.document("nope", "TASKS.md"), Err("gone"));
    assert_eq!(c.document(&key, "BILAN.md"), Err("gone"));
    assert!(c.place_of(&key, None).unwrap().ends_with("HUB-1"));
    assert_eq!(c.place_of(&key, Some("BILAN.md")), Err("gone"));
    // Switched off: nothing is read any more, even with a key that was good.
    c.0.st().settings.enabled = false;
    assert_eq!(c.document(&key, "TASKS.md"), Err("refused"));
}

#[test]
fn a_folder_that_would_leave_with_the_project_is_told() {
    let e = env();
    let a = repo(&e, "Repo");
    put(a.join("AI-Coordination/TASKS.md"), TASKS);
    let c = on(&e, &[&a]);
    assert_eq!(step(&c, T0).body.places[1].exposed, Some(true));
    fs::write(a.join(".git/info/exclude"), "/AI-Coordination/\n").unwrap();
    assert_eq!(step(&c, T0).body.places[1].exposed, Some(false));
    let plain = project(&e, "Plain", "");
    let c = on(&e, &[&plain]);
    assert_eq!(step(&c, T0).body.places[1].exposed, None);
}

/// 20 projects of 5 missions: the first round and a quiet one stay short. Printed with `--nocapture`.
#[test]
fn twenty_projects_stay_cheap() {
    let e = env();
    let dirs: Vec<PathBuf> = (0..20).map(|i| {
        let d = e.tmp.path().join(format!("N{i}"));
        for m in 0..5 {
            for f in ["TASKS.md", "REGLES.md", "MISSION-CODEX.md", "RETOUR-CODEX.md"] {
                put(d.join(format!("AI-Coordination/M-{m}/{f}")), &TASKS.replace("HUB-1", &format!("M-{m}")));
            }
        }
        d
    }).collect();
    let c = on(&e, &dirs.iter().collect::<Vec<_>>());
    let mut w = Worker::new(c.0.clone());
    let t = Instant::now();
    assert_eq!(round(&mut w, &c, T0).body.folders.len(), 100);
    let first = t.elapsed();
    let t = Instant::now();
    round(&mut w, &c, T0 + 2000);
    let quiet = t.elapsed();
    println!("100 missions: first round {first:?}, quiet round {quiet:?}");
    assert!(quiet < Duration::from_secs(2), "{quiet:?}");
}
