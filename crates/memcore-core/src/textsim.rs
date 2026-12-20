//! Local text similarity: tokens, Jaccard, polarity and an IDF-weighted ranker. No model, no network.
use std::collections::{HashMap, HashSet};

const STOP: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "are", "was", "were", "has", "have", "had", "not", "but",
    "you", "your", "its", "can", "will", "all", "any", "use", "uses", "when", "what", "which", "how", "does",
    "into", "than", "then", "them", "they", "also", "only", "about", "would", "could", "who", "why", "where",
];
/// Words that carry polarity: removed from tokens so "never X" and "always X" compare on X.
const MARKERS: &[&str] = &[
    "never", "always", "must", "should", "prefer", "require", "required", "avoid", "stop", "dont", "don", "without",
    "longer", "shall",
];

pub fn tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .filter(|w| !STOP.contains(w) && !MARKERS.contains(w))
        .map(|w| {
            if w.chars().count() > 4 && w.ends_with('s') && !w.ends_with("ss") {
                w[..w.len() - 1].to_string()
            } else {
                w.to_string()
            }
        })
        .collect()
}

pub fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let i = a.intersection(b).count() as f64;
    i / a.union(b).count() as f64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polarity {
    Negative,
    Affirmative,
    Neutral,
}

pub fn polarity(text: &str) -> Polarity {
    let t = text.to_lowercase().replace('’', "'");
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    let pair = |a: &str, b: &str| words.windows(2).any(|p| p[0] == a && p[1] == b);
    if has("never") || has("don't") || has("avoid") || has("stop") || has("without") || pair("do", "not")
        || pair("must", "not") || pair("no", "longer") || pair("should", "not") || has("cannot")
    {
        Polarity::Negative
    } else if has("always") || has("must") || has("should") || has("prefer") || has("require") || has("required") {
        Polarity::Affirmative
    } else {
        Polarity::Neutral
    }
}

pub fn opposite(a: Polarity, b: Polarity) -> bool {
    matches!(
        (a, b),
        (Polarity::Negative, Polarity::Affirmative) | (Polarity::Affirmative, Polarity::Negative)
    )
}

/// Ranks documents `(id, title, body)` against a free-text query.
pub struct Ranker {
    docs: Vec<(String, HashSet<String>, HashSet<String>)>,
    df: HashMap<String, usize>,
}

impl Ranker {
    pub fn new(docs: &[(String, String, String)]) -> Self {
        let docs: Vec<_> = docs.iter().map(|(id, t, b)| (id.clone(), tokens(t), tokens(b))).collect();
        let mut df: HashMap<String, usize> = HashMap::new();
        for (_, t, b) in &docs {
            for w in t.union(b) {
                *df.entry(w.clone()).or_default() += 1;
            }
        }
        Ranker { docs, df }
    }

    fn idf(&self, w: &str) -> f64 {
        let n = self.docs.len() as f64 + 1.0;
        let d = *self.df.get(w).unwrap_or(&0) as f64 + 1.0;
        (n / d).ln() + 1.0
    }

    /// Score = weighted share of the query terms found (title 1.0, body 0.6). Keeps scores >= 0.5.
    pub fn rank(&self, query: &str) -> Vec<(String, f64)> {
        let q = tokens(query);
        if q.is_empty() {
            return Vec::new();
        }
        let total: f64 = q.iter().map(|w| self.idf(w)).sum();
        let mut out: Vec<(String, f64)> = self
            .docs
            .iter()
            .filter_map(|(id, t, b)| {
                let got: f64 = q
                    .iter()
                    .map(|w| {
                        let wt = if t.contains(w) { 1.0 } else if b.contains(w) { 0.6 } else { 0.0 };
                        wt * self.idf(w)
                    })
                    .sum();
                let s = got / total;
                (s >= 0.5).then(|| (id.clone(), s))
            })
            .collect();
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(s: &str) -> HashSet<String> {
        tokens(s)
    }

    #[test]
    fn tokens_drop_stop_words_and_markers() {
        let t = set("Never use the Docker containers");
        assert!(t.contains("docker") && t.contains("container"));
        assert!(!t.contains("never") && !t.contains("the") && !t.contains("use"));
    }

    #[test]
    fn jaccard_of_identical_and_disjoint_sets() {
        assert!((jaccard(&set("alpha beta gamma"), &set("alpha beta gamma")) - 1.0).abs() < 1e-9);
        assert_eq!(jaccard(&set("alpha beta"), &set("delta epsilon")), 0.0);
        assert!((jaccard(&set("alpha beta"), &set("beta gamma")) - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn polarity_detects_never_and_always() {
        assert_eq!(polarity("Never push to main"), Polarity::Negative);
        assert_eq!(polarity("Don't push to main"), Polarity::Negative);
        assert_eq!(polarity("Always run the tests"), Polarity::Affirmative);
        assert_eq!(polarity("The tests live in tests/"), Polarity::Neutral);
    }

    #[test]
    fn opposite_only_negative_vs_affirmative() {
        assert!(opposite(Polarity::Negative, Polarity::Affirmative));
        assert!(!opposite(Polarity::Negative, Polarity::Negative));
        assert!(!opposite(Polarity::Neutral, Polarity::Affirmative));
    }

    fn docs() -> Vec<(String, String, String)> {
        vec![
            ("a".into(), "Docker setup".into(), "containers run on port 8080".into()),
            ("b".into(), "Release notes".into(), "docker images are tagged".into()),
            ("c".into(), "Unrelated".into(), "gardening tomatoes".into()),
        ]
    }

    #[test]
    fn ranker_orders_title_matches_first() {
        let r = Ranker::new(&docs()).rank("docker");
        assert_eq!(r[0].0, "a");
        assert_eq!(r[1].0, "b");
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn ranker_empty_for_stop_word_query() {
        assert!(Ranker::new(&docs()).rank("the and for").is_empty());
        assert!(Ranker::new(&docs()).rank("").is_empty());
    }

    #[test]
    fn ranker_nothing_for_unrelated_query() {
        assert!(Ranker::new(&docs()).rank("kubernetes operator").is_empty());
    }
}
