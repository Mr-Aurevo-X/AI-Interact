//! What needs a look, from what the documents declare: reports, decisions, missions without news, and reservations that meet.
//! Pure: no disk, no clock. Nothing is concluded beyond the documents: `sure` is kept for what they state without any doubt, the
//! rest is a possible risk, and a long silence never means that a mission was given up.
use super::changes::Change;
use super::components;
use super::docs::parse_instant;
use super::folder::{is_expected, key_of, may_be_same, Coordination, Lot, Member};
use super::locks::Reservation;
use super::privacy::Privacy;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

const DAY_MS: i64 = 24 * 3_600_000;
/// A finished mission is news for this long.
const NEWS_MS: i64 = 3 * DAY_MS;
pub const MAX_ALERTS: usize = 300;
const MAX_HOLDS: usize = 4_000;
const MAX_FILES: usize = 6;

/// Every kind, the most pressing first.
pub const KINDS: [&str; 17] = [
    "clash", "decision", "blocked", "report", "touched", "order", "joining", "builds", "close", "untaken", "stalled", "held", "mismatch", "unread", "changes", "done", "cleanup",
];
/// What the user can mute, and the kinds of each.
pub const GROUPS: [(&str, &[&str]); 9] = [
    ("report", &["report"]), ("decision", &["decision"]), ("blocked", &["blocked"]), ("conflict", &["clash", "touched", "order", "joining", "builds"]), ("forgotten", &["untaken", "stalled", "held", "mismatch", "unread"]),
    ("close", &["close"]), ("changes", &["changes"]), ("done", &["done"]), ("cleanup", &["cleanup"]),
];
pub fn group_of(kind: &str) -> &'static str {
    GROUPS.iter().find(|(_, k)| k.contains(&kind)).map_or("report", |(g, _)| g)
}
/// Told for information: nobody has to do anything.
const INFO: [&str; 3] = ["changes", "done", "cleanup"];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    /// The same fact keeps the same id; a new report, question or date gives a new one.
    pub id: String,
    pub kind: &'static str,
    /// Stated by the documents or by git. Otherwise it is a possible risk.
    pub sure: bool,
    pub info: bool,
    /// The folder of the snapshot it is about, when there is one.
    pub card: Option<String>,
    pub mission: String,
    /// The other mission, when two are concerned.
    pub also: Option<String>,
    pub project: Option<String>,
    pub who: Vec<String>,
    pub files: Vec<String>,
    /// Files not listed in `files`.
    pub more: usize,
    pub doc: Option<String>,
    pub rev: Option<String>,
    pub lot: Option<String>,
    pub ms: Option<i64>,
    /// The user said they looked at it.
    pub seen: bool,
}

/// One coordination folder.
pub struct Card<'a> {
    pub key: &'a str,
    pub project: Option<&'a str>,
    /// Relative paths of its documents start in its project. Otherwise they are only compared with each other.
    pub in_project: bool,
    /// The newest date among its files.
    pub files_ms: Option<i64>,
    /// Some of its documents are no longer useful once it is closed (`papers::advice`).
    pub tidy: bool,
    pub info: &'a Coordination,
}

/// A mission declared in the coordination root.
#[derive(Debug, Clone)]
pub struct Line {
    pub id: String,
    pub project: Option<String>,
    /// As in `Coordination::state`.
    pub state: &'static str,
    pub owner: Option<String>,
    pub updated_ms: Option<i64>,
    /// Two documents of the root disagree about it.
    pub disagrees: bool,
}

pub struct Input<'a> {
    pub cards: Vec<Card<'a>>,
    pub lines: Vec<Line>,
    pub reservations: &'a [Reservation],
    pub changes: &'a [Change],
    pub now: i64,
    pub days: u32,
    pub pr: &'a Privacy,
    /// The project and the path inside it of a full path, when it is in a project of the user.
    pub place: &'a dyn Fn(&str) -> Option<(String, String)>,
}

/// Stable from one version of the app to the next: the ids are kept on disk.
pub fn id_of(parts: &[&str]) -> String {
    struct Fnv(u64);
    impl Hasher for Fnv {
        fn write(&mut self, b: &[u8]) {
            for x in b {
                self.0 = (self.0 ^ u64::from(*x)).wrapping_mul(0x100_0000_01b3);
            }
        }
        fn finish(&self) -> u64 {
            self.0
        }
    }
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    parts.iter().for_each(|p| (*p).hash(&mut h));
    format!("{:016x}", h.finish())
}

fn is_open(state: &str) -> bool {
    !matches!(state, "closed" | "cancelled")
}
struct Out<'a> {
    list: Vec<Alert>,
    ids: HashSet<String>,
    pr: &'a Privacy,
}
impl Out<'_> {
    fn add(&mut self, a: Alert) {
        if self.ids.insert(a.id.clone()) {
            self.list.push(a);
        }
    }
    fn of(&self, c: &Card, kind: &'static str, mark: &str, ms: Option<i64>) -> Alert {
        // The folder key follows the place and the mission: the same number in two projects stays two missions.
        Alert { id: id_of(&[kind, c.key, mark]), kind, sure: true, info: INFO.contains(&kind), card: Some(c.key.into()), mission: c.info.id.clone(), also: None, project: c.project.map(String::from), who: vec![], files: vec![], more: 0, doc: None, rev: None, lot: None, ms, seen: false }
    }
    fn line(&self, l: &Line, kind: &'static str, mark: &str) -> Alert {
        Alert { id: id_of(&[kind, "line", &l.id, mark]), kind, sure: true, info: INFO.contains(&kind), card: None, mission: l.id.clone(), also: None, project: l.project.clone(), who: l.owner.iter().cloned().collect(), files: vec![], more: 0, doc: None, rev: None, lot: None, ms: l.updated_ms, seen: false }
    }
}

pub fn find(x: &Input) -> Vec<Alert> {
    let mut out = Out { list: Vec::new(), ids: HashSet::new(), pr: x.pr };
    let old = |ms: Option<i64>| ms.is_some_and(|t| x.now - t > i64::from(x.days.max(1)) * DAY_MS);
    for c in &x.cards {
        of_card(&mut out, c, x, &old);
    }
    for l in &x.lines {
        of_line(&mut out, l, x, &old);
    }
    meetings(&mut out, x);
    touched(&mut out, x);
    builds(&mut out, x);
    let rank = |k: &str| KINDS.iter().position(|y| *y == k);
    out.list.sort_by(|a, b| a.info.cmp(&b.info).then(rank(a.kind).cmp(&rank(b.kind))).then(b.ms.cmp(&a.ms)).then(a.id.cmp(&b.id)));
    out.list.truncate(MAX_ALERTS);
    out.list
}

/// What names one version of a report: its number and its date.
fn version(m: &Member) -> String {
    format!("{} {} {}", m.key, m.rev.as_deref().unwrap_or(""), m.report_ms.map(|t| t.to_string()).unwrap_or_default())
}

fn of_card(out: &mut Out, c: &Card, x: &Input, old: &dyn Fn(Option<i64>) -> bool) {
    let i = c.info;
    let last = i.updated_ms.max(c.files_ms);
    if !is_open(i.state) {
        if i.state == "closed" && i.updated_ms.is_some_and(|t| x.now - t < NEWS_MS) {
            let a = out.of(c, "done", "", i.updated_ms);
            out.add(a);
        }
        if c.tidy {
            let a = out.of(c, "cleanup", "", i.updated_ms);
            out.add(a);
        }
        return;
    }
    let before = out.list.len();
    for m in &i.members {
        let kind = match m.state {
            "decision" => "decision",
            "blocked" => "blocked",
            "changes" => "changes",
            // Same condition as `to_check`: handed in, and the lead has said nothing of it since.
            "delivered" | "review" if !m.lead && matches!(m.report_state, Some("delivered" | "review")) && i.state != "validated" => "report",
            _ => continue,
        };
        // A table that is saved again with the same state is not news.
        let mark = if m.from == "report" { version(m) } else { m.key.clone() };
        let mut a = out.of(c, kind, &mark, if m.from == "report" { m.report_ms } else { i.updated_ms });
        a.who = vec![m.name.clone()];
        a.doc = if m.from == "report" { m.report.clone() } else { None };
        a.rev = m.rev.clone().filter(|_| m.from == "report");
        out.add(a);
    }
    // A lot in the hands of the owner, or of nobody: no AI says it, and it waits all the same.
    for l in i.lots.iter().filter(|l| l.owners.is_empty() && matches!(l.state, "decision" | "blocked")) {
        let mut a = out.of(c, if l.state == "decision" { "decision" } else { "blocked" }, &format!("lot {}", l.id), i.updated_ms);
        a.lot = Some(l.id.clone());
        out.add(a);
    }
    for (state, kind) in [("decision", "decision"), ("blocked", "blocked")] {
        // Said for the whole mission, by no AI in particular.
        if i.state == state && !out.list[before..].iter().any(|a| a.kind == kind) {
            let a = out.of(c, kind, "", i.updated_ms);
            out.add(a);
        }
    }
    if i.to_close {
        let a = out.of(c, "close", "", i.updated_ms);
        out.add(a);
    }
    if i.state == "unknown" {
        let a = out.of(c, "unread", "", i.updated_ms);
        out.add(a);
    }
    for m in i.members.iter().filter(|m| m.state == "assigned" && !m.lead && m.mission.is_some() && old(last)) {
        let mut a = out.of(c, "untaken", &m.key, last);
        a.who = vec![m.name.clone()];
        a.sure = false;
        out.add(a);
    }
    if old(last) && !matches!(i.state, "waiting" | "unknown") && !out.list[before..].iter().any(|a| matches!(a.kind, "untaken" | "close")) {
        let mut a = out.of(c, "stalled", &last.unwrap_or(0).to_string(), last);
        a.sure = false;
        out.add(a);
    }
    if let Some(l) = x.lines.iter().find(|l| same_mission(l, c)) {
        // Which one is late is not known: only that they do not say the same.
        if l.state != "unknown" && i.state != "unknown" && !i.id.is_empty() && (!is_open(l.state) || (l.state == "blocked") != (i.state == "blocked") || (l.state == "decision") != (i.state == "decision")) {
            let mut a = out.of(c, "mismatch", &format!("{} {}", l.state, i.state), last);
            a.files = vec![l.state.into(), i.state.into()];
            out.add(a);
        }
    }
    for n in &i.odd {
        let mut a = out.of(c, "mismatch", &format!("report {n}"), last);
        a.doc = Some(n.clone());
        out.add(a);
    }
    // An AI was replaced, and files are still reserved in its name.
    for gone in i.members.iter().filter_map(|m| m.replaces.as_deref()).map(key_of) {
        let held: Vec<String> = i.locks.iter().filter(|e| key_of(&e.owner) == gone).flat_map(|e| e.include.iter().map(|p| out.pr.clean_path(p))).collect();
        if !held.is_empty() {
            let mut a = out.of(c, "held", &format!("replaced {gone}"), last);
            a.who = i.members.iter().find(|m| m.key == gone).map(|m| m.name.clone()).into_iter().chain((!i.members.iter().any(|m| m.key == gone)).then(|| gone.clone())).collect();
            (a.files, a.more) = few(held);
            a.sure = false;
            out.add(a);
        }
    }
    lots(out, c);
}

fn few(mut v: Vec<String>) -> (Vec<String>, usize) {
    v.sort();
    v.dedup();
    let more = v.len().saturating_sub(MAX_FILES);
    v.truncate(MAX_FILES);
    (v, more)
}

fn same_mission(l: &Line, c: &Card) -> bool {
    l.id.eq_ignore_ascii_case(&c.info.id) && (l.project.is_none() || c.project.is_none() || l.project.as_deref() == c.project)
}

fn of_line(out: &mut Out, l: &Line, x: &Input, old: &dyn Fn(Option<i64>) -> bool) {
    if x.cards.iter().any(|c| same_mission(l, c)) {
        return; // its folder says more
    }
    let when = l.updated_ms.unwrap_or(0).to_string();
    match l.state {
        "closed" => {
            if l.updated_ms.is_some_and(|t| x.now - t < NEWS_MS) {
                let a = out.line(l, "done", "");
                out.add(a);
            }
            return;
        }
        "cancelled" => return,
        "decision" | "blocked" => {
            let a = out.line(l, if l.state == "decision" { "decision" } else { "blocked" }, "");
            out.add(a);
        }
        "waiting" | "unknown" => {}
        s if old(l.updated_ms) => {
            let mut a = out.line(l, if s == "assigned" { "untaken" } else { "stalled" }, &when);
            a.sure = false;
            out.add(a);
        }
        _ => {}
    }
    if l.disagrees {
        let a = out.line(l, "mismatch", "");
        out.add(a);
    }
}

/// For every lot, all those it waits for, directly or not.
fn before_each(all: &[Lot]) -> HashMap<&str, HashSet<&str>> {
    let direct: HashMap<&str, Vec<&str>> = all.iter().map(|l| (l.id.as_str(), needs(l, all).into_iter().map(|d| d.id.as_str()).collect())).collect();
    direct
        .keys()
        .map(|&id| {
            let (mut seen, mut todo): (HashSet<&str>, Vec<&str>) = (HashSet::new(), vec![id]);
            while let Some(l) = todo.pop() {
                for &d in direct.get(l).into_iter().flatten() {
                    if d != id && seen.insert(d) {
                        todo.push(d);
                    }
                }
            }
            (id, seen)
        })
        .collect()
}
/// The lots named in the "depends on" cell, by their exact number.
fn needs<'a>(lot: &Lot, all: &'a [Lot]) -> Vec<&'a Lot> {
    let words: Vec<String> = lot.depends.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '.' | '_'))).map(|w| w.trim_matches('.').to_lowercase()).filter(|w| !w.is_empty()).collect();
    all.iter().filter(|l| l.id != lot.id && words.contains(&l.id.trim().to_lowercase())).collect()
}

fn lots(out: &mut Out, c: &Card) {
    let (all, i) = (&c.info.lots, c.info);
    let names = |l: &Lot| -> Vec<String> { l.owners.iter().map(|k| i.members.iter().find(|m| m.key == *k).map_or(k.clone(), |m| m.name.clone())).collect() };
    for l in all.iter().filter(|l| matches!(l.state, "accepted" | "doing" | "changes")) {
        let late: Vec<&Lot> = needs(l, all).into_iter().filter(|d| !matches!(d.state, "delivered" | "review" | "validated" | "closed" | "cancelled" | "unknown")).collect();
        if !late.is_empty() {
            let mut a = out.of(c, "order", &format!("{} {}", l.id, late.iter().map(|d| d.id.as_str()).collect::<Vec<_>>().join(" ")), i.updated_ms);
            a.lot = Some(l.id.clone());
            a.files = late.iter().map(|d| d.id.clone()).collect();
            a.who = names(l);
            a.sure = false;
            out.add(a);
        }
        if l.joins {
            let busy: Vec<&Lot> = all.iter().filter(|o| o.id != l.id && matches!(o.state, "doing" | "changes") && !o.owners.iter().any(|k| l.owners.contains(k)) && !late.iter().any(|d| d.id == o.id)).collect();
            if !busy.is_empty() {
                let mut a = out.of(c, "joining", &format!("{} {}", l.id, busy.iter().map(|d| d.id.as_str()).collect::<Vec<_>>().join(" ")), i.updated_ms);
                a.lot = Some(l.id.clone());
                a.files = busy.iter().map(|d| d.id.clone()).collect();
                a.who = unique(busy.iter().flat_map(|o| names(o)).collect());
                a.sure = false;
                out.add(a);
            }
        }
    }
}
fn unique(v: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    v.into_iter().filter(|s| seen.insert(s.clone())).collect()
}

/// A file or a folder that someone has for themselves.
struct Hold<'a> {
    who: String,
    name: String,
    mission: String,
    card: Option<&'a Card<'a>>,
    project: Option<String>,
    path: Vec<String>,
    shown: String,
    except: Vec<Vec<String>>,
    /// Reserved, or being worked on. A lot that is only given may still wait for its turn.
    firm: bool,
    lot: Option<&'a Lot>,
}

fn holds<'a>(x: &'a Input<'a>) -> Vec<Hold<'a>> {
    let mut out: Vec<Hold> = Vec::new();
    let closed = |id: &str| {
        let mut all = x.cards.iter().filter(|c| c.info.id.eq_ignore_ascii_case(id)).map(|c| c.info.state).chain(x.lines.iter().filter(|l| l.id.eq_ignore_ascii_case(id)).map(|l| l.state)).peekable();
        all.peek().is_some() && all.all(|s| !is_open(s))
    };
    let full = |p: &str| p.as_bytes().get(1) == Some(&b':') || p.starts_with(['/', '\\']);
    // A place is a project, the coordination root, or one folder when nothing says where its paths start.
    let at = |c: Option<&Card>, p: &str| -> Option<(Option<String>, Vec<String>)> {
        if full(p) {
            return Some(match (x.place)(p) {
                Some((id, rel)) => (Some(id.clone()), std::iter::once(format!("project:{id}")).chain(components(&rel)).collect()),
                None => (None, std::iter::once("disk:".to_string()).chain(components(p)).collect()),
            });
        }
        let rel = super::locks::check(p).ok()?;
        // `TASKS.md` or a report alone is the one of its own folder.
        let own = !p.contains(['/', '\\']) && is_expected(p);
        let (project, head) = match c {
            Some(c) if own => (c.project.map(String::from), format!("folder:{}", c.key)),
            Some(c) if c.in_project => (c.project.map(String::from), format!("project:{}", c.project.unwrap_or(""))),
            Some(c) => (c.project.map(String::from), format!("folder:{}", c.key)),
            None => (None, "coordination:".into()),
        };
        Some((project, std::iter::once(head).chain(components(&rel)).collect()))
    };
    for r in x.reservations.iter().filter(|r| r.state == "ok" && !r.mission.as_deref().is_some_and(closed)) {
        let head = r.project.as_ref().map_or("coordination:".to_string(), |p| format!("project:{p}"));
        let path = |p: &String| -> Vec<String> { std::iter::once(head.clone()).chain(components(p)).collect() };
        for p in &r.include {
            out.push(Hold { who: key_of(&r.owner), name: r.owner.clone(), mission: r.mission.clone().unwrap_or_default(), card: None, project: r.project.clone(), path: path(p), shown: p.clone(), except: r.exclude.iter().map(path).collect(), firm: true, lot: None });
        }
    }
    for c in x.cards.iter().filter(|c| is_open(c.info.state)) {
        let name = |k: &str| c.info.members.iter().find(|m| m.key == k).map_or(k.to_string(), |m| m.name.clone());
        for e in c.info.locks.iter().filter(|e| e.bad.is_none()) {
            let who = key_of(&e.owner);
            for p in &e.include {
                if let Some((project, path)) = at(Some(c), p) {
                    out.push(Hold { name: name(&who), who: who.clone(), mission: c.info.id.clone(), card: Some(c), project, path, shown: p.clone(), except: e.exclude.iter().filter_map(|p| at(Some(c), p)).map(|(_, p)| p).collect(), firm: true, lot: None });
                }
            }
        }
        for l in c.info.lots.iter().filter(|l| matches!(l.state, "assigned" | "accepted" | "doing" | "changes")) {
            for (k, p) in l.owners.iter().flat_map(|k| l.paths.iter().map(move |p| (k, p))) {
                if let Some((project, path)) = at(Some(c), p) {
                    out.push(Hold { who: k.clone(), name: name(k), mission: c.info.id.clone(), card: Some(c), project, path, shown: p.clone(), except: vec![], firm: l.state != "assigned", lot: Some(l) });
                }
            }
        }
    }
    out.retain(|h| h.path.len() > 1);
    out.truncate(MAX_HOLDS);
    out
}

/// Reservations of two AIs that are about the same file, or one inside the folder of the other.
fn meetings(out: &mut Out, x: &Input) {
    let all = holds(x);
    let mut by: HashMap<&[String], Vec<usize>> = HashMap::new();
    for (n, h) in all.iter().enumerate() {
        by.entry(&h.path).or_default().push(n);
    }
    let key = |h: &Hold| (h.card.map_or(String::new(), |c| c.key.to_string()), h.mission.clone(), h.who.clone());
    type Pair = ((String, String, String), (String, String, String), bool);
    let mut found: BTreeMap<Pair, (usize, usize, Vec<String>)> = BTreeMap::new();
    let mut looked = 0;
    let order: HashMap<&str, HashMap<&str, HashSet<&str>>> = x.cards.iter().filter(|c| is_open(c.info.state)).map(|c| (c.key, before_each(&c.info.lots))).collect();
    let after = |c: &Card, a: &Lot, b: &Lot| order.get(c.key).and_then(|o| o.get(a.id.as_str())).is_some_and(|s| s.contains(b.id.as_str()));
    'all: for (n, h) in all.iter().enumerate() {
        for len in 2..=h.path.len() {
            for &m in by.get(&h.path[..len]).map(Vec::as_slice).unwrap_or(&[]) {
                let o = &all[m];
                let same = len == h.path.len();
                looked += 1;
                if looked > 200_000 {
                    break 'all; // documents made to be slow: what was found is told
                }
                if (same && m <= n) || may_be_same(&h.who, &o.who) || o.except.iter().any(|e| h.path.starts_with(e)) || h.except.iter().any(|e| same && o.path.starts_with(e)) {
                    continue;
                }
                if let (Some(a), Some(b), Some(ca), Some(cb)) = (h.lot, o.lot, h.card, o.card) {
                    // Shared on purpose, or one after the other: an order was given.
                    if ca.key == cb.key && (a.id == b.id || after(ca, a, b) || after(ca, b, a)) {
                        continue;
                    }
                }
                let sure = same && h.firm && o.firm;
                let (first, second) = if key(h) <= key(o) { (n, m) } else { (m, n) };
                found.entry((key(&all[first]), key(&all[second]), sure)).or_insert((first, second, vec![])).2.push(h.shown.clone());
            }
        }
    }
    for ((ka, kb, sure), (a, b, files)) in found {
        let (a, b) = (&all[a], &all[b]);
        let (files, more) = few(files);
        let files: Vec<String> = files.iter().map(|f| out.pr.clean_path(f)).collect();
        let mission = if a.mission.is_empty() { b.mission.clone() } else { a.mission.clone() };
        let also = Some(b.mission.clone()).filter(|m| !m.is_empty() && *m != mission);
        out.add(Alert {
            id: id_of(&["clash", if sure { "same" } else { "near" }, &ka.0, &ka.1, &ka.2, &kb.0, &kb.1, &kb.2, &files.join("\n")]),
            kind: "clash", sure, info: false, card: a.card.or(b.card).map(|c| c.key.to_string()), mission, also, project: a.project.clone().or(b.project.clone()), who: vec![a.name.clone(), b.name.clone()], files, more, doc: None, rev: None, lot: None, ms: None, seen: false,
        });
    }
    // Reserved long ago in the root, by its own date.
    for r in x.reservations.iter().filter(|r| r.state == "ok") {
        let Some(since) = r.since.as_deref().and_then(parse_instant).map(|(ms, _)| ms).filter(|t| x.now - t > i64::from(x.days.max(1)) * DAY_MS) else { continue };
        let (files, more) = few(r.include.iter().map(|p| out.pr.clean_path(p)).collect());
        out.add(Alert { id: id_of(&["held", &r.id, &since.to_string()]), kind: "held", sure: false, info: false, card: None, mission: r.mission.clone().unwrap_or_default(), also: None, project: r.project.clone(), who: vec![r.owner.clone()], files, more, doc: None, rev: None, lot: None, ms: Some(since), seen: false });
    }
}

/// Several AIs whose work under way includes a build: on one computer they slow each other down, or use the same folder.
fn builds(out: &mut Out, x: &Input) {
    let mut at: Vec<(String, String, &Card)> = Vec::new();
    for c in x.cards.iter().filter(|c| is_open(c.info.state)) {
        for l in c.info.lots.iter().filter(|l| l.builds && matches!(l.state, "doing" | "accepted" | "changes")) {
            for k in &l.owners {
                let name = c.info.members.iter().find(|m| m.key == *k).map_or(k.clone(), |m| m.name.clone());
                if !at.iter().any(|(o, _, d)| o == k && d.key == c.key) {
                    at.push((k.clone(), name, c));
                }
            }
        }
    }
    let Some((who, _, c)) = at.first() else { return };
    let Some(other) = at.iter().skip(1).find(|(k, _, d)| d.key != c.key || !may_be_same(k, who)) else { return };
    let mut marks: Vec<String> = at.iter().map(|(k, _, c)| format!("{} {k}", c.key)).collect();
    marks.sort();
    let mut a = out.of(c, "builds", &marks.join("\n"), None);
    a.id = id_of(&["builds", &marks.join("\n")]);
    a.also = Some(other.2.info.id.clone()).filter(|m| *m != a.mission);
    a.who = unique(at.iter().map(|(_, n, _)| n.clone()).collect());
    a.sure = false;
    out.add(a);
}

/// Files changed in a place reserved for another, as announced by the agents or told by git.
fn touched(out: &mut Out, x: &Input) {
    type Who<'a> = (bool, &'a Option<String>, &'a Option<String>, &'a Vec<String>);
    let mut by: BTreeMap<Who, Vec<&Change>> = BTreeMap::new();
    for c in x.changes.iter().filter(|c| c.alert) {
        by.entry((c.kind == "conflict", &c.project, &c.holder, &c.by)).or_default().push(c);
    }
    for ((git, project, holder, who), list) in by {
        let kind = if git { "clash" } else { "touched" };
        let (files, more) = few(list.iter().map(|c| out.pr.clean_path(&c.path)).collect());
        out.add(Alert {
            id: id_of(&[kind, "git", project.as_deref().unwrap_or(""), holder.as_deref().unwrap_or(""), &who.join(" "), &files.join("\n"), &more.to_string()]),
            // An author that was announced is known; without one, only the change is.
            kind, sure: git || !who.is_empty(), info: false, card: None, mission: String::new(), also: None, project: project.clone(), who: unique(who.iter().cloned().chain(holder.clone()).collect()), files, more, doc: None, rev: None, lot: None,
            ms: list.iter().map(|c| c.alert_ms.max(c.at_ms)).max(), seen: false,
        });
    }
}
