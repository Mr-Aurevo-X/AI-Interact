//! Reads a project diagnosis (`doctor.report/2`, written by the Doctor script) for the Projects page.
//! Pure: text in, a cleaned report out. A report is data: nothing in it is ever executed, its texts are only shown.
//! The totals are counted again from the rows, so a cut or edited report is flagged instead of trusted.
use serde::Serialize;
use serde_json::Value;

/// The only format read. Another version is refused rather than guessed.
pub const SCHEMA: &str = "doctor.report/2";
/// A report bigger than this is not read.
pub const MAX_BYTES: u64 = 8 << 20;
const MAX_REPOS: usize = 500;
const MAX_CHECKS: usize = 100;
const MAX_TEXT: usize = 600;
const MAX_NAME: usize = 120;
const MAX_NAMES: usize = 50;

/// Why a file is not a report that can be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Empty,
    /// Not JSON, cut in the middle, or without its list of projects.
    Invalid,
    OtherVersion,
    /// A JSON file about something else.
    OtherKind,
}

impl Problem {
    pub fn code(self) -> &'static str {
        match self {
            Problem::Empty => "empty",
            Problem::Invalid => "invalid",
            Problem::OtherVersion => "other_version",
            Problem::OtherKind => "other_kind",
        }
    }
}

/// One check that is not a plain success: a finding, or a check that could not be done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    /// issue | unavailable | error
    pub state: &'static str,
    /// none | low | medium | high
    pub severity: &'static str,
    pub evidence: String,
    pub suggestion: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub name: String,
    pub group: String,
    pub rel: String,
    /// Put aside by the script (work in progress): listed, not judged.
    pub wip: bool,
    /// ok | issue | incomplete | skipped. Worked out from the checks, not read from the report.
    pub state: &'static str,
    /// The worst severity among the findings.
    pub severity: &'static str,
    pub branch: Option<String>,
    pub dirty: Option<u64>,
    pub sync: Option<String>,
    pub version: Option<String>,
    pub ci: Option<String>,
    pub ok: usize,
    pub skipped: usize,
    /// Worst first. Successes and skipped checks are only counted.
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub repos: usize,
    pub checks: usize,
    pub ok: usize,
    pub issue: usize,
    pub skipped: usize,
    pub unavailable: usize,
    pub error: usize,
    pub high: usize,
    pub medium: usize,
    pub low: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Local time without a zone, as the script writes it (`2026-01-31T18:00:00`). Empty when absent or malformed.
    pub generated_at: String,
    pub duration_ms: u64,
    /// Every known project, or only the main folders.
    pub wide: bool,
    /// The names asked for; empty = everything in the scope.
    pub only: Vec<String>,
    /// Names asked for that match no project.
    pub unknown: Vec<String>,
    pub fetched: bool,
    pub audited: bool,
    pub ci_checked: bool,
    /// Nothing is missing: the script says so, and the rows agree.
    pub complete: bool,
    /// What makes it incomplete: declared | checks | summary | rows | names | too_many | empty | date
    pub gaps: Vec<&'static str>,
    /// Projects left out because their folder is on the hidden list.
    pub hidden: usize,
    pub missing_tools: Vec<String>,
    /// Counted from the projects shown.
    pub totals: Totals,
    pub repos: Vec<Repo>,
}

/// One line, control characters out, cut to `max` characters.
fn clean(s: &str, max: usize) -> String {
    let flat: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let one = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    one.chars().take(max - 1).chain(['…']).collect()
}

fn text(v: &Value, k: &str, max: usize) -> String {
    v.get(k).and_then(Value::as_str).map(|s| clean(s, max)).unwrap_or_default()
}

fn opt(v: &Value, k: &str) -> Option<String> {
    Some(text(v, k, MAX_NAME)).filter(|s| !s.is_empty())
}

fn flag(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// PowerShell writes a list of one as the element alone in some versions: both forms are read.
fn list<'a>(v: &'a Value, k: &str) -> Vec<&'a Value> {
    match v.get(k) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.iter().collect(),
        Some(one) => vec![one],
    }
}

fn names(v: &Value, k: &str) -> Vec<String> {
    list(v, k).into_iter().filter_map(Value::as_str).map(|s| clean(s, MAX_NAME)).filter(|s| !s.is_empty()).take(MAX_NAMES).collect()
}

fn rank(severity: &str) -> u8 {
    match severity {
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}

fn severity(s: &str) -> Option<&'static str> {
    ["none", "low", "medium", "high"].into_iter().find(|x| x.eq_ignore_ascii_case(s))
}

fn state(s: &str) -> Option<&'static str> {
    ["ok", "issue", "skipped", "unavailable", "error"].into_iter().find(|x| x.eq_ignore_ascii_case(s))
}

/// `2026-01-31T18:00:00`, a day and a time that exist, and nothing else (the page turns it into a local time).
fn date(s: &str) -> Option<String> {
    let b = s.get(..19)?.as_bytes();
    let shape = b"dddd-dd-ddTdd:dd:dd";
    let ok = b.iter().zip(shape).all(|(c, m)| if *m == b'd' { c.is_ascii_digit() } else { c == m });
    if !ok || (s.len() != 19 && s.as_bytes()[19] != b'.') {
        return None;
    }
    let n = |from: usize, to: usize| s[from..to].parse::<u32>().unwrap_or(u32::MAX);
    let (year, month) = (n(0, 4), n(5, 7));
    let days = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    ((1..=days).contains(&n(8, 10)) && n(11, 13) < 24 && n(14, 16) < 60 && n(17, 19) < 60).then(|| s[..19].to_string())
}

/// A hidden entry is a folder name, or a piece of path: it matches whole folders only, in any case. The paths of a report
/// are relative to a folder it does not name, so of a full path (`D:/x/Den`) only the last folder can be compared.
fn is_hidden(rel: &str, name: &str, hidden: &[Vec<String>]) -> bool {
    let parts = pieces(rel);
    let name = name.to_lowercase();
    hidden.iter().any(|h| !h.is_empty() && (parts.windows(h.len()).any(|w| w == h.as_slice()) || (h.len() == 1 && h[0] == name)))
}

fn pieces(p: &str) -> Vec<String> {
    p.split(['/', '\\']).map(str::trim).filter(|x| !x.is_empty() && *x != "." && *x != "..").map(str::to_lowercase).collect()
}

/// Whether a text names a hidden folder, as a whole word: `Den` is in `D:/x/Den/y`, not in `identity`.
pub fn mentions(text: &str, hidden: &[String]) -> bool {
    let words = |s: &str| -> Vec<String> { s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect() };
    let text = words(text);
    hidden.iter().any(|h| {
        let h = words(pieces(h).last().map_or("", String::as_str));
        !h.is_empty() && text.windows(h.len()).any(|w| w == h.as_slice())
    })
}

/// What replaces a text that names a hidden folder.
const MASKED: &str = "•••";

struct Row {
    repo: Repo,
    totals: Totals,
    /// Something in the row was not understood.
    odd: bool,
    cut: bool,
}

fn row(v: &Value) -> Option<Row> {
    let name = text(v, "Name", MAX_NAME);
    if name.is_empty() {
        return None;
    }
    let git = v.get("Git").unwrap_or(&Value::Null);
    let mut t = Totals::default();
    let mut odd = false;
    let mut checks: Vec<Check> = Vec::new();
    for c in list(v, "Checks") {
        let id = text(c, "Id", MAX_NAME);
        // A state that is not known cannot be a success: it counts as a check that failed to finish.
        let st = state(&text(c, "State", 40)).unwrap_or_else(|| {
            odd = true;
            "error"
        });
        let sev = severity(&text(c, "Severity", 40)).unwrap_or_else(|| {
            odd = true;
            "medium"
        });
        odd |= id.is_empty();
        t.checks += 1;
        match st {
            "ok" => t.ok += 1,
            "skipped" => t.skipped += 1,
            "unavailable" => t.unavailable += 1,
            "error" => t.error += 1,
            _ => {
                t.issue += 1;
                match sev {
                    "high" => t.high += 1,
                    "medium" => t.medium += 1,
                    "low" => t.low += 1,
                    _ => odd = true,
                }
            }
        }
        if st != "ok" && st != "skipped" {
            checks.push(Check { id, state: st, severity: sev, evidence: text(c, "Evidence", MAX_TEXT), suggestion: text(c, "Suggestion", MAX_TEXT) });
        }
    }
    let wip = flag(v, "Wip");
    t.repos = usize::from(!wip);
    // Findings first, the worst at the top; then the checks that could not be done. The order of the script is kept inside.
    checks.sort_by_key(|c| (c.state != "issue", std::cmp::Reverse(rank(c.severity))));
    let cut = checks.len() > MAX_CHECKS;
    let worst = checks.iter().filter(|c| c.state == "issue").map(|c| c.severity).max_by_key(|s| rank(s)).unwrap_or("none");
    checks.truncate(MAX_CHECKS);
    let state = if t.issue > 0 {
        "issue"
    } else if t.unavailable + t.error > 0 || (t.checks == 0 && !wip) {
        "incomplete"
    } else if wip {
        "skipped"
    } else {
        "ok"
    };
    // A project without a single check was not diagnosed, whatever its row says.
    odd |= t.checks == 0 && !wip;
    let repo = Repo {
        group: text(v, "Group", MAX_NAME),
        rel: text(v, "Rel", 260),
        wip,
        state,
        severity: worst,
        branch: opt(git, "Branch"),
        dirty: git.get("Dirty").and_then(Value::as_u64),
        sync: opt(git, "SyncState"),
        version: v.get("Release").and_then(|r| opt(r, "LocalVersion")),
        ci: v.get("Ci").and_then(|c| opt(c, "Last")),
        ok: t.ok,
        skipped: t.skipped,
        checks,
        name,
    };
    Some(Row { repo, totals: t, odd, cut })
}

fn add(a: &mut Totals, b: &Totals) {
    a.repos += b.repos;
    a.checks += b.checks;
    a.ok += b.ok;
    a.issue += b.issue;
    a.skipped += b.skipped;
    a.unavailable += b.unavailable;
    a.error += b.error;
    a.high += b.high;
    a.medium += b.medium;
    a.low += b.low;
}

/// The summary written by the script; `None` when a number is missing.
fn declared(v: &Value) -> Option<Totals> {
    let s = v.get("Summary")?;
    let n = |k: &str| s.get(k).and_then(Value::as_u64).and_then(|x| usize::try_from(x).ok());
    Some(Totals {
        repos: n("Repos")?,
        checks: n("Checks")?,
        ok: n("Ok")?,
        issue: n("Issue")?,
        skipped: n("Skipped")?,
        unavailable: n("Unavailable")?,
        error: n("Error")?,
        high: n("High")?,
        medium: n("Medium")?,
        low: n("Low")?,
    })
}

/// Reads a report. `hidden`: folders whose projects are left out (only their number is given).
pub fn parse(bytes: &[u8], hidden: &[String]) -> Result<Report, Problem> {
    let raw = String::from_utf8_lossy(bytes);
    let raw = raw.trim_start_matches('\u{feff}').trim();
    if raw.is_empty() {
        return Err(Problem::Empty);
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| Problem::Invalid)?;
    match v.get("Schema").and_then(Value::as_str) {
        Some(SCHEMA) => {}
        Some(s) if s.starts_with("doctor.report/") => return Err(Problem::OtherVersion),
        _ => return Err(Problem::OtherKind),
    }
    if v.get("Repos").is_none() {
        return Err(Problem::Invalid);
    }
    let names_hidden = |s: &str| mentions(s, hidden);
    let folders: Vec<Vec<String>> = hidden.iter().map(|h| pieces(h)).map(|p| if p.len() > 1 && p[0].ends_with(':') { p[p.len() - 1..].to_vec() } else { p }).collect();
    let rows = list(&v, "Repos");
    let mut gaps: Vec<&'static str> = Vec::new();
    let mut gap = |on: bool, code: &'static str| {
        if on && !gaps.contains(&code) {
            gaps.push(code);
        }
    };
    gap(!flag(&v, "Complete"), "declared");
    gap(rows.is_empty(), "empty");
    gap(rows.len() > MAX_REPOS, "too_many");
    let (mut all, mut shown, mut left_out) = (Totals::default(), Totals::default(), 0);
    let mut repos: Vec<Repo> = Vec::new();
    for r in rows.iter().take(MAX_REPOS) {
        let Some(mut got) = row(r) else {
            gap(true, "rows");
            continue;
        };
        add(&mut all, &got.totals);
        if is_hidden(&got.repo.rel, &got.repo.name, &folders) {
            left_out += 1;
            continue;
        }
        gap(got.odd, "rows");
        gap(got.cut, "too_many");
        let mask = |s: &mut String| {
            if names_hidden(s) {
                *s = MASKED.into();
            }
        };
        let repo = &mut got.repo;
        mask(&mut repo.group);
        [&mut repo.branch, &mut repo.sync, &mut repo.version, &mut repo.ci].into_iter().flatten().for_each(mask);
        for c in &mut repo.checks {
            [&mut c.id, &mut c.evidence, &mut c.suggestion].into_iter().for_each(mask);
        }
        add(&mut shown, &got.totals);
        repos.push(got.repo);
    }
    gap(shown.unavailable + shown.error > 0, "checks");
    gap(declared(&v) != Some(all), "summary");
    let scope = v.get("Scope").unwrap_or(&Value::Null);
    let shown_as = |n: String| if names_hidden(&n) { MASKED.into() } else { n };
    let visible = |k: &str| -> Vec<String> { names(scope, k).into_iter().map(shown_as).collect() };
    let unknown = visible("Unknown");
    gap(!unknown.is_empty(), "names");
    let generated_at = v.get("GeneratedAt").and_then(Value::as_str).and_then(date).unwrap_or_default();
    gap(generated_at.is_empty(), "date");
    let order = |r: &Repo| match r.state {
        "issue" => 0,
        "incomplete" => 1,
        "ok" => 2,
        _ => 3,
    };
    repos.sort_by(|a, b| (order(a), rank(b.severity)).cmp(&(order(b), rank(a.severity))).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let missing_tools = list(&v, "MissingTools").into_iter().filter_map(|m| m.as_str().map(|s| clean(s, MAX_NAME)).or_else(|| opt(m, "Tool"))).map(shown_as).take(MAX_NAMES).collect();
    Ok(Report {
        generated_at,
        duration_ms: v.get("DurationMs").and_then(Value::as_u64).unwrap_or(0),
        wide: flag(scope, "Wide"),
        only: visible("Only"),
        unknown,
        fetched: flag(&v, "Fetched"),
        audited: flag(&v, "Audited"),
        ci_checked: flag(&v, "CiChecked"),
        complete: gaps.is_empty(),
        gaps,
        hidden: left_out,
        missing_tools,
        totals: shown,
        repos,
    })
}
