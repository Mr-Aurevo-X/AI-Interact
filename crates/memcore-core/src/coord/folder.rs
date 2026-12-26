//! One coordination folder: the documents of a mission shared by several AIs, whoever makes them. Pure text in, plain facts out:
//! what is not written, or not understood, stays unknown and is never guessed. The disk is read by `src-tauri/src/coord_folders.rs`.
use super::docs::parse_instant;
use super::folder_words as w;
use super::locks::{self, Entry};
use super::privacy::Privacy;
use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

const MAX_LOTS: usize = 200;
const MAX_MEMBERS: usize = 30;
const MAX_MISSIONS: usize = 20;
const FUTURE_SLACK_MS: i64 = 10 * 60_000;
const MAX_LINE: usize = 20_000;

/// Documents opened to be understood. The others are only listed.
pub const READ: [&str; 4] = ["MISSION.md", "REGLES.md", "TASKS.md", "LOCKS.json"];
const FIXED: [&str; 11] =
    ["MISSION.md", "REGLES.md", "TASKS.md", "LOCKS.json", "BILAN.md", "ARCHITECTURE.md", "DECISIONS.md", "RISQUES.md", "INTEGRATION.md", "TESTS.md", "REPRISE.md"];

/// `MISSION-CODEX.md` as `("MISSION", "CODEX")`: the document of one AI.
pub fn of_one(name: &str) -> Option<(&'static str, &str)> {
    let stem = name.strip_suffix(".md")?;
    ["MISSION", "RETOUR", "REPRISE"].iter().find_map(|k| {
        let who = stem.strip_prefix(k)?.strip_prefix('-')?;
        // A second takeover by the same AI carries its date: it is still about that AI. A date alone is about no one.
        let who = match super::papers::stamp(stem).filter(|_| *k == "REPRISE") {
            Some(s) => who.strip_suffix(s)?.strip_suffix('-')?,
            None => who,
        };
        let ok = (1..=40).contains(&who.len()) && who.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-') && !who.starts_with('-') && !who.ends_with('-');
        ok.then_some((*k, who))
    })
}
/// A name this module knows. Nothing else in the folder is listed or opened.
pub fn is_expected(name: &str) -> bool {
    FIXED.contains(&name) || of_one(name).is_some() || name.strip_suffix(".md").is_some_and(|s| super::papers::stamp(s).is_some_and(|d| s.len() == "REPRISE-".len() + d.len() && s.starts_with("REPRISE-")))
}
pub fn is_read(name: &str) -> bool {
    READ.contains(&name) || of_one(name).is_some_and(|(k, _)| k != "MISSION")
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lot {
    pub id: String,
    pub owners: Vec<String>,
    pub result: String,
    pub files: String,
    pub depends: String,
    pub check: String,
    pub phase: String,
    pub state: &'static str,
    /// As written, only when it was not understood.
    pub raw: Option<String>,
    /// The state comes from a report newer than the table.
    pub reported: bool,
    /// The files as written, to compare them: `files` is only what is shown.
    #[serde(skip)]
    pub paths: Vec<String>,
    /// It puts the work of the others together, or it runs a build.
    #[serde(skip)]
    pub joins: bool,
    #[serde(skip)]
    pub builds: bool,
    #[serde(skip)]
    weight: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub percent: u32,
    /// The percentage counts the weights given by the lead, not the number of lots.
    pub weighted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    /// The name in file names: `CLAUDE-2`.
    pub key: String,
    pub name: String,
    pub role: Option<String>,
    pub lead: bool,
    pub reviewer: bool,
    pub state: &'static str,
    /// Where the state comes from: report | lots | mission | none.
    pub from: &'static str,
    pub done: usize,
    pub total: usize,
    pub mission: Option<String>,
    pub report: Option<String>,
    pub resume: Option<String>,
    /// For a takeover: the AI replaced, when its document names it.
    pub replaces: Option<String>,
    pub report_state: Option<&'static str>,
    pub report_ms: Option<i64>,
    pub rev: Option<String>,
    /// What blocks or has to be decided, as its report says.
    pub note: Option<String>,
}

/// Files reserved in the `LOCKS.json` of the mission itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Held {
    pub owner: String,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coordination {
    pub id: String,
    pub title: Option<String>,
    pub project_name: Option<String>,
    pub level: Option<&'static str>,
    pub state: &'static str,
    pub updated_ms: Option<i64>,
    pub members: Vec<Member>,
    pub lots: Vec<Lot>,
    pub progress: Option<Progress>,
    /// Every lot counted is finished, but the mission is still open.
    pub to_close: bool,
    /// A report was handed in and the lead has not said anything of it yet, as far as the documents tell.
    pub to_check: usize,
    /// Reports whose line names another mission or another AI than their file: nothing is taken from them.
    #[serde(skip)]
    pub odd: Vec<String>,
    /// The lines of its own `LOCKS.json`, as read.
    #[serde(skip)]
    pub locks: Vec<Entry>,
    /// The same, for the page. `held_sure`: false when that document could not be read, or not entirely understood.
    pub held: Vec<Held>,
    pub held_sure: bool,
}

/// The displayed state for a status code and its step.
pub fn state_of(status: &str, step: &str) -> &'static str {
    match (status, step) {
        ("ready", _) => "assigned",
        ("planned", _) => "waiting",
        ("in_progress", "accepted") => "accepted",
        ("in_progress", "changes") => "changes",
        ("in_progress", "validated") => "validated",
        ("in_progress", _) => "doing",
        ("waiting_review", "delivered") => "delivered",
        ("waiting_review", _) => "review",
        ("waiting_approval", _) => "decision",
        ("blocked", _) => "blocked",
        ("completed", _) => "closed",
        ("cancelled", _) => "cancelled",
        _ => "unknown",
    }
}
const DONE: [&str; 2] = ["validated", "closed"];
/// For someone with several lots, the state that matters most.
const FIRST: [&str; 13] = ["decision", "blocked", "changes", "doing", "accepted", "review", "delivered", "assigned", "waiting", "unknown", "validated", "closed", "cancelled"];

/// `Claude 2` as `CLAUDE-2`, the form used in file names.
pub fn key_of(name: &str) -> String {
    let mut out = String::new();
    for c in w::fold(name).chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_uppercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}
/// Two names that may be the same session: `CLAUDE` and `CLAUDE-2` cannot be told apart, `CLAUDE-1` and `CLAUDE-2` can.
pub fn may_be_same(a: &str, b: &str) -> bool {
    let bare = |long: &str, short: &str| long.strip_prefix(short).and_then(|r| r.strip_prefix('-')).is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
    a == b || bare(a, b) || bare(b, a)
}
fn name_of(key: &str) -> String {
    key.split('-').map(|p| p.chars().enumerate().map(|(i, c)| if i == 0 { c } else { c.to_ascii_lowercase() }).collect::<String>()).collect::<Vec<_>>().join(" ")
}

struct Mark {
    attrs: Vec<(String, String)>,
}
impl Mark {
    fn get(&self, k: &str) -> &str {
        self.attrs.iter().find(|(n, _)| n == k).map_or("", |(_, v)| v.trim())
    }
    fn at(&self, now: i64) -> Option<i64> {
        parse_instant(self.get("updated")).map(|(ms, _)| ms).filter(|ms| *ms <= now + FUTURE_SLACK_MS)
    }
}
/// `<!-- mission … -->` or `<!-- report … -->`.
fn mark(line: &str, kind: &str) -> Option<Mark> {
    static R: OnceLock<Regex> = OnceLock::new();
    let inner = line.trim().strip_prefix("<!--")?.trim_start().strip_prefix(kind)?;
    if !inner.starts_with(char::is_whitespace) {
        return None;
    }
    let re = R.get_or_init(|| Regex::new(r#"([A-Za-z_]+)="([^"]*)""#).unwrap());
    Some(Mark { attrs: re.captures_iter(inner.split("-->").next().unwrap_or("")).map(|c| (c[1].to_lowercase(), c[2].to_string())).collect() })
}
fn good_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_'))
}

/// The lines of a document, without the examples between fences.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut fence: Option<&str> = None;
    text.lines().filter(move |l| {
        let t = l.trim_start();
        let f = ["```", "~~~"].into_iter().find(|f| t.starts_with(f));
        match (fence, f) {
            (None, Some(f)) => fence = Some(f),
            (Some(open), Some(f)) if open == f => fence = None,
            (None, None) => return l.len() <= MAX_LINE,
            _ => {}
        }
        false
    })
}

/// The cells of a table row; `\|` is a character of the text.
fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let (mut out, mut cur, mut esc) = (Vec::new(), String::new(), false);
    for c in t.chars() {
        match c {
            '|' if esc => { cur.pop(); cur.push('|'); }
            '|' => out.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
        esc = c == '\\';
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}
fn is_rule(row: &[String]) -> bool {
    !row.is_empty() && row.iter().all(|c| c.contains('-') && c.chars().all(|x| matches!(x, '-' | ':' | ' ')))
}

/// Every table as (columns, rows).
fn tables(text: &str) -> Vec<(Vec<Option<&'static str>>, Vec<Vec<String>>)> {
    let mut out: Vec<(Vec<Option<&'static str>>, Vec<Vec<String>>)> = Vec::new();
    let mut head: Option<Vec<String>> = None;
    let mut inside = false;
    for l in lines(text) {
        if !l.trim_start().starts_with('|') {
            (head, inside) = (None, false);
            continue;
        }
        let row = cells(l);
        if inside {
            out.last_mut().unwrap().1.push(row);
        } else if is_rule(&row) && head.is_some() {
            out.push((head.take().unwrap().iter().map(|h| w::column(h)).collect(), Vec::new()));
            inside = true;
        } else {
            head = Some(row);
        }
    }
    out
}

struct Team<'a> {
    list: Vec<Member>,
    owner_name: &'a str,
    pr: &'a Privacy,
}
impl Team<'_> {
    /// The place of an AI in the list, added when it is new. The owner is a person, not one of the AIs.
    fn at(&mut self, raw: &str) -> Option<usize> {
        let name = self.pr.clean(raw.trim().trim_matches(['*', '`', '_', '"', '«', '»', ' ']));
        let key = key_of(&name);
        let who = w::fold(&name);
        if key.is_empty() || w::is_nobody(&name) || who == "owner" || (!self.owner_name.trim().is_empty() && who == w::fold(self.owner_name)) {
            return None;
        }
        if name.chars().count() > 40 || name.split_whitespace().count() > 4 {
            return None; // a sentence, not a name
        }
        if let Some(i) = self.list.iter().position(|m| m.key == key) {
            return Some(i);
        }
        if self.list.len() >= MAX_MEMBERS {
            return None;
        }
        let name = if name == key || name.chars().all(|c| !c.is_uppercase()) { name_of(&key) } else { name };
        self.list.push(Member {
            key, name, role: None, lead: false, reviewer: false, state: "unknown", from: "none", done: 0, total: 0, mission: None, report: None, resume: None,
            replaces: None, report_state: None, report_ms: None, rev: None, note: None,
        });
        Some(self.list.len() - 1)
    }
    fn role(&mut self, raw: &str, role: Option<String>) {
        if let (Some(i), Some(r)) = (self.at(raw), role) {
            let r = self.pr.clean(r.trim_matches(['*', ' ']));
            if self.list[i].role.is_none() && !r.is_empty() {
                self.list[i].role = Some(r);
            }
        }
    }
}

/// `docs`: the documents read (name, text). `names`: every expected document of the folder. Empty when nothing there is a mission.
pub fn parse(docs: &[(String, String)], names: &[String], owner_name: &str, pr: &Privacy, now: i64) -> Vec<Coordination> {
    let text = |n: &str| docs.iter().find(|(d, _)| d == n).map(|(_, t)| t.as_str());
    let main: Vec<&str> = ["TASKS.md", "MISSION.md", "REGLES.md"].iter().filter_map(|n| text(n)).collect();
    // The last dated line of each mission; without a date, the last one written.
    let mut marks: Vec<(String, Mark)> = Vec::new();
    for m in main.iter().flat_map(|t| lines(t)).filter_map(|l| mark(l, "mission")) {
        let id = m.get("id").to_string();
        if !good_id(&id) {
            continue;
        }
        match marks.iter().position(|(i, _)| *i == id) {
            Some(i) => {
                if m.at(now) >= marks[i].1.at(now) {
                    marks[i].1 = m;
                }
            }
            None if marks.len() < MAX_MISSIONS => marks.push((id, m)),
            None => {}
        }
    }
    let alone = marks.len() < 2;
    if marks.is_empty() {
        // Rules or a mission without its line: shown, with nothing said of its state.
        if !names.iter().any(|n| n == "MISSION.md" || n == "REGLES.md") {
            return Vec::new();
        }
        marks.push((String::new(), Mark { attrs: Vec::new() }));
    }
    marks.into_iter().map(|(id, m)| one(id, &m, alone, docs, &main, names, owner_name, pr, now)).collect()
}

#[allow(clippy::too_many_arguments)]
fn one(id: String, m: &Mark, alone: bool, docs: &[(String, String)], main: &[&str], names: &[String], owner_name: &str, pr: &Privacy, now: i64) -> Coordination {
    let at = m.at(now);
    let mut team = Team { list: Vec::new(), owner_name, pr };
    let mut lead = Some(m.get("owner").to_string()).filter(|s| !s.is_empty());
    let (mut level, mut project_name, mut heading) = (None, None, None);
    let mut lots: Vec<Lot> = Vec::new();
    let mut cut = false;
    // Several missions in the same documents: nobody can tell whose lots or team these are.
    for t in main.iter().filter(|_| alone) {
        let mut in_team = false;
        for l in lines(t).filter(|l| !l.trim_start().starts_with('|')) {
            if let Some(h) = l.trim_start().strip_prefix('#') {
                let h = h.trim_start_matches('#').trim();
                in_team = w::is_team_heading(h);
                heading = heading.or_else(|| Some(h.split_once('|').map_or(h, |(_, x)| x.trim()).to_string()));
                continue;
            }
            level = level.or_else(|| w::level(l));
            project_name = project_name.or_else(|| w::project(l));
            if let Some(x) = w::lead(l) {
                let (n, role) = w::name_role(&x);
                lead = lead.or_else(|| Some(n.clone()));
                team.role(&n, role);
                team.at(&n);
            }
            for (n, role) in w::team(l) {
                team.at(&n);
                team.role(&n, role);
            }
            if in_team {
                if let Some((n, r)) = l.trim_start().strip_prefix(['-', '*']).and_then(|x| x.split_once(':')) {
                    let (n, own) = w::name_role(n);
                    if team.at(&n).is_some() {
                        team.role(&n, own.or_else(|| Some(r.trim().trim_end_matches('.').to_string())));
                    }
                }
            }
        }
        let had = !lots.is_empty();
        for (cols, rows) in tables(t) {
            let col = |row: &[String], k: &str| cols.iter().position(|c| *c == Some(k)).and_then(|i| row.get(i)).cloned().unwrap_or_default();
            let has = |k: &str| cols.contains(&Some(k));
            if has("ai") && has("role") {
                for r in &rows {
                    let n = w::name_role(&col(r, "ai")).0;
                    team.role(&n, Some(col(r, "role")));
                }
            } else if has("lot") && has("state") && !had {
                let room = MAX_LOTS.saturating_sub(lots.len());
                cut |= rows.len() > room;
                for r in rows.iter().take(room) {
                    let owners: Vec<String> = w::split_flat(&col(r, "owner")).iter().filter_map(|n| team.at(&w::name_role(n).0).map(|i| team.list[i].key.clone())).collect();
                    let raw = col(r, "state");
                    let state = w::lot_state(&raw);
                    let c = |k: &str| pr.clean_path(&col(r, k).replace('`', ""));
                    let weight = col(r, "weight").replace(',', ".").trim().parse::<f64>().ok().filter(|x| *x > 0.0 && *x <= 1000.0).map(|x| (x * 100.0).round() as u32).filter(|x| *x > 0);
                    lots.push(Lot { id: c("lot"), owners, result: c("result"), files: c("files"), depends: c("depends"), check: c("check"), phase: c("phase"), state,
                        raw: (state == "unknown").then(|| pr.clean(&raw)), reported: false, weight,
                        paths: w::paths(&col(r, "files")), joins: w::is_join(&col(r, "result")), builds: w::is_build(&col(r, "result")) || w::is_build(&col(r, "check")) });
                }
            }
        }
    }
    // The documents of each AI say who takes part, even when no list does.
    for n in names.iter().filter(|_| alone) {
        if let Some((kind, who)) = of_one(n) {
            if let Some(i) = team.at(who) {
                let slot = match kind { "MISSION" => &mut team.list[i].mission, "RETOUR" => &mut team.list[i].report, _ => &mut team.list[i].resume };
                // Of several takeovers, the newest: the one with the latest date in its name.
                let dated = |x: &str| x.strip_suffix(".md").and_then(super::papers::stamp).map(String::from);
                if slot.as_deref().is_none_or(|old| dated(n) >= dated(old)) {
                    *slot = Some(n.clone());
                }
            }
        }
    }
    if let Some(l) = lead.as_deref().map(|l| w::name_role(l).0) {
        // "claude" leads, and the only Claude of the team is written "Claude 1".
        let k = key_of(&l);
        let near: Vec<usize> = team.list.iter().enumerate().filter(|(_, m)| m.key.strip_prefix(&k).is_some_and(|r| r.strip_prefix('-').is_some_and(|d| d.bytes().all(|b| b.is_ascii_digit())))).map(|(i, _)| i).collect();
        let i = if team.list.iter().any(|m| m.key == k) || near.len() != 1 { team.at(&l) } else { Some(near[0]) };
        if let Some(i) = i {
            team.list[i].lead = true;
            let x = team.list.remove(i);
            team.list.insert(0, x);
        }
    }
    let state = if id.is_empty() { "unknown" } else { state_of(m.get("status"), m.get("step")) };

    // Reports: what each AI says of its own work.
    let mut odd: Vec<String> = Vec::new();
    for (name, text) in docs {
        let Some((kind, who)) = of_one(name) else { continue };
        let Some(i) = team.list.iter().position(|x| x.key == who) else { continue };
        if kind == "REPRISE" {
            if team.list[i].resume.as_deref() != Some(name.as_str()) {
                continue;
            }
            team.list[i].replaces = lines(text).find_map(w::replaces).map(|x| pr.clean(&x));
            continue;
        }
        let said: Vec<Mark> = lines(text).filter_map(|l| mark(l, "report")).collect();
        let any = !said.is_empty();
        let ours = |r: &Mark| (id.is_empty() || r.get("mission").is_empty() || r.get("mission").eq_ignore_ascii_case(&id)) && (r.get("agent").is_empty() || may_be_same(&key_of(r.get("agent")), who));
        let Some(r) = said.into_iter().filter(ours).max_by_key(|r| r.at(now)) else {
            // It says it is about something else, or from someone else: never passed on as the report of this AI.
            if any && alone {
                team.list[i].report = None;
                odd.push(name.clone());
            }
            continue;
        };
        let mut s = state_of(r.get("status"), r.get("step"));
        // Nobody validates or closes their own work, except the lead.
        if DONE.contains(&s) && !team.list[i].lead {
            s = "delivered";
        }
        let x = &mut team.list[i];
        x.report_state = Some(s);
        x.report_ms = r.at(now);
        x.rev = Some(r.get("rev").to_string()).filter(|v| !v.is_empty() && v.len() <= 6);
        if matches!(s, "decision" | "blocked") {
            x.note = w::blocker(lines(text)).map(|n| pr.clean(&n));
        }
    }
    let mut to_check = 0;
    for i in 0..team.list.len() {
        let key = team.list[i].key.clone();
        let mine: Vec<usize> = lots.iter().enumerate().filter(|(_, l)| l.owners.contains(&key)).map(|(n, _)| n).collect();
        // Something that stops an AI is shown even when its report has no readable date: better once too often than hidden.
        // The same minute proves no order: what the lead decided on this AI (corrections asked, validated) then holds.
        let decided = mine.iter().any(|n| lots[*n].state == "changes") || (!mine.is_empty() && mine.iter().all(|n| DONE.contains(&lots[*n].state)));
        let stops = matches!(team.list[i].report_state, Some("blocked" | "decision"));
        let newer = match team.list[i].report_ms {
            Some(r) => at.is_none_or(|t| r > t || (r == t && (stops || !decided))),
            None => stops,
        };
        let left: Vec<usize> = mine.iter().copied().filter(|n| !DONE.contains(&lots[*n].state) && lots[*n].state != "cancelled").collect();
        let said = team.list[i].report_state;
        if let (true, Some(s), [n]) = (newer && s_known(said), said, left.as_slice()) {
            // A report is about one AI, not one lot: it moves the lot only when there is no doubt which one.
            if lots[*n].state != s {
                lots[*n].reported = true;
                lots[*n].raw = None;
            }
            lots[*n].state = s;
        }
        let from_lots = mine.iter().map(|n| lots[*n].state).min_by_key(|s| FIRST.iter().position(|f| f == s));
        let x = &mut team.list[i];
        (x.state, x.from) = match (said, from_lots) {
            (Some(s), _) if newer && s_known(said) => (s, "report"),
            (_, Some(s)) => (s, "lots"),
            (Some(s), None) => (s, "report"),
            (None, None) if x.lead => (state, "mission"),
            _ => ("unknown", "none"),
        };
        x.total = mine.iter().filter(|n| lots[**n].state != "cancelled").count();
        x.done = mine.iter().filter(|n| DONE.contains(&lots[**n].state)).count();
        x.reviewer = !x.lead && (x.role.as_deref().is_some_and(w::is_review) || (!mine.is_empty() && mine.iter().all(|n| w::is_review(&lots[*n].result))));
        if !x.lead && matches!(said, Some("delivered" | "review")) && matches!(x.state, "delivered" | "review") && !matches!(state, "closed" | "cancelled" | "validated") {
            to_check += 1;
        }
    }
    // Lots were left out: any figure would be wrong.
    let progress = if cut { None } else { progress(&lots) };
    let read = docs.iter().find(|(n, _)| alone && n == "LOCKS.json").map(|(_, t)| locks::parse_any(t, owner_name, pr));
    let held_sure = read.as_ref().map_or(!names.iter().any(|n| n == "LOCKS.json"), |r| r.skipped == 0);
    let locks = read.map_or_else(Vec::new, |r| r.entries);
    let paths = |l: &[String]| l.iter().map(|p| pr.clean_path(p)).collect();
    let held = locks.iter().filter(|e| e.bad.is_none()).map(|e| Held { owner: e.owner.clone(), include: paths(&e.include), exclude: paths(&e.exclude) }).collect();
    let open = !matches!(state, "closed" | "cancelled" | "decision" | "blocked");
    let title = Some(m.get("title").to_string()).filter(|t| !t.is_empty()).or(heading).map(|t| pr.clean(&t)).filter(|t| !t.is_empty());
    let updated_ms = team.list.iter().filter_map(|x| x.report_ms).chain(at).max();
    Coordination {
        to_close: open && (state == "validated" || progress.as_ref().is_some_and(|p| p.done == p.total)),
        id, title, project_name: project_name.map(|p| pr.clean(&p)), level, state, updated_ms, members: team.list, lots, progress, to_check, odd, locks, held, held_sure,
    }
}
fn s_known(s: Option<&'static str>) -> bool {
    s.is_some_and(|s| s != "unknown")
}

/// Lots finished out of those that count. Unknown as soon as one state is not understood: a figure would be invented.
fn progress(lots: &[Lot]) -> Option<Progress> {
    let kept: Vec<&Lot> = lots.iter().filter(|l| l.state != "cancelled").collect();
    if kept.is_empty() || kept.iter().any(|l| l.state == "unknown") {
        return None;
    }
    let weighted = kept.iter().all(|l| l.weight.is_some());
    let of = |l: &Lot| if weighted { u64::from(l.weight.unwrap_or(0)) } else { 1 };
    let all: u64 = kept.iter().map(|l| of(l)).sum();
    let done: u64 = kept.iter().filter(|l| DONE.contains(&l.state)).map(|l| of(l)).sum();
    Some(Progress { done: kept.iter().filter(|l| DONE.contains(&l.state)).count(), total: kept.len(), percent: (done * 100 / all) as u32, weighted })
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_798_300_000_000; // 2026-12-26

    fn read(files: &[(&str, &str)]) -> Vec<Coordination> {
        let docs: Vec<(String, String)> = files.iter().filter(|(n, _)| is_read(n)).map(|(n, t)| (n.to_string(), t.to_string())).collect();
        let names: Vec<String> = files.iter().map(|(n, _)| n.to_string()).collect();
        parse(&docs, &names, "Aurore", &Privacy::default(), NOW)
    }
    fn member<'a>(c: &'a Coordination, key: &str) -> &'a Member {
        c.members.iter().find(|m| m.key == key).unwrap_or_else(|| panic!("no {key} in {:?}", c.members.iter().map(|m| &m.key).collect::<Vec<_>>()))
    }
    const RULES: &str = "# HUB-1 | Règles communes\n\n- Projet : Démo été, `D:\\Demo été`\n- Niveau : standard\n- Pilote : Claude. Participants : Claude (tests, intégration), Codex (conversion), Gemini (affichage)\n- Demande d’Aurore : rien.\n";
    const HEAD: &str = "| Lot | Responsable | Résultat attendu | Fichiers réservés | Dépend de | Vérification de fin | État |\n|---|---|---|---|---|---|---|\n";
    fn tasks(status: &str, at: &str, rows: &str) -> String {
        format!("# HUB-1 | Lots\n<!-- mission id=\"HUB-1\" {status} owner=\"claude\" title=\"Refonte\" updated=\"{at}\" -->\n\n{HEAD}{rows}\n")
    }
    fn report(who: &str, status: &str, at: &str, more: &str) -> String {
        format!("# HUB-1 | Retour\n<!-- report mission=\"HUB-1\" agent=\"{who}\" {status} rev=\"2\" updated=\"{at}\" -->\n{more}\n")
    }

    #[test]
    fn a_standard_mission_gives_team_lots_and_progress() {
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | Conversion | `src/a.py` | aucune | ok | Validée |\n| 2 | Gemini | Écran | `b\\|c.py` | 1 | ok | En cours |\n| 3 | Claude | Tests | x | 1, 2 | ok | En attente |\n| 4 | Codex | Vieux | x | - | ok | Annulée |\n");
        let c = &read(&[("REGLES.md", RULES), ("TASKS.md", &t), ("MISSION-CODEX.md", ""), ("MISSION-GEMINI.md", "")])[0];
        assert_eq!((c.id.as_str(), c.title.as_deref(), c.level, c.state), ("HUB-1", Some("Refonte"), Some("standard"), "doing"));
        assert_eq!(c.project_name.as_deref(), Some("Démo été"));
        assert_eq!(c.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Claude", "Codex", "Gemini"]);
        assert_eq!(member(c, "CODEX").role.as_deref(), Some("conversion"));
        assert!(member(c, "CLAUDE").lead && !member(c, "CODEX").lead);
        assert_eq!(c.progress, Some(Progress { done: 1, total: 3, percent: 33, weighted: false }));
        assert_eq!((member(c, "CODEX").done, member(c, "CODEX").total), (1, 1));
        assert_eq!(c.lots[1].files, "b|c.py");
        assert!(!c.to_close);
    }

    #[test]
    fn the_newest_of_the_table_and_the_report_wins() {
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | a | x | - | ok | Attribuée |\n| 2 | Claude | b | x | - | ok | En attente |\n");
        let newer = report("codex", "status=\"waiting_review\" step=\"delivered\"", "2026-12-26T11:00+01:00", "");
        let c = &read(&[("TASKS.md", &t), ("RETOUR-CODEX.md", &newer)])[0];
        assert_eq!((c.lots[0].state, c.lots[0].reported, member(c, "CODEX").from, c.to_check), ("delivered", true, "report", 1));
        let older = report("codex", "status=\"waiting_review\" step=\"delivered\"", "2026-12-26T09:00+01:00", "");
        let c = &read(&[("TASKS.md", &t), ("RETOUR-CODEX.md", &older)])[0];
        assert_eq!((c.lots[0].state, c.lots[0].reported, member(c, "CODEX").from, c.to_check), ("assigned", false, "lots", 0));
        assert_eq!(member(c, "CODEX").report_state, Some("delivered"));
    }

    #[test]
    fn a_block_without_a_readable_date_is_not_hidden() {
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | a | x | - | ok | Attribuée |\n");
        for (status, state) in [("blocked", "blocked"), ("waiting_approval", "decision"), ("waiting_review", "assigned")] {
            let r = report("codex", &format!("status=\"{status}\""), "soon", "");
            assert_eq!(member(&read(&[("REGLES.md", RULES), ("TASKS.md", &t), ("RETOUR-CODEX.md", &r)])[0], "CODEX").state, state, "{status}");
        }
    }
    #[test]
    fn a_report_never_validates_its_own_work_nor_moves_a_lot_in_doubt() {
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | a | x | - | ok | En cours |\n");
        let me = report("codex", "status=\"completed\"", "2026-12-26T11:00+01:00", "");
        let c = &read(&[("TASKS.md", &t), ("RETOUR-CODEX.md", &me)])[0];
        assert_eq!((c.lots[0].state, c.progress.as_ref().unwrap().done), ("delivered", 0));
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | a | x | - | ok | En cours |\n| 2 | Codex | b | x | - | ok | En attente |\n");
        let c = &read(&[("TASKS.md", &t), ("RETOUR-CODEX.md", &me)])[0];
        assert_eq!((c.lots[0].state, c.lots[1].state), ("doing", "waiting"));
    }

    #[test]
    fn progress_is_unknown_rather_than_invented() {
        for rows in ["| 1 | Codex | a | x | - | ok | presque |\n| 2 | Codex | a | x | - | ok | Validée |\n", ""] {
            let c = &read(&[("TASKS.md", &tasks("status=\"in_progress\"", "2026-12-26", rows))])[0];
            assert_eq!(c.progress, None, "{rows}");
        }
        let c = &read(&[("TASKS.md", &tasks("status=\"in_progress\"", "2026-12-26", "| 1 | Codex | a | x | - | ok | presque |\n"))])[0];
        assert_eq!(c.lots[0].raw.as_deref(), Some("presque"));
    }

    #[test]
    fn weights_and_phases_of_an_advanced_mission() {
        let t = "<!-- mission id=\"A-1\" status=\"in_progress\" updated=\"2026-12-26\" -->\n| Lot | Responsable | Résultat | Phase | Poids | État |\n|:--|---|---|---|--:|---|\n| 1 | Codex | a | Base | 3 | Validée |\n| 2 | Codex | b | Écran | 1 | En cours |\n";
        let c = &read(&[("REGLES.md", "- Niveau : avancé\n"), ("TASKS.md", t)])[0];
        assert_eq!((c.level, c.progress.clone()), (Some("advanced"), Some(Progress { done: 1, total: 2, percent: 75, weighted: true })));
        assert_eq!(c.lots[1].phase, "Écran");
        let half = t.replace("| 1 | En cours", "|  | En cours");
        assert_eq!(read(&[("TASKS.md", &half)])[0].progress, Some(Progress { done: 1, total: 2, percent: 50, weighted: false }));
    }

    #[test]
    fn a_simple_mission_lives_in_one_document_with_two_of_the_same_ai() {
        let m = format!("# Mission C-1 : message clair\n\nProjet : Démo, `D:\\Demo`\n\nVérification : ok. Niveau : Simple.\n\n## Équipe\n- Claude 1 : pilote (coordination, bilan)\n- Codex : correction\n- Claude 2 : test\n\n## Lots\n<!-- mission id=\"C-1\" status=\"ready\" owner=\"Claude 1\" title=\"Clair\" updated=\"2026-12-26T09:53:17+01:00\" -->\n\n{HEAD}| L1 | Codex | a | x | - | ok | ready |\n| L2 | Claude 2 | b | x | - | ok | ready |\n| L3 | Claude 1 | c | x | - | ok | planned |\n\n## Fichiers réservés\n- `a` : Codex\n");
        let c = &read(&[("MISSION.md", &m), ("MISSION-CLAUDE-2.md", ""), ("MISSION-CODEX.md", "")])[0];
        assert_eq!((c.level, c.state), (Some("simple"), "assigned"));
        assert_eq!(c.members.iter().map(|m| m.key.as_str()).collect::<Vec<_>>(), ["CLAUDE-1", "CODEX", "CLAUDE-2"]);
        assert!(member(c, "CLAUDE-1").lead);
        assert_eq!(member(c, "CLAUDE-2").mission.as_deref(), Some("MISSION-CLAUDE-2.md"));
        assert_eq!(member(c, "CLAUDE-1").state, "waiting");
        // Written "claude" on the line: still Claude 1 when it is the only one.
        let c = &read(&[("MISSION.md", &m.replace("owner=\"Claude 1\"", "owner=\"claude\"").replace("Claude 2", "Gemini"))])[0];
        assert!(member(c, "CLAUDE-1").lead && c.members.len() == 3);
    }

    #[test]
    fn an_unusual_ai_and_the_owner_are_told_apart() {
        let t = tasks("status=\"in_progress\"", "2026-12-26", "| 1 | Mon IA maison | a | x | - | ok | En cours |\n| 2 | Aurore | choisir | x | - | ok | Décision nécessaire |\n| 3 | à définir | b | x | - | ok | En attente |\n| 4 | Codex et Gemini | b | x | - | ok | En attente |\n");
        let c = &read(&[("TASKS.md", &t), ("MISSION-MON-IA-MAISON.md", "")])[0];
        assert_eq!(c.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Claude", "Mon IA maison", "Codex", "Gemini"]);
        assert!(member(c, "MON-IA-MAISON").mission.is_some());
        assert!(c.lots[1].owners.is_empty() && c.lots[3].owners.len() == 2);
    }

    #[test]
    fn a_decision_gives_its_question_and_a_finished_mission_waits_to_be_closed() {
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | a | x | - | ok | En cours |\n");
        let r = report("codex", "status=\"waiting_approval\"", "2026-12-26T10:30+01:00", "- Blocages et décisions nécessaires : garder l’ancien format ?");
        let c = &read(&[("TASKS.md", &t), ("RETOUR-CODEX.md", &r)])[0];
        assert_eq!((member(c, "CODEX").state, member(c, "CODEX").note.as_deref()), ("decision", Some("garder l’ancien format ?")));
        let all = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "| 1 | Codex | a | x | - | ok | Clôturée |\n");
        assert!(read(&[("TASKS.md", &all)])[0].to_close);
        assert!(!read(&[("TASKS.md", &all.replace("status=\"in_progress\"", "status=\"completed\""))])[0].to_close);
    }

    #[test]
    fn a_takeover_names_the_ai_replaced_and_a_change_of_lead_is_followed() {
        let t = tasks("status=\"in_progress\"", "2026-12-26T10:00+01:00", "").replace("owner=\"claude\"", "owner=\"codex\"");
        let c = &read(&[("REGLES.md", RULES), ("TASKS.md", &t), ("REPRISE-CODEX.md", "# HUB-1 | Reprise par Codex, remplacement de Claude\n")])[0];
        assert!(member(c, "CODEX").lead && !member(c, "CLAUDE").lead);
        assert_eq!(member(c, "CODEX").replaces.as_deref(), Some("Claude"));
    }

    #[test]
    fn several_missions_in_one_document_are_kept_apart_and_examples_are_not_read() {
        let t = format!("<!-- mission id=\"A-1\" status=\"in_progress\" updated=\"2026-12-25\" -->\n<!-- mission id=\"A-2\" status=\"completed\" updated=\"2026-12-25\" -->\n<!-- mission id=\"A-1\" status=\"blocked\" updated=\"2026-12-26\" -->\n~~~\n<!-- mission id=\"X-9\" status=\"ready\" updated=\"2026-12-26\" -->\n~~~\n{HEAD}| 1 | Codex | a | x | - | ok | Validée |\n");
        let c = read(&[("TASKS.md", &t)]);
        assert_eq!(c.iter().map(|c| (c.id.as_str(), c.state)).collect::<Vec<_>>(), [("A-1", "blocked"), ("A-2", "closed")]);
        assert!(c.iter().all(|c| c.lots.is_empty() && c.progress.is_none()));
    }

    #[test]
    fn a_folder_without_a_mission_is_nothing_and_one_without_its_line_is_unknown() {
        assert!(read(&[("TASKS.md", "# Notes\n")]).is_empty());
        assert!(read(&[("TESTS.md", "")]).is_empty());
        let c = &read(&[("REGLES.md", RULES)])[0];
        assert_eq!((c.id.as_str(), c.state, c.progress.is_none()), ("", "unknown", true));
        // Unknown status, future date, wrong number: nothing breaks, nothing is claimed.
        assert_eq!(read(&[("TASKS.md", &tasks("status=\"almost\"", "2036-12-26", ""))])[0].state, "unknown");
        assert_eq!(read(&[("TASKS.md", &tasks("status=\"almost\"", "2036-12-26", ""))])[0].updated_ms, None);
    }

    #[test]
    fn only_expected_names_are_known() {
        for n in ["MISSION.md", "MISSION-CLAUDE-2.md", "RETOUR-CODEX.md", "REPRISE-GEMINI.md", "LOCKS.json"] {
            assert!(is_expected(n), "{n}");
        }
        for n in ["notes.md", "MISSION-.md", "MISSION-a b.md", "MISSION-..\\X.md", "mission.md", "RETOUR-CODEX.md.bak", "MISSION-CODEX.txt"] {
            assert!(!is_expected(n), "{n}");
        }
    }

    #[test]
    fn a_huge_document_stays_bounded() {
        let rows = "| 1 | Codex | a | x | - | ok | En cours |\n".repeat(5000);
        let t = tasks("status=\"in_progress\"", "2026-12-26", &rows) + &"x".repeat(900_000);
        let from = std::time::Instant::now();
        assert_eq!(read(&[("TASKS.md", &t)])[0].lots.len(), MAX_LOTS);
        assert!(from.elapsed().as_secs() < 5);
    }
}
