#![windows_subsystem = "windows"]
//! Silent relay for the hooks of Claude Code, and of any other AI that names itself with `--agent <name>`: reads stdin, keeps only an allow-listed summary of it
//! (see `filter`) and POSTs that to http://127.0.0.1:<AIINTERACT_PORT|3545>/hook, prints nothing,
//! always exits 0. When the user turned "Undo" on, `backup` first keeps the file an AI is about to change.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use memcore_hook::filter::{filter, is_agent};

const DEFAULT_PORT: u16 = 3545;
const TIMEOUT: Duration = Duration::from_millis(800);
/// Budget for the loopback TCP connect alone: a listening local server accepts in under 1 ms,
/// while a refused connect is retried by Windows for the whole timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(150);
/// First pause after a refusal; each next one is twice as long, all within `TIMEOUT`.
const RETRY_PAUSE: Duration = Duration::from_millis(50);
/// A stdin larger than this is dropped: nothing is sent.
const MAX_INPUT: usize = 4 * 1024 * 1024;

fn port() -> u16 {
    std::env::var("AIINTERACT_PORT")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(DEFAULT_PORT)
}

fn remaining(deadline: Instant) -> Option<Duration> {
    let d = deadline.saturating_duration_since(Instant::now());
    if d.is_zero() { None } else { Some(d) }
}

/// Sends the hook, and again only while the receiver answers 503, which it does before keeping anything. Any
/// other outcome (no answer, a cut one, another status) may mean that the hook was taken: it is never sent twice.
fn post(port: u16, body: &[u8]) {
    let deadline = Instant::now() + TIMEOUT;
    let mut pause = RETRY_PAUSE;
    while let Ok(true) = refused(port, body, deadline) {
        // Relays refused together do not all come back at the same time.
        let wait = pause + Duration::from_millis(u64::from(std::process::id() / 4 % 40));
        if remaining(deadline).is_none_or(|left| left <= wait) {
            return;
        }
        std::thread::sleep(wait);
        pause *= 2;
    }
}

/// One attempt: true when the receiver clearly refused the hook.
fn refused(port: u16, body: &[u8], deadline: Instant) -> std::io::Result<bool> {
    let timed_out = || std::io::Error::from(std::io::ErrorKind::TimedOut);
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s = TcpStream::connect_timeout(
        &addr,
        remaining(deadline).ok_or_else(timed_out)?.min(CONNECT_TIMEOUT),
    )?;
    s.set_write_timeout(Some(remaining(deadline).ok_or_else(timed_out)?))?;
    let head = format!(
        "POST /hook HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()?;
    // Wait for the acknowledgement, within the remaining time budget.
    s.set_read_timeout(Some(remaining(deadline).ok_or_else(timed_out)?))?;
    let mut status = [0u8; 12];
    s.read_exact(&mut status)?;
    Ok(&status[..7] == b"HTTP/1." && &status[8..] == b" 503")
}

/// Reads stdin on a thread; returns what was read once TIMEOUT elapses, even if stdin is never
/// closed. `None` when stdin exceeds `MAX_INPUT` (the rest is still drained, so the writer is
/// never blocked by a full pipe, but not kept).
fn read_stdin_bounded() -> Option<Vec<u8>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 8192];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let deadline = Instant::now() + TIMEOUT;
    let mut body = Vec::new();
    let mut too_big = false;
    while let Some(left) = remaining(deadline) {
        match rx.recv_timeout(left) {
            Ok(chunk) if too_big => drop(chunk),
            Ok(chunk) => {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_INPUT {
                    too_big = true;
                    body = Vec::new();
                }
            }
            Err(_) => break, // end of stream (disconnect) or timeout
        }
    }
    if too_big { None } else { Some(body) }
}

fn run() {
    let Some(raw) = read_stdin_bounded() else { return };
    memcore_hook::backup::keep(&raw);
    if let Some(body) = filter(&raw) {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if args.first().is_some_and(|a| a == "--agent") {
            match args.get(1).and_then(|a| a.to_str()) {
                Some(agent) if is_agent(agent) => {
                    let Ok(mut event) = serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&body) else { return };
                    event.insert("agent".into(), agent.into());
                    if let Ok(bytes) = serde_json::to_vec(&event) {
                        post(port(), &bytes);
                    }
                    return;
                }
                Some("claude") => {}
                _ => return,
            }
        }
        post(port(), &body);
    }
}

fn main() {
    let _ = std::panic::catch_unwind(run);
    // explicit exit: a blocked reader thread must not keep the process alive.
    std::process::exit(0);
}
