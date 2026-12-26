//! Text filter applied to every string that enters the coordination snapshot (never to document names or line numbers).
use regex::Regex;
use std::sync::OnceLock;

const MAX_CHARS: usize = 500;
/// More than is shown, less than what would be slow on huge input.
const MAX_READ: usize = MAX_CHARS * 8;

/// The first 500 characters. A private name or path in what is dropped is still told by its mark, at the end: whoever quotes the
/// text has to know that the rest of it is about the same thing.
fn cut(t: String) -> String {
    if t.chars().count() <= MAX_CHARS {
        return t;
    }
    let first = |n: usize| t.chars().take(n).collect::<String>();
    let head = first(MAX_CHARS);
    match ["[private]", "[path]"].into_iter().find(|m| t.matches(m).count() > head.matches(m).count()) {
        Some(m) => first(MAX_CHARS - m.len()) + m,
        None => head,
    }
}

struct Fixed {
    profile: Regex,
    email: Regex,
    uuid: Regex,
    hex: Regex,
    token: Regex,
    pid: Regex,
}

fn fixed() -> &'static Fixed {
    static F: OnceLock<Fixed> = OnceLock::new();
    F.get_or_init(|| Fixed {
        profile: Regex::new(r#"(?i)(?:\b[a-z]:[\\/]+users[\\/]+|/[a-z]/users/|/home/|/users/)[^\s\\/"'<>|]+(?:[\\/][^\s"'<>|]*)?"#).unwrap(),
        email: Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}").unwrap(),
        uuid: Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b").unwrap(),
        hex: Regex::new(r"\b[0-9a-fA-F]{8,}\b").unwrap(),
        token: Regex::new(r"\b(?:sk|pk|ghp|gho|ghs|github_pat|xox[a-z]|AKIA|AIza|eyJ)[-_A-Za-z0-9.]{12,}|\b[A-Za-z0-9_\-]{32,}\b").unwrap(),
        pid: Regex::new(r"(?i)\bpid[ :=#]*\d+").unwrap(),
    })
}

/// Characters that hide or reorder text: controls, format (Cf), private use, variation selectors, tags.
fn hidden(c: char) -> bool {
    let u = c as u32;
    c.is_control()
        || matches!(u, 0xAD | 0x61C | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB)
        || matches!(u, 0xE000..=0xF8FF | 0xFE00..=0xFE0F | 0xE0000..=0xE01EF | 0xF0000..=0x10FFFF)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Found {
    /// secret | private | email | path
    pub kind: &'static str,
    pub lines: Vec<usize>,
    pub count: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Privacy {
    words: Option<Regex>,
}

impl Privacy {
    /// `words`: private names (last component of every denied folder, labels and folders of private projects).
    pub fn new(words: &[String]) -> Privacy {
        let any_space = |s: &String| s.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+");
        let mut w: Vec<String> = words.iter().map(any_space).filter(|s| !s.is_empty()).collect();
        w.sort_by_key(|s| std::cmp::Reverse(s.len()));
        w.dedup();
        let words = if w.is_empty() { None } else { Regex::new(&format!("(?i){}", w.join("|"))).ok() };
        Privacy { words }
    }

    /// A file or folder path to show: like `clean`, but a long or hexadecimal file name stays a name.
    pub fn clean_path(&self, s: &str) -> String {
        let head: String = s.chars().filter(|c| !hidden(*c)).take(MAX_READ).collect();
        let f = fixed();
        let mut t = f.profile.replace_all(&head, "[path]").into_owned();
        t = f.email.replace_all(&t, "[email]").into_owned();
        if let Some(w) = &self.words {
            t = w.replace_all(&t, "[private]").into_owned();
        }
        cut(t)
    }

    /// What a text to give away says about this computer, by kind, with the lines (first ones, counted from 1) and how many lines
    /// there are. A help for the reader, never a promise that nothing else is private.
    pub fn found(&self, text: &str) -> Vec<Found> {
        let f = fixed();
        let extra = {
            static X: OnceLock<(Regex, Regex)> = OnceLock::new();
            X.get_or_init(|| (
                Regex::new(r#"(?i)(?:\b[a-z]:[\\/]|(?:^|[\s"'`(])\\\\[^\s\\]+\\)"#).unwrap(),
                Regex::new(r#"(?i)\b(?:password|passwd|mot de passe|secret|api[ _-]?key|clé (?:api|secrète)|token|jeton)\b\s*[:=]\s*\S"#).unwrap(),
            ))
        };
        let mut out: Vec<Found> = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line: String = line.chars().take(MAX_READ * 5).collect();
            let kinds = [
                ("secret", f.token.is_match(&line) || extra.1.is_match(&line)),
                ("private", self.words.as_ref().is_some_and(|w| w.is_match(&line))),
                ("email", f.email.is_match(&line)),
                ("path", f.profile.is_match(&line) || extra.0.is_match(&line)),
            ];
            for (kind, _) in kinds.into_iter().filter(|k| k.1) {
                match out.iter_mut().find(|x| x.kind == kind) {
                    Some(x) => {
                        x.count += 1;
                        if x.lines.len() < 5 {
                            x.lines.push(n + 1);
                        }
                    }
                    None => out.push(Found { kind, lines: vec![n + 1], count: 1 }),
                }
            }
        }
        out.sort_by_key(|x| ["secret", "private", "email", "path"].iter().position(|k| *k == x.kind));
        out
    }

    /// Plain one-line text: hidden characters dropped, private data replaced, cut at 500 characters.
    pub fn clean(&self, s: &str) -> String {
        let head: String = s.chars().take(MAX_READ).collect();
        let mut t: String = head.chars().filter(|c| !hidden(*c) || c.is_control() && c.is_whitespace()).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let f = fixed();
        t = f.profile.replace_all(&t, "[path]").into_owned();
        t = f.email.replace_all(&t, "[email]").into_owned();
        t = f.uuid.replace_all(&t, "[id]").into_owned();
        t = f.token.replace_all(&t, "[secret]").into_owned();
        t = f.hex.replace_all(&t, |c: &regex::Captures| {
            let m = &c[0];
            if m.chars().all(|x| x.is_ascii_digit()) { m.to_string() } else { "[hex]".to_string() }
        }).into_owned();
        t = f.pid.replace_all(&t, "[pid]").into_owned();
        if let Some(w) = &self.words {
            t = w.replace_all(&t, "[private]").into_owned();
        }
        cut(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_text_gives_away_is_told_by_kind_and_line() {
        let p = Privacy::new(&["Secretplace".into()]);
        let text = "Read this.\nIn `D:\\Work\\Demo`, and C:/x\nWrite to a.b@unit.example\nAPI key = hunter\nabout secretplace\nD:\\y\nratio 3:4, http://x.example/a";
        let got: Vec<(&str, Vec<usize>)> = p.found(text).into_iter().map(|f| (f.kind, f.lines)).collect();
        assert_eq!(got, [("secret", vec![4]), ("private", vec![5]), ("email", vec![3]), ("path", vec![2, 6])]);
        assert!(p.found("Nothing here: a normal text, 12:30, one/two.").is_empty());
    }
}
