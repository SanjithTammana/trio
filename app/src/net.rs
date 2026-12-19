//! Bounded loopback HTTP client for attaching to or starting a room's local Trio server.
//!
//! The port comes from `<room>/.trio/server.json`, which can be stale: a port that now belongs to
//! another room's server is recognised by its `room_id` and never opened.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const REQUEST_DEADLINE: Duration = Duration::from_secs(5);
const MAX_BODY: usize = 4 << 20;
const MAX_HEAD: usize = 16 << 10;

#[derive(serde::Deserialize)]
struct ServerInfo {
    port: u16,
}

#[derive(serde::Deserialize)]
struct StateIdentity {
    room_id: String,
}

pub fn read_port(room: &Path) -> Option<u16> {
    let bytes = std::fs::read(room.join(".trio").join("server.json")).ok()?;
    let info: ServerInfo = serde_json::from_slice(&bytes).ok()?;
    (info.port > 0).then_some(info.port)
}

/// Bounded HTTP/1.1 GET on loopback with a strict header/body cap and deadline.
fn get_loopback(port: u16, path: &str) -> Result<(u16, Vec<u8>), String> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        TcpStream::connect_timeout(&addr, REQUEST_DEADLINE).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(REQUEST_DEADLINE));
    let _ = stream.set_write_timeout(Some(REQUEST_DEADLINE));
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;

    let deadline = Instant::now() + REQUEST_DEADLINE;
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let head_end;
    loop {
        if Instant::now() > deadline {
            return Err("loopback request timed out".into());
        }
        match stream.read(&mut tmp) {
            Ok(0) => return Err("unexpected EOF reading headers".into()),
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_header_end(&buf) {
                    head_end = pos;
                    break;
                }
                if buf.len() > MAX_HEAD {
                    return Err("HTTP response headers too large".into());
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }

    let head = String::from_utf8_lossy(&buf[..head_end]);
    let status_line = head.lines().next().unwrap_or("");
    let code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "invalid HTTP status line".to_string())?;

    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < MAX_BODY {
        if Instant::now() > deadline {
            return Err("loopback body timed out".into());
        }
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(MAX_BODY - body.len());
                body.extend_from_slice(&tmp[..take]);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok((code, body))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Returns true only when the loopback server on `port` responds with `expected_room_id`.
pub fn verify_room(port: u16, expected_room_id: &str) -> Result<bool, String> {
    let (code, body) = get_loopback(port, "/api/state")?;
    if code != 200 {
        return Ok(false);
    }
    let id: StateIdentity = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(id.room_id == expected_room_id)
}

/// Attach to an existing verified server for `room`, or spawn `trio open <room> --no-browser --port 0`
/// and poll until it answers with the matching `room_id`. Returns `http://127.0.0.1:<port>/`.
pub fn attach_or_start(room: &Path) -> Result<String, String> {
    let room = room
        .canonicalize()
        .map_err(|e| format!("{}: {e}", crate::roomid::display(room)))?;
    let expected = crate::roomid::room_id(&room);
    let probe = || -> Option<u16> {
        let port = read_port(&room)?;
        verify_room(port, &expected).ok().filter(|ok| *ok).map(|_| port)
    };
    if let Some(port) = probe() {
        return Ok(format!("http://127.0.0.1:{port}/"));
    }
    start_server(&room)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        if let Some(port) = probe() {
            return Ok(format!("http://127.0.0.1:{port}/"));
        }
    }
    Err(format!(
        "the Trio server for {} did not start",
        crate::roomid::display(&room)
    ))
}

fn start_server(room: &Path) -> Result<(), String> {
    let mut cmd = trio_command();
    cmd.arg("open").arg(room).args(["--no-browser", "--port", "0"]);
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start trio: {e}"))
}

/// The `trio` executable: next to this one, else on PATH.
pub fn trio_exe() -> PathBuf {
    let name = format!("trio{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(&name)))
        .filter(|p| p.exists());
    beside.unwrap_or_else(|| PathBuf::from(&name))
}

/// A `trio` command with no stdin and, on Windows, no console window.
pub fn trio_command() -> std::process::Command {
    let mut cmd = crate::sys::hidden(trio_exe());
    cmd.stdin(std::process::Stdio::null());
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn serve_once(body: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut req = [0u8; 512];
                let _ = s.read(&mut req);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        port
    }

    #[test]
    fn verify_room_accepts_matching_id_and_rejects_stale_port() {
        let ok_port = serve_once(r#"{"room_id":"abc123"}"#);
        assert!(verify_room(ok_port, "abc123").unwrap());

        let wrong_port = serve_once(r#"{"room_id":"other999"}"#);
        assert!(!verify_room(wrong_port, "abc123").unwrap());
    }

    #[test]
    fn find_header_end_detects_crlf_boundary() {
        assert_eq!(find_header_end(b"HTTP/1.1 200 OK\r\n\r\n{}"), Some(15));
        assert_eq!(find_header_end(b"HTTP/1.1 200 OK\r\n"), None);
    }
}
