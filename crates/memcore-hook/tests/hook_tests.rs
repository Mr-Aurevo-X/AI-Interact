use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_ai-interact-hook");

fn run_hook(port: u16, input: &str) -> std::process::Output {
    let mut child = Command::new(EXE)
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
    assert!(t.elapsed() < Duration::from_millis(300));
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
fn message_is_cut_and_other_keys_pass() {
    let long = "m".repeat(500);
    let input = format!(
        r#"{{"hook_event_name":"Notification","notification_type":"permission_prompt","message":"{long}","file_path":"C:/x/CLAUDE.md","load_reason":"session_start","source":"startup","tool_input":{{"notebook_path":"C:/n.ipynb","path":"C:/q"}},"extra":"no"}}"#
    );
    let v = json(&received_body(&input).unwrap());
    assert_eq!(v["message"].as_str().unwrap().chars().count(), 200);
    assert_eq!(v["notification_type"], "permission_prompt");
    assert_eq!(v["file_path"], "C:/x/CLAUDE.md");
    assert_eq!(v["load_reason"], "session_start");
    assert_eq!(v["source"], "startup");
    assert_eq!(v["file"], "C:/n.ipynb", "notebook_path wins over path");
    assert!(v.get("extra").is_none());
}
