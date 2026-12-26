//! Judges changed files: who could have written them. A change is never attributed without an announcement or a
//! reservation; when nothing explains it, it is said so.
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// An agent is active during an action and this long after.
pub const ACTIVE_MS: i64 = 2 * 60_000;
/// Two agents announcing the same file less than this apart are signalled.
pub const NEAR_MS: i64 = 30 * 60_000;
const KEEP_MS: i64 = 24 * 3_600_000;
/// How long after a write its announcement may still be received, or before a look that found nothing.
pub const GAP_MS: i64 = 15_000;
/// The clock that dates files moves by steps (16 ms on Windows): a file may seem written just before the command that wrote it.
const TICK_MS: i64 = 50;
/// What is kept in memory for `KEEP_MS`: the oldest leaves first, and the loss is counted (see `lost`).
pub const MAX_ANN: usize = 5_000;
pub const MAX_ACT: usize = 5_000;
/// Judgements that an announcement handled late may still correct: for how long, and how many (beyond, they are final).
const RECENT_MS: i64 = 60_000;
pub const MAX_RECENT: usize = 2_000;
pub const MAX_CHANGES: usize = 200;
/// Before any time (far enough from the limit to be added to).
const NEVER: i64 = i64::MIN / 2;

pub fn key(project: Option<&str>, path: &str) -> String {
    format!("{}:{}", project.unwrap_or("coordination"), path.to_lowercase())
}

/// Which verdict stays when a file is judged again. The level shown is another thing: any modified file is at 2.
fn rank(kind: &str) -> u8 {
    match kind {
        "conflict" => 5,
        "other_announced" | "two_agents" => 4,
        "unexplained" => 3,
        "holder_indirect" => 2,
        "unreserved" => 1,
        _ => 0,
    }
}

#[derive(Debug, Clone)]
pub struct ChangedFile {
    pub project: Option<String>,
    pub path: String,
    /// Content fingerprint: the same value means the same content.
    pub fp: u64,
    /// Modification time of the file.
    pub date_ms: Option<i64>,
    pub holder: Option<String>,
    /// Unmerged entry in git.
    pub conflict: bool,
    /// Branch or commit moved in the same round.
    pub git_moved: bool,
    /// It was already changed at the previous look, but nobody had reserved or announced it then.
    pub was_dirty: bool,
    /// When its content was read (never before the time of the round).
    pub seen_ms: i64,
}

pub struct Round {
    /// When the round began, before anything was read.
    pub now: i64,
    pub files: Vec<ChangedFile>,
    /// Projects read without error this round (`None` = the coordination folder). The others are left as they were.
    pub projects_ok: Vec<Option<String>>,
    /// Files (see `key`) that could not be found just now: left as they were, a file being replaced comes back.
    pub absent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: String,
    pub project: Option<String>,
    pub path: String,
    pub holder: Option<String>,
    pub by: Vec<String>,
    pub unnamed_by: Vec<String>,
    /// Other agents at work in that very place at that time. It never says who wrote.
    pub active: Vec<String>,
    pub kind: String,
    pub level: u8,
    pub alert: bool,
    pub at_ms: i64,
    pub alert_ms: i64,
    pub git_moved: bool,
}

/// Where an agent works: a project id, or `None` for the coordination folder.
pub type Place = Option<String>;

/// How much an activity says about a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Near {
    /// From elsewhere: a folder above it, a place inside it, or a command that may reach it. It does not say the agent was there.
    Around,
    /// In that very place.
    Here,
}

struct Ann {
    at: i64,
    /// When the tool was over, once it is known. Equal to `at`: only the end was announced.
    done: Option<i64>,
    agent: String,
    key: Option<String>,
    /// Kept for a write whose file is not known.
    places: Vec<Place>,
}

impl Ann {
    fn end(&self) -> i64 {
        self.done.unwrap_or(self.at)
    }
}

/// The announcements that changes already used: an announcement is about one change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Used {
    /// When the last of these changes was seen.
    upto: i64,
    /// Those made after that look and used all the same, by agent and time.
    also: Vec<(String, i64)>,
}

impl Used {
    fn upto(t: i64) -> Used {
        Used { upto: t, also: Vec::new() }
    }
    /// A tool that ended well after that look may have written since.
    fn has(&self, x: &Ann) -> bool {
        (x.at <= self.upto && x.end() <= self.upto + GAP_MS) || self.also.iter().any(|(g, t)| *t == x.at && *g == x.agent)
    }
}

struct Act {
    agent: String,
    place: Place,
    near: Near,
    a: i64,
    b: i64,
}

/// The announcements by file, and those without one.
struct Said<'a> {
    named: HashMap<&'a str, Vec<&'a Ann>>,
    unnamed: Vec<&'a Ann>,
}

impl<'a> Said<'a> {
    fn of(ann: &'a VecDeque<Ann>) -> Said<'a> {
        let mut s = Said { named: HashMap::new(), unnamed: Vec::new() };
        for x in ann {
            match &x.key {
                Some(k) => s.named.entry(k.as_str()).or_default().push(x),
                None => s.unnamed.push(x),
            }
        }
        s
    }
}

/// The time a change happened in: after `lo`, when the file was last read (or its project, when it was clean), until `hi`.
#[derive(Debug, Clone)]
struct Span {
    lo: i64,
    hi: i64,
    /// Last look that found the file clean in git, before it was changed again.
    clean: i64,
    /// What the changes seen before it was clean used, then with those seen since.
    floor: Used,
    used: Used,
}

/// What is remembered of a file from one look to the next.
struct Seen {
    project: Place,
    fp: u64,
    at: i64,
    clean: i64,
    floor: Used,
    used: Used,
}

struct Verdict {
    kind: &'static str,
    level: u8,
    alert: bool,
    by: Vec<String>,
    unnamed: Vec<String>,
    active: Vec<String>,
    used: Used,
}

impl Verdict {
    fn plain(kind: &'static str, level: u8, alert: bool, used: Used) -> Verdict {
        Verdict { kind, level, alert, by: Vec::new(), unnamed: Vec::new(), active: Vec::new(), used }
    }
}

/// A judgement that may still be corrected, with the verdict the file had before it.
struct Judged {
    k: String,
    f: ChangedFile,
    span: Span,
    /// Told by git or by a first look: announcements change nothing to it.
    fixed: bool,
    used: Used,
    change: Change,
    before: Option<Change>,
}

/// The verdict of a file after a new judgement: the most serious one stays, with a new alert when there is one.
fn keep(old: Option<&Change>, new: Change) -> Change {
    let Some(old) = old else { return new };
    if rank(&new.kind) < rank(&old.kind) && new.kind != "known_before" && old.kind != "conflict" {
        let mut c = old.clone();
        if new.alert {
            c.at_ms = new.at_ms;
            c.alert_ms = new.alert_ms; // checked once already perhaps, but not this change
        }
        return c;
    }
    Change { alert_ms: if new.alert { new.alert_ms } else { old.alert_ms }, ..new }
}

/// How many times something could not be kept, and when that last happened.
#[derive(Default)]
struct Tally(usize, i64);

impl Tally {
    fn add(&mut self, n: usize, now: i64) {
        if n > 0 {
            *self = Tally(self.get(now) + n, now.max(self.1));
        }
    }
    /// As long as it matters: a day after the last one, what is kept is complete again.
    fn get(&self, now: i64) -> usize {
        if now - self.1 <= KEEP_MS { self.0 } else { 0 }
    }
}

#[derive(Default)]
pub struct Engine {
    prev: HashMap<String, Seen>,
    /// Files that became clean a moment ago, and the announcements used until then.
    gone: HashMap<String, Used>,
    verdicts: HashMap<String, Change>,
    /// Last time each project was read: one that git could not tell about for a while is judged on the whole while.
    last: HashMap<Place, i64>,
    ann: VecDeque<Ann>,
    act: VecDeque<Act>,
    recent: VecDeque<Judged>,
    /// Time of the oldest event received since the judgements were reviewed.
    news: Option<i64>,
    lost: Tally,
    settled: Tally,
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    /// An agent announced a write, with the file when the relay knew it, and `done` once the tool is over (the same
    /// announcement is then completed, not added). `places`: where that shows it at work.
    pub fn announce(&mut self, at: i64, done: Option<i64>, agent: &str, key: Option<String>, places: &[(Place, Near)]) {
        let known = done.is_some().then(|| self.ann.iter_mut().rev().find(|x| x.at == at && x.agent == agent && x.key == key)).flatten();
        if let Some(x) = known {
            x.done = done;
        } else {
            while self.ann.front().is_some_and(|x| x.end() < at - KEEP_MS) {
                self.ann.pop_front();
            }
            if self.ann.len() >= MAX_ANN {
                self.ann.pop_front();
                self.forget(1, at);
            }
            let kept = if key.is_none() { places.iter().map(|p| p.0.clone()).collect() } else { Vec::new() };
            self.ann.push_back(Ann { at, done, agent: agent.to_string(), key, places: kept });
        }
        for (p, near) in places {
            self.add_activity(agent, p, *near, at, at);
            if let Some(d) = done {
                self.add_activity(agent, p, *near, d, d);
            }
        }
        self.heard(at);
    }

    /// An agent was at work from `a` to `b`, as told by an event (it may be received late).
    pub fn add_activity(&mut self, agent: &str, place: &Place, near: Near, a: i64, b: i64) {
        self.touch(agent, place, near, a, b);
        self.heard(a);
    }

    /// Agents whose faces are working at `now`, and where.
    pub fn activity(&mut self, now: i64, agents: &[(String, Place, Near)]) {
        for (g, place, near) in agents {
            self.touch(g, place, *near, now, now);
        }
    }

    fn touch(&mut self, agent: &str, place: &Place, near: Near, a: i64, b: i64) {
        // An activity lasts `ACTIVE_MS` more than its end: two of them closer than that are one, nothing is lost.
        if let Some(x) = self.act.iter_mut().rev().find(|x| x.agent == agent && &x.place == place && x.near == near && x.a <= a && x.b + ACTIVE_MS >= a) {
            x.b = x.b.max(b);
            return;
        }
        while self.act.front().is_some_and(|x| x.b < a - KEEP_MS) {
            self.act.pop_front();
        }
        if self.act.len() >= MAX_ACT {
            self.act.pop_front();
            self.forget(1, a);
        }
        self.act.push_back(Act { agent: agent.to_string(), place: place.clone(), near, a, b });
    }

    fn heard(&mut self, at: i64) {
        self.news = Some(self.news.map_or(at, |t| t.min(at)));
    }

    /// Notes that `n` events could not be kept: from then on something may be missed.
    pub fn forget(&mut self, n: usize, now: i64) {
        self.lost.add(n, now);
    }

    /// How many events were lost, as long as it matters (a day after the last one, what is kept is complete again).
    pub fn lost(&self, now: i64) -> usize {
        self.lost.get(now)
    }

    /// How many recent judgements became final before their time, for lack of room: an announcement received late can no longer
    /// correct them. No event was lost: this is another count, told as long as the other one.
    pub fn settled_early(&self, now: i64) -> usize {
        self.settled.get(now)
    }

    /// The files announced and still remembered (see `key`).
    pub fn announced(&self) -> HashSet<String> {
        self.ann.iter().filter_map(|x| x.key.clone()).collect()
    }

    /// Who was at work in that very place or around it: being busy elsewhere explains nothing.
    fn at_work(&self, place: &Place, lo: i64, hi: i64) -> BTreeMap<&str, Near> {
        let mut v: BTreeMap<&str, Near> = BTreeMap::new();
        for x in self.act.iter().filter(|x| &x.place == place && x.a <= hi + TICK_MS && x.b + ACTIVE_MS >= lo) {
            let n = v.entry(x.agent.as_str()).or_insert(x.near);
            *n = (*n).max(x.near);
        }
        v
    }

    fn judge(&self, f: &ChangedFile, k: &str, said: &Said, s: &Span) -> Verdict {
        let mine: &[&Ann] = said.named.get(k).map(|v| v.as_slice()).unwrap_or(&[]);
        let own = f.holder.as_deref();
        let date = f.date_ms.filter(|d| s.lo <= *d && *d <= s.hi);
        let (a, b) = date.map_or((s.lo, s.hi), |d| (d, d));
        // The holder's announcement explains a write only near the time of that write: the view may have been closed for
        // hours since. The one of another agent counts anywhere since the last look: it asks for a check, it excuses nothing.
        // Received once the file was read, it is about a later write.
        let until = date.map_or(s.hi, |d| s.hi.min(d + GAP_MS));
        // Over before the last look, that write was already in the file then.
        let counts = |x: &Ann| {
            let its_own = own == Some(x.agent.as_str());
            let (from, to) = if its_own { (a, until) } else { (s.lo, s.hi) };
            !s.used.has(x) && x.at <= to && if its_own { x.end() >= from - ACTIVE_MS } else { x.done.map_or(x.at >= from - ACTIVE_MS, |d| d > from) }
        };
        let mut now: Vec<&Ann> = mine.iter().copied().filter(|x| counts(x)).collect();
        // Only the end of a write was announced, just after the file was read: that write was made before. Looked for when
        // nothing else was heard of that agent, whatever was heard of the others; its first one, the next ones are about later writes.
        let ended = |x: &Ann| x.done == Some(x.at) && x.at > s.hi && date.is_some_and(|d| x.at <= d + GAP_MS);
        let mut late: Vec<&Ann> = mine.iter().copied().filter(|x| ended(x) && !now.iter().any(|y| y.agent == x.agent)).collect();
        late.sort_by(|x, y| (&x.agent, x.at).cmp(&(&y.agent, y.at)));
        late.dedup_by(|x, y| x.agent == y.agent);
        let used = Used { upto: s.hi, also: late.iter().map(|x| (x.agent.clone(), x.at)).collect() };
        now.extend(late.iter().copied());
        let by: BTreeSet<&str> = now.iter().map(|x| x.agent.as_str()).collect();
        // Two agents close in time: one of them wrote this change, the other one wrote since the file was last clean. Git tells
        // when that was; outside git only the present change is known.
        let since_clean = |x: &Ann| x.done.map_or(x.at > s.clean - GAP_MS, |d| d > s.clean) && !s.floor.has(x);
        let still = |x: &Ann| if f.project.is_some() { since_clean(x) } else { !s.used.has(x) && x.done.is_none_or(|d| d > s.lo) };
        let mut ends: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
        for x in mine.iter().copied().filter(|x| x.at <= s.hi).chain(late.iter().copied()).filter(|x| still(x)) {
            ends.entry(x.agent.as_str()).or_default().push(x.end());
        }
        ends.values_mut().for_each(|v| v.sort_unstable());
        let mut both: BTreeSet<&str> = BTreeSet::new();
        for x in now.iter().filter(|x| still(x)) {
            let t = x.end();
            for (g, v) in ends.iter().filter(|(g, _)| **g != x.agent) {
                if v.get(v.partition_point(|e| *e < t - NEAR_MS)).is_some_and(|e| *e <= t + NEAR_MS) {
                    both.extend([x.agent.as_str(), *g]);
                }
            }
        }
        let names = |v: &BTreeSet<&str>| v.iter().map(|g| g.to_string()).collect::<Vec<_>>();
        let mut v = if own.is_some_and(|o| by.iter().any(|g| *g != o)) {
            Verdict { by: names(&by), ..Verdict::plain("other_announced", 3, true, used) }
        } else if !both.is_empty() {
            // Both are named, even when only one of them wrote since the last look.
            Verdict { by: names(&both), ..Verdict::plain("two_agents", 3, true, used) }
        } else if own.is_none() {
            Verdict { by: names(&by), ..Verdict::plain("unreserved", 2, false, used) }
        } else if !by.is_empty() {
            Verdict { by: names(&by), ..Verdict::plain("announced_by_holder", 2, false, used) }
        } else {
            let who = self.at_work(&f.project, a, b);
            let others: Vec<String> = who.iter().filter(|(g, n)| own != Some(**g) && **n == Near::Here).map(|(g, _)| g.to_string()).collect();
            let (kind, alert) = match own.and_then(|o| who.get(o)) {
                Some(Near::Here) => ("holder_active", false),
                // From elsewhere: it may be the holder, unless another agent was at work right there.
                Some(Near::Around) if others.is_empty() => ("holder_indirect", false),
                _ => ("unexplained", true),
            };
            Verdict { active: others, ..Verdict::plain(kind, 2, alert, used) }
        };
        v.unnamed = said
            .unnamed
            .iter()
            .filter(|x| x.places.contains(&f.project) && x.end() >= s.lo - ACTIVE_MS && x.at <= s.hi && !by.contains(x.agent.as_str()))
            .map(|x| x.agent.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        v
    }

    /// Judges the last changes again when an event about them was received since: it may have been handled after the files
    /// were read. A verdict given before the change is never lost.
    pub fn review(&mut self, now: i64) {
        let from = self.news.take();
        let mut recent = std::mem::take(&mut self.recent);
        let mut moved: HashSet<String> = HashSet::new();
        if let Some(from) = from.filter(|t| recent.iter().any(|j| !j.fixed && j.span.hi + GAP_MS >= *t)) {
            let said = Said::of(&self.ann);
            let mut used: Vec<(String, Used, Used)> = Vec::new();
            for j in recent.iter_mut().filter(|j| !j.fixed && j.span.hi + GAP_MS >= from) {
                let v = self.judge(&j.f, &j.k, &said, &j.span);
                if v.used != j.used {
                    used.push((j.k.clone(), std::mem::replace(&mut j.used, v.used.clone()), v.used));
                }
                let c = &mut j.change;
                if c.kind == v.kind && c.by == v.by && c.unnamed_by == v.unnamed && c.active == v.active {
                    continue;
                }
                if v.alert && c.kind != v.kind {
                    c.alert_ms = now; // something else than what may have been checked meanwhile
                } else if !v.alert {
                    c.alert_ms = 0;
                }
                (c.kind, c.level, c.alert) = (v.kind.into(), v.level, v.alert);
                (c.by, c.unnamed_by, c.active) = (v.by, v.unnamed, v.active);
                moved.insert(j.k.clone());
            }
            // An announcement that is no longer needed is given back, unless the file changed again since.
            for (k, was, is) in used {
                if let Some(p) = self.prev.get_mut(&k).filter(|p| p.used == was) {
                    p.used = is;
                }
            }
        }
        let mut now_is: HashMap<String, Change> = HashMap::new();
        for j in recent.iter_mut().filter(|j| moved.contains(&j.k)) {
            if let Some(c) = now_is.remove(&j.k) {
                j.before = Some(c);
            }
            now_is.insert(j.k.clone(), keep(j.before.as_ref(), j.change.clone()));
        }
        self.verdicts.extend(now_is);
        recent.retain(|j| now - j.span.hi <= RECENT_MS);
        self.recent = recent;
    }

    /// One look at the changed files. The first look of a project is `known_before`; later, only files whose content
    /// changed are judged, the most serious verdict stays while the file stays changed.
    pub fn round(&mut self, r: Round) {
        let now = r.now;
        self.review(now);
        let said = Said::of(&self.ann);
        let mut judged: Vec<Judged> = Vec::new();
        let mut current: HashSet<String> = r.absent.iter().cloned().collect();
        let mut seen: Vec<(String, Seen)> = Vec::new();
        for f in r.files {
            let k = key(f.project.as_deref(), &f.path);
            current.insert(k.clone());
            let last = self.last.get(&f.project).copied();
            let prev = self.prev.get(&k);
            let first = last.is_none() && r.projects_ok.contains(&f.project);
            let hi = f.seen_ms.max(now);
            let lo = prev.map(|p| p.at).or(last).unwrap_or(hi);
            let span = match prev {
                Some(p) => Span { lo, hi, clean: p.clean, floor: p.floor.clone(), used: p.used.clone() },
                None => {
                    let floor = self.gone.get(&k).cloned().unwrap_or(Used::upto(NEVER));
                    Span { lo, hi, clean: last.filter(|_| !f.was_dirty).unwrap_or(NEVER), used: floor.clone(), floor }
                }
            };
            let mut next = Seen { project: f.project.clone(), fp: f.fp, at: hi, clean: span.clean, floor: span.floor.clone(), used: span.used.clone() };
            // Outside git nothing says since when a file is changed: an old date is not worth a line.
            let old = f.project.is_none() && f.date_ms.is_some_and(|d| now - d > KEEP_MS);
            let known = prev.map(|p| p.fp);
            let was_conflict = self.verdicts.get(&k).is_some_and(|c| c.kind == "conflict");
            // Git no longer reports the conflict: that verdict would now be false, so the file is judged again.
            let resolved = was_conflict && !f.conflict;
            let new = !first && (resolved || known != Some(f.fp));
            // Reserved after the fact: it had changed before, nothing happened since the last look.
            let late = !resolved && known.is_none() && f.was_dirty && f.date_ms.map_or(true, |d| d < lo);
            // What it contains then is not judged: nobody is paired with who wrote it. As if it had been clean at that look.
            if first || late {
                next.clean = hi;
            }
            let v = if f.conflict {
                // Still the same conflict: its time does not move.
                (!was_conflict).then(|| Verdict::plain("conflict", 4, true, span.used.clone()))
            } else if first || late {
                (!old).then(|| Verdict::plain("known_before", 2, false, span.used.clone()))
            } else {
                new.then(|| self.judge(&f, &k, &said, &span))
            };
            if let Some(v) = v {
                next.used = v.used.clone();
                let change = Change {
                    id: k.clone(),
                    project: f.project.clone(),
                    path: f.path.clone(),
                    holder: f.holder.clone(),
                    by: v.by,
                    unnamed_by: v.unnamed,
                    active: v.active,
                    kind: v.kind.into(),
                    level: v.level,
                    alert: v.alert,
                    at_ms: now,
                    alert_ms: if v.alert { now } else { 0 },
                    git_moved: f.git_moved,
                };
                judged.push(Judged { k: k.clone(), fixed: f.conflict || first || late, used: v.used, f, span, change, before: None });
            }
            seen.push((k, next));
        }
        for mut j in judged {
            j.before = self.verdicts.get(&j.k).cloned();
            self.verdicts.insert(j.k.clone(), keep(j.before.as_ref(), j.change.clone()));
            self.recent.push_back(j);
        }
        // Files no longer changed leave; projects not read this round are left as they were.
        let ok = &r.projects_ok;
        let stays = |p: &Place, k: &str| !ok.contains(p) || current.contains(k);
        self.verdicts.retain(|k, c| stays(&c.project, k));
        self.recent.retain(|j| stays(&j.f.project, &j.k));
        let over = self.recent.len().saturating_sub(MAX_RECENT);
        // The older ones left at the review above; those that nothing could change are no loss.
        let early = self.recent.drain(..over).filter(|j| !j.fixed).count();
        self.settled.add(early, now);
        let gone = &mut self.gone;
        self.prev.retain(|k, p| {
            let stay = stays(&p.project, k);
            if !stay {
                gone.insert(k.clone(), p.used.clone());
            }
            stay
        });
        gone.retain(|_, used| used.upto + ACTIVE_MS + GAP_MS >= now); // older announcements no longer count anyway
        self.prev.extend(seen);
        for p in ok {
            self.last.insert(p.clone(), now);
        }
        // Outside git nothing ends a change: an alert stays until it is checked or the app closes, the rest leaves after a day.
        self.verdicts.retain(|_, c| c.project.is_some() || c.alert || now - c.at_ms <= KEEP_MS);
        self.ann.retain(|a| a.end() >= now - KEEP_MS);
        self.act.retain(|a| a.b >= now - KEEP_MS);
    }

    /// Current verdicts, most urgent first, at most 200; and how many there are.
    pub fn changes(&self) -> (Vec<Change>, usize) {
        let mut v: Vec<&Change> = self.verdicts.values().collect();
        v.sort_by(|a, b| b.alert.cmp(&a.alert).then(b.level.cmp(&a.level)).then(b.at_ms.cmp(&a.at_ms)).then(a.id.cmp(&b.id)));
        (v.iter().take(MAX_CHANGES).map(|c| (*c).clone()).collect(), v.len())
    }
}
