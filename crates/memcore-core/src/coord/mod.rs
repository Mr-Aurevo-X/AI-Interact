//! Coordination view, pure part: reads the text of the coordination documents, the reservation file, git status
//! output and the announced writes, and judges which changes need a look. No disk, no clock (time is a parameter).
pub mod alerts;
pub mod changes;
pub mod docs;
pub mod folder;
pub mod folder_words;
pub mod journal;
pub mod locks;
pub mod papers;
pub mod porcelain;
pub mod privacy;
pub mod words;

use serde::{Deserialize, Serialize};

/// Where a value comes from: written in a document, seen by the app, or worked out from a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Declared,
    Observed,
    Deduced,
}

/// A value with its origin and its source (document name and line only, e.g. `TASKS.md:12`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct F<T> {
    pub value: T,
    pub origin: Origin,
    pub source: String,
}

impl<T> F<T> {
    pub fn new(value: T, origin: Origin, source: impl Into<String>) -> F<T> {
        F { value, origin, source: source.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub text: String,
    pub source: String,
}

/// Two documents say different things about the same mission. `kind`: status | installed | backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disagreement {
    pub kind: String,
    pub a: Side,
    pub b: Side,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mission {
    pub id: String,
    pub title: Option<F<String>>,
    pub owner: Option<F<String>>,
    pub next: Option<F<String>>,
    pub project: Option<F<String>>,
    pub priority: Option<F<String>>,
    pub needs: Option<F<String>>,
    pub updated: Option<F<String>>,
    pub report: Option<F<String>>,
    pub depends: Option<F<Vec<String>>>,
    pub status: F<String>,
    pub status_text: Option<String>,
    pub installed: Option<F<String>>,
    pub disagreements: Vec<Disagreement>,
}

/// One declared project: a git repository the agents work in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectCfg {
    pub id: String,
    pub label: String,
    pub path: String,
    pub prefixes: Vec<String>,
    pub private: bool,
}

/// The project a document means by `name`: the one with that id, or else the only one with that label.
pub fn project_named<'a>(projects: &'a [ProjectCfg], name: &str) -> Option<&'a ProjectCfg> {
    let is = |s: &str| s.trim().to_lowercase() == name.trim().to_lowercase();
    projects.iter().find(|p| is(&p.id)).or_else(|| {
        let mut hits = projects.iter().filter(|p| is(&p.label));
        hits.next().filter(|_| hits.next().is_none())
    })
}

/// What the user chose: the content of `coordination.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    pub root: String,
    pub owner_name: String,
    pub denied: Vec<String>,
    pub projects: Vec<ProjectCfg>,
    pub alerts: AlertCfg,
}

/// What the user wants to be told of. Off by default: then nothing is read while the view is closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlertCfg {
    /// Look at the documents from time to time while the view is closed, and notify.
    pub enabled: bool,
    /// Kinds that are listed but never notified.
    pub muted: Vec<String>,
    /// Days without a word before a mission is said to be waiting for someone.
    pub days: u32,
}
impl Default for AlertCfg {
    fn default() -> AlertCfg {
        AlertCfg { enabled: false, muted: vec!["changes".into(), "cleanup".into()], days: 3 }
    }
}

/// Case-insensitive, slash-normalised relative path split into components (empty ones dropped).
pub fn components(p: &str) -> Vec<String> {
    p.split(['/', '\\']).filter(|c| !c.is_empty() && *c != ".").map(|c| c.to_lowercase()).collect()
}
