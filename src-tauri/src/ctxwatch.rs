//! Exact context fill per Claude Code session (`mem://context`), read from the session transcripts.
//!
//! The hook relay never forwards transcript paths, so the transcript is located from the session id under the
//! projects directory (`memcore_core::context::find_transcript`). A hook of the session marks it dirty; a worker
//! thread reads the end of its transcript at most once per `MIN_GAP` per session, off the hook thread, and emits
//! a reading when it changed. `PreCompact` emits a compaction at once; a compact boundary found in the
//! transcript emits one too when the hook did not (hooks installed before `PreCompact` was registered).
use crate::commands::ContextDto;
use crate::live::{log, Emit};
use memcore_core::context::{find_transcript, is_session_id, learn_limit, model_key, read_tail, LimitPolicy, TailEntry};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// At most one transcript read per session in this time.
pub const MIN_GAP: Duration = Duration::from_millis(1000);
/// Sessions tracked at once; the least recently active is dropped beyond it.
const MAX_SESSIONS: usize = 64;
/// Hooks after which the transcript may hold a new usage entry.
const READ_ON: [&str; 7] = ["SessionStart", "UserPromptSubmit", "PostToolUse", "PostToolUseFailure", "Stop", "SubagentStop", "PreCompact"];

/// A limit learned from an auto-compaction: (model key, limit), to be saved in the settings.
pub type Learned = (String, u64);

/// What is known of one session's context.
#[derive(Debug, Default)]
pub struct SessCtx {
    path: Option<PathBuf>,
    last_read: Option<Instant>,
    last_hook: Option<Instant>,
    dirty: bool,
    /// Identity of the last usage entry emitted (its uuid, or its token count).
    last_usage: Option<String>,
    /// Identity of the last compaction seen in the transcript.
    last_compact: Option<String>,
    /// A reading was made (a compaction found on the first reading is history, not news).
    seen: bool,
    /// `PreCompact` was emitted; its compaction is not emitted a second time from the transcript.
    compacting: bool,
    /// The session's model id (last usage entry), the key of its limit.
    model: Option<String>,
    /// Tokens of the last reading emitted (re-emitted when the limit policy changes).
    tokens: Option<u64>,
}

impl SessCtx {
    /// A reading of `tokens` with the limit the policy gives (`None`: not certain, tokens only).
    fn reading(&mut self, session: &str, tokens: u64, policy: &LimitPolicy) -> ContextDto {
        self.tokens = Some(tokens);
        let found = policy.resolve(self.model.as_deref(), tokens);
        ContextDto {
            session: session.into(),
            tokens: Some(tokens),
            limit: found.map(|(l, _)| l),
            limit_source: found.map(|(_, s)| s.as_str().to_string()),
            compact: false,
        }
    }

    /// `PreCompact`: the compaction starts now.
    pub fn on_precompact(&mut self, session: &str) -> Vec<ContextDto> {
        self.compacting = true;
        self.tokens = None;
        vec![ContextDto { session: session.into(), tokens: None, limit: None, limit_source: None, compact: true }]
    }

    /// A transcript reading -> the emissions it causes (none when nothing changed), and the limit learned from
    /// an auto-compaction (already applied to `policy`).
    pub fn on_reading(&mut self, session: &str, entry: Option<TailEntry>, policy: &mut LimitPolicy) -> (Vec<ContextDto>, Option<Learned>) {
        let mut out = Vec::new();
        let mut learned = None;
        match entry {
            None => {}
            Some(TailEntry::Usage { tokens, model, uuid }) => {
                let key = uuid.unwrap_or_else(|| format!("t{tokens}"));
                if self.last_usage.as_deref() != Some(key.as_str()) {
                    self.last_usage = Some(key);
                    self.compacting = false;
                    if model.is_some() {
                        self.model = model;
                    }
                    out.push(self.reading(session, tokens, policy));
                }
                self.seen = true;
            }
            Some(TailEntry::Compact { uuid, pre_tokens, post_tokens, auto, model }) => {
                let key = uuid.unwrap_or_else(|| format!("c{}", pre_tokens.unwrap_or(0)));
                if self.last_compact.as_deref() != Some(key.as_str()) {
                    self.last_compact = Some(key);
                    if model.is_some() {
                        self.model = model;
                    }
                    // an auto-compaction (even an old one, on the first reading) tells where this model is full
                    if let (true, Some(pre), Some(m)) = (auto, pre_tokens, self.model.as_deref()) {
                        let k = model_key(m);
                        let old = policy.learned.get(&k).copied();
                        if let Some(l) = learn_limit(old, pre).filter(|&l| Some(l) != old) {
                            policy.learned.insert(k.clone(), l);
                            learned = Some((k, l));
                        }
                    }
                    if self.seen && !self.compacting {
                        out.push(ContextDto { session: session.into(), tokens: None, limit: None, limit_source: None, compact: true });
                    }
                    self.compacting = false;
                    self.tokens = None;
                    if let Some(t) = post_tokens {
                        out.push(self.reading(session, t, policy));
                    }
                }
                self.seen = true;
            }
        }
        (out, learned)
    }
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, SessCtx>,
    policy: LimitPolicy,
    stop: bool,
}

/// Saves a learned limit (called without any lock of this module held).
pub type OnLearn = Box<dyn Fn(&str, u64) + Send + Sync>;

/// The per-session readings and the worker that makes them.
pub struct ContextWatch {
    projects: PathBuf,
    emit: Arc<dyn Emit>,
    inner: Mutex<Inner>,
    cv: Condvar,
    on_learn: Mutex<Option<OnLearn>>,
}

impl ContextWatch {
    pub fn new(projects: PathBuf, emit: Arc<dyn Emit>) -> ContextWatch {
        ContextWatch { projects, emit, inner: Mutex::default(), cv: Condvar::new(), on_learn: Mutex::new(None) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Where learned limits are saved (the app settings).
    pub fn set_on_learn(&self, f: OnLearn) {
        *self.on_learn.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
    }

    /// New limit policy (settings loaded or changed). When it differs, every session with a reading is emitted
    /// again with its new limit, so a changed setting shows at once.
    pub fn set_policy(&self, policy: LimitPolicy) {
        let out: Vec<ContextDto> = {
            let mut g = self.lock();
            if g.policy == policy {
                return;
            }
            g.policy = policy;
            let Inner { sessions, policy, .. } = &mut *g;
            sessions.iter_mut().filter_map(|(sid, s)| s.tokens.map(|t| s.reading(sid, t, policy))).collect()
        };
        out.iter().for_each(|c| self.emit.context(c));
    }

    #[cfg(test)]
    fn policy(&self) -> LimitPolicy {
        self.lock().policy.clone()
    }

    /// A relayed hook payload: marks its session for a reading; `PreCompact` emits the compaction now.
    pub fn on_hook(&self, v: &Value) {
        let Some(name) = v.get("hook_event_name").and_then(Value::as_str) else { return };
        let Some(sid) = v.get("session_id").and_then(Value::as_str).filter(|s| is_session_id(s)) else { return };
        let mut out = Vec::new();
        {
            let mut g = self.lock();
            if name == "SessionEnd" {
                g.sessions.remove(sid);
                return;
            }
            if !READ_ON.contains(&name) {
                return;
            }
            if !g.sessions.contains_key(sid) && g.sessions.len() >= MAX_SESSIONS {
                let oldest = g.sessions.iter().min_by_key(|(_, s)| s.last_hook).map(|(k, _)| k.clone());
                if let Some(k) = oldest {
                    g.sessions.remove(&k);
                }
            }
            let s = g.sessions.entry(sid.to_string()).or_default();
            s.last_hook = Some(Instant::now());
            s.dirty = true;
            if name == "PreCompact" {
                out = s.on_precompact(sid);
            }
        }
        self.cv.notify_one();
        out.iter().for_each(|c| self.emit.context(c));
    }

    /// Sessions due for a reading now, marked as read; or how long to wait for the next one.
    fn due(&self, g: &mut Inner, now: Instant) -> Result<Vec<(String, Option<PathBuf>)>, Option<Duration>> {
        let mut due = Vec::new();
        let mut wait: Option<Duration> = None;
        for (sid, s) in g.sessions.iter_mut().filter(|(_, s)| s.dirty) {
            match s.last_read.map(|t| t + MIN_GAP).filter(|&at| at > now) {
                Some(at) => wait = Some(wait.map_or(at - now, |w| w.min(at - now))),
                None => {
                    s.dirty = false;
                    s.last_read = Some(now);
                    due.push((sid.clone(), s.path.clone()));
                }
            }
        }
        if due.is_empty() { Err(wait) } else { Ok(due) }
    }

    /// One pass: reads the due transcripts (no lock held during the reads) and emits the changes.
    fn pass(&self, due: Vec<(String, Option<PathBuf>)>) {
        for (sid, path) in due {
            let path = path.or_else(|| find_transcript(&self.projects, &sid));
            let Some(path) = path else { continue };     // no transcript yet: the estimate stays
            let entry = match read_tail(&path) {
                Ok(e) => e,
                Err(e) => {
                    log(&format!("context: transcript unreadable: {e}"));
                    None
                }
            };
            let (out, learned) = {
                let mut g = self.lock();
                let Inner { sessions, policy, .. } = &mut *g;
                let Some(s) = sessions.get_mut(&sid) else { continue };
                s.path = Some(path);
                s.on_reading(&sid, entry, policy)
            };
            if let Some((model, limit)) = learned {
                log(&format!("context: limit of {model} learned from an auto-compaction: {limit}"));
                if let Some(f) = self.on_learn.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
                    f(&model, limit);
                }
            }
            out.iter().for_each(|c| self.emit.context(c));
        }
    }

    /// The worker loop (returns after `stop`).
    pub fn run(&self) {
        let mut g = self.lock();
        loop {
            if g.stop {
                return;
            }
            match self.due(&mut g, Instant::now()) {
                Ok(due) => {
                    drop(g);
                    self.pass(due);
                    g = self.lock();
                }
                Err(None) => g = self.cv.wait(g).unwrap_or_else(|p| p.into_inner()),
                Err(Some(d)) => g = self.cv.wait_timeout(g, d).unwrap_or_else(|p| p.into_inner()).0,
            }
        }
    }

    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        if let Err(e) = std::thread::Builder::new().name("memcore-context".into()).spawn(move || me.run()) {
            log(&format!("context reader unavailable: {e}"));
        }
    }

    #[cfg(test)]
    pub fn stop(&self) {
        self.lock().stop = true;
        self.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{CodeEventDto, TreeDiffDto, TreeDto};
    use crate::commands::{GraphDto, HealthDto};
    use memcore_core::events::MemEvent;
    use serde_json::json;

    fn usage(uuid: &str, tokens: u64) -> Option<TailEntry> {
        usage_of("claude-opus-4-5", uuid, tokens)
    }
    fn usage_of(model: &str, uuid: &str, tokens: u64) -> Option<TailEntry> {
        Some(TailEntry::Usage { tokens, model: Some(model.into()), uuid: Some(uuid.into()) })
    }
    fn boundary(uuid: &str, pre: u64, post: Option<u64>, model: Option<&str>) -> Option<TailEntry> {
        Some(TailEntry::Compact { uuid: Some(uuid.into()), pre_tokens: Some(pre), post_tokens: post, auto: true, model: model.map(Into::into) })
    }
    fn reading(tokens: u64, limit: u64, source: &str) -> ContextDto {
        ContextDto { session: "s".into(), tokens: Some(tokens), limit: Some(limit), limit_source: Some(source.into()), compact: false }
    }
    fn uncertain(tokens: u64) -> ContextDto {
        ContextDto { session: "s".into(), tokens: Some(tokens), limit: None, limit_source: None, compact: false }
    }
    fn compact() -> ContextDto {
        ContextDto { session: "s".into(), tokens: None, limit: None, limit_source: None, compact: true }
    }

    #[test]
    fn a_new_usage_is_emitted_once() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy::default());
        assert_eq!(s.on_reading("s", usage("a1", 86_000), &mut p).0, vec![reading(86_000, 200_000, "model")]);
        assert!(s.on_reading("s", usage("a1", 86_000), &mut p).0.is_empty());
        assert_eq!(s.on_reading("s", usage("a2", 90_000), &mut p).0, vec![reading(90_000, 200_000, "model")]);
        assert!(s.on_reading("s", None, &mut p).0.is_empty());
    }

    #[test]
    fn no_silent_switch_to_1m_tokens_only_when_not_certain() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy::default());
        assert_eq!(s.on_reading("s", usage("a1", 196_000), &mut p).0, vec![reading(196_000, 200_000, "model")]);
        assert_eq!(s.on_reading("s", usage("a2", 204_000), &mut p).0, vec![uncertain(204_000)]);
        // unknown model, nothing learned: tokens only
        let mut s2 = SessCtx::default();
        assert_eq!(s2.on_reading("s", usage_of("claude-opus-5-5", "b1", 86_000), &mut p).0, vec![uncertain(86_000)]);
        // the [1m] variant is known
        let mut s3 = SessCtx::default();
        assert_eq!(s3.on_reading("s", usage_of("claude-opus-5-5[1m]", "c1", 250_000), &mut p).0, vec![reading(250_000, 1_000_000, "model")]);
    }

    #[test]
    fn an_auto_compaction_teaches_the_limit_of_the_model() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy::default());
        s.on_reading("s", usage_of("claude-opus-5-5", "a1", 260_000), &mut p);
        let (out, learned) = s.on_reading("s", boundary("b1", 266_754, Some(37_054), None), &mut p);
        assert_eq!(learned, Some(("claude-opus-5-5".into(), 266_754)));
        assert_eq!(out, vec![compact(), reading(37_054, 266_754, "learned")]);
        assert_eq!(s.on_reading("s", usage_of("claude-opus-5-5", "a2", 133_377), &mut p).0, vec![reading(133_377, 266_754, "learned")]);
        // a manual /compact teaches nothing
        let mut m = SessCtx::default();
        let manual = Some(TailEntry::Compact { uuid: Some("m".into()), pre_tokens: Some(90_000), post_tokens: None, auto: false, model: Some("claude-x".into()) });
        assert_eq!(m.on_reading("s", manual, &mut p).1, None);
        assert!(!p.learned.contains_key("claude-x"));
    }

    #[test]
    fn a_boundary_on_the_first_reading_is_history_but_still_teaches() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy::default());
        let (out, learned) = s.on_reading("s", boundary("b1", 266_754, Some(37_054), Some("claude-opus-5-5")), &mut p);
        assert_eq!(out, vec![reading(37_054, 266_754, "learned")]);
        assert_eq!(learned, Some(("claude-opus-5-5".into(), 266_754)));
        // the same limit seen again is not saved again
        let mut s2 = SessCtx::default();
        assert_eq!(s2.on_reading("s", boundary("b2", 266_000, None, Some("claude-opus-5-5")), &mut p).1, None);
    }

    #[test]
    fn the_setting_overrides_everything() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy { setting: Some(1_000_000), ..Default::default() });
        assert_eq!(s.on_reading("s", usage_of("claude-opus-5-5", "a1", 211_000), &mut p).0, vec![reading(211_000, 1_000_000, "setting")]);
    }

    #[test]
    fn precompact_then_boundary_compacts_once_and_gives_the_new_size() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy::default());
        s.on_reading("s", usage("a1", 180_000), &mut p);
        assert_eq!(s.on_precompact("s"), vec![compact()]);
        // read before the boundary is written: the stale usage is not emitted again
        assert!(s.on_reading("s", usage("a1", 180_000), &mut p).0.is_empty());
        let b = boundary("b1", 180_000, Some(30_000), None);
        assert_eq!(s.on_reading("s", b.clone(), &mut p).0, vec![reading(30_000, 180_000, "learned")]);
        assert!(s.on_reading("s", b, &mut p).0.is_empty());
        assert_eq!(s.on_reading("s", usage("a3", 32_000), &mut p).0, vec![reading(32_000, 180_000, "learned")]);
    }

    #[test]
    fn a_boundary_without_the_hook_compacts_from_the_transcript() {
        let (mut s, mut p) = (SessCtx::default(), LimitPolicy::default());
        s.on_reading("s", usage("a1", 180_000), &mut p);
        assert_eq!(s.on_reading("s", boundary("b1", 180_000, None, None), &mut p).0, vec![compact()]);
    }

    #[derive(Default)]
    struct Rec(Mutex<Vec<ContextDto>>);
    impl Emit for Rec {
        fn graph(&self, _: &GraphDto) {}
        fn event(&self, _: &MemEvent) {}
        fn brain(&self, _: bool) {}
        fn health(&self, _: &HealthDto) {}
        fn tree(&self, _: &TreeDto) {}
        fn tree_diff(&self, _: &TreeDiffDto) {}
        fn code(&self, _: &CodeEventDto) {}
        fn context(&self, c: &ContextDto) {
            self.0.lock().unwrap().push(c.clone());
        }
    }

    fn wait_for(rec: &Rec, n: usize) -> Vec<ContextDto> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            let v = rec.0.lock().unwrap().clone();
            if v.len() >= n {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        rec.0.lock().unwrap().clone()
    }

    #[test]
    fn hooks_lead_to_transcript_readings_and_precompact_to_a_compaction() {
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        std::fs::create_dir_all(projects.join("C--p")).unwrap();
        let sid = "abc-1";
        let t = projects.join("C--p").join(format!("{sid}.jsonl"));
        let line = |uuid: &str, read: u64| {
            json!({"type":"assistant","uuid":uuid,"message":{"model":"claude-opus-4-5","usage":{"input_tokens":1,"cache_read_input_tokens":read,"output_tokens":1}}}).to_string() + "\n"
        };
        std::fs::write(&t, line("a1", 85_998)).unwrap();
        let rec = Arc::new(Rec::default());
        let w = Arc::new(ContextWatch::new(projects.clone(), rec.clone()));
        w.start();
        w.on_hook(&json!({"hook_event_name":"Stop","session_id":sid}));
        let got = wait_for(&rec, 1);
        assert_eq!(got, vec![ContextDto { session: sid.into(), tokens: Some(86_000), limit: Some(200_000), limit_source: Some("model".into()), compact: false }]);
        // not a reading hook, a bad id, a path-like id: nothing
        w.on_hook(&json!({"hook_event_name":"Notification","session_id":sid}));
        w.on_hook(&json!({"hook_event_name":"Stop","session_id":"../x"}));
        // A Codex session must not read or compact the Claude session with the same raw id.
        w.on_hook(&json!({"hook_event_name":"PreCompact","session_id":format!("codex:{sid}")}));
        assert!(!w.lock().sessions.contains_key(&format!("codex:{sid}")));
        w.on_hook(&json!({"hook_event_name":"PreCompact","session_id":sid}));
        let got = wait_for(&rec, 2);
        assert_eq!(got[1], ContextDto { session: sid.into(), tokens: None, limit: None, limit_source: None, compact: true });
        let mut f = std::fs::OpenOptions::new().append(true).open(&t).unwrap();
        std::io::Write::write_all(&mut f, line("a2", 20_000).as_bytes()).unwrap();
        drop(f);
        w.on_hook(&json!({"hook_event_name":"UserPromptSubmit","session_id":sid}));
        let got = wait_for(&rec, 3);
        assert_eq!(got[2], ContextDto { session: sid.into(), tokens: Some(20_002), limit: Some(200_000), limit_source: Some("model".into()), compact: false });
        assert_eq!(got.len(), 3);
        // a new setting re-emits the session's reading with its limit; the same policy again emits nothing
        w.set_policy(LimitPolicy { setting: Some(1_000_000), ..Default::default() });
        let got = wait_for(&rec, 4);
        assert_eq!(got[3], ContextDto { session: sid.into(), tokens: Some(20_002), limit: Some(1_000_000), limit_source: Some("setting".into()), compact: false });
        w.set_policy(LimitPolicy { setting: Some(1_000_000), ..Default::default() });
        // an auto-compaction in the transcript is learned and saved
        let saved = Arc::new(Mutex::new(Vec::new()));
        let sv = saved.clone();
        w.set_on_learn(Box::new(move |m, l| sv.lock().unwrap().push((m.to_string(), l))));
        w.set_policy(LimitPolicy::default());
        let b = json!({"type":"system","subtype":"compact_boundary","uuid":"b9","compactMetadata":{"trigger":"auto","preTokens":150_000,"postTokens":30_000}}).to_string() + "\n";
        let mut f = std::fs::OpenOptions::new().append(true).open(&t).unwrap();
        std::io::Write::write_all(&mut f, b.as_bytes()).unwrap();
        drop(f);
        w.on_hook(&json!({"hook_event_name":"Stop","session_id":sid}));
        let got = wait_for(&rec, 7);
        assert_eq!(saved.lock().unwrap().clone(), vec![("claude-opus-4-5".to_string(), 150_000)]);
        assert_eq!(w.policy().learned.get("claude-opus-4-5"), Some(&150_000));
        assert_eq!(got.last().unwrap(), &ContextDto { session: sid.into(), tokens: Some(30_000), limit: Some(150_000), limit_source: Some("learned".into()), compact: false });
        w.stop();
    }
}
