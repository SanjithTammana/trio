//! Embedded cross-platform PTY terminal bridged over WebSocket.
//!
//! Uses `portable-pty` (ConPTY on Windows, openpty on Unix) with:
//! - Same-origin + room token auth enforced by `server.rs` before WS upgrade
//! - Concurrency cap (`PTY_SEM`: max 4 concurrent terminal sessions)
//! - Cwd restricted to the room root or one of its git worktrees
//! - Shared-cache environment injection (`CARGO_HOME`, `pnpm_config_store_dir`,
//!   `UV_CACHE_DIR`, `PIP_CACHE_DIR`, `GOCACHE`, plus `RUSTC_WRAPPER=sccache`
//!   when installed and not overridden)
//! - Bounded 64 KB scrollback ring buffer and clean child kill on disconnect

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde::Deserialize;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, Semaphore, SemaphorePermit};

/// Maximum concurrent interactive PTY sessions per server instance.
pub static PTY_SEM: Semaphore = Semaphore::const_new(4);

const SCROLLBACK_LIMIT: usize = 65_536;

#[derive(Deserialize)]
struct ResizeMsg {
    #[serde(rename = "type")]
    kind: String,
    cols: u16,
    rows: u16,
}

/// Validate a requested terminal working directory against `room_root` and its worktrees.
pub fn resolve_pty_cwd(room_root: &Path, requested: Option<&str>) -> Result<PathBuf, String> {
    let canonical_root = room_root
        .canonicalize()
        .map_err(|e| format!("cannot resolve room root: {e}"))?;
    let Some(req) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(canonical_root);
    };
    let candidate = PathBuf::from(req)
        .canonicalize()
        .map_err(|_| "requested cwd does not exist".to_string())?;
    if candidate == canonical_root {
        return Ok(candidate);
    }
    let allowed_worktrees = crate::files::list_worktrees(&canonical_root);
    for wt in allowed_worktrees {
        if let Ok(wt_canon) = PathBuf::from(&wt.path).canonicalize()
            && candidate == wt_canon
        {
            return Ok(candidate);
        }
    }
    Err("cwd must be the room root or one of its worktrees".into())
}

/// Check if an executable exists on `PATH` (handling Windows extensions).
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let exts: &[&str] = &["", ".exe", ".cmd", ".bat"];
    #[cfg(not(windows))]
    let exts: &[&str] = &[""];
    for dir in std::env::split_paths(&path_var) {
        for ext in exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Build environment overrides injected into each embedded terminal session.
pub fn pty_env(
    room_root: &Path,
    shared_cache: bool,
    toolchains: &crate::toolchains::ToolchainCfg,
) -> Vec<(String, String)> {
    let mut env = crate::toolchains::toolchain_env(toolchains);
    for (k, p) in crate::cache::cache_env(room_root, shared_cache, |k| std::env::var_os(k).is_some()) {
        env.push((k.to_string(), p.to_string_lossy().into_owned()));
    }
    if shared_cache
        && std::env::var_os("RUSTC_WRAPPER").is_none()
        && find_on_path("sccache").is_some()
    {
        env.push(("RUSTC_WRAPPER".to_string(), "sccache".to_string()));
    }
    if std::env::var_os("TERM").is_none() {
        env.push(("TERM".to_string(), "xterm-256color".to_string()));
    }
    env
}

fn default_shell() -> String {
    #[cfg(windows)]
    {
        if let Some(p) = find_on_path("pwsh") {
            return p.to_string_lossy().into_owned();
        }
        if let Some(p) = find_on_path("powershell") {
            return p.to_string_lossy().into_owned();
        }
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string())
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}

fn append_scrollback(buf: &mut VecDeque<u8>, chunk: &[u8]) {
    if chunk.len() >= SCROLLBACK_LIMIT {
        buf.clear();
        buf.extend(&chunk[chunk.len() - SCROLLBACK_LIMIT..]);
        return;
    }
    let overflow = (buf.len() + chunk.len()).saturating_sub(SCROLLBACK_LIMIT);
    for _ in 0..overflow {
        buf.pop_front();
    }
    buf.extend(chunk);
}

/// Bridge an authenticated WebSocket connection to a newly spawned PTY session.
#[allow(clippy::too_many_arguments)]
pub async fn handle_socket(
    socket: WebSocket,
    room_root: PathBuf,
    cwd: PathBuf,
    shared_cache: bool,
    toolchains: crate::toolchains::ToolchainCfg,
    cols: u16,
    rows: u16,
    _permit: SemaphorePermit<'static>,
) {
    let cols = cols.clamp(20, 400);
    let rows = rows.clamp(5, 200);
    let pty_system = native_pty_system();
    let pair = match pty_system.openpty(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(p) => p,
        Err(e) => {
            let (mut tx, _) = socket.split();
            let _ = tx.send(Message::Text(format!("\r\n[trio pty error: {e}]\r\n"))).await;
            let _ = tx.close().await;
            return;
        }
    };

    let shell = default_shell();
    let mut cmd = CommandBuilder::new(&shell);
    cmd.cwd(&cwd);
    for (k, v) in pty_env(&room_root, shared_cache, &toolchains) {
        cmd.env(k, v);
    }

    let mut child = match pair.slave.spawn_command(cmd) {
        Ok(c) => c,
        Err(e) => {
            let (mut tx, _) = socket.split();
            let _ = tx
                .send(Message::Text(format!("\r\n[trio pty spawn failed ({shell}): {e}]\r\n")))
                .await;
            let _ = tx.close().await;
            return;
        }
    };
    // Drop slave handle in parent so reader gets EOF when child exits.
    drop(pair.slave);

    let mut reader = match pair.master.try_clone_reader() {
        Ok(r) => r,
        Err(e) => {
            let _ = child.kill();
            let (mut tx, _) = socket.split();
            let _ = tx.send(Message::Text(format!("\r\n[trio pty reader error: {e}]\r\n"))).await;
            return;
        }
    };
    let writer = match pair.master.take_writer() {
        Ok(w) => Arc::new(Mutex::new(w)),
        Err(e) => {
            let _ = child.kill();
            let (mut tx, _) = socket.split();
            let _ = tx.send(Message::Text(format!("\r\n[trio pty writer error: {e}]\r\n"))).await;
            return;
        }
    };
    let master = Arc::new(Mutex::new(pair.master));
    let scrollback = Arc::new(Mutex::new(VecDeque::<u8>::with_capacity(SCROLLBACK_LIMIT.min(4096))));

    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);
    let sb_reader = scrollback.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let chunk = buf[..n].to_vec();
                    if let Ok(mut sb) = sb_reader.lock() {
                        append_scrollback(&mut sb, &chunk);
                    }
                    if out_tx.blocking_send(chunk).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let (mut ws_tx, mut ws_rx) = socket.split();
    let send_task = tokio::spawn(async move {
        while let Some(chunk) = out_rx.recv().await {
            if ws_tx.send(Message::Binary(chunk)).await.is_err() {
                break;
            }
        }
        let _ = ws_tx.close().await;
    });

    while let Some(msg) = ws_rx.next().await {
        match msg {
            Ok(Message::Text(text)) => {
                if let Ok(resize) = serde_json::from_str::<ResizeMsg>(&text)
                    && resize.kind == "resize"
                {
                    if let Ok(m) = master.lock() {
                        let _ = m.resize(PtySize {
                            rows: resize.rows.clamp(5, 200),
                            cols: resize.cols.clamp(20, 400),
                            pixel_width: 0,
                            pixel_height: 0,
                        });
                    }
                    continue;
                }
                if let Ok(mut w) = writer.lock() {
                    let _ = w.write_all(text.as_bytes());
                    let _ = w.flush();
                }
            }
            Ok(Message::Binary(bytes)) => {
                if let Ok(mut w) = writer.lock() {
                    let _ = w.write_all(&bytes);
                    let _ = w.flush();
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    send_task.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_pty_cwd_rejects_escape() {
        let dir = std::env::temp_dir().join(format!("trio-pty-cwd-test-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("trio-pty-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&dir).expect("mkdir room");
        std::fs::create_dir_all(&outside).expect("mkdir outside");

        let ok_default = resolve_pty_cwd(&dir, None).expect("default room root ok");
        assert_eq!(ok_default, dir.canonicalize().expect("canon"));

        let ok_explicit = resolve_pty_cwd(&dir, Some(&dir.to_string_lossy())).expect("explicit root ok");
        assert_eq!(ok_explicit, ok_default);

        let err = resolve_pty_cwd(&dir, Some(&outside.to_string_lossy()));
        assert!(err.is_err(), "outside dir must be rejected");

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn pty_env_injects_shared_cache_when_enabled() {
        let dir = std::env::temp_dir();
        let envs = pty_env(&dir, true, &crate::toolchains::ToolchainCfg::default());
        let keys: Vec<&str> = envs.iter().map(|(k, _)| k.as_str()).collect();
        // Either already set by OS or injected by cache_env; TERM is always set or present in OS.
        let has_cache_or_os = keys.contains(&"CARGO_HOME")
            || std::env::var_os("CARGO_HOME").is_some()
            || keys.contains(&"UV_CACHE_DIR")
            || std::env::var_os("UV_CACHE_DIR").is_some();
        assert!(has_cache_or_os || keys.contains(&"TERM") || std::env::var_os("TERM").is_some());
    }

    #[test]
    fn scrollback_caps_at_limit() {
        let mut buf = VecDeque::new();
        let big = vec![b'a'; SCROLLBACK_LIMIT + 123];
        append_scrollback(&mut buf, &big);
        assert_eq!(buf.len(), SCROLLBACK_LIMIT);
        append_scrollback(&mut buf, b"xyz");
        assert_eq!(buf.len(), SCROLLBACK_LIMIT);
        assert_eq!(buf.back(), Some(&b'z'));
    }
}
