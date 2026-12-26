//! `LOCKS.json`: who reserved which files. Reads the plain form (`mode` and lists of strings) and the richer objects.
use super::components;
use super::privacy::Privacy;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

const MAX_ENTRIES: usize = 200;
/// Files looked for one by one, in the coordination folder and in every project: those of the entries that do not say where.
const MAX_SEARCHED: usize = 400;
/// Declared files and exceptions looked for in the one place where they are said to be. After that they are not looked for, and said so.
const MAX_CHECKED: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub owner: String,
    pub raw: String,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// `coordination`, `project` or none (then found by looking).
    pub base: Option<String>,
    pub project: Option<String>,
    pub mission: Option<String>,
    pub since: Option<String>,
    /// Why the entry is not understood.
    pub bad: Option<String>,
}

impl Entry {
    /// Where it says its files are: `None` = the coordination folder. Nothing when they have to be looked for.
    fn declared(&self) -> Option<Option<&str>> {
        match (self.base.as_deref(), self.project.as_deref()) {
            (Some("coordination"), _) => Some(None),
            (_, Some(id)) => Some(Some(id)),
            _ => None,
        }
    }
}

impl Reservation {
    /// The form shown on screen. The reservation itself keeps the paths as written: they are what files are compared with.
    pub fn shown(&self, p: &Privacy) -> Reservation {
        let paths = |v: &[String]| v.iter().map(|s| p.clean_path(s)).collect();
        Reservation { id: p.clean_path(&self.id), include: paths(&self.include), exclude: paths(&self.exclude), unseen: paths(&self.unseen), project: self.project.as_deref().map(|s| p.clean_path(s)), ..self.clone() }
    }
}

pub struct LockParse {
    pub entries: Vec<Entry>,
    /// Entries and keys not understood or beyond the limit.
    pub skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reservation {
    pub id: String,
    pub owner: String,
    /// Where the files are when `state` is `ok`; only what the entry declared otherwise.
    pub base: Option<String>,
    pub project: Option<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Paths of `include` and `exclude` that were not found where this reservation is, or not looked for. They count all the same: a file may be
    /// reserved before it is created. But nothing says that they are about this project, so they are not told as if it were sure.
    pub unseen: Vec<String>,
    pub mission: Option<String>,
    pub since: Option<String>,
    /// ok | ambiguous | not_found | not_understood. Only `ok` reserves anything.
    pub state: String,
    pub reason: Option<String>,
    pub raw: String,
}

const DEVICES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
    "LPT8", "LPT9",
];

/// A relative path as written in a reservation, normalised to `/`; the reason when it is refused.
pub fn check(rel: &str) -> Result<String, &'static str> {
    let t = rel.trim();
    if t.is_empty() {
        return Err("empty");
    }
    if t.len() > 260 {
        return Err("too long");
    }
    if t.chars().any(|c| c.is_control()) {
        return Err("control character");
    }
    if t.starts_with("\\\\") || t.starts_with("//") {
        return Err("network path");
    }
    if t.starts_with('/') || t.starts_with('\\') {
        return Err("absolute path");
    }
    if t.contains(':') {
        return Err("drive or stream");
    }
    for c in t.split(['/', '\\']).filter(|c| !c.is_empty()) {
        if c == ".." {
            return Err("parent folder");
        }
        if c == "." {
            continue;
        }
        let stem = c.split('.').next().unwrap_or("").to_uppercase();
        if DEVICES.contains(&stem.as_str()) {
            return Err("device name");
        }
        if let Some(i) = c.find('~') {
            if c[i + 1..].starts_with(|d: char| d.is_ascii_digit()) {
                return Err("short name");
            }
        }
        if c.ends_with('.') || c.ends_with(' ') {
            return Err("trailing dot or space");
        }
    }
    Ok(t.replace('\\', "/"))
}

fn person(key: &str, owner_name: &str) -> Option<String> {
    let l = key.trim().to_lowercase();
    match l.as_str() {
        "claude" | "codex" | "owner" => Some(l),
        _ if !owner_name.trim().is_empty() && l == owner_name.trim().to_lowercase() => Some("owner".into()),
        _ => None,
    }
}

/// `dir/ except dir/sub/ except …`
fn from_string(owner: &str, raw: &str, p: &Privacy) -> Entry {
    let mut parts = raw.split(" except ");
    let mut e = Entry { owner: owner.into(), raw: p.clean_path(raw), include: vec![], exclude: vec![], base: None, project: None, mission: None, since: None, bad: None };
    let inc = parts.next().unwrap_or("");
    match check(inc) {
        Ok(v) => e.include.push(v),
        Err(r) => e.bad = Some(r.into()),
    }
    for x in parts {
        match check(x) {
            Ok(v) => e.exclude.push(v),
            Err(r) => e.bad = e.bad.take().or(Some(r.into())),
        }
    }
    e
}

fn from_object(owner: &str, o: &serde_json::Map<String, Value>, p: &Privacy) -> Entry {
    let list = |k: &str| -> Vec<String> { o.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let text = |k: &str| o.get(k).and_then(|v| v.as_str()).map(|s| p.clean(s)).filter(|s| !s.is_empty());
    let raw = format!("{}", Value::Object(o.clone()));
    let mut e = Entry { owner: owner.into(), raw: p.clean(&raw), include: vec![], exclude: vec![], base: None, project: o.get("project").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()), mission: text("mission"), since: text("since"), bad: None };
    match o.get("base").and_then(|v| v.as_str()) {
        None => {}
        Some("coordination") => e.base = Some("coordination".into()),
        Some("project") => e.base = Some("project".into()),
        Some(_) => e.bad = Some("unknown base".into()),
    }
    let inc = list("include");
    if inc.is_empty() {
        e.bad = e.bad.take().or(Some("empty".into()));
    }
    for x in inc.iter().take(50) {
        match check(x) {
            Ok(v) => e.include.push(v),
            Err(r) => e.bad = e.bad.take().or(Some(r.into())),
        }
    }
    for x in list("exclude").iter().take(50) {
        match check(x) {
            Ok(v) => e.exclude.push(v),
            Err(r) => e.bad = e.bad.take().or(Some(r.into())),
        }
    }
    e
}

pub fn parse(text: &str, owner_name: &str, p: &Privacy) -> LockParse {
    parse_as(text, p, &|key| person(key, owner_name))
}
/// The same for the folder of one coordination, where any AI may take part: a name that is not known is kept as written.
pub fn parse_any(text: &str, owner_name: &str, p: &Privacy) -> LockParse {
    parse_as(text, p, &|key| person(key, owner_name).or_else(|| Some(p.clean(key.trim())).filter(|k| !k.is_empty() && k.chars().count() <= 40)))
}

fn parse_as(text: &str, p: &Privacy, who: &dyn Fn(&str) -> Option<String>) -> LockParse {
    let mut out = LockParse { entries: Vec::new(), skipped: 0 };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        out.skipped = 1;
        return out;
    };
    let mut searched = 0;
    for (key, v) in &root {
        if key == "mode" || key == "version" {
            continue;
        }
        let (Some(owner), Some(list)) = (who(key), v.as_array()) else {
            out.skipped += 1;
            continue;
        };
        for item in list {
            if out.entries.len() >= MAX_ENTRIES {
                out.skipped += 1;
                continue;
            }
            let e = match item {
                Value::String(s) => from_string(&owner, s, p),
                Value::Object(o) => from_object(&owner, o, p),
                _ => {
                    out.skipped += 1;
                    continue;
                }
            };
            if e.bad.is_some() {
                out.skipped += 1;
            } else if e.declared().is_none() {
                searched += e.include.len();
                if searched > MAX_SEARCHED {
                    out.skipped += 1;
                    continue;
                }
            }
            out.entries.push(e);
        }
    }
    out
}

/// Where a part of an entry was found: in one place (`None` = the coordination folder), nowhere, or in several places.
#[derive(Clone, Copy, PartialEq)]
enum Found<'a> {
    At(Option<&'a str>),
    Nowhere,
    Several,
}

/// The files of an entry by where they are, in the order they are written, each part with the exceptions that are about it. A
/// declared place is taken as it is, as long as it is known. Without one each file is looked for: what is not found, or
/// in several places, is never supposed to be with the others, it could be a file of a private project.
fn parts<'a>(e: &'a Entry, projects: &'a [String], exists: &dyn Fn(Option<&str>, &str) -> bool) -> Vec<(Found<'a>, Vec<String>, Vec<String>)> {
    if let Some(place) = e.declared() {
        let known = place.map_or(true, |id| projects.iter().any(|p| p == id));
        let found = if known { Found::At(place) } else { Found::Nowhere };
        return vec![(found, e.include.clone(), e.exclude.clone())];
    }
    let folder = e.base.is_none().then_some(None);
    let places: Vec<Option<&str>> = folder.into_iter().chain(projects.iter().map(|x| Some(x.as_str()))).collect();
    let at: Vec<Vec<Option<&str>>> = e.include.iter().map(|x| places.iter().copied().filter(|p| exists(*p, x)).collect()).collect();
    // The only place where all those that exist are: it settles the ones that are elsewhere too.
    let mut all = places.iter().copied().filter(|p| at.iter().all(|v| v.is_empty() || v.contains(p)));
    let common = all.next().filter(|_| all.next().is_none());
    let mut out: Vec<(Found, Vec<String>, Vec<String>)> = Vec::new();
    for (x, v) in e.include.iter().zip(&at) {
        let found = match (v.as_slice(), common) {
            ([], _) => Found::Nowhere,
            ([one], _) => Found::At(*one),
            (_, Some(p)) => Found::At(p),
            _ => Found::Several,
        };
        match out.iter_mut().find(|o| o.0 == found) {
            Some(o) => o.1.push(x.clone()),
            None => out.push((found, vec![x.clone()], Vec::new())),
        }
    }
    if let [one] = out.as_mut_slice() {
        one.2 = e.exclude.clone();
        return out;
    }
    let mut left = Vec::new();
    for x in &e.exclude {
        let path = components(x);
        let mut told = false;
        // inside a file of this part, or a folder around it
        for o in out.iter_mut().filter(|o| o.1.iter().map(|i| components(i)).any(|i| covers(&i, &path) || covers(&path, &i))) {
            o.2.push(x.clone());
            told = true;
        }
        if !told {
            left.push(x.clone());
        }
    }
    if !left.is_empty() {
        out.push((Found::Several, Vec::new(), left)); // about none of them: told without effect
    }
    out
}

/// Settles where each entry lives: one reservation for each place it is about. `exists(project, path)`: `None` = the coordination
/// folder, `Some(id)` = a project.
pub fn resolve(entries: Vec<Entry>, projects: &[String], exists: &dyn Fn(Option<&str>, &str) -> bool) -> Vec<Reservation> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut left = MAX_CHECKED;
    for e in entries {
        let settled = match &e.bad {
            Some(_) => vec![(Found::Nowhere, e.include.clone(), e.exclude.clone())],
            None => parts(&e, projects, exists),
        };
        for (found, include, exclude) in settled {
            let name = format!("{}:{}", e.owner, include.first().unwrap_or(&e.raw));
            let (mut id, mut n) = (name.clone(), ids.len());
            while !ids.insert(id.clone()) {
                id = format!("{name}#{n}");
                n += 1;
            }
            // what the entry declares stays known without effect: a private project is still recognised as such
            let mut base = e.base.clone();
            let mut project = e.project.clone().filter(|_| e.base.as_deref() != Some("coordination"));
            let mut unseen = Vec::new();
            let state = match found {
                _ if e.bad.is_some() => "not_understood",
                Found::At(p) => {
                    base = Some(if p.is_none() { "coordination" } else { "project" }.into());
                    project = p.map(String::from);
                    // Without a declared place, the files are here because they were found here.
                    let said = if e.declared().is_some() { &include[..] } else { &[] };
                    for x in said.iter().chain(&exclude) {
                        let look = left > 0;
                        left -= look as usize;
                        if !(look && exists(p, x)) {
                            unseen.push(x.clone());
                        }
                    }
                    "ok"
                }
                Found::Nowhere => "not_found",
                Found::Several => "ambiguous",
            };
            out.push(Reservation {
                id,
                owner: e.owner.clone(),
                base,
                project,
                include,
                exclude,
                unseen,
                mission: e.mission.clone(),
                since: e.since.clone(),
                state: state.into(),
                reason: e.bad.clone(),
                raw: e.raw.clone(),
            });
        }
    }
    out
}

fn covers(prefix: &[String], path: &[String]) -> bool {
    !prefix.is_empty() && prefix.len() <= path.len() && prefix.iter().zip(path).all(|(a, b)| a == b)
}

/// The reservation that covers `path` of `project` (`None` = coordination folder): folder by folder, case-insensitive,
/// an exclusion wins, the most precise entry wins, the first one on a tie.
pub fn holder<'a>(res: &'a [Reservation], project: Option<&str>, path: &str) -> Option<&'a Reservation> {
    let pc = components(path);
    let mut best: Option<(usize, &Reservation)> = None;
    for r in res.iter().filter(|r| r.state == "ok" && r.project.as_deref() == project) {
        if r.exclude.iter().any(|x| covers(&components(x), &pc)) {
            continue;
        }
        let depth = r.include.iter().map(|x| components(x)).filter(|c| covers(c, &pc)).map(|c| c.len()).max();
        if let Some(d) = depth {
            if best.map(|(bd, _)| d > bd).unwrap_or(true) {
                best = Some((d, r));
            }
        }
    }
    best.map(|(_, r)| r)
}
