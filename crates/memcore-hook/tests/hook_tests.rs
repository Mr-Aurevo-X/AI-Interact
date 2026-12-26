use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_ai-interact-hook");

/// Data folder of these tests: the secret of the command keys is never written in the real one.
fn data() -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hook-tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_hook(port: u16, input: &str) -> std::process::Output {
    let mut child = Command::new(EXE)
        .env("AIINTERACT_DATA", data())
        .env("AIINTERACT_PORT", port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn silent_when_no_server() {
    // Reserve a free port, then close it so nothing listens there.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let t = Instant::now();
    let out = run_hook(port, r#"{"hook_event_name":"Stop"}"#);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
}

fn read_request(s: &mut TcpStream) -> (String, Vec<u8>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = s.read(&mut tmp).unwrap();
        assert!(n > 0, "connection closed early");
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..p]).to_string();
            let len = head
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                .unwrap_or(0);
            while buf.len() < p + 4 + len {
                let n = s.read(&mut tmp).unwrap();
                assert!(n > 0, "connection closed early");
                buf.extend_from_slice(&tmp[..n]);
            }
            return (head, buf[p + 4..p + 4 + len].to_vec());
        }
    }
}

#[test]
fn posts_to_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let r = read_request(&mut s);
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        r
    });
    let json = r#"{"hook_event_name":"PostToolUse","tool_name":"Read","é":"ü"}"#;
    let out = run_hook(port, json);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    let (head, body) = srv.join().unwrap();
    assert!(head.starts_with("POST /hook HTTP/1.1"), "{head}");
    let sent: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(sent, serde_json::json!({"hook_event_name":"PostToolUse","tool_name":"Read"}));
}

#[test]
fn exits_when_stdin_never_closes() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut child = Command::new(EXE)
        .env("AIINTERACT_PORT", port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _held = child.stdin.take().unwrap(); // never closed
    let t = Instant::now();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn exits_when_server_never_replies() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        std::thread::sleep(Duration::from_millis(2500));
        drop(s);
    });
    let t = Instant::now();
    let out = run_hook(port, r#"{"hook_event_name":"Stop"}"#);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    assert!(t.elapsed() < Duration::from_secs(2));
    srv.join().unwrap();
}

#[test]
fn no_post_on_empty_stdin() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let out = run_hook(port, "");
    assert_eq!(out.status.code(), Some(0));
    assert!(listener.accept().is_err(), "no connection expected");
}

/// Runs the relay against a fake listener; returns the body it received, or `None` when the
/// relay opened no connection.
fn received_body(input: &str) -> Option<String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(4) {
            if let Ok((mut s, _)) = listener.accept() {
                s.set_nonblocking(false).unwrap();
                let (_, body) = read_request(&mut s);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return Some(String::from_utf8(body).unwrap());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    });
    let out = run_hook(port, input);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    srv.join().unwrap()
}

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn forbidden_fields_never_leave_the_relay() {
    let input = r#"{"hook_event_name":"PreToolUse","session_id":"s1","cwd":"C:/p","tool_name":"Bash",
        "tool_input":{"command":"secret-cmd","file_path":"C:/p/a.rs","content":"secret-body"},
        "tool_response":{"stdout":"secret-out"},"transcript_path":"C:/t.jsonl"}"#;
    let body = received_body(input).expect("a body is sent");
    for s in ["secret-cmd", "secret-body", "secret-out", "transcript_path", "tool_input"] {
        assert!(!body.contains(s), "{s} leaked: {body}");
    }
    let v = json(&body);
    assert_eq!(v["file"], "C:/p/a.rs");
    assert_eq!(v["tool_name"], "Bash");
    assert_eq!(v["session_id"], "s1");
    assert_eq!(v["cwd"], "C:/p");
}

#[test]
fn invalid_json_sends_nothing() {
    assert!(received_body("not json").is_none());
}

#[test]
fn huge_payload_is_trimmed_and_fast() {
    let big = "x".repeat(3 * 1024 * 1024);
    let input = format!(
        r#"{{"hook_event_name":"PostToolUse","session_id":"s1","tool_name":"Write","tool_response":{{"content":"{big}"}}}}"#
    );
    let t = Instant::now();
    let body = received_body(&input).expect("a body is sent");
    assert!(t.elapsed() < Duration::from_millis(300), "{:?}", t.elapsed());
    assert!(body.len() < 4096, "{} bytes", body.len());
    assert_eq!(json(&body)["tool_name"], "Write");
}

#[test]
fn input_over_4_mb_is_dropped() {
    let big = "x".repeat(5 * 1024 * 1024);
    let input = format!(r#"{{"hook_event_name":"PostToolUse","tool_response":{{"content":"{big}"}}}}"#);
    assert!(received_body(&input).is_none());
}

#[test]
fn message_stays_and_other_keys_pass() {
    let long = "m".repeat(500);
    let input = format!(
        r#"{{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"{long}","file_path":"C:/x/CLAUDE.md","load_reason":"session_start","source":"startup","tool_input":{{"notebook_path":"C:/n.ipynb","path":"C:/q"}},"extra":"no"}}"#
    );
    let v = json(&received_body(&input).unwrap());
    assert!(v.get("message").is_none());
    assert_eq!(v["notification_type"], "permission_prompt");
    assert_eq!(v["file_path"], "C:/x/CLAUDE.md");
    assert_eq!(v["load_reason"], "session_start");
    assert_eq!(v["source"], "startup");
    assert_eq!(v["file"], "C:/n.ipynb", "notebook_path wins over path");
    assert!(v.get("extra").is_none());
}

#[test]
fn codex_launcher_filters_private_fields() {
    a_named_agent_filters_private_fields("codex");
}

#[test]
fn any_agent_may_name_itself() {
    a_named_agent_filters_private_fields("some-ai_2");
}

#[test]
fn agent_names_are_short_lowercase_words() {
    use memcore_hook::filter::is_agent;
    assert!(["codex", "gemini", "some-ai_2", &"a".repeat(24)].iter().all(|n| is_agent(n)));
    assert!(["", "claude", "unknown", "Codex", "2ai", "a b", "a:b", "é", &"a".repeat(25)].iter().all(|n| !is_agent(n)));
}

fn a_named_agent_filters_private_fields(agent: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut child = Command::new(EXE)
        .args(["--agent", agent])
        .env("AIINTERACT_DATA", data())
        .env("AIINTERACT_PORT", port.to_string())
        .stdin(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(br#"{"hook_event_name":"SessionStart","session_id":"abcdefgh2","agent":"claude","source":"startup","message":"secret","prompt":"secret","tool_input":{"command":"secret"},"tool_response":"secret"}"#).unwrap();
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut stream = loop {
        if let Ok((s, _)) = listener.accept() { break s; }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let (_, body) = read_request(&mut stream);
    stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap();
    assert!(child.wait().unwrap().success());
    let sent: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(sent, serde_json::json!({"hook_event_name":"SessionStart","session_id":"abcdefgh2","agent":agent,"source":"startup"}));
}

// ---- refusals (503)

/// A receiver that gives these answers in turn, one per connection; returns the bodies it got.
fn answering(answers: Vec<&'static str>, input: &str) -> (Vec<Vec<u8>>, Duration) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let srv = std::thread::spawn(move || {
        let mut got = Vec::new();
        while stopped.try_recv().is_err() {
            if let Ok((mut s, _)) = listener.accept() {
                s.set_nonblocking(false).unwrap();
                got.push(read_request(&mut s).1);
                let _ = s.write_all(answers.get(got.len() - 1).or(answers.last()).unwrap().as_bytes());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        got
    });
    let t = Instant::now();
    let out = run_hook(port, input);
    let took = t.elapsed();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    stop.send(()).unwrap();
    (srv.join().unwrap(), took)
}

const BUSY: &str = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const TAKEN: &str = "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n";

#[test]
fn a_refused_hook_is_sent_again_until_taken() {
    for event in ["SessionStart", "SessionEnd", "Stop", "UserPromptSubmit", "PreToolUse", "PostToolUse", "PermissionRequest"] {
        let (got, _) = answering(vec![BUSY, BUSY, TAKEN], &format!(r#"{{"hook_event_name":"{event}","session_id":"s"}}"#));
        assert_eq!(got.len(), 3, "{event}");
        assert!(got.iter().all(|b| b == &got[0]), "the same hook each time");
    }
}

#[test]
fn a_receiver_that_keeps_refusing_is_left_alone_in_time() {
    let (got, took) = answering(vec![BUSY], r#"{"hook_event_name":"SessionEnd","session_id":"s"}"#);
    assert!((2..=6).contains(&got.len()), "{} attempts", got.len());
    assert!(took < Duration::from_millis(1_300), "{took:?}");
}

#[test]
fn only_a_clear_refusal_is_retried() {
    for answer in [TAKEN, "HTTP/1.1 200 OK\r\n\r\n", "HTTP/1.1 400 Bad Request\r\n\r\n", "HTTP/1.1 500 x\r\n\r\n", "HTTP/1.1 5", "", "503"] {
        let (got, _) = answering(vec![answer], r#"{"hook_event_name":"Stop","session_id":"s"}"#);
        assert_eq!(got.len(), 1, "{answer:?}: maybe taken, so never sent twice");
    }
}

// ---- notification text

#[test]
fn a_notification_leaves_as_a_category_never_as_text() {
    let long = format!("{}waiting for your input", "m".repeat(200));
    for (kind, text, want) in [
        (Some("permission_prompt"), "PRIVATE-MARK needs you", Some("permission_prompt")),
        (Some("idle_prompt"), "PRIVATE-MARK", Some("idle_prompt")),
        (None, "Claude is Waiting For Your Input PRIVATE-MARK", Some("idle_prompt")),
        (Some("other"), "is waiting for your input PRIVATE-MARK", Some("idle_prompt")),
        (None, "PRIVATE-MARK", None),
        (None, long.as_str(), None),
        (Some("PRIVATE-MARK in a sentence"), "x", None),
    ] {
        let mut input = serde_json::json!({"hook_event_name": "Notification", "session_id": "s", "message": text, "title": "PRIVATE-MARK"});
        if let Some(k) = kind {
            input["notification_type"] = k.into();
        }
        let body = received_body(&input.to_string()).unwrap();
        assert!(!body.contains("PRIVATE-MARK") && !body.contains("mmm"), "{body}");
        let v = json(&body);
        assert!(v.get("message").is_none());
        assert_eq!(v["notification_type"].as_str(), want, "{text}");
    }
    // Only a notification is read this way.
    let v = json(&received_body(r#"{"hook_event_name":"Stop","session_id":"s","message":"waiting for your input"}"#).unwrap());
    assert_eq!(v, serde_json::json!({"hook_event_name": "Stop", "session_id": "s"}));
}

// ---- shell commands

#[test]
fn a_command_leaves_as_words_and_keys_never_as_text() {
    let run = |event: &str, command: &str| {
        let input = serde_json::json!({"hook_event_name": event, "session_id": "s", "tool_name": "Bash", "tool_use_id": "t", "cwd": "C:/p",
            "tool_input": {"command": command, "description": "PRIVATE-MARK"}, "tool_response": {"stdout": "PRIVATE-MARK"}, "error": "Exit code 1\nPRIVATE-MARK"});
        let body = received_body(&input.to_string()).unwrap();
        assert!(!body.contains("PRIVATE-MARK") && !body.contains("npm"), "{body}");
        json(&body)["command"].clone()
    };
    let started = run("PreToolUse", "npm test -- PRIVATE-MARK");
    let failed = run("PostToolUseFailure", "npm test -- PRIVATE-MARK");
    assert_eq!(started["steps"][0]["kind"], "test");
    assert_eq!((started["outcome"].as_str(), failed["outcome"].as_str()), (Some("pending"), Some("failed")));
    assert_eq!(started["key"], failed["key"], "the same command, recognised by two relays");
    assert_ne!(started["key"], run("PreToolUse", "npm test")["key"]);
    assert_eq!(std::fs::read(data().join("relay.salt")).unwrap().len(), 32);
}

#[test]
fn undo_keeps_the_file_only_when_it_is_on_and_stays_silent() {
    let dir = tempfile::tempdir().unwrap();
    let (data, file) = (dir.path().join("data"), dir.path().join("a.txt"));
    std::fs::write(&file, "before").unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();   // closed: nobody listens
    let input = serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Write", "session_id": "s", "cwd": dir.path(),
        "tool_input": {"file_path": file, "content": "after"}}).to_string();
    let run = || {
        let mut child = Command::new(EXE)
            .env("AIINTERACT_PORT", port.to_string())
            .env("AIINTERACT_DATA", &data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.code() == Some(0) && out.stdout.is_empty() && out.stderr.is_empty());
    };
    run();
    assert!(!data.exists(), "off by default: nothing is written");
    let store = memcore_hook::backup::Store::at(&data);
    store.set_on(true).unwrap();
    run();
    assert_eq!(std::fs::read_dir(store.sessions()).unwrap().count(), 1);
}
