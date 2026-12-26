//! Tests of `coord_papers.rs`: a child of `coord::tests`. Made-up documents in a temporary folder only, and a made-up Recycle Bin.
use super::*;
use crate::coord::papers::{Outcome, Ticked};
use std::cell::RefCell;

const T0: i64 = 1_798_300_000_000;

fn tasks(id: &str, status: &str) -> String {
    format!("# {id} | Lots\n<!-- mission id=\"{id}\" status=\"{status}\" owner=\"claude\" title=\"T\" updated=\"2026-12-26T10:00+01:00\" -->\n")
}
fn put(p: PathBuf, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}
/// A mission in the root, with the documents of a finished work.
fn mission(e: &Env, id: &str, status: &str) -> PathBuf {
    let d = e.root.join(id);
    put(d.join("TASKS.md"), &tasks(id, status));
    for n in ["REGLES.md", "MISSION-CODEX.md", "RETOUR-CODEX.md", "BILAN.md", "REPRISE.md"] {
        put(d.join(n), &format!("# {id} {n}\n"));
    }
    put(d.join("LOCKS.json"), "{}");
    put(d.join("livrable.png"), "a result the app knows nothing of");
    d
}
/// The app after one reading, and the key of a mission.
fn seen(e: &Env, id: &str) -> (Coord, String) {
    let c = coord(e, settings(e));
    c.0.st().open_until = i64::MAX;
    let k = key(&c, id);
    (c, k)
}
fn key(c: &Coord, id: &str) -> String {
    step(c, T0).body.folders.iter().find(|f| f.info.id == id).unwrap_or_else(|| panic!("no {id}")).key.clone()
}
fn ticks(c: &Coord, key: &str, names: &[&str]) -> Vec<Ticked> {
    let l = c.papers(key).unwrap().list;
    names.iter().map(|n| Ticked { name: n.to_string(), stamp: l.iter().find(|p| p.name == *n).and_then(|p| p.stamp.clone()).unwrap_or_default() }).collect()
}
fn said(o: &[Outcome]) -> Vec<(&str, &str)> {
    o.iter().map(|x| (x.name.as_str(), x.result)).collect()
}
/// A Recycle Bin made of a list: the file is moved beside, never lost.
fn bin(e: &Env) -> impl Fn(&Path) -> Result<(), &'static str> + '_ {
    let to = e.tmp.path().join("bin");
    fs::create_dir_all(&to).unwrap();
    move |p| fs::rename(p, to.join(p.file_name().unwrap())).map_err(|_| "in_use")
}
fn no_bin(_: &Path) -> Result<(), &'static str> {
    panic!("nothing may leave")
}

#[test]
fn a_takeover_is_created_once_and_never_over_a_file() {
    let e = env();
    let d = mission(&e, "HUB-1", "in_progress");
    let (c, k) = seen(&e, "HUB-1");
    assert_eq!(c.write_resume(&k, "REPRISE-GEMINI.md", "# Reprise été\n"), Ok(()));
    assert_eq!(fs::read_to_string(d.join("REPRISE-GEMINI.md")).unwrap(), "# Reprise été\n");
    let before = hashes(&d);
    for n in ["REPRISE-GEMINI.md", "REPRISE.md"] {
        assert_eq!(c.write_resume(&k, n, "other"), Err("exists"));
    }
    for n in ["TASKS.md", "RETOUR-CODEX.md", "..\\REPRISE.md", "REPRISE-..\\X.md", "x.md", "", "CLAUDE.md"] {
        assert_eq!(c.write_resume(&k, n, "other"), Err("refused"), "{n}");
    }
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "  \n"), Err("refused"));
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", &"x".repeat(70_000)), Err("too_big"));
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "password: hunter22"), Err("secret"));
    assert_eq!(c.write_resume("nope", "REPRISE-MUSE.md", "x"), Err("gone"));
    assert_eq!(before, hashes(&d));
}

#[test]
fn a_finished_mission_is_not_taken_over_even_when_the_page_is_late() {
    let e = env();
    let d = mission(&e, "HUB-1", "in_progress");
    let (c, k) = seen(&e, "HUB-1");
    put(d.join("TASKS.md"), &tasks("HUB-1", "completed"));
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "x"), Err("closed"));
    assert!(!d.join("REPRISE-MUSE.md").exists());
}

#[test]
fn nothing_is_written_in_a_folder_that_git_would_take_along() {
    let e = env();
    let p = e.tmp.path().join("Projet");
    put(p.join("AI-Coordination/TASKS.md"), &tasks("HUB-1", "in_progress"));
    let git = |a: &[&str]| assert!(Command::new("git").args(a).current_dir(&p).output().unwrap().status.success());
    git(&["init", "-q"]);
    let mut s = settings(&e);
    s["projects"] = serde_json::json!([{ "id": "p0", "label": "P", "path": p.to_string_lossy(), "prefixes": [], "private": false }]);
    let c = coord(&e, s);
    c.0.st().open_until = i64::MAX;
    let k = key(&c, "HUB-1");
    assert_eq!(c.write_resume(&k, "REPRISE.md", "x"), Err("exposed"));
    put(p.join(".git/info/exclude"), "/AI-Coordination/\n");
    assert_eq!(c.write_resume(&k, "REPRISE.md", "x"), Ok(()));
}

#[test]
fn an_open_mission_has_nothing_to_tidy() {
    let e = env();
    for (n, status) in ["in_progress", "waiting_review", "waiting_approval", "blocked", "planned", "ready", "nonsense"].iter().enumerate() {
        let id = format!("HUB-{n}");
        let d = mission(&e, &id, status);
        let (c, k) = seen(&e, &id);
        assert_eq!(c.papers(&k), Err("open"), "{status}");
        assert_eq!(c.tidy(&k, &[Ticked { name: "REPRISE.md".into(), stamp: String::new() }], &no_bin), Err("open"));
        assert!(d.join("REPRISE.md").exists());
    }
}

#[test]
fn the_list_says_what_would_stay_and_why_and_touches_nothing() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    let before = hashes(&d);
    let (c, k) = seen(&e, "HUB-1");
    let p = c.papers(&k).unwrap();
    assert_eq!(p.others, 1);
    let got: Vec<(&str, bool, &str, bool)> = p.list.iter().map(|x| (x.name.as_str(), x.keep, x.why, x.locked)).collect();
    assert_eq!(got, [("BILAN.md", true, "result", false), ("LOCKS.json", false, "locks", false), ("MISSION-CODEX.md", false, "orders", false), ("REGLES.md", true, "rules", false),
        ("REPRISE.md", false, "resume", false), ("RETOUR-CODEX.md", false, "report", false), ("TASKS.md", true, "state", false)]);
    assert!(p.list.iter().all(|x| x.path == d.join(&x.name).to_string_lossy() && x.stamp.is_some() && x.size > 0));
    assert_eq!(before, hashes(&d));
    // Without a summary, the reports are all that is left of the work.
    fs::remove_file(d.join("BILAN.md")).unwrap();
    assert!(c.papers(&k).unwrap().list.iter().any(|x| x.name == "RETOUR-CODEX.md" && x.keep && x.why == "only"));
}

#[test]
fn only_what_is_ticked_leaves_and_the_folder_stays() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    let (c, k) = seen(&e, "HUB-1");
    let t = ticks(&c, &k, &["REPRISE.md", "MISSION-CODEX.md"]);
    assert_eq!(said(&c.tidy(&k, &t, &bin(&e)).unwrap()), [("REPRISE.md", "done"), ("MISSION-CODEX.md", "done")]);
    let mut left: Vec<String> = fs::read_dir(&d).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["BILAN.md", "LOCKS.json", "REGLES.md", "RETOUR-CODEX.md", "TASKS.md", "livrable.png"]);
    assert_eq!(fs::read_dir(e.tmp.path().join("bin")).unwrap().count(), 2);
    assert_eq!(said(&c.tidy(&k, &t, &no_bin).unwrap()), [("REPRISE.md", "gone"), ("MISSION-CODEX.md", "gone")]);
}

#[test]
fn a_file_changed_since_the_list_stays_and_so_does_what_was_never_listed() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    let (c, k) = seen(&e, "HUB-1");
    let mut t = ticks(&c, &k, &["REPRISE.md", "LOCKS.json"]);
    // Same size, and the date put back: only the content tells.
    let was = fs::metadata(d.join("LOCKS.json")).unwrap().modified().unwrap();
    fs::write(d.join("LOCKS.json"), "[]").unwrap();
    fs::File::options().write(true).open(d.join("LOCKS.json")).unwrap().set_modified(was).unwrap();
    fs::write(d.join("REPRISE.md"), "# more\n").unwrap();
    t.extend(["livrable.png", "..\\HUB-1\\BILAN.md", "MISSION-MUSE.md"].map(|n| Ticked { name: n.into(), stamp: String::new() }));
    t.push(Ticked { name: "BILAN.md".into(), stamp: String::new() });
    assert_eq!(said(&c.tidy(&k, &t, &no_bin).unwrap()), [("REPRISE.md", "changed"), ("LOCKS.json", "changed"), ("livrable.png", "refused"), ("..\\HUB-1\\BILAN.md", "refused"), ("MISSION-MUSE.md", "gone"), ("BILAN.md", "changed")]);
    assert_eq!(c.tidy(&k, &[], &no_bin), Err("refused"));
}

#[test]
fn a_mission_opened_again_since_the_list_keeps_everything() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    let (c, k) = seen(&e, "HUB-1");
    let t = ticks(&c, &k, &["REPRISE.md"]);
    put(d.join("TASKS.md"), &tasks("HUB-1", "in_progress"));
    assert_eq!(c.tidy(&k, &t, &no_bin), Err("open"));
}

#[test]
fn what_another_mission_uses_cannot_be_ticked() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    put(e.root.join("HUB-2/TASKS.md"), &format!("{}Lire `{}`.\n", tasks("HUB-2", "in_progress"), d.join("MISSION-CODEX.md").display()));
    put(e.root.join("TASKS.md"), &format!("- HUB-1 : lis {}\n", d.join("RETOUR-CODEX.md").display()));
    let (c, k) = seen(&e, "HUB-1");
    let l = c.papers(&k).unwrap().list;
    let of = |n: &str| l.iter().find(|p| p.name == n).map(|p| (p.keep, p.why, p.locked)).unwrap();
    assert_eq!((of("MISSION-CODEX.md"), of("RETOUR-CODEX.md"), of("REPRISE.md")), ((true, "used", true), (true, "named", false), (false, "resume", false)));
    let t = ticks(&c, &k, &["MISSION-CODEX.md"]);
    assert_eq!(said(&c.tidy(&k, &t, &no_bin).unwrap()), [("MISSION-CODEX.md", "locked")]);
}

#[test]
fn documents_shared_by_several_missions_all_stay() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    put(d.join("TASKS.md"), &format!("{}{}", tasks("HUB-1", "completed"), tasks("HUB-2", "in_progress")));
    let (c, k) = seen(&e, "HUB-1");
    assert!(c.papers(&k).unwrap().list.iter().all(|p| p.locked && p.why == "shared"));
}

#[cfg(windows)]
#[test]
fn a_folder_or_a_file_that_became_a_link_is_refused() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    let (c, k) = seen(&e, "HUB-1");
    let t = ticks(&c, &k, &["REPRISE.md"]);
    let real = e.tmp.path().join("moved");
    fs::rename(&d, &real).unwrap();
    assert!(Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&d).arg(&real).output().unwrap().status.success());
    assert_eq!(c.tidy(&k, &t, &no_bin), Err("refused"));
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "x"), Err("refused"));
    assert!(real.join("REPRISE.md").exists() && !real.join("REPRISE-MUSE.md").exists());
}

#[test]
fn a_full_or_missing_bin_is_told_and_the_file_stays() {
    let e = env();
    let d = mission(&e, "HUB-1", "cancelled");
    let (c, k) = seen(&e, "HUB-1");
    let t = ticks(&c, &k, &["REPRISE.md", "LOCKS.json"]);
    let calls = RefCell::new(0);
    let r = c.tidy(&k, &t, &|_| { *calls.borrow_mut() += 1; Err("no_bin") }).unwrap();
    assert_eq!((said(&r), *calls.borrow()), (vec![("REPRISE.md", "no_bin"), ("LOCKS.json", "no_bin")], 2));
    assert!(d.join("REPRISE.md").exists());
}

#[test]
fn what_is_used_by_a_folder_the_view_does_not_show_or_by_a_short_path_stays() {
    let e = env();
    mission(&e, "HUB-1", "completed");
    // No mission line there: no card, but a text that still sends the reader here.
    put(e.root.join("notes/RETOUR-MUSE.md"), "Suite de `..\\HUB-1\\MISSION-CODEX.md`.\n");
    for i in 0..70 {
        fs::create_dir_all(e.root.join(format!("a{i:02}"))).unwrap();
    }
    put(e.root.join("zz/REGLES.md"), "Voir HUB-1/RETOUR-CODEX.md\n");
    let (c, k) = seen(&e, "HUB-1");
    let l = c.papers(&k).unwrap().list;
    let of = |n: &str| l.iter().find(|p| p.name == n).map(|p| (p.why, p.locked)).unwrap();
    assert_eq!((of("MISSION-CODEX.md"), of("RETOUR-CODEX.md"), of("REPRISE.md")), (("used", true), ("used", true), ("resume", false)));
}

#[test]
fn a_report_of_another_mission_a_live_reservation_and_an_empty_summary_are_not_suggested() {
    let e = env();
    let d = mission(&e, "HUB-1", "completed");
    put(d.join("RETOUR-MUSE.md"), "# HUB-2\n<!-- report mission=\"HUB-2\" agent=\"muse\" status=\"delivered\" updated=\"2026-12-26T10:00+01:00\" -->\n");
    put(d.join("LOCKS.json"), r#"{ "mode": "manual", "Codex": ["src/"] }"#);
    put(d.join("BILAN.md"), "");
    let (c, k) = seen(&e, "HUB-1");
    let l = c.papers(&k).unwrap().list;
    let of = |n: &str| l.iter().find(|p| p.name == n).map(|p| (p.keep, p.why, p.locked)).unwrap();
    assert_eq!((of("RETOUR-MUSE.md"), of("LOCKS.json"), of("RETOUR-CODEX.md")), ((true, "shared", true), (true, "reserved", false), (true, "only", false)));
}

#[test]
fn a_mission_of_the_root_is_not_written_where_git_would_take_it_and_a_doubt_counts() {
    let e = env();
    let d = mission(&e, "HUB-1", "in_progress");
    let (c, k) = seen(&e, "HUB-1");
    fs::create_dir_all(e.root.join(".git")).unwrap(); // not a repository git understands
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "x"), Err("exposed"));
    fs::remove_dir(e.root.join(".git")).unwrap();
    assert!(Command::new("git").args(["init", "-q"]).current_dir(&e.root).output().unwrap().status.success());
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "x"), Err("exposed"));
    put(e.root.join(".git/info/exclude"), "/HUB-1/\n");
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", "x"), Ok(()));
    assert!(d.join("REPRISE-MUSE.md").exists());
}

#[test]
fn a_long_folder_name_is_not_a_secret() {
    let e = env();
    let id = "HUB-1";
    let long = e.root.join("refonte-complete-du-moteur-de-conversion-2026");
    fs::rename(mission(&e, id, "in_progress"), &long).unwrap();
    let (c, k) = seen(&e, id);
    assert_eq!(c.write_resume(&k, "REPRISE-MUSE.md", &format!("- {}\\TASKS.md\n", long.display())), Ok(()));
}
