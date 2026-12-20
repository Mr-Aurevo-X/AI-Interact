use memcore_core::context::{
    entry_of_line, find_transcript, is_session_id, last_entry_in, learn_limit, model_limit, read_tail, read_tail_with,
    transcript_allowed, usage_tokens, LimitPolicy, LimitSource, TailEntry, DEFAULT_LIMIT, LARGE_LIMIT,
};
use serde_json::json;
use std::fs;
use std::io::Write;

fn assistant(uuid: &str, input: u64, create: u64, read: u64, output: u64) -> String {
    json!({
        "type": "assistant", "uuid": uuid, "isSidechain": false,
        "message": { "model": "claude-opus-5-5", "role": "assistant",
            "usage": { "input_tokens": input, "cache_creation_input_tokens": create,
                       "cache_read_input_tokens": read, "output_tokens": output } }
    })
    .to_string()
}

fn boundary(uuid: &str, pre: u64, post: u64) -> String {
    json!({ "type": "system", "subtype": "compact_boundary", "uuid": uuid,
            "compactMetadata": { "trigger": "auto", "preTokens": pre, "postTokens": post } })
    .to_string()
}

fn user(text: &str) -> String {
    json!({ "type": "user", "uuid": "u", "message": { "role": "user", "content": text } }).to_string()
}

fn usage(uuid: &str, tokens: u64) -> TailEntry {
    TailEntry::Usage { tokens, model: Some("claude-opus-5-5".into()), uuid: Some(uuid.into()) }
}

#[test]
fn usage_sums_input_cache_and_output() {
    let u = json!({ "input_tokens": 2, "cache_creation_input_tokens": 247, "cache_read_input_tokens": 168373, "output_tokens": 575 });
    assert_eq!(usage_tokens(&u), Some(2 + 247 + 168373 + 575));
    assert_eq!(usage_tokens(&json!({ "input_tokens": 10 })), Some(10));
    assert_eq!(usage_tokens(&json!({ "input_tokens": 0, "output_tokens": 0 })), None);
    assert_eq!(usage_tokens(&json!("x")), None);
}

#[test]
fn entry_of_line_reads_assistant_usage() {
    assert_eq!(entry_of_line(&assistant("a1", 1, 2, 3, 4)), Some(usage("a1", 10)));
}

#[test]
fn entry_of_line_ignores_sidechain_synthetic_and_others() {
    let side = assistant("s", 1, 1, 1, 1).replace("\"isSidechain\":false", "\"isSidechain\":true");
    assert_eq!(entry_of_line(&side), None);
    let synth = json!({ "type": "assistant", "message": { "model": "<synthetic>",
        "usage": { "input_tokens": 5, "output_tokens": 0 } } }).to_string();
    assert_eq!(entry_of_line(&synth), None);
    assert_eq!(entry_of_line(&user("hello \"usage\": 3")), None);
    assert_eq!(entry_of_line("{not json"), None);
}

#[test]
fn entry_of_line_reads_compact_boundary() {
    assert_eq!(
        entry_of_line(&boundary("b1", 266754, 37054)),
        Some(TailEntry::Compact { uuid: Some("b1".into()), pre_tokens: Some(266754), post_tokens: Some(37054), auto: true, model: None })
    );
}

#[test]
fn last_entry_wins() {
    let text = [assistant("a1", 1, 0, 100, 1), user("next"), assistant("a2", 1, 0, 200, 1), user("tool result")].join("\n");
    assert_eq!(last_entry_in(text.as_bytes(), false), Some(usage("a2", 202)));
}

#[test]
fn compact_boundary_after_the_last_usage_wins() {
    let summary = json!({ "type": "user", "uuid": "sum", "isCompactSummary": true,
        "message": { "role": "user", "content": "summary" } }).to_string();
    let text = [assistant("a1", 1, 0, 150000, 1), boundary("b1", 150002, 30000), summary].join("\n") + "\n";
    assert_eq!(
        last_entry_in(text.as_bytes(), false),
        Some(TailEntry::Compact {
            uuid: Some("b1".into()),
            pre_tokens: Some(150002),
            post_tokens: Some(30000),
            auto: true,
            model: Some("claude-opus-5-5".into())
        })
    );
    // a new turn after the compaction: its usage is the reading
    let text2 = format!("{text}{}\n", assistant("a3", 1, 0, 31000, 1));
    assert_eq!(last_entry_in(text2.as_bytes(), false), Some(usage("a3", 31002)));
}

#[test]
fn compact_summary_without_boundary_still_counts_as_a_compaction() {
    let summary = json!({ "type": "user", "uuid": "sum", "isCompactSummary": true,
        "message": { "role": "user", "content": "summary" } }).to_string();
    let text = [assistant("a1", 1, 0, 150000, 1), summary].join("\n");
    assert_eq!(
        last_entry_in(text.as_bytes(), false),
        Some(TailEntry::Compact { uuid: Some("sum".into()), pre_tokens: None, post_tokens: None, auto: false, model: Some("claude-opus-5-5".into()) })
    );
}

#[test]
fn truncated_last_line_is_skipped() {
    let full = assistant("a2", 1, 0, 200, 1);
    let text = format!("{}\n{}\n{}", assistant("a1", 1, 0, 100, 1), full, &full[..full.len() / 2]);
    assert_eq!(last_entry_in(text.as_bytes(), false), Some(usage("a2", 202)));
}

#[test]
fn partial_first_line_of_a_window_is_skipped() {
    let a1 = assistant("a1", 1, 0, 100, 1);
    // the window starts in the middle of a1: even if the cut piece parsed, it must not be used
    let text = format!("{}\n{}", &a1[10..], user("x"));
    assert_eq!(last_entry_in(text.as_bytes(), true), None);
    assert_eq!(last_entry_in(text.as_bytes(), false), None);
}

#[test]
fn read_tail_finds_the_last_usage_of_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("s.jsonl");
    fs::write(&p, [assistant("a1", 1, 0, 100, 1), assistant("a2", 1, 0, 5000, 1), user("bye")].join("\n") + "\n").unwrap();
    assert_eq!(read_tail(&p).unwrap(), Some(usage("a2", 5002)));
    let empty = dir.path().join("e.jsonl");
    fs::write(&empty, "").unwrap();
    assert_eq!(read_tail(&empty).unwrap(), None);
    assert!(read_tail(&dir.path().join("missing.jsonl")).is_err());
}

#[test]
fn huge_file_is_read_only_at_the_tail() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.jsonl");
    let mut f = fs::File::create(&p).unwrap();
    writeln!(f, "{}", assistant("early", 1, 0, 999, 1)).unwrap();
    let filler = user(&"x".repeat(1000));
    for _ in 0..3000 {
        writeln!(f, "{filler}").unwrap(); // ~3 MB of lines without usage
    }
    writeln!(f, "{}", assistant("late", 1, 0, 7000, 1)).unwrap();
    for _ in 0..50 {
        writeln!(f, "{filler}").unwrap();
    }
    drop(f);
    // the late entry is found in a small window
    assert_eq!(read_tail_with(&p, 16 * 1024, 256 * 1024).unwrap(), Some(usage("late", 7002)));
    // the early one lies beyond the cap: never reached, so the file is not read whole
    let only_early = dir.path().join("early.jsonl");
    let mut f = fs::File::create(&only_early).unwrap();
    writeln!(f, "{}", assistant("early", 1, 0, 999, 1)).unwrap();
    for _ in 0..3000 {
        writeln!(f, "{filler}").unwrap();
    }
    drop(f);
    assert_eq!(read_tail_with(&only_early, 16 * 1024, 256 * 1024).unwrap(), None);
    // with a cap above the file size, the whole file is the window
    assert_eq!(read_tail_with(&only_early, 16 * 1024, 8 * 1024 * 1024).unwrap(), Some(usage("early", 1001)));
}

#[test]
fn model_limit_follows_the_documented_table() {
    assert_eq!(model_limit(Some("claude-opus-5-5[1m]")), Some(LARGE_LIMIT));
    assert_eq!(model_limit(Some("claude-sonnet-4-5-20250929[1M]")), Some(LARGE_LIMIT));
    for id in [
        "claude-3-7-sonnet-20250219",
        "claude-3-5-haiku-20241022",
        "claude-opus-4-20250514",
        "claude-opus-4-1-20250805",
        "claude-opus-4-5",
        "claude-sonnet-4-20250514",
        "claude-sonnet-4-5-20250929",
        "claude-haiku-4-5-20251001",
        " Claude-Opus-4-1 ",
    ] {
        assert_eq!(model_limit(Some(id)), Some(DEFAULT_LIMIT), "{id}");
    }
    // unknown: newer families, unlisted minors, aliases, nothing
    for id in ["claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-4-8", "claude-haiku-4", "opus", "sonnet", ""] {
        assert_eq!(model_limit(Some(id)), None, "{id}");
    }
    assert_eq!(model_limit(None), None);
}

#[test]
fn policy_resolves_setting_then_learned_then_model() {
    let mut p = LimitPolicy::default();
    assert_eq!(p.resolve(Some("claude-opus-4-5"), 86_000), Some((DEFAULT_LIMIT, LimitSource::Model)));
    assert_eq!(p.resolve(Some("claude-opus-5-5"), 86_000), None, "unknown model, nothing learned");
    assert_eq!(p.resolve(None, 86_000), None);
    // above the assumed limit: not certain any more (no silent switch to 1M)
    assert_eq!(p.resolve(Some("claude-opus-4-5"), 211_000), None);
    p.learned.insert("claude-opus-5-5".into(), 268_722);
    assert_eq!(p.resolve(Some("Claude-Opus-5-5"), 86_000), Some((268_722, LimitSource::Learned)));
    assert_eq!(p.resolve(Some("claude-opus-5-5"), 270_000), None);
    p.setting = Some(LARGE_LIMIT);
    assert_eq!(p.resolve(Some("claude-opus-5-5"), 270_000), Some((LARGE_LIMIT, LimitSource::Setting)));
    assert_eq!(p.resolve(None, 1_000), Some((LARGE_LIMIT, LimitSource::Setting)));
    p.setting = Some(DEFAULT_LIMIT);
    assert_eq!(p.resolve(Some("claude-opus-5-5"), 211_000), None, "even a set limit is not shown above 100 %");
}

#[test]
fn learned_limit_keeps_the_largest_close_reading_and_follows_a_change() {
    assert_eq!(learn_limit(None, 266_754), Some(266_754));
    assert_eq!(learn_limit(Some(266_754), 268_722), Some(268_722));
    assert_eq!(learn_limit(Some(268_722), 266_999), Some(268_722));
    assert_eq!(learn_limit(Some(268_722), 950_000), Some(950_000), "the window changed");
    assert_eq!(learn_limit(Some(950_000), 268_000), Some(268_000));
    assert_eq!(learn_limit(Some(268_722), 30_000), None, "too small to be a full context");
}

#[test]
fn a_boundary_carries_its_trigger_and_the_model_before_it() {
    let manual = json!({ "type": "system", "subtype": "compact_boundary", "uuid": "m1",
        "compactMetadata": { "trigger": "manual", "preTokens": 90000 } })
    .to_string();
    let text = [assistant("a1", 1, 0, 90000, 1), manual].join("\n");
    assert_eq!(
        last_entry_in(text.as_bytes(), false),
        Some(TailEntry::Compact {
            uuid: Some("m1".into()),
            pre_tokens: Some(90000),
            post_tokens: None,
            auto: false,
            model: Some("claude-opus-5-5".into())
        })
    );
    // no usage before it in the window: model unknown
    assert_eq!(
        last_entry_in(boundary("b1", 266754, 37054).as_bytes(), false),
        Some(TailEntry::Compact { uuid: Some("b1".into()), pre_tokens: Some(266754), post_tokens: Some(37054), auto: true, model: None })
    );
}

#[test]
fn session_ids_are_restricted() {
    assert!(is_session_id("0f6e6751-7181-4815-9978-f228f2c56392"));
    assert!(!is_session_id(""));
    assert!(!is_session_id("../x"));
    assert!(!is_session_id("a/b"));
    assert!(!is_session_id("a\\b"));
    assert!(!is_session_id(&"a".repeat(200)));
}

#[test]
fn transcript_outside_projects_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let projects = root.path().join("projects");
    fs::create_dir_all(projects.join("C--x")).unwrap();
    let inside = projects.join("C--x").join("s1.jsonl");
    fs::write(&inside, "").unwrap();
    let outside = root.path().join("s1.jsonl");
    fs::write(&outside, "").unwrap();
    let not_jsonl = projects.join("C--x").join("s1.txt");
    fs::write(&not_jsonl, "").unwrap();
    assert!(transcript_allowed(&inside, &projects));
    assert!(!transcript_allowed(&outside, &projects));
    assert!(!transcript_allowed(&projects.join("C--x").join("..").join("..").join("s1.jsonl"), &projects));
    assert!(!transcript_allowed(&not_jsonl, &projects));
    assert!(!transcript_allowed(&projects.join("C--x").join("missing.jsonl"), &projects));
}

#[test]
fn find_transcript_looks_up_the_session_file_under_projects() {
    let root = tempfile::tempdir().unwrap();
    let projects = root.path().join("projects");
    fs::create_dir_all(projects.join("C--a")).unwrap();
    fs::create_dir_all(projects.join("D--b")).unwrap();
    let t = projects.join("D--b").join("abc-123.jsonl");
    fs::write(&t, "").unwrap();
    assert_eq!(find_transcript(&projects, "abc-123").map(|p| p.canonicalize().unwrap()), Some(t.canonicalize().unwrap()));
    assert_eq!(find_transcript(&projects, "nope"), None);
    assert_eq!(find_transcript(&projects, "../D--b/abc-123"), None);
}
