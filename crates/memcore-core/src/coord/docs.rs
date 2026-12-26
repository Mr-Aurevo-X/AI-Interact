//! Reads the coordination documents: mission lines, task bullets, headings and the installed / not installed rule.
use super::privacy::Privacy;
use super::words;
use super::{Disagreement, Mission, Origin, ProjectCfg, Side, F};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

pub const STATUSES: [&str; 9] =
    ["planned", "ready", "in_progress", "blocked", "waiting_review", "waiting_approval", "completed", "cancelled", "unknown"];
/// Read line by line in full; the other documents give only their headings and mission lines.
const FULL: [&str; 3] = ["TASKS.md", "PROGRESS.md", "DECISIONS.md"];
const ORDER: [&str; 7] = ["TASKS.md", "PROGRESS.md", "DECISIONS.md", "HANDOFF.md", "CODEX.md", "REVIEW.md", "DEPLOYMENT.md"];
const MAX_MISSIONS: usize = 500;
/// A date further ahead than this is a typing mistake, not a plan (time zones fit well inside it).
const FUTURE_SLACK_MS: i64 = 36 * 3_600_000;

pub struct DocIn<'a> {
    pub name: &'a str,
    pub text: &'a str,
}

pub struct DocsCfg {
    /// Name of the owner as written in the documents, matched case-insensitively.
    pub owner_name: String,
    pub now_ms: i64,
    /// Missions that have a backup folder in the deployment folder (names given by the caller).
    pub backups: Vec<String>,
    pub privacy: Privacy,
    /// Declared projects: a mission says its project by id or label, or shows it by its prefix.
    pub projects: Vec<ProjectCfg>,
}

impl DocsCfg {
    pub fn new(owner_name: &str, now_ms: i64) -> DocsCfg {
        DocsCfg { owner_name: owner_name.to_string(), now_ms, backups: Vec::new(), privacy: Privacy::default(), projects: Vec::new() }
    }
}

pub struct Parsed {
    pub missions: Vec<Mission>,
    /// Mission lines, bullets and dates not understood.
    pub skipped: usize,
}

fn re_attr() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"([A-Za-z_]+)="([^"]*)""#).unwrap())
}
fn re_base() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[A-Z]{2,6}-\d{1,4}(?:\.\d{1,2})?").unwrap())
}

/// `2027-01-12T08:30:00Z` for an instant in ms.
pub fn iso(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000) / 1000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DD[THH:MM[:SS[.fff]][Z|+HH:MM]]` to (ms since epoch, date only). A date without a time stays a date.
pub fn parse_instant(s: &str) -> Option<(i64, bool)> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 10 || !s.is_char_boundary(10) {
        return None;
    }
    let num = |a: usize, z: usize| -> Option<i64> { s.get(a..z).filter(|t| t.bytes().all(|c| c.is_ascii_digit())).and_then(|t| t.parse().ok()) };
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=9999).contains(&y) || !(1..=12).contains(&mo) || d < 1 || d > dim[(mo - 1) as usize] {
        return None;
    }
    let day_ms = days_from_civil(y, mo, d) * 86_400_000;
    if b.len() == 10 {
        return Some((day_ms, true));
    }
    if b[10] != b'T' && b[10] != b' ' {
        return None;
    }
    let (h, mi) = (num(11, 13)?, num(14, 16)?);
    if b.get(13) != Some(&b':') || h > 23 || mi > 59 {
        return None;
    }
    let mut at = 16;
    let mut sec = 0;
    if b.get(16) == Some(&b':') {
        sec = num(17, 19)?;
        if sec > 59 {
            return None;
        }
        at = 19;
        // A fraction of a second is read past, not kept.
        if b.get(19) == Some(&b'.') {
            let digits = b[20..].iter().take_while(|c| c.is_ascii_digit()).count();
            if digits == 0 {
                return None;
            }
            at = 20 + digits;
        }
    }
    let mut off = 0;
    match b.get(at) {
        None => {}
        Some(b'Z') if at + 1 == b.len() => {}
        Some(sign @ (b'+' | b'-')) => {
            let rest = &s[at + 1..];
            let (oh, om) = match rest.len() {
                5 if rest.as_bytes()[2] == b':' => (rest[..2].parse::<i64>().ok()?, rest[3..].parse::<i64>().ok()?),
                4 => (rest[..2].parse::<i64>().ok()?, rest[2..].parse::<i64>().ok()?),
                2 => (rest.parse::<i64>().ok()?, 0),
                _ => return None,
            };
            off = (oh * 60 + om) * 60_000 * if *sign == b'-' { -1 } else { 1 };
        }
        _ => return None,
    }
    Some((day_ms + ((h * 60 + mi) * 60 + sec) * 1000 - off, false))
}

struct MLine {
    attrs: HashMap<String, String>,
    src: String,
    at: Option<i64>,
}

struct Bullet {
    owner: Option<String>,
    text: String,
    src: String,
}

#[derive(Default)]
struct Acc {
    src: String,
    lines: Vec<MLine>,
    bullet: Option<Bullet>,
    /// Heading of the mission: level, text after the id, source. The highest level wins, then the first one read.
    heading: Option<(usize, String, String)>,
    installed: Vec<(String, bool, String)>,
}

fn person(raw: &str, owner_name: &str) -> Option<String> {
    let l = raw.trim().to_lowercase();
    match l.as_str() {
        "claude" | "codex" | "owner" => Some(l),
        "" => None,
        _ if !owner_name.trim().is_empty() && l == owner_name.trim().to_lowercase() => Some("owner".into()),
        _ => None,
    }
}

/// `<!-- mission id="…" status="…" updated="…" … -->`: `None` when the line is not one, `Err` when it is malformed.
fn mission_line(line: &str, src: &str, cfg: &DocsCfg, skipped: &mut usize) -> Option<Result<(String, MLine), ()>> {
    let t = line.trim_start();
    let inner = t.strip_prefix("<!--")?.trim_start().strip_prefix("mission")?;
    if !inner.starts_with(char::is_whitespace) {
        return None;
    }
    let inner = inner.split("-->").next().unwrap_or("");
    let mut attrs = HashMap::new();
    for c in re_attr().captures_iter(inner) {
        attrs.entry(c[1].to_lowercase()).or_insert_with(|| c[2].to_string());
    }
    let id = attrs.get("id").cloned().unwrap_or_default();
    let ok_id = words::id_at_start(&id).map(|x| x == id).unwrap_or(false);
    let status = attrs.get("status").map(|s| STATUSES.contains(&s.as_str())).unwrap_or(false);
    if !ok_id || !status || !attrs.contains_key("updated") {
        return Some(Err(()));
    }
    let at = match parse_instant(&attrs["updated"]) {
        Some((ms, _)) if ms <= cfg.now_ms + FUTURE_SLACK_MS => Some(ms),
        _ => {
            *skipped += 1; // date not understood or in the future: ignored
            None
        }
    };
    Some(Ok((id, MLine { attrs, src: src.to_string(), at })))
}

/// Letters of a header such as `A/B/C`, `A, C et E`, `A à D`, and the owner word.
fn header_parts(header: &str, owner_name: &str) -> (Vec<char>, Option<String>, bool) {
    let mut letters: Vec<char> = Vec::new();
    let mut owner = None;
    let mut range = false;
    let mut only_parts = true;
    for tok in header.split(|c: char| c.is_whitespace() || c == '/' || c == ',').filter(|t| !t.is_empty()) {
        let mut cs = tok.chars();
        match (cs.next(), cs.next()) {
            (Some(c), None) if c.is_ascii_uppercase() => {
                if range {
                    if let Some(&from) = letters.last() {
                        letters.extend((from as u8 + 1..=c as u8).map(|x| x as char));
                    }
                    range = false;
                } else {
                    letters.push(c);
                }
            }
            _ if tok == "à" => range = true,
            _ if tok == "et" || tok == "and" => {}
            _ => {
                if owner.is_none() {
                    owner = person(tok, owner_name);
                }
                if person(tok, owner_name).is_none() {
                    only_parts = false;
                }
            }
        }
    }
    (letters, owner, only_parts)
}

/// `ATL-10 A/B/C | Preparing the package`: the missions a heading is about, and its text. No text without a separator.
fn heading_parts<'a>(text: &'a str, owner_name: &str) -> (Vec<String>, &'a str) {
    let Some(base) = re_base().find(text) else { return (Vec::new(), "") };
    let after = &text[base.end()..];
    let (head, title) = ['|', '—', '–', ':'].iter().filter_map(|c| after.split_once(*c)).min_by_key(|(h, _)| h.len()).unwrap_or((after, ""));
    let (letters, _, only_parts) = header_parts(head, owner_name);
    let b = base.as_str();
    if !only_parts {
        return (words::id_at_start(text).into_iter().collect(), "");
    }
    (if letters.is_empty() { vec![b.to_string()] } else { letters.iter().map(|l| format!("{b} {l}")).collect() }, title.trim())
}

fn push_acc<'a>(order: &mut Vec<String>, map: &'a mut HashMap<String, Acc>, id: &str, src: &str) -> Option<&'a mut Acc> {
    if !map.contains_key(id) {
        if order.len() >= MAX_MISSIONS {
            return None;
        }
        order.push(id.to_string());
        map.insert(id.to_string(), Acc { src: src.to_string(), ..Acc::default() });
    }
    map.get_mut(id)
}

pub fn parse(docs: &[DocIn], cfg: &DocsCfg) -> Parsed {
    let mut sorted: Vec<&DocIn> = docs.iter().collect();
    sorted.sort_by_key(|d| ORDER.iter().position(|n| n.eq_ignore_ascii_case(d.name)).unwrap_or(ORDER.len()));
    let (mut order, mut map): (Vec<String>, HashMap<String, Acc>) = (Vec::new(), HashMap::new());
    let mut skipped = 0usize;
    let mut seen: Vec<(String, String, bool, String)> = Vec::new(); // installed sentences, kept only for missions that exist
    for d in sorted {
        let full = FULL.iter().any(|n| n.eq_ignore_ascii_case(d.name));
        let is_tasks = d.name.eq_ignore_ascii_case("TASKS.md");
        let mut parent: Option<String> = None;
        for (i, raw) in d.text.split('\n').enumerate() {
            let line = words::bound(raw.trim_end_matches('\r'));
            let src = format!("{}:{}", d.name, i + 1);
            let heading = line.starts_with('#');
            if !full && !heading && !line.trim_start().starts_with("<!--") {
                continue;
            }
            match mission_line(line, &src, cfg, &mut skipped) {
                Some(Ok((id, ml))) => {
                    if let Some(a) = push_acc(&mut order, &mut map, &id, &src) {
                        a.lines.push(ml);
                    }
                    continue;
                }
                Some(Err(())) => {
                    skipped += 1;
                    continue;
                }
                None => {}
            }
            if heading {
                let text = line.trim_start_matches('#').trim();
                let level = line.len() - line.trim_start_matches('#').len();
                let (ids, title) = heading_parts(text, &cfg.owner_name);
                for id in ids {
                    if let Some(a) = push_acc(&mut order, &mut map, &id, &src) {
                        if !title.is_empty() && a.heading.as_ref().map_or(true, |h| level < h.0) {
                            a.heading = Some((level, title.to_string(), src.clone()));
                        }
                    }
                }
            }
            if !full && !heading {
                continue;
            }
            for (id, yes) in words::installed(line) {
                seen.push((id, d.name.to_string(), yes, src.clone()));
            }
            if is_tasks {
                let t = line.trim_start();
                if let Some(rest) = t.strip_prefix("- ") {
                    let indent = line.len() - t.len();
                    bullet(rest, indent, &src, &mut parent, cfg, &mut order, &mut map, &mut skipped);
                }
            }
        }
    }
    for (id, doc, yes, src) in seen {
        if let Some(a) = map.get_mut(&id) {
            set_installed(a, &doc, yes, &src);
        }
    }
    let missions = order.iter().filter_map(|id| map.remove(id).map(|a| build(id, a, cfg, &mut skipped))).collect();
    Parsed { missions, skipped }
}

fn set_installed(a: &mut Acc, doc: &str, yes: bool, src: &str) {
    a.installed.retain(|(d, _, _)| d != doc); // the last understood sentence of a document wins
    a.installed.push((doc.to_string(), yes, src.to_string()));
}

#[allow(clippy::too_many_arguments)]
fn bullet(
    rest: &str,
    indent: usize,
    src: &str,
    parent: &mut Option<String>,
    cfg: &DocsCfg,
    order: &mut Vec<String>,
    map: &mut HashMap<String, Acc>,
    skipped: &mut usize,
) {
    let rest = rest.trim_start();
    let (base, after) = match re_base().find(rest) {
        Some(m) => (Some(m.as_str().to_string()), &rest[m.end()..]),
        None => (None, rest),
    };
    let (header, text) = match after.split_once('|') {
        Some((h, t)) => (h, t),
        None if base.is_some() => ("", after),
        None => (after, ""),
    };
    let (letters, mut owner, only_parts) = header_parts(header, &cfg.owner_name);
    // "B | Codex | text": the owner may be a field of its own.
    let mut text = text;
    if owner.is_none() {
        if let Some((f, rest)) = text.split_once('|') {
            if let Some(p) = person(f.trim(), &cfg.owner_name) {
                owner = Some(p);
                text = rest;
            }
        }
    }
    let ids: Vec<String> = match base {
        Some(b) => {
            if indent == 0 {
                *parent = Some(b.clone());
            }
            let ids = if letters.is_empty() { vec![b.clone()] } else { letters.iter().map(|l| format!("{b} {l}")).collect() };
            ids
        }
        None => match parent {
            Some(p) if !letters.is_empty() && only_parts => letters.iter().map(|l| format!("{p} {l}")).collect(),
            _ => {
                *skipped += 1;
                return;
            }
        },
    };
    for id in ids {
        if let Some(a) = push_acc(order, map, &id, src) {
            a.bullet = Some(Bullet { owner: owner.clone(), text: text.trim().to_string(), src: src.to_string() });
        }
    }
}

/// The project whose prefix the mission id carries, when exactly one has it: worked out, never declared.
fn by_prefix(id: &str, cfg: &DocsCfg, src: &str) -> Option<F<String>> {
    let prefix = id.split('-').next()?;
    let mut hits = cfg.projects.iter().filter(|p| p.prefixes.iter().any(|x| x.eq_ignore_ascii_case(prefix)));
    match (hits.next(), hits.next()) {
        (Some(p), None) => Some(F::new(p.id.clone(), Origin::Deduced, src)),
        _ => None,
    }
}

fn build(id: &str, a: Acc, cfg: &DocsCfg, skipped: &mut usize) -> Mission {
    let p = &cfg.privacy;
    let clean = |s: &str| p.clean(s);
    let fs = |v: &str, o: Origin, src: &str| F::new(clean(v), o, src);
    let mut m = Mission {
        id: id.to_string(),
        title: None,
        owner: None,
        next: None,
        project: None,
        priority: None,
        needs: None,
        updated: None,
        report: None,
        depends: None,
        status: F::new("unknown".into(), Origin::Deduced, a.src.clone()),
        status_text: None,
        installed: None,
        disagreements: Vec::new(),
    };
    if let Some((_, text, src)) = &a.heading {
        m.title = Some(fs(text, Origin::Declared, src));
    }
    // Installed or not, across documents.
    let mut inst_yes = false;
    if let Some((_, first, src)) = a.installed.first() {
        inst_yes = *first;
        m.installed = Some(F::new(if *first { "yes" } else { "no" }.into(), Origin::Deduced, src.clone()));
        if let Some((_, other, osrc)) = a.installed.iter().find(|(_, v, _)| v != first) {
            let t = |v: bool| if v { "yes" } else { "no" }.to_string();
            m.disagreements.push(Disagreement {
                kind: "installed".into(),
                a: Side { text: t(*first), source: src.clone() },
                b: Side { text: t(*other), source: osrc.clone() },
            });
        } else if !*first && cfg.backups.iter().any(|b| b == id) {
            m.disagreements.push(Disagreement {
                kind: "backup".into(),
                a: Side { text: "no".into(), source: src.clone() },
                b: Side { text: "backup".into(), source: "deploy/".into() },
            });
        }
    }
    if let Some(r) = a.bullet.as_ref().and_then(|b| words::report_of(&b.text)) {
        m.report = Some(fs(&r, Origin::Deduced, &a.bullet.as_ref().unwrap().src));
    }
    if !a.lines.is_empty() {
        // The newest dated line wins; same instant or no date with another status is a disagreement.
        let win = (0..a.lines.len()).filter(|&i| a.lines[i].at.is_some()).max_by_key(|&i| (a.lines[i].at, std::cmp::Reverse(i))).unwrap_or(0);
        let w = &a.lines[win];
        for (i, l) in a.lines.iter().enumerate() {
            if i != win && (l.at.is_none() || l.at == w.at) && l.attrs.get("status") != w.attrs.get("status") && m.disagreements.len() < 4 {
                m.disagreements.push(Disagreement {
                    kind: "status".into(),
                    a: Side { text: w.attrs["status"].clone(), source: w.src.clone() },
                    b: Side { text: l.attrs["status"].clone(), source: l.src.clone() },
                });
            }
        }
        let get = |k: &str| w.attrs.get(k).filter(|v| !v.trim().is_empty()).map(|v| fs(v, Origin::Declared, &w.src));
        let pers = |k: &str| {
            w.attrs.get(k).filter(|v| !v.trim().is_empty()).map(|v| fs(&person(v, &cfg.owner_name).unwrap_or_else(|| v.trim().to_string()), Origin::Declared, &w.src))
        };
        m.status = F::new(w.attrs["status"].clone(), Origin::Declared, w.src.clone());
        m.title = get("title").or(m.title);
        m.owner = pers("owner");
        m.next = pers("next");
        m.project = get("project");
        m.priority = get("priority");
        m.needs = get("needs");
        // Always an ISO instant with its zone (the page reads it with `Date.parse`); an unreadable one was refused above.
        m.updated = w.at.map(|ms| F::new(iso(ms), Origin::Declared, w.src.clone()));
        m.depends = w.attrs.get("depends").map(|v| F::new(words::mission_ids(v), Origin::Declared, w.src.clone())).filter(|f| !f.value.is_empty());
        if let (Some(f), Some(raw)) = (&mut m.project, w.attrs.get("project")) {
            if let Some(p) = super::project_named(&cfg.projects, raw) {
                f.value = p.id.clone();
            }
        } else {
            m.project = by_prefix(id, cfg, &m.status.source);
        }
        return m;
    }
    m.project = by_prefix(id, cfg, &m.status.source);
    if let Some(b) = &a.bullet {
        if let Some(o) = &b.owner {
            m.owner = Some(F::new(o.clone(), Origin::Declared, b.src.clone()));
        }
        match words::deduce_status(&b.text, inst_yes) {
            Some((s, sentence)) => {
                m.status = F::new(s.into(), Origin::Deduced, b.src.clone());
                m.status_text = Some(clean(&sentence));
            }
            None => {
                m.status = F::new("unknown".into(), Origin::Deduced, b.src.clone());
                let first = words::sentences(&b.text).into_iter().next().unwrap_or_default();
                m.status_text = Some(clean(first.trim())).filter(|s| !s.is_empty());
            }
        }
    }
    let _ = skipped;
    m
}
