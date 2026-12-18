//! Stdio JSON-RPC 2.0 Model Context Protocol (MCP) server for Trio rooms.
//!
//! Exposes read-only inspection (`room_state`, `spend_summary`, `list_skills`)
//! and bounded room steering (`say`, `hold`, `resume`, `constrain`,
//! `clear_constraints`, `interrupt`). Destructive actions (merge, push,
//! rewind, gate approval) are intentionally excluded.

use crate::model::{Body, Event};
use crate::room::{Room, RoomCfg};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_LINE_BYTES: usize = 1024 * 1024;
const MAX_HTTP_BYTES: usize = 16 * 1024 * 1024;

/// CLI entry point for `trio mcp [room-dir]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    if args.len() > 1 || args.first().is_some_and(|a| a.starts_with('-')) {
        return Err("usage: trio mcp [room-dir]".into());
    }
    let root = match args.first() {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    if !root.join(".trio").is_dir() {
        return Err(format!("not a trio room (missing .trio): {}", root.display()));
    }
    serve_stdio(&root).map_err(|e| format!("mcp stdio: {e}"))
}

fn serve_stdio(room_root: &Path) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = io::BufWriter::new(stdout.lock());

    while let Some(line) = read_bounded_line(&mut reader, MAX_LINE_BYTES)? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_request(room_root, trimmed) {
            serde_json::to_writer(&mut writer, &resp)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if total + take > max_bytes {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "JSON-RPC line too large"));
            }
            buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            break;
        }
        let len = available.len();
        if total + len > max_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "JSON-RPC line too large"));
        }
        buf.extend_from_slice(available);
        total += len;
        reader.consume(len);
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn is_valid_id(id: &Value) -> bool {
    id.is_null() || id.is_number() || id.is_string()
}

/// Dispatch a single JSON-RPC 2.0 line against `room_root`.
/// Returns `None` for notifications (valid requests without an `id` field).
pub fn handle_request(room_root: &Path, line: &str) -> Option<Value> {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(err_resp(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    let Some(obj) = req.as_object() else {
        return Some(err_resp(Value::Null, -32600, "request must be a JSON object"));
    };
    let id = obj.get("id").cloned();
    if let Some(ref id_val) = id
        && !is_valid_id(id_val)
    {
        return Some(err_resp(Value::Null, -32600, "id must be string, number, or null"));
    }
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(err_resp(id.unwrap_or(Value::Null), -32600, "jsonrpc must be \"2.0\""));
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Some(err_resp(id.unwrap_or(Value::Null), -32600, "missing method"));
    };
    let params = obj.get("params").cloned().unwrap_or(Value::Null);

    // Valid notifications carry no `id` and expect no reply.
    let id = id?;

    if method.starts_with("notifications/") {
        return Some(ok_resp(id, json!({})));
    }

    match method {
        "initialize" => Some(ok_resp(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "trio-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(ok_resp(id, json!({}))),
        "tools/list" => Some(ok_resp(id, json!({ "tools": tool_definitions() }))),
        "tools/call" => Some(handle_tools_call(room_root, id, &params)),
        _ => Some(err_resp(id, -32601, &format!("method not found: {method}"))),
    }
}

fn handle_tools_call(room_root: &Path, id: Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return err_resp(id, -32602, "tools/call requires string param `name`");
    };
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return err_resp(id, -32602, "tools/call `arguments` must be an object");
    }

    match dispatch_tool(room_root, name, &args) {
        Ok(payload) => {
            let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
            ok_resp(
                id,
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }),
            )
        }
        Err(ToolError::Unknown(msg)) => err_resp(id, -32602, &msg),
        Err(ToolError::InvalidParams(msg)) => err_resp(id, -32602, &msg),
        Err(ToolError::Execution(msg)) => ok_resp(
            id,
            json!({
                "content": [{ "type": "text", "text": msg }],
                "isError": true
            }),
        ),
    }
}

enum ToolError {
    Unknown(String),
    InvalidParams(String),
    Execution(String),
}

fn dispatch_tool(room_root: &Path, name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "room_state" => tool_room_state(room_root, args),
        "spend_summary" => tool_spend_summary(room_root),
        "list_skills" => tool_list_skills(room_root),
        "say" => tool_say(room_root, args),
        "hold" => tool_control(room_root, "hold", args, false),
        "resume" => tool_control(room_root, "resume", args, false),
        "constrain" => tool_control(room_root, "constrain", args, true),
        "clear_constraints" => tool_control(room_root, "clear", args, false),
        "interrupt" => tool_interrupt(room_root, args),
        _ => Err(ToolError::Unknown(format!("unknown tool: {name}"))),
    }
}

fn fetch_live_state(room_root: &Path) -> Option<(u16, Value)> {
    let port = crate::hook::poke(room_root)?;
    let state = http_loopback_json(port, "GET", "/api/state", None).ok()?;
    let expected_id = crate::roomid::room_id(room_root);
    if state.get("room_id").and_then(Value::as_str) != Some(expected_id.as_str()) {
        return None;
    }
    Some((port, state))
}

fn tool_room_state(room_root: &Path, args: &Value) -> Result<Value, ToolError> {
    let limit = args
        .get("message_limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 100) as usize;

    // Prefer the verified running server so live fields (paused, hop, agents) are authoritative.
    if let Some((_port, mut state)) = fetch_live_state(room_root) {
        if let Some(obj) = state.as_object_mut() {
            obj.remove("token");
            obj.insert("live".into(), Value::Bool(true));
            if let Some(msgs) = obj.get_mut("messages").and_then(Value::as_array_mut)
                && msgs.len() > limit
            {
                let drain = msgs.len() - limit;
                msgs.drain(..drain);
            }
        }
        return Ok(state);
    }

    let mut room = Room::open_read(room_root).map_err(|e| ToolError::Execution(e.to_string()))?;
    room.tick();
    let msgs = room.messages(limit);
    let holds: Vec<String> = room.holds.values().cloned().collect();
    let constraints: BTreeMap<String, Vec<String>> = room
        .constraints
        .values()
        .map(|c| (c.item.clone(), c.notes.clone()))
        .collect();

    Ok(json!({
        "live": false,
        "room": room.name(),
        "room_id": crate::roomid::room_id(room_root),
        "me": room.me(),
        "hop": room.hop(),
        "paused": room.cfg.paused,
        "hop_budget": room.cfg.hop_budget,
        "agents": room.agent_states(),
        "holds": holds,
        "constraints": constraints,
        "gates": room.gates,
        "messages": msgs,
    }))
}

#[derive(Default)]
struct AgentSpend {
    runs: u64,
    secs: u64,
    cost_usd: f64,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
}

fn read_ledger_consistent(ledger_path: &Path) -> Result<Option<String>, String> {
    if !ledger_path.exists() {
        return Ok(None);
    }
    let mut last_err = None;
    for attempt in 0..5 {
        match File::open(ledger_path) {
            Ok(mut f) => {
                let mut content = String::new();
                match f.read_to_string(&mut content) {
                    Ok(_) => return Ok(Some(content)),
                    Err(e) => last_err = Some(e.to_string()),
                }
            }
            Err(e) => last_err = Some(e.to_string()),
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    Err(format!(
        "failed to read ledger {}: {}",
        ledger_path.display(),
        last_err.unwrap_or_else(|| "unknown error".into())
    ))
}

fn tool_spend_summary(room_root: &Path) -> Result<Value, ToolError> {
    let cfg = read_room_cfg(room_root)?;
    let ledger_path = room_root.join(".trio").join("room.jsonl");
    let content = read_ledger_consistent(&ledger_path).map_err(ToolError::Execution)?;

    let mut by_agent: BTreeMap<String, AgentSpend> = BTreeMap::new();
    let mut total_cost = 0.0_f64;
    let mut total_runs = 0_u64;
    let mut total_secs = 0_u64;
    let mut total_in = 0_u64;
    let mut total_out = 0_u64;
    let mut total_cache_read = 0_u64;
    let mut total_cache_write = 0_u64;

    if let Some(raw) = content {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(ev) = serde_json::from_str::<Event>(trimmed) else {
                continue;
            };
            if let Body::RunFinished { agent, secs, cost, tokens, .. } = ev.body {
                let entry = by_agent.entry(agent).or_default();
                entry.runs += 1;
                entry.secs += secs;
                total_runs += 1;
                total_secs += secs;
                if let Some(c) = cost {
                    entry.cost_usd += c;
                    total_cost += c;
                }
                if let Some(t) = tokens {
                    let inp = t.input.unwrap_or(0);
                    let out = t.output.unwrap_or(0);
                    let cr = t.cache_read.unwrap_or(0);
                    let cw = t.cache_write.unwrap_or(0);
                    entry.input_tokens += inp;
                    entry.output_tokens += out;
                    entry.cache_read_tokens += cr;
                    entry.cache_write_tokens += cw;
                    total_in += inp;
                    total_out += out;
                    total_cache_read += cr;
                    total_cache_write += cw;
                }
            }
        }
    }

    let agents_json: BTreeMap<String, Value> = by_agent
        .into_iter()
        .map(|(agent, s)| {
            (
                agent,
                json!({
                    "runs": s.runs,
                    "secs": s.secs,
                    "cost_usd": s.cost_usd,
                    "input_tokens": s.input_tokens,
                    "output_tokens": s.output_tokens,
                    "cache_read_tokens": s.cache_read_tokens,
                    "cache_write_tokens": s.cache_write_tokens,
                }),
            )
        })
        .collect();

    let room_name = if cfg.name.trim().is_empty() {
        room_root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("room")
            .to_string()
    } else {
        cfg.name
    };

    Ok(json!({
        "room": room_name,
        "total_runs": total_runs,
        "total_secs": total_secs,
        "total_cost_usd": total_cost,
        "total_input_tokens": total_in,
        "total_output_tokens": total_out,
        "total_cache_read_tokens": total_cache_read,
        "total_cache_write_tokens": total_cache_write,
        "agents": agents_json,
    }))
}

fn read_room_cfg(room_root: &Path) -> Result<RoomCfg, ToolError> {
    let toml_path = room_root.join(".trio").join("room.toml");
    match std::fs::read_to_string(&toml_path) {
        Ok(raw) => toml::from_str::<RoomCfg>(&raw).map_err(|e| ToolError::Execution(e.to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(RoomCfg::default()),
        Err(e) => Err(ToolError::Execution(e.to_string())),
    }
}

fn tool_list_skills(room_root: &Path) -> Result<Value, ToolError> {
    let cfg = read_room_cfg(room_root)?;
    let skills: Vec<Value> = crate::skills::discover(room_root, &cfg.skills)
        .into_iter()
        .map(|s| {
            json!({
                "name": s.name,
                "description": s.description,
                "path": s.path.display().to_string(),
            })
        })
        .collect();
    Ok(json!({ "skills": skills }))
}

fn tool_say(room_root: &Path, args: &Value) -> Result<Value, ToolError> {
    let summary = required_str(args, "summary")?;
    let detail = args.get("detail").and_then(Value::as_str).map(str::to_string);
    let room = Room::open_to_post(room_root).map_err(|e| ToolError::Execution(e.to_string()))?;
    // Bind authorship to the room's configured human identity so callers cannot spoof reviewers.
    let from = room.me();

    room.say(&from, summary, detail)
        .map_err(ToolError::Execution)?;
    let _ = crate::hook::poke(room_root);
    Ok(json!({ "ok": true, "from": from, "summary": summary }))
}

fn tool_control(
    room_root: &Path,
    verb: &str,
    args: &Value,
    require_text: bool,
) -> Result<Value, ToolError> {
    let item = required_str(args, "item")?;
    let text = if require_text {
        Some(required_str(args, "text")?)
    } else {
        None
    };
    let room = Room::open_to_post(room_root).map_err(|e| ToolError::Execution(e.to_string()))?;
    room.control(verb, item, text).map_err(ToolError::Execution)?;
    let _ = crate::hook::poke(room_root);
    Ok(json!({ "ok": true, "verb": verb, "item": item }))
}

fn tool_interrupt(room_root: &Path, args: &Value) -> Result<Value, ToolError> {
    let agent = required_str(args, "agent")?;
    let steer = args
        .get("steer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let port = crate::hook::poke(room_root).ok_or_else(|| {
        ToolError::Execution(
            "no running trio server found for this room (start `trio open` first)".into(),
        )
    })?;

    let state = http_loopback_json(port, "GET", "/api/state", None)
        .map_err(ToolError::Execution)?;
    let expected_id = crate::roomid::room_id(room_root);
    if state.get("room_id").and_then(Value::as_str) != Some(expected_id.as_str()) {
        return Err(ToolError::Execution(
            "loopback server room_id does not match target room".into(),
        ));
    }
    let token = state
        .get("token")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::Execution("server state missing CSRF token".into()))?;

    let mut body = json!({ "token": token, "agent": agent });
    if let Some(s) = steer {
        body["steer"] = Value::String(s.to_string());
    }
    http_loopback_json(port, "POST", "/api/interrupt", Some(&body))
        .map_err(ToolError::Execution)?;
    Ok(json!({ "ok": true, "agent": agent }))
}

fn http_loopback_json(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_err(|e| format!("connect 127.0.0.1:{port}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let payload = body
        .map(|b| serde_json::to_string(b).unwrap_or_default())
        .unwrap_or_default();
    let req = if body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
    } else {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )
    };
    stream.write_all(req.as_bytes()).map_err(|e| format!("write http: {e}"))?;

    let mut raw = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if Instant::now() >= deadline {
            return Err(format!("HTTP {method} {path} timed out"));
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if raw.len() + n > MAX_HTTP_BYTES {
                    return Err(format!(
                        "HTTP {method} {path} response exceeded {MAX_HTTP_BYTES} bytes"
                    ));
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(format!("HTTP {method} {path} timed out"));
                }
            }
            Err(e) => return Err(format!("read http: {e}")),
        }
    }

    let text = String::from_utf8_lossy(&raw);
    let (head, body_str) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if status == 204 || body_str.trim().is_empty() {
        if (200..300).contains(&status) {
            return Ok(json!({ "ok": true }));
        }
        return Err(format!("HTTP {status}: empty error response"));
    }
    let parsed: Value = serde_json::from_str(body_str.trim())
        .unwrap_or_else(|_| json!({ "raw": body_str.trim() }));
    if !(200..300).contains(&status) {
        let msg = parsed
            .get("error")
            .and_then(Value::as_str)
            .or_else(|| parsed.get("raw").and_then(Value::as_str))
            .unwrap_or("request failed");
        return Err(format!("HTTP {status}: {msg}"));
    }
    Ok(parsed)
}

fn required_str<'a>(args: &'a Value, field: &str) -> Result<&'a str, ToolError> {
    args.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::InvalidParams(format!("missing required string `{field}`")))
}

fn ok_resp(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err_resp(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "room_state",
            "description": "Snapshot of Trio room state, agents, holds, constraints, gates, and recent messages (live from running server when available, otherwise ledger replay).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }
            }
        }),
        json!({
            "name": "spend_summary",
            "description": "Read-only token and USD spend breakdown by agent from the room ledger.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "list_skills",
            "description": "List portable skills discovered for this room.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "say",
            "description": "Post a message to the Trio room ledger as the room's configured operator identity.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "summary": { "type": "string" },
                    "detail": { "type": "string" }
                },
                "required": ["summary"]
            }
        }),
        json!({
            "name": "hold",
            "description": "Place a hold on a work item ID (e.g. XF1) so no agent is woken for that item until resumed.",
            "inputSchema": {
                "type": "object",
                "properties": { "item": { "type": "string" } },
                "required": ["item"]
            }
        }),
        json!({
            "name": "resume",
            "description": "Release a previously placed hold on a work item ID.",
            "inputSchema": {
                "type": "object",
                "properties": { "item": { "type": "string" } },
                "required": ["item"]
            }
        }),
        json!({
            "name": "constrain",
            "description": "Add a steering constraint (max 500 chars) on a work item ID.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "item": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["item", "text"]
            }
        }),
        json!({
            "name": "clear_constraints",
            "description": "Clear all constraints on a work item ID.",
            "inputSchema": {
                "type": "object",
                "properties": { "item": { "type": "string" } },
                "required": ["item"]
            }
        }),
        json!({
            "name": "interrupt",
            "description": "Interrupt a currently running agent via the local `trio open` server, optionally with a steering note.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent": { "type": "string" },
                    "steer": { "type": "string" }
                },
                "required": ["agent"]
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Event;
    use crate::usage::Tokens;
    use std::net::TcpListener;

    struct TestDir(PathBuf);
    impl TestDir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mk_temp_room() -> TestDir {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("trio-mcp-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join(".trio")).expect("mkdir .trio");
        TestDir(path)
    }

    #[test]
    fn handshake_envelope_and_forbidden_dispatch() {
        let dir = mk_temp_room();
        let init = handle_request(
            dir.path(),
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        )
        .expect("initialize response");
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);

        // Notification must not emit a response.
        assert!(handle_request(
            dir.path(),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());

        // Malformed envelopes (missing method or boolean id) must emit JSON-RPC errors.
        let missing_method = handle_request(dir.path(), r#"{"jsonrpc":"2.0"}"#)
            .expect("missing method must return error");
        assert_eq!(missing_method["error"]["code"], -32600);
        let bool_id = handle_request(dir.path(), r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#)
            .expect("boolean id must return error");
        assert_eq!(bool_id["error"]["code"], -32600);

        let list = handle_request(
            dir.path(),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        )
        .expect("tools/list response");
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(names.len(), 9);
        for forbidden in ["merge", "push", "rewind", "approve_gate"] {
            assert!(!names.contains(&forbidden), "unexpected tool {forbidden}");
            let req = json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": "tools/call",
                "params": { "name": forbidden, "arguments": {} }
            })
            .to_string();
            let resp = handle_request(dir.path(), &req).expect("forbidden call resp");
            assert_eq!(resp["error"]["code"], -32602);
        }
    }

    #[test]
    fn room_state_say_control_and_spend_summary() {
        let dir = mk_temp_room();
        let say_req = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": { "name": "say", "arguments": { "summary": "hello from mcp", "as": "reviewer" } }
        })
        .to_string();
        let say_resp = handle_request(dir.path(), &say_req).expect("say resp");
        assert_eq!(say_resp["result"]["isError"], false);
        let say_json: Value = serde_json::from_str(
            say_resp["result"]["content"][0]["text"].as_str().expect("say text"),
        )
        .expect("say json");
        // Must ignore caller-supplied `as` and use operator identity.
        assert_ne!(say_json["from"], "reviewer");

        let hold_req = json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": { "name": "hold", "arguments": { "item": "XF1" } }
        })
        .to_string();
        handle_request(dir.path(), &hold_req).expect("hold resp");

        let constrain_req = json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": { "name": "constrain", "arguments": { "item": "XF1", "text": "stay on tests" } }
        })
        .to_string();
        handle_request(dir.path(), &constrain_req).expect("constrain resp");

        let state_req = json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": { "name": "room_state", "arguments": {} }
        })
        .to_string();
        let state_resp = handle_request(dir.path(), &state_req).expect("state resp");
        let state_text = state_resp["result"]["content"][0]["text"]
            .as_str()
            .expect("state text");
        let state_json: Value = serde_json::from_str(state_text).expect("state json");
        assert_eq!(state_json["live"], false);
        assert_eq!(state_json["holds"], json!(["XF1"]));
        assert_eq!(state_json["constraints"]["XF1"], json!(["stay on tests"]));
        assert!(state_json["messages"]
            .as_array()
            .expect("msgs")
            .iter()
            .any(|m| m["summary"] == "hello from mcp"));

        // Append a synthetic RunFinished event to verify spend_summary aggregation.
        let ev = Event {
            id: "l999".into(),
            at: "2026-12-18T00:00:00Z".into(),
            from: "claude".into(),
            body: Body::RunFinished {
                agent: "claude".into(),
                exit: 0,
                secs: 12,
                cost: Some(0.42),
                tokens: Some(Tokens {
                    input: Some(1000),
                    output: Some(250),
                    cache_read: Some(500),
                    cache_write: Some(100),
                    ..Default::default()
                }),
                totals: None,
            },
        };
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.path().join(".trio").join("room.jsonl"))
            .expect("open room.jsonl");
        writeln!(f, "{}", serde_json::to_string(&ev).expect("serialize ev")).expect("write ev");

        let spend_req = json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": { "name": "spend_summary", "arguments": {} }
        })
        .to_string();
        let spend_resp = handle_request(dir.path(), &spend_req).expect("spend resp");
        let spend_text = spend_resp["result"]["content"][0]["text"]
            .as_str()
            .expect("spend text");
        let spend_json: Value = serde_json::from_str(spend_text).expect("spend json");
        assert_eq!(spend_json["total_runs"], 1);
        assert_eq!(spend_json["agents"]["claude"]["input_tokens"], 1000);
        assert_eq!(spend_json["agents"]["claude"]["cache_read_tokens"], 500);
    }

    #[test]
    fn http_post_sends_matching_origin_and_handles_204() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("addr").port();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).expect("read req");
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let expected_origin = format!("origin: http://127.0.0.1:{port}");
            assert!(
                req.to_ascii_lowercase().contains(&expected_origin),
                "missing Origin header in request: {req}"
            );
            sock.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .expect("write 204");
        });

        let res = http_loopback_json(
            port,
            "POST",
            "/api/interrupt",
            Some(&json!({ "token": "t", "agent": "claude" })),
        )
        .expect("post 204 ok");
        assert_eq!(res["ok"], true);
        handle.join().expect("server thread");
    }
}
