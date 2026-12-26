//! What the app remembers between two looks: the alerts already told, those the user looked at, and the changes it noticed.
//! Identifiers, states and document names only, never the text of a document. Bounded, and pure: the caller reads and writes the file.
use super::alerts::{Alert, Card};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// An alert that is no longer there for this long is forgotten: the same fact coming back is told again.
const FORGET_MS: i64 = 10 * 60_000;
/// The same thing about the same people is not told twice within this time, even when the files differ.
const QUIET_MS: i64 = 30 * 60_000;
const MAX_KNOWN: usize = 2_000;
const MAX_STATES: usize = 3_000;
pub const MAX_EVENTS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub ms: i64,
    /// The date is the one written in the document. Otherwise it is when the app noticed the change.
    pub declared: bool,
    pub card: String,
    pub mission: String,
    pub who: Option<String>,
    pub state: String,
    pub doc: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    /// The user asked to be told: what was already there at that moment is known, not news.
    pub armed: bool,
    pub known: BTreeSet<String>,
    pub seen: BTreeSet<String>,
    states: BTreeMap<String, String>,
    pub events: Vec<Event>,
    #[serde(skip)]
    gone: HashMap<String, i64>,
    #[serde(skip)]
    told: HashMap<String, i64>,
}

/// How many events one mission keeps: a small one stays small.
fn room(level: Option<&str>) -> usize {
    match level {
        Some("simple") => 15,
        Some("advanced") => 80,
        _ => 40,
    }
}

impl Journal {
    /// A file from elsewhere stays within the same limits.
    pub fn bounded(mut self) -> Journal {
        let extra = self.events.len().saturating_sub(MAX_EVENTS);
        self.events.drain(..extra);
        while self.known.len() > MAX_KNOWN {
            self.known.pop_last();
        }
        self.seen.retain(|s| self.known.contains(s));
        if self.states.len() > MAX_STATES {
            self.states.clear();
        }
        self
    }

    /// Marks what was looked at in `alerts` and gives what is news. `tell`: the user wants to be told.
    /// The second value says that the file has to be written.
    pub fn alerts(&mut self, alerts: &mut [Alert], tell: bool, now: i64) -> (Vec<Alert>, bool) {
        let first = tell && !self.armed;
        let mut changed = self.armed != tell;
        self.armed = tell;
        let here: HashSet<&str> = alerts.iter().map(|a| a.id.as_str()).collect();
        self.gone.retain(|id, _| !here.contains(id.as_str()));
        for id in self.known.iter().filter(|id| !here.contains(id.as_str())) {
            self.gone.entry(id.clone()).or_insert(now);
        }
        let old: Vec<String> = self.gone.iter().filter(|(_, t)| now - **t > FORGET_MS).map(|(id, _)| id.clone()).collect();
        for id in old {
            self.gone.remove(&id);
            self.known.remove(&id);
            self.seen.remove(&id);
            changed = true;
        }
        self.told.retain(|_, t| now - *t < QUIET_MS);
        let mut news = Vec::new();
        for a in alerts.iter_mut() {
            a.seen = self.seen.contains(&a.id);
            if self.known.contains(&a.id) || self.known.len() >= MAX_KNOWN {
                continue;
            }
            self.known.insert(a.id.clone());
            changed = true;
            // Files that change one after the other would ring each time: once for the same people is enough.
            let again = matches!(a.kind, "touched" | "clash") && self.told.insert(format!("{} {} {:?} {:?}", a.kind, a.mission, a.project, a.who), now).is_some();
            if tell && !first && !again {
                news.push(a.clone());
            }
        }
        (news, changed)
    }

    /// Looked at, or not after all. Only what is known: the page cannot fill the file.
    pub fn mark(&mut self, ids: &[String], seen: bool) -> bool {
        let before = self.seen.len();
        for id in ids {
            if !seen {
                self.seen.remove(id);
            } else if self.known.contains(id) {
                self.seen.insert(id.clone());
            }
        }
        self.seen.len() != before
    }

    /// Compares with the last look. A mission seen for the first time gives no event: nothing was observed yet.
    pub fn observe(&mut self, cards: &[Card], now: i64) -> bool {
        let mut changed = false;
        for c in cards {
            let i = c.info;
            let mut now_is: Vec<(String, String, Option<Event>)> = Vec::new();
            let event = |ms: Option<i64>, who: Option<&str>, state: &str, doc: Option<&str>| {
                let own = ms.filter(|t| *t <= now);
                Event { ms: own.unwrap_or(now), declared: own.is_some(), card: c.key.into(), mission: i.id.clone(), who: who.map(String::from), state: state.into(), doc: doc.map(String::from) }
            };
            // The date of the mission line says when the table was changed, which is when these states were declared.
            let line = |key: &str, state: &str, who: Option<&str>| (key.to_string(), state.to_string(), Some(event(i.updated_ms.filter(|t| self.states.get(&format!("{}|date", c.key)).is_none_or(|d| *d != t.to_string())), who, state, None)));
            now_is.push(line("", i.state, None));
            for m in &i.members {
                let said = m.report_state.is_some() && m.report.is_some();
                if said {
                    let version = format!("{} {} {}", m.report_state.unwrap_or(""), m.rev.as_deref().unwrap_or(""), m.report_ms.unwrap_or(0));
                    now_is.push((format!("{}|report", m.key), version, Some(event(m.report_ms, Some(&m.name), m.report_state.unwrap_or("unknown"), m.report.as_deref()))));
                }
                let (key, state, e) = line(&m.key, m.state, Some(&m.name));
                // A state that comes from its report is told by the report.
                now_is.push((key, state, e.filter(|_| m.from != "report")));
            }
            now_is.push(("date".into(), i.updated_ms.unwrap_or(0).to_string(), None));
            let known = self.states.contains_key(&format!("{}|", c.key));
            for (key, state, e) in now_is {
                let key = format!("{}|{key}", c.key);
                if self.states.get(&key) == Some(&state) {
                    continue;
                }
                self.states.insert(key, state);
                changed = true;
                if let Some(e) = e.filter(|_| known) {
                    self.events.push(e);
                }
            }
            let mine = self.events.iter().filter(|e| e.card == c.key).count();
            let mut extra = mine.saturating_sub(room(i.level));
            self.events.retain(|e| e.card != c.key || extra == 0 || { extra -= 1; false });
        }
        if self.states.len() > MAX_STATES {
            let here: HashSet<&str> = cards.iter().map(|c| c.key).collect();
            self.states.retain(|k, _| k.split('|').next().is_some_and(|c| here.contains(c)));
        }
        let extra = self.events.len().saturating_sub(MAX_EVENTS);
        self.events.drain(..extra);
        changed
    }
}
