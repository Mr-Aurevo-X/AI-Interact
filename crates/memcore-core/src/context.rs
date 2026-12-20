//! Exact context window fill of a Claude Code session, read from the tail of its transcript (JSONL).
//!
//! The last main-chain assistant entry carries `message.usage`; the context the model saw for that turn is
//! `input_tokens + cache_creation_input_tokens + cache_read_input_tokens`, plus that turn's `output_tokens`
//! (which join the context of the next turn). A `system` / `compact_boundary` entry (or, in older transcripts,
//! an `isCompactSummary` user entry) after the last usage means the context was just compacted; the boundary's
//! `compactMetadata.postTokens` is then the new size.
//!
//! Only the end of the file is read: a window of `TAIL_START` bytes, grown up to `TAIL_MAX` when no entry is
//! found in it. A transcript is opened only under the projects directory (`~/.claude/projects`).
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The 200k context window (Claude 3 and 4 families, see `model_limit`).
pub const DEFAULT_LIMIT: u64 = 200_000;
/// The 1M context window: a model id with the `[1m]` suffix.
pub const LARGE_LIMIT: u64 = 1_000_000;
/// An auto-compaction below this many tokens is not taken as a context limit.
pub const MIN_LEARNED: u64 = 50_000;
/// First tail window, then grown 4x at a time up to `TAIL_MAX`.
pub const TAIL_START: u64 = 256 * 1024;
pub const TAIL_MAX: u64 = 4 * 1024 * 1024;

/// The latest context-relevant entry of a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TailEntry {
    /// An assistant turn: the context size it reports.
    Usage { tokens: u64, model: Option<String>, uuid: Option<String> },
    /// A compaction, after the last usage. `auto`: Claude Code compacted on its own (`trigger: "auto"`), so
    /// `pre_tokens` is where this model's context was full. `model`: that of the last usage before it, when
    /// one is in the window read.
    Compact { uuid: Option<String>, pre_tokens: Option<u64>, post_tokens: Option<u64>, auto: bool, model: Option<String> },
}

fn num(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

/// Context tokens of a `message.usage` object; `None` when it is not one or counts nothing.
pub fn usage_tokens(usage: &Value) -> Option<u64> {
    if !usage.is_object() {
        return None;
    }
    let t = num(usage, "input_tokens")
        + num(usage, "cache_creation_input_tokens")
        + num(usage, "cache_read_input_tokens")
        + num(usage, "output_tokens");
    (t > 0).then_some(t)
}

/// What one transcript line says about the context, if anything.
/// `isCompactSummary` entries are reported by `last_entry_in`, not here.
pub fn entry_of_line(line: &str) -> Option<TailEntry> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v.get("type").and_then(Value::as_str)? {
        "system" if v.get("subtype").and_then(Value::as_str) == Some("compact_boundary") => {
            let meta = v.get("compactMetadata");
            Some(TailEntry::Compact {
                uuid: text(&v, "uuid"),
                pre_tokens: meta.and_then(|m| m.get("preTokens")).and_then(Value::as_u64),
                post_tokens: meta.and_then(|m| m.get("postTokens")).and_then(Value::as_u64),
                auto: meta.and_then(|m| m.get("trigger")).and_then(Value::as_str) == Some("auto"),
                model: None,
            })
        }
        "assistant" => {
            if v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                return None;
            }
            let msg = v.get("message")?;
            let model = text(msg, "model");
            if model.as_deref() == Some("<synthetic>") {
                return None;
            }
            let tokens = usage_tokens(msg.get("usage")?)?;
            Some(TailEntry::Usage { tokens, model, uuid: text(&v, "uuid") })
        }
        _ => None,
    }
}

fn is_compact_summary(line: &str) -> Option<Option<String>> {
    let v: Value = serde_json::from_str(line).ok()?;
    (v.get("isCompactSummary").and_then(Value::as_bool) == Some(true)).then(|| text(&v, "uuid"))
}

/// The latest entry in a block of JSONL bytes, scanning backwards. `starts_mid_line`: the block was cut
/// out of a file, its first line is partial and ignored. Lines that do not parse (a last line still being
/// written, invalid UTF-8) are skipped.
pub fn last_entry_in(bytes: &[u8], starts_mid_line: bool) -> Option<TailEntry> {
    let body = if starts_mid_line {
        match bytes.iter().position(|&b| b == b'\n') {
            Some(i) => &bytes[i + 1..],
            None => return None,
        }
    } else {
        bytes
    };
    let mut summary: Option<Option<String>> = None;
    let mut lines = body.split(|&b| b == b'\n').rev();
    let mut found: Option<TailEntry> = None;
    for raw in lines.by_ref() {
        let Ok(line) = std::str::from_utf8(raw) else { continue };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.contains("compact_boundary") || line.contains("\"usage\"") {
            match entry_of_line(line) {
                Some(e @ TailEntry::Compact { .. }) => {
                    found = Some(e);
                    break;
                }
                Some(e) => {
                    return Some(match (summary, e) {
                        (Some(uuid), TailEntry::Usage { model, .. }) => {
                            TailEntry::Compact { uuid, pre_tokens: None, post_tokens: None, auto: false, model }
                        }
                        (_, e) => e,
                    })
                }
                None => {}
            }
        }
        if summary.is_none() && line.contains("isCompactSummary") {
            summary = is_compact_summary(line);
        }
    }
    let mut found = found
        .or_else(|| summary.map(|uuid| TailEntry::Compact { uuid, pre_tokens: None, post_tokens: None, auto: false, model: None }))?;
    // the model of the compacted context: that of the last usage before the boundary, if in the window
    if let TailEntry::Compact { model, .. } = &mut found {
        for raw in lines {
            let Ok(line) = std::str::from_utf8(raw) else { continue };
            if !line.contains("\"usage\"") {
                continue;
            }
            if let Some(TailEntry::Usage { model: m, .. }) = entry_of_line(line.trim()) {
                *model = m;
                break;
            }
        }
    }
    Some(found)
}

/// `read_tail` with explicit window sizes.
pub fn read_tail_with(path: &Path, start: u64, max: u64) -> io::Result<Option<TailEntry>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut window = start.max(1).min(len);
    loop {
        let from = len - window;
        f.seek(SeekFrom::Start(from))?;
        let mut buf = Vec::with_capacity(window as usize);
        (&mut f).take(window).read_to_end(&mut buf)?;
        if let Some(e) = last_entry_in(&buf, from > 0) {
            return Ok(Some(e));
        }
        if window >= len || window >= max {
            return Ok(None);
        }
        window = (window * 4).min(max).min(len);
    }
}

/// The latest context entry of a transcript, reading only its end (at most `TAIL_MAX` bytes).
pub fn read_tail(path: &Path) -> io::Result<Option<TailEntry>> {
    read_tail_with(path, TAIL_START, TAIL_MAX)
}

/// Context window of a model id, from what is documented for its family; `None` when the id is not in the table.
///
/// | model id                                                          | window |
/// |-------------------------------------------------------------------|--------|
/// | any id ending in `[1m]` (Claude Code's 1M-context variant)        | 1M     |
/// | `claude-3-*` (Claude 3, 3.5, 3.7)                                 | 200k   |
/// | `claude-opus-4[-<date>]`, `claude-opus-4-1-*`, `claude-opus-4-5-*` | 200k   |
/// | `claude-sonnet-4[-<date>]`, `claude-sonnet-4-5-*`                 | 200k   |
/// | `claude-haiku-4-5[-*]`                                            | 200k   |
///
/// Any other id (newer families, aliases such as `opus`) is unknown on purpose: real transcripts show
/// `claude-opus-5-5` auto-compacting near 267k, so assuming 200k would be wrong for it. Those limits are
/// learned from auto-compactions (`learn_limit`) or set by the user.
pub fn model_limit(model: Option<&str>) -> Option<u64> {
    let m = model?.trim().to_ascii_lowercase();
    if m.ends_with("[1m]") {
        return Some(LARGE_LIMIT);
    }
    if m.starts_with("claude-3-") {
        return Some(DEFAULT_LIMIT);
    }
    let dated = |s: &str| s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit());
    let families: [(&str, bool, &[&str]); 3] =
        [("claude-opus-4", true, &["1", "5"]), ("claude-sonnet-4", true, &["5"]), ("claude-haiku-4", false, &["5"])];
    for (family, bare_ok, minors) in families {
        let Some(rest) = m.strip_prefix(family) else { continue };
        let known = match rest.strip_prefix('-') {
            None => rest.is_empty() && bare_ok,
            Some(r) => {
                let seg = r.split('-').next().unwrap_or("");
                (bare_ok && dated(seg)) || minors.contains(&seg)
            }
        };
        if known {
            return Some(DEFAULT_LIMIT);
        }
    }
    None
}

/// Where the limit of a reading comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitSource {
    /// `model_limit` of the session's model id.
    Model,
    /// The size at which this model id was auto-compacted (`learn_limit`).
    Learned,
    /// The user's setting (200k or 1M), above everything else.
    Setting,
}

impl LimitSource {
    pub fn as_str(self) -> &'static str {
        match self {
            LimitSource::Model => "model",
            LimitSource::Learned => "learned",
            LimitSource::Setting => "setting",
        }
    }
}

/// What decides the context limit: the user's setting (`None` = Auto) and the limits learned per model id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitPolicy {
    pub setting: Option<u64>,
    /// Key: `model_key` of the model id.
    pub learned: BTreeMap<String, u64>,
}

/// Key of a model id in `LimitPolicy::learned`: trimmed, lowercase.
pub fn model_key(model: &str) -> String {
    model.trim().to_ascii_lowercase()
}

impl LimitPolicy {
    /// The limit of a reading of `tokens` for `model`: the setting, else the learned limit, else `model_limit`.
    /// `None` when no limit is known, or when the reading is already above it: then no percentage is shown
    /// rather than a wrong one.
    pub fn resolve(&self, model: Option<&str>, tokens: u64) -> Option<(u64, LimitSource)> {
        let found = match self.setting {
            Some(s) => Some((s, LimitSource::Setting)),
            None => model
                .and_then(|m| self.learned.get(&model_key(m)))
                .map(|&l| (l, LimitSource::Learned))
                .or_else(|| model_limit(model).map(|l| (l, LimitSource::Model))),
        };
        found.filter(|&(limit, _)| limit > 0 && tokens <= limit)
    }
}

/// The learned limit after an auto-compaction at `pre_tokens`, given the one learned before: the larger of the
/// two while they agree within 25 % (the size at compaction varies by a few thousand tokens), the new one when
/// they do not (the model's window changed). `None`: nothing to learn (too small to be a full context).
pub fn learn_limit(old: Option<u64>, pre_tokens: u64) -> Option<u64> {
    if pre_tokens < MIN_LEARNED {
        return None;
    }
    Some(match old {
        Some(o) if pre_tokens.saturating_mul(4) >= o.saturating_mul(3) && pre_tokens.saturating_mul(4) <= o.saturating_mul(5) => {
            o.max(pre_tokens)
        }
        _ => pre_tokens,
    })
}

/// A session id usable as a file name: 1 to 128 ASCII letters, digits, `-` or `_`.
pub fn is_session_id(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// True for an existing `.jsonl` file that really lies under `projects` (after resolving `..` and links).
pub fn transcript_allowed(path: &Path, projects: &Path) -> bool {
    let ext_ok = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
    let (Ok(p), Ok(root)) = (path.canonicalize(), projects.canonicalize()) else { return false };
    ext_ok && p.starts_with(&root) && p != root && p.is_file()
}

/// `<projects>/<any project dir>/<session_id>.jsonl`, the transcript Claude Code writes for a session.
pub fn find_transcript(projects: &Path, session_id: &str) -> Option<PathBuf> {
    if !is_session_id(session_id) {
        return None;
    }
    let name = format!("{session_id}.jsonl");
    std::fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|d| d.path().join(&name))
        .find(|p| transcript_allowed(p, projects))
}
