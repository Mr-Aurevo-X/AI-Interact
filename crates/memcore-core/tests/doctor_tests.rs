use memcore_core::doctor::{mentions, parse, Problem, SCHEMA};
use serde_json::{json, Value};

fn check(id: &str, state: &str, severity: &str) -> Value {
    json!({"Id": id, "State": state, "Severity": severity, "Evidence": format!("seen by {id}"), "Suggestion": "", "DurationMs": 1})
}

fn repo(name: &str, rel: &str, checks: Vec<Value>) -> Value {
    json!({"Name": name, "Group": "App", "Rel": rel, "Wip": false, "Git": {"Branch": "main", "Dirty": 2, "SyncState": "ahead"},
        "Release": {"LocalVersion": "1.2.3"}, "Ci": {"Present": true, "Last": "green"}, "State": "ok", "Severity": "none", "Checks": checks})
}

/// A report whose summary matches its rows, as the script writes it.
fn report(repos: Vec<Value>) -> Value {
    let all: Vec<&Value> = repos.iter().flat_map(|r| r["Checks"].as_array().unwrap()).collect();
    let n = |s: &str| all.iter().filter(|c| c["State"] == s).count();
    let sev = |s: &str| all.iter().filter(|c| c["State"] == "issue" && c["Severity"] == s).count();
    let kept = repos.iter().filter(|r| r["Wip"] == false).count();
    json!({"Schema": SCHEMA, "GeneratedAt": "2026-01-31T18:00:00", "DurationMs": 7000, "Scope": {"Only": [], "Wide": true, "Unknown": []},
        "Complete": n("unavailable") + n("error") == 0,
        "Summary": {"Repos": kept, "Checks": all.len(), "Ok": n("ok"), "Issue": n("issue"), "Skipped": n("skipped"), "Unavailable": n("unavailable"), "Error": n("error"),
            "High": sev("high"), "Medium": sev("medium"), "Low": sev("low")},
        "CiChecked": false, "Fetched": false, "Audited": false, "MissingTools": [], "Repos": repos})
}

fn read(v: &Value) -> memcore_core::doctor::Report {
    parse(v.to_string().as_bytes(), &[]).unwrap()
}

#[test]
fn a_full_report_gives_the_same_numbers_as_the_script() {
    let v = report(vec![
        repo("Atlas", "apps/Atlas", vec![check("git.sync", "issue", "low"), check("kits", "ok", "none"), check("ci.last", "issue", "high"), check("audit", "skipped", "none")]),
        repo("Boussole", "apps/Boussole", vec![check("git.sync", "ok", "none")]),
    ]);
    let r = read(&v);
    assert!(r.complete, "{:?}", r.gaps);
    let s = &v["Summary"];
    let t = r.totals;
    let shown = [t.repos, t.checks, t.ok, t.issue, t.skipped, t.unavailable, t.error, t.high, t.medium, t.low];
    let written: Vec<usize> = ["Repos", "Checks", "Ok", "Issue", "Skipped", "Unavailable", "Error", "High", "Medium", "Low"].iter().map(|k| s[*k].as_u64().unwrap() as usize).collect();
    assert_eq!(shown.to_vec(), written);
    let atlas = &r.repos[0];
    assert_eq!((atlas.name.as_str(), atlas.state, atlas.severity, atlas.ok, atlas.skipped), ("Atlas", "issue", "high", 1, 1));
    assert_eq!(atlas.checks.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["ci.last", "git.sync"], "the worst first, successes only counted");
    assert_eq!((atlas.branch.as_deref(), atlas.dirty, atlas.sync.as_deref(), atlas.version.as_deref(), atlas.ci.as_deref()), (Some("main"), Some(2), Some("ahead"), Some("1.2.3"), Some("green")));
    assert_eq!((r.repos[1].state, r.repos[1].severity), ("ok", "none"));
}

#[test]
fn a_file_that_is_not_a_report_is_refused() {
    let full = report(vec![repo("Atlas", "apps/Atlas", vec![check("a", "ok", "none")])]).to_string();
    let cut = &full[..full.len() / 2];
    for (text, want) in [
        ("", Problem::Empty),
        ("\u{feff}  \r\n", Problem::Empty),
        ("not json", Problem::Invalid),
        (cut, Problem::Invalid),
        ("[]", Problem::OtherKind),
        ("{\"Repos\": []}", Problem::OtherKind),
        ("{\"Schema\": \"fleet.inventory/1\"}", Problem::OtherKind),
        ("{\"Schema\": \"doctor.report/2\"}", Problem::Invalid),
        ("{\"Schema\": \"doctor.report/1\", \"Repos\": []}", Problem::OtherVersion),
        ("{\"Schema\": \"doctor.report/20\", \"Repos\": []}", Problem::OtherVersion),
    ] {
        assert_eq!(parse(text.as_bytes(), &[]).unwrap_err(), want, "{text:.40}");
    }
    assert!(parse(format!("\u{feff}{full}").as_bytes(), &[]).is_ok(), "a byte order mark is fine");
}

#[test]
fn checks_that_could_not_be_done_make_the_report_incomplete() {
    let r = read(&report(vec![
        repo("Atlas", "a", vec![check("audit", "unavailable", "none"), check("git", "ok", "none")]),
        repo("Boussole", "b", vec![check("git", "error", "medium"), check("kits", "issue", "low")]),
    ]));
    assert!(!r.complete);
    assert_eq!(r.gaps, ["declared", "checks"]);
    assert_eq!(r.repos.iter().map(|x| (x.name.as_str(), x.state, x.severity)).collect::<Vec<_>>(), [("Boussole", "issue", "low"), ("Atlas", "incomplete", "none")]);
    assert_eq!(r.repos[0].checks.iter().map(|c| c.state).collect::<Vec<_>>(), ["issue", "error"]);
}

#[test]
fn a_report_that_does_not_add_up_is_flagged_even_when_it_says_complete() {
    let good = report(vec![repo("Atlas", "a", vec![check("git", "issue", "high")]), repo("Boussole", "b", vec![check("git", "ok", "none")])]);
    let mut missing_row = good.clone();
    missing_row["Repos"].as_array_mut().unwrap().pop();
    let r = read(&missing_row);
    assert_eq!((r.complete, r.gaps, r.totals.repos), (false, vec!["summary"], 1));

    let mut no_summary = good.clone();
    no_summary["Summary"] = Value::Null;
    assert_eq!(read(&no_summary).gaps, ["summary"]);

    let mut softened = good.clone();
    softened["Summary"]["High"] = json!(0);
    let r = read(&softened);
    assert_eq!((r.gaps, r.totals.high), (vec!["summary"], 1), "the rows win over the summary");

    let mut empty = good.clone();
    empty["Repos"] = json!([]);
    assert_eq!(read(&empty).gaps, ["empty", "summary"]);

    let mut nameless = good;
    nameless["Repos"][1]["Name"] = json!("");
    assert_eq!(read(&nameless).gaps, ["rows", "summary"]);
}

#[test]
fn an_unknown_state_or_severity_never_reads_as_a_success() {
    let r = read(&report(vec![repo("Atlas", "a", vec![check("new", "perfect", "none"), check("git", "issue", "terrible")])]));
    assert!(!r.complete && r.gaps.contains(&"rows"));
    assert_eq!((r.totals.ok, r.totals.error, r.totals.medium), (0, 1, 1));
    // The row itself cannot declare that all is well.
    let mut v = report(vec![repo("Atlas", "a", vec![])]);
    v["Repos"][0]["State"] = json!("ok");
    let r = read(&v);
    assert_eq!((r.repos[0].state, r.complete), ("incomplete", false), "no check at all is not a success");
}

#[test]
fn projects_put_aside_are_listed_without_a_verdict() {
    let mut v = report(vec![repo("Atlas", "a", vec![check("git", "ok", "none")])]);
    v["Repos"].as_array_mut().unwrap().push(json!({"Name": "Later", "Group": "App", "Rel": "apps/Later", "Wip": true, "Git": null, "Checks": null}));
    let r = read(&v);
    assert!(r.complete, "{:?}", r.gaps);
    assert_eq!((r.totals.repos, r.repos.len(), r.repos[1].state, r.repos[1].wip), (1, 2, "skipped", true));
}

#[test]
fn hidden_folders_leave_nothing_but_their_number() {
    let v = report(vec![
        repo("Atlas", "apps/Atlas", vec![check("git", "ok", "none")]),
        repo("Interne", "Quiet Place/Interne", vec![check("git", "issue", "high")]),
        repo("Quieter", "Quiet Places/Quieter", vec![check("git", "ok", "none")]),
        repo("Solo", "apps/Solo", vec![check("git", "error", "medium")]),
    ]);
    let r = parse(v.to_string().as_bytes(), &["quiet place".into(), "D:\\x\\..\\nothing".into(), "SOLO".into(), " ".into()]).unwrap();
    assert_eq!(r.hidden, 2);
    assert_eq!(r.repos.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Atlas", "Quieter"], "whole folder names only");
    assert_eq!((r.totals.high, r.totals.repos), (0, 2));
    assert!(!r.gaps.contains(&"summary"), "the hidden rows still count when the summary is checked");
    let sent = serde_json::to_string(&r).unwrap();
    assert!(!sent.contains("Interne") && !sent.contains("Solo") && !sent.contains("Quiet Place/"), "{sent}");
}

#[test]
fn a_text_that_names_a_hidden_folder_is_masked() {
    let hidden = ["Quiet Place".to_string(), "D:/x/Den".to_string(), "/".to_string()];
    for (text, want) in [("copy it to D:\\quiet place\\a.txt", true), ("see Den.", true), ("dense, an identity", false), ("a quiet and calm place", false), ("", false)] {
        assert_eq!(mentions(text, &hidden), want, "{text}");
    }
    let mut v = report(vec![repo("Atlas", "a", vec![check("git", "issue", "low"), check("den", "issue", "low")])]);
    v["Repos"][0]["Checks"][0]["Evidence"] = json!("same key as Den/Interne");
    v["Repos"][0]["Checks"][1]["Suggestion"] = json!("identify it");
    v["Scope"]["Only"] = json!(["Atlas", "Den"]);
    let r = parse(v.to_string().as_bytes(), &hidden).unwrap();
    assert_eq!((r.repos[0].checks[0].evidence.as_str(), r.repos[0].checks[1].suggestion.as_str()), ("•••", "identify it"));
    assert_eq!((r.only, r.totals.low), (vec!["Atlas".to_string(), "•••".to_string()], 2), "the finding still counts");
    // Every other text of a visible row, too.
    v["Repos"][0]["Group"] = json!("Den tools");
    v["Repos"][0]["Git"]["Branch"] = json!("from-den");
    v["Repos"][0]["Release"]["LocalVersion"] = json!("1.0-den");
    v["Repos"][0]["Checks"][1]["Id"] = json!("den.sync");
    v["MissingTools"] = json!(["den-tool", "git"]);
    let sent = serde_json::to_string(&parse(v.to_string().as_bytes(), &hidden).unwrap()).unwrap();
    for told in ["Den tools", "from-den", "1.0-den", "den.sync", "den-tool"] {
        assert!(!sent.contains(told), "{told} in {sent}");
    }
    assert!(sent.contains("\"missingTools\":[\"•••\",\"git\"]"), "{sent}");
}

#[test]
fn a_folder_hidden_by_its_full_path_is_hidden() {
    let v = report(vec![repo("Atlas", "apps/Atlas", vec![check("git", "ok", "none")]), repo("Runner", "private/Den/Runner", vec![check("git", "ok", "none")]), repo("Dev", "Dev", vec![check("git", "ok", "none")])]);
    let r = parse(v.to_string().as_bytes(), &["D:\\Work\\private\\Den\\".into(), "E:/".into()]).unwrap();
    assert_eq!((r.hidden, r.repos.len()), (1, 2));
}

#[test]
fn scope_names_and_tools_are_read_whatever_powershell_does_with_a_list_of_one() {
    let mut v = report(vec![repo("Atlas", "a", vec![check("git", "ok", "none")])]);
    v["Scope"] = json!({"Only": "Atlas", "Wide": false, "Unknown": ["Nope"]});
    v["MissingTools"] = json!({"Tool": "pip-audit", "Install": "pip install pip-audit"});
    v["Repos"] = v["Repos"][0].clone();
    v["Repos"]["Checks"] = v["Repos"]["Checks"][0].clone();
    let r = read(&v);
    assert_eq!((r.only, r.unknown, r.wide), (vec!["Atlas".to_string()], vec!["Nope".to_string()], false));
    assert_eq!((r.missing_tools, r.repos.len(), r.gaps), (vec!["pip-audit".to_string()], 1, vec!["names"]));
}

#[test]
fn texts_are_flat_and_bounded_and_dates_are_strict() {
    let mut v = report(vec![repo("Atlas", "a", vec![check("git", "issue", "low")])]);
    v["Repos"][0]["Checks"][0]["Evidence"] = json!(format!("a\u{7}\r\n  b {}", "x".repeat(5000)));
    let r = read(&v);
    let e = &r.repos[0].checks[0].evidence;
    assert!(e.starts_with("a b x") && e.ends_with('…') && e.chars().count() == 600, "{}", e.chars().count());
    assert_eq!(r.generated_at, "2026-01-31T18:00:00");
    for (given, want) in [("2026-01-31T18:00:00.1234567+01:00", "2026-01-31T18:00:00"), ("31/01/2026", ""), ("2026-01-31T18:00:0é", ""), ("", ""), ("2026-13-31T18:00:00", ""), ("2026-02-29T18:00:00", ""), ("2028-02-29T23:59:59", "2028-02-29T23:59:59"), ("2026-04-00T18:00:00", ""), ("2026-01-31T24:00:00", ""), ("2026-01-31T18:60:00", "")] {
        v["GeneratedAt"] = json!(given);
        let r = read(&v);
        assert_eq!((r.generated_at.as_str(), r.gaps.contains(&"date")), (want, want.is_empty()), "{given}");
    }
}

#[test]
fn a_huge_report_is_cut_and_says_so() {
    let many: Vec<Value> = (0..520).map(|i| repo(&format!("P{i}"), "a", vec![check("git", "ok", "none")])).collect();
    let r = read(&report(many));
    assert_eq!((r.repos.len(), r.complete), (500, false));
    assert!(r.gaps.contains(&"too_many"));
}

/// The real script on the real folders: `DOCTOR_REPORT=<file> cargo test -p memcore-core --test doctor_tests -- --ignored`.
#[test]
#[ignore]
fn a_real_report_reads_without_a_gap_of_our_own() {
    let bytes = std::fs::read(std::env::var("DOCTOR_REPORT").unwrap()).unwrap();
    let v: Value = serde_json::from_str(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}')).unwrap();
    let r = parse(&bytes, &[]).unwrap();
    assert!(r.gaps.iter().all(|g| ["declared", "checks", "names"].contains(g)), "{:?}", r.gaps);
    assert_eq!(r.totals.checks as u64, v["Summary"]["Checks"].as_u64().unwrap());
    assert_eq!(r.repos.len(), v["Repos"].as_array().unwrap().len());
    println!("{:?} {} rows, {:?}", r.totals, r.repos.len(), r.gaps);
    // For the visual check: what the page receives, next to the numbers of the file.
    if let Ok(out) = std::env::var("DOCTOR_OUT") {
        std::fs::write(out, json!({"shown": r, "summary": v["Summary"], "rows": v["Repos"].as_array().unwrap().len()}).to_string()).unwrap();
    }
}
