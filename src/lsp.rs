//! Lightweight Rust LSP proxy (`stdio <-> WebSocket`) plus bounded MCP queries.
//!
//! Supports installed language servers without bundling any runtime:
//! - `rust` -> `rust-analyzer`
//! - `typescript` -> `typescript-language-server --stdio`
//! - `python` -> `pyright-langserver --stdio` (fallback: `ruff server`)
//! - `go` -> `gopls`

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Semaphore, SemaphorePermit};

/// Maximum concurrent LSP WebSocket sessions per server instance.
pub static LSP_SEM: Semaphore = Semaphore::const_new(6);

const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
const MCP_TIMEOUT: Duration = Duration::from_secs(8);
const MCP_DIAG_WAIT: Duration = Duration::from_millis(2500);

struct LspCandidate {
    bin: &'static str,
    args: &'static [&'static str],
}

struct LspSpec {
    lang: &'static str,
    candidates: &'static [LspCandidate],
    extensions: &'static [&'static str],
    install_hint: &'static str,
}

const SPECS: &[LspSpec] = &[
    LspSpec {
        lang: "rust",
        candidates: &[LspCandidate { bin: "rust-analyzer", args: &[] }],
        extensions: &["rs"],
        install_hint: "rustup component add rust-analyzer",
    },
    LspSpec {
        lang: "typescript",
        candidates: &[LspCandidate {
            bin: "typescript-language-server",
            args: &["--stdio"],
        }],
        extensions: &["ts", "tsx", "js", "jsx", "mjs", "cjs"],
        install_hint: "npm i -g typescript-language-server typescript",
    },
    LspSpec {
        lang: "python",
        candidates: &[
            LspCandidate {
                bin: "pyright-langserver",
                args: &["--stdio"],
            },
            LspCandidate {
                bin: "ruff",
                args: &["server"],
            },
        ],
        extensions: &["py"],
        install_hint: "uv tool install pyright  (or: uv tool install ruff)",
    },
    LspSpec {
        lang: "go",
        candidates: &[LspCandidate { bin: "gopls", args: &[] }],
        extensions: &["go"],
        install_hint: "go install golang.org/x/tools/gopls@latest",
    },
];

#[derive(Debug, Clone, Serialize)]
pub struct LspServerStatus {
    pub lang: &'static str,
    pub binary: &'static str,
    pub available: bool,
    pub install_hint: &'static str,
}

fn resolve_spec(lang: &str) -> Option<&'static LspSpec> {
    SPECS.iter().find(|s| s.lang.eq_ignore_ascii_case(lang))
}

fn resolve_binary(spec: &LspSpec) -> Option<(PathBuf, &'static [&'static str], &'static str)> {
    for cand in spec.candidates {
        if let Some(p) = crate::pty::find_on_path(cand.bin) {
            return Some((p, cand.args, cand.bin));
        }
    }
    None
}

/// Detect installed language servers for `GET /api/lsp`.
pub fn status() -> Vec<LspServerStatus> {
    SPECS
        .iter()
        .map(|spec| {
            let found = resolve_binary(spec);
            LspServerStatus {
                lang: spec.lang,
                binary: found.as_ref().map_or(spec.candidates[0].bin, |(_, _, b)| *b),
                available: found.is_some(),
                install_hint: spec.install_hint,
            }
        })
        .collect()
}

/// Map a file path to its LSP language id (matching `SPECS`), if supported.
pub fn lang_for_path(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    SPECS
        .iter()
        .find(|s| s.extensions.iter().any(|e| *e == ext))
        .map(|s| s.lang)
}

fn lsp_language_id(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "rs" => "rust",
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "py" => "python",
        "go" => "go",
        _ => "plaintext",
    }
}

/// Convert a filesystem path to a `file://` URI (normalizing Windows separators).
pub fn path_to_uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

/// Convert a `file://` URI back to a relative path under `room_root` when possible.
pub fn uri_to_rel_path(room_root: &Path, uri: &str) -> String {
    let stripped = uri
        .strip_prefix("file:///")
        .or_else(|| uri.strip_prefix("file://"))
        .unwrap_or(uri);
    let normalized = stripped.replace("%3A", ":").replace("%3a", ":").replace("%20", " ");
    let root_str = room_root
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .trim_end_matches('/')
        .to_string();
    let norm_unix = if normalized.len() >= 2 && normalized.as_bytes()[1] == b':' {
        normalized.clone()
    } else if !normalized.starts_with('/') && cfg!(not(windows)) {
        format!("/{normalized}")
    } else {
        normalized.clone()
    };
    if let Some(rel) = norm_unix.strip_prefix(&root_str) {
        return rel.trim_start_matches('/').to_string();
    }
    if norm_unix.len() >= root_str.len()
        && norm_unix[..root_str.len()].eq_ignore_ascii_case(&root_str)
    {
        return norm_unix[root_str.len()..].trim_start_matches('/').to_string();
    }
    norm_unix
}

/// Write a single LSP `Content-Length` framed JSON-RPC message.
pub async fn write_lsp_frame<W: AsyncWrite + Unpin>(w: &mut W, payload: &[u8]) -> io::Result<()> {
    let header = format!("Content-Length: {}\r\n\r\n", payload.len());
    w.write_all(header.as_bytes()).await?;
    w.write_all(payload).await?;
    w.flush().await
}

/// Read a single LSP `Content-Length` framed JSON-RPC message, rejecting oversized frames.
pub async fn read_lsp_frame<R: AsyncBufRead + Unpin>(r: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = r.read_line(&mut line).await?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            let len: usize = v
                .trim()
                .parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length"))?;
            if len > MAX_FRAME_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "LSP frame exceeds 8 MB limit",
                ));
            }
            content_length = Some(len);
        }
    }
    let Some(len) = content_length else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing Content-Length header",
        ));
    };
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

/// Bridge an authenticated WebSocket directly to an installed language server's stdio.
pub async fn handle_ws(
    socket: WebSocket,
    room_root: PathBuf,
    lang: String,
    toolchains: crate::toolchains::ToolchainCfg,
    _permit: SemaphorePermit<'static>,
) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let Some(spec) = resolve_spec(&lang) else {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "trio/lspUnavailable",
            "params": { "lang": lang, "reason": "unsupported language" }
        });
        let _ = ws_tx.send(Message::Text(msg.to_string())).await;
        let _ = ws_tx.close().await;
        return;
    };
    let Some((bin, args, _name)) = resolve_binary(spec) else {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "trio/lspUnavailable",
            "params": {
                "lang": spec.lang,
                "reason": "not installed",
                "install_hint": spec.install_hint
            }
        });
        let _ = ws_tx.send(Message::Text(msg.to_string())).await;
        let _ = ws_tx.close().await;
        return;
    };

    let mut cmd = tokio::process::Command::from(crate::sys::hidden(&bin));
    cmd.args(args)
        .current_dir(&room_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (k, v) in crate::toolchains::toolchain_env(&toolchains) {
        cmd.env(k, v);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = json!({
                "jsonrpc": "2.0",
                "method": "trio/lspUnavailable",
                "params": { "lang": spec.lang, "reason": format!("spawn failed: {e}") }
            });
            let _ = ws_tx.send(Message::Text(msg.to_string())).await;
            let _ = ws_tx.close().await;
            return;
        }
    };

    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        return;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return;
    };

    let mut reader = BufReader::new(stdout);
    let out_task = tokio::spawn(async move {
        while let Ok(Some(frame)) = read_lsp_frame(&mut reader).await {
            let Ok(text) = String::from_utf8(frame) else {
                continue;
            };
            if ws_tx.send(Message::Text(text)).await.is_err() {
                break;
            }
        }
        let _ = ws_tx.close().await;
    });

    while let Some(msg) = ws_rx.next().await {
        match msg {
            Ok(Message::Text(text)) => {
                if text.len() > MAX_FRAME_BYTES {
                    break;
                }
                if write_lsp_frame(&mut stdin, text.as_bytes()).await.is_err() {
                    break;
                }
            }
            Ok(Message::Binary(bytes)) => {
                if bytes.len() > MAX_FRAME_BYTES {
                    break;
                }
                if write_lsp_frame(&mut stdin, &bytes).await.is_err() {
                    break;
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }

    let _ = child.kill().await;
    out_task.abort();
}

/// Bounded synchronous LSP query used by `src/mcp.rs` tools (`definition`, `references`, `diagnostics`).
pub fn query_mcp(
    room_root: &Path,
    action: &str,
    rel_path: &str,
    line: u32,
    character: u32,
) -> Result<Value, String> {
    // Reuse all source file security checks (blocks .trio, .git, .env*, symlinks, traversal).
    let file_view = crate::files::read_source_file(room_root, rel_path)?;
    let lang = lang_for_path(&file_view.path)
        .ok_or_else(|| format!("unsupported LSP file type: {}", file_view.path))?;
    let spec = resolve_spec(lang).ok_or_else(|| format!("unknown LSP language: {lang}"))?;
    let (bin, args, bin_name) = resolve_binary(spec).ok_or_else(|| {
        format!(
            "language server for {lang} is not installed; install with: {}",
            spec.install_hint
        )
    })?;

    let root = room_root
        .canonicalize()
        .unwrap_or_else(|_| room_root.to_path_buf());
    let abs_file = root.join(&file_view.path);
    let root_uri = path_to_uri(&root);
    let doc_uri = path_to_uri(&abs_file);
    let lang_id = lsp_language_id(&file_view.path);
    let action_owned = action.to_string();
    let content = file_view.content;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("lsp runtime: {e}"))?;

    let result = rt.block_on(async move {
        tokio::time::timeout(
            MCP_TIMEOUT,
            run_mcp_session(
                &root,
                &bin,
                args,
                &root_uri,
                &doc_uri,
                lang_id,
                &content,
                &action_owned,
                line,
                character,
            ),
        )
        .await
    });

    match result {
        Ok(Ok(val)) => Ok(json!({
            "server": bin_name,
            "lang": lang,
            "path": file_view.path,
            "action": action,
            "result": val
        })),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(format!("LSP {action} timed out after {}s", MCP_TIMEOUT.as_secs())),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_mcp_session(
    room_root: &Path,
    bin: &Path,
    args: &[&str],
    root_uri: &str,
    doc_uri: &str,
    lang_id: &str,
    content: &str,
    action: &str,
    line: u32,
    character: u32,
) -> Result<Value, String> {
    let mut cmd = tokio::process::Command::from(crate::sys::hidden(bin));
    cmd.args(args)
        .current_dir(room_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| format!("failed to spawn LSP: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("missing LSP stdin")?;
    let stdout = child.stdout.take().ok_or("missing LSP stdout")?;
    let mut reader = BufReader::new(stdout);

    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": std::process::id(),
            "rootUri": root_uri,
            "capabilities": {
                "textDocument": {
                    "publishDiagnostics": {},
                    "definition": {},
                    "references": {}
                }
            }
        }
    });
    write_lsp_frame(&mut stdin, init.to_string().as_bytes())
        .await
        .map_err(|e| format!("write init: {e}"))?;
    let _ = wait_for_id(&mut reader, 1).await?;

    let initialized = json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} });
    write_lsp_frame(&mut stdin, initialized.to_string().as_bytes())
        .await
        .map_err(|e| format!("write initialized: {e}"))?;

    let did_open = json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": doc_uri,
                "languageId": lang_id,
                "version": 1,
                "text": content
            }
        }
    });
    write_lsp_frame(&mut stdin, did_open.to_string().as_bytes())
        .await
        .map_err(|e| format!("write didOpen: {e}"))?;

    let out = match action {
        "definition" => {
            let req = json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/definition",
                "params": {
                    "textDocument": { "uri": doc_uri },
                    "position": { "line": line, "character": character }
                }
            });
            write_lsp_frame(&mut stdin, req.to_string().as_bytes())
                .await
                .map_err(|e| format!("write definition: {e}"))?;
            let resp = wait_for_id(&mut reader, 2).await?;
            normalize_locations(room_root, &resp["result"])
        }
        "references" => {
            let req = json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/references",
                "params": {
                    "textDocument": { "uri": doc_uri },
                    "position": { "line": line, "character": character },
                    "context": { "includeDeclaration": true }
                }
            });
            write_lsp_frame(&mut stdin, req.to_string().as_bytes())
                .await
                .map_err(|e| format!("write references: {e}"))?;
            let resp = wait_for_id(&mut reader, 2).await?;
            normalize_locations(room_root, &resp["result"])
        }
        "diagnostics" => {
            let deadline = Instant::now() + MCP_DIAG_WAIT;
            let mut diags = json!([]);
            while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                match tokio::time::timeout(rem, read_lsp_frame(&mut reader)).await {
                    Ok(Ok(Some(frame))) => {
                        let Ok(msg) = serde_json::from_slice::<Value>(&frame) else {
                            continue;
                        };
                        if msg["method"] == "textDocument/publishDiagnostics" {
                            let target = msg["params"]["uri"].as_str().unwrap_or("");
                            if target.eq_ignore_ascii_case(doc_uri) {
                                diags = normalize_diagnostics(&msg["params"]["diagnostics"]);
                                break;
                            }
                        }
                    }
                    _ => break,
                }
            }
            diags
        }
        other => return Err(format!("unknown LSP action: {other}")),
    };

    let shutdown = json!({ "jsonrpc": "2.0", "id": 99, "method": "shutdown", "params": null });
    let _ = write_lsp_frame(&mut stdin, shutdown.to_string().as_bytes()).await;
    let exit = json!({ "jsonrpc": "2.0", "method": "exit", "params": null });
    let _ = write_lsp_frame(&mut stdin, exit.to_string().as_bytes()).await;
    let _ = child.kill().await;
    Ok(out)
}

async fn wait_for_id<R: AsyncBufRead + Unpin>(reader: &mut R, id: u64) -> Result<Value, String> {
    while let Some(frame) = read_lsp_frame(reader)
        .await
        .map_err(|e| format!("read LSP frame: {e}"))?
    {
        if let Ok(msg) = serde_json::from_slice::<Value>(&frame)
            && msg["id"].as_u64() == Some(id)
        {
            return Ok(msg);
        }
    }
    Err("LSP closed before responding".into())
}

fn normalize_locations(room_root: &Path, raw: &Value) -> Value {
    let items: Vec<&Value> = match raw {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![raw],
        _ => Vec::new(),
    };
    let out: Vec<Value> = items
        .into_iter()
        .filter_map(|item| {
            let uri = item["uri"]
                .as_str()
                .or_else(|| item["targetUri"].as_str())?;
            let start = item["range"]["start"]
                .as_object()
                .or_else(|| item["targetSelectionRange"]["start"].as_object())?;
            let line = start.get("line").and_then(Value::as_u64).unwrap_or(0);
            let character = start.get("character").and_then(Value::as_u64).unwrap_or(0);
            Some(json!({
                "path": uri_to_rel_path(room_root, uri),
                "line": line,
                "character": character
            }))
        })
        .collect();
    Value::Array(out)
}

fn normalize_diagnostics(raw: &Value) -> Value {
    let Some(arr) = raw.as_array() else {
        return json!([]);
    };
    let out: Vec<Value> = arr
        .iter()
        .map(|d| {
            let sev = match d["severity"].as_u64().unwrap_or(1) {
                1 => "error",
                2 => "warning",
                3 => "info",
                _ => "hint",
            };
            json!({
                "severity": sev,
                "line": d["range"]["start"]["line"].as_u64().unwrap_or(0),
                "character": d["range"]["start"]["character"].as_u64().unwrap_or(0),
                "message": d["message"].as_str().unwrap_or(""),
                "source": d["source"].as_str().unwrap_or("")
            })
        })
        .collect();
    Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsp_frame_roundtrip() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let payload = r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":"λ"}"#.as_bytes();
            let mut buf = Vec::new();
            write_lsp_frame(&mut buf, payload).await.expect("write");
            let mut reader = BufReader::new(&buf[..]);
            let got = read_lsp_frame(&mut reader).await.expect("read").expect("some");
            assert_eq!(got, payload);

            let huge = format!("Content-Length: {}\r\n\r\n", MAX_FRAME_BYTES + 1);
            let mut huge_reader = BufReader::new(huge.as_bytes());
            assert!(read_lsp_frame(&mut huge_reader).await.is_err());
        });
    }

    #[test]
    fn lang_for_extension_maps_correctly() {
        assert_eq!(lang_for_path("src/main.rs"), Some("rust"));
        assert_eq!(lang_for_path("web/src/App.tsx"), Some("typescript"));
        assert_eq!(lang_for_path("scripts/check.mjs"), Some("typescript"));
        assert_eq!(lang_for_path("app.py"), Some("python"));
        assert_eq!(lang_for_path("cmd/main.go"), Some("go"));
        assert_eq!(lang_for_path("README.md"), None);
    }

    #[test]
    fn uri_conversion_roundtrip() {
        let root = Path::new("C:/work/proj");
        assert_eq!(path_to_uri(Path::new("C:\\work\\proj\\src\\main.rs")), "file:///C:/work/proj/src/main.rs");
        assert_eq!(uri_to_rel_path(root, "file:///C:/work/proj/src/main.rs"), "src/main.rs");
        assert_eq!(uri_to_rel_path(root, "file:///c%3A/work/proj/web/app.ts"), "web/app.ts");
    }
}
