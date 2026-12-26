//! Tests of the alerts, disk side: a child of `coord::tests`, for its helpers. Made-up documents in a temporary folder only.
use super::*;

const T0: i64 = 1_798_300_000_000;
const MIN: i64 = 60_000;

fn mission(e: &Env, id: &str, status: &str) {
    let d = e.root.join(id);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("TASKS.md"), format!("<!-- mission id=\"{id}\" status=\"{status}\" owner=\"claude\" title=\"T\" updated=\"2026-12-26T10:00+01:00\" -->\n")).unwrap();
}
fn on(e: &Env, alerts: Value) -> Coord {
    let mut s = settings(e);
    s["alerts"] = alerts;
    coord(e, s)
}
fn round(w: &mut Worker, c: &Coord, now: i64) -> Snapshot {
    w.step(0, now);
    let st = c.0.st();
    c.0.snapshot(&st, now)
}
fn kinds(s: &Snapshot) -> Vec<&'static str> {
    s.body.alerts.iter().map(|a| a.kind).collect()
}
fn news(e: &Env) -> Vec<News> {
    std::mem::take(&mut *e.count.1.lock().unwrap())
}

#[test]
fn a_closed_view_reads_nothing_until_alerts_are_asked_for() {
    let e = env();
    mission(&e, "HUB-1", "blocked");
    let c = on(&e, serde_json::json!({ "enabled": false }));
    let mut w = Worker::new(c.0.clone());
    for n in 0..5 {
        assert!(round(&mut w, &c, T0 + n * MIN).body.folders.is_empty());
    }
    assert!(!c.0.journal_file().exists() && news(&e).is_empty());
}

#[test]
fn a_closed_view_with_alerts_looks_each_minute_and_tells_what_is_new_once() {
    let e = env();
    mission(&e, "HUB-1", "blocked");
    let c = on(&e, serde_json::json!({ "enabled": true }));
    let mut w = Worker::new(c.0.clone());
    assert!(round(&mut w, &c, T0).body.folders.is_empty(), "the windows are still opening");
    let s = round(&mut w, &c, T0 + 20_000);
    assert_eq!((kinds(&s), s.status), (vec!["blocked"], "starting"));
    assert!(news(&e).is_empty(), "it was there before");
    mission(&e, "HUB-2", "waiting_approval");
    round(&mut w, &c, T0 + 40_000);
    assert!(news(&e).is_empty(), "not looked at yet");
    let s = round(&mut w, &c, T0 + 90_000);
    let n = news(&e);
    assert_eq!((kinds(&s), n.len(), n[0].kind, n[0].mission.as_str()), (vec!["decision", "blocked"], 1, "decision", "HUB-2"));
    round(&mut w, &c, T0 + 160_000);
    assert!(news(&e).is_empty());
    // After a restart of the app.
    let mut w = Worker::new(Coord::new(e.live.clone()).0.clone());
    w.sh.st().settings = c.0.st().settings.clone();
    w.step(0, T0 + 200_000);
    w.step(0, T0 + 230_000);
    assert!(news(&e).is_empty());
}

#[test]
fn a_muted_kind_is_listed_and_not_told() {
    let e = env();
    let c = on(&e, serde_json::json!({ "enabled": true, "muted": ["blocked", "made-up"], "days": 0 }));
    let kept = c.0.st().settings.alerts.clone();
    assert_eq!((kept.muted, kept.days), (vec!["blocked".to_string()], 1));
    let mut w = Worker::new(c.0.clone());
    round(&mut w, &c, T0);
    round(&mut w, &c, T0 + MIN);
    mission(&e, "HUB-1", "blocked");
    let s = round(&mut w, &c, T0 + 2 * MIN);
    assert_eq!((kinds(&s), news(&e).len()), (vec!["blocked"], 0));
}

#[test]
fn a_private_project_gives_no_name_to_a_notification() {
    let e = env();
    let d = e.tmp.path().join("Hidden thing");
    fs::create_dir_all(d.join("AI-Coordination")).unwrap();
    let mut s = settings(&e);
    s["alerts"] = serde_json::json!({ "enabled": true });
    s["projects"] = serde_json::json!([{ "label": "Hidden thing", "path": d.to_string_lossy(), "prefixes": [], "private": true }]);
    let c = coord(&e, s);
    let mut w = Worker::new(c.0.clone());
    round(&mut w, &c, T0);
    round(&mut w, &c, T0 + MIN);
    fs::write(d.join("AI-Coordination/TASKS.md"), "<!-- mission id=\"SECRET-1\" status=\"blocked\" owner=\"claude\" title=\"T\" -->\n").unwrap();
    round(&mut w, &c, T0 + 2 * MIN);
    let n = news(&e);
    assert_eq!(n.len(), 1);
    let text = serde_json::to_string(&n).unwrap();
    assert!(n[0].private && !text.contains("SECRET") && !text.contains("Hidden") && !text.contains("laude"), "{text}");
}

#[test]
fn an_alert_marked_as_seen_stays_so_and_the_documents_are_untouched() {
    let e = env();
    mission(&e, "HUB-1", "blocked");
    let c = on(&e, serde_json::json!({}));
    c.0.st().open_until = i64::MAX;
    let mut w = Worker::new(c.0.clone());
    let s = round(&mut w, &c, T0);
    let (before, id) = (hashes(&e.root.join("HUB-1")), s.body.alerts[0].id.clone());
    assert!(!s.body.alerts[0].seen);
    let s = c.mark(&[id.clone(), "../../x".into()], true);
    assert!(s.body.alerts[0].seen);
    w.last_docs = 0;
    assert!(round(&mut w, &c, T0 + MIN).body.alerts[0].seen);
    assert!(load_journal(&c.0.journal_file()).seen.contains(&id));
    let text = fs::read_to_string(c.0.journal_file()).unwrap();
    assert!(!text.contains("../../x"));
    assert!(!c.mark(&[id], false).body.alerts[0].seen);
    assert_eq!(hashes(&e.root.join("HUB-1")), before);
}

#[test]
fn a_damaged_journal_starts_again_and_old_settings_stay_valid() {
    let e = env();
    let p = e.tmp.path().join("j.json");
    for bad in ["", "{", "[1]", "{\"known\":3}"] {
        fs::write(&p, bad).unwrap();
        assert_eq!(load_journal(&p), Journal::default());
    }
    let f = e.tmp.path().join("coordination.json");
    fs::write(&f, "{\"enabled\":true,\"root\":\"D:\\\\x\",\"ownerName\":\"A\",\"denied\":[],\"projects\":[]}").unwrap();
    let s = load_settings(&f).unwrap();
    assert!(s.enabled && !s.alerts.enabled && s.alerts.days == 3);
}
