//! Models running on this machine (Ollama, LM Studio, llama.cpp, vLLM, Jan, KoboldCpp, or
//! any OpenAI-compatible server on one of their usual ports), found with nothing to configure.
//!
//! Finding: one `GET` to each known port on 127.0.0.1 (never another host), with a short connect
//! and read timeout, asking only for the model list (Ollama's `/api/tags`, everyone else's
//! `/v1/models`). Nothing is sent to a model and nothing is spent.
//!
//! Running: Trio does not write an agent loop of its own. A local model runs inside OpenCode
//! (`opencode acp`, through Trio's `acp-run` bridge, read-only like every ACP agent), which takes
//! any OpenAI-compatible server as a provider (`npm: "@ai-sdk/openai-compatible"` with
//! `options.baseURL`, models listed under `models`; https://opencode.ai/docs/providers/ and
//! https://opencode.ai/docs/config/). Trio writes those providers to its own file,
//! `~/.trio/opencode/local.json`, and the agent's launch points OpenCode at it with
//! `OPENCODE_CONFIG`, which OpenCode merges over the user's own config (opencode 1.19: the global
//! config, then the project's, then `OPENCODE_CONFIG`); the user's own config is never edited.
//! A model is then `trio-<server>/<model>`. Codex was the other candidate (`--oss`), but it now
//! speaks only the Responses API to a custom provider (`wire_api`), which most local servers lack.
//!
//! Limits: a local model has no quota ("unmetered/local"). Its server can be down, though: each
//! server Trio wrote down is checked with a TCP connect in the background, and an agent whose
//! server does not answer is out (rerouted to an agent sharing a role) until it answers again.

use crate::bgcache::Bg;
use crate::usage::{Reading, Window};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A server kind: its port, provider id suffix, label and the path that lists its models.
pub struct Kind {
    pub port: u16,
    pub id: &'static str,
    pub label: &'static str,
    /// Ollama's own list (`/api/tags`, names as `ollama run` takes them), else OpenAI's.
    pub ollama: bool,
    /// The provider id and label this port takes when the server on it is Unsloth
    /// (`is_unsloth`); only then is Unsloth's API key ever sent to it.
    pub unsloth: Option<(&'static str, &'static str)>,
}

/// The usual ports (each tool's documented default). 8000 and 8080 are any OpenAI-compatible
/// server (vLLM, llama.cpp's `llama-server`, LocalAI, …): only a `/v1/models` answer counts.
/// Unsloth (Studio and Desktop) serves its OpenAI-compatible API on the port it was started
/// with, "typically 8000 or 8888" (https://unsloth.ai/docs/basics/api); 8888 is also Jupyter's,
/// so on either port a server counts as Unsloth only when it says so (`is_unsloth`).
pub const KINDS: &[Kind] = &[
    Kind { port: 11434, id: "ollama", label: "Ollama", ollama: true, unsloth: None },
    Kind { port: 1234, id: "lmstudio", label: "LM Studio", ollama: false, unsloth: None },
    Kind { port: 8080, id: "local-8080", label: "OpenAI-compatible server (:8080)", ollama: false, unsloth: None },
    Kind { port: 8000, id: "local-8000", label: "OpenAI-compatible server (:8000)", ollama: false, unsloth: Some(("unsloth-8000", "Unsloth (:8000)")) },
    Kind { port: 8888, id: "local-8888", label: "OpenAI-compatible server (:8888)", ollama: false, unsloth: Some(("unsloth", "Unsloth")) },
    Kind { port: 1337, id: "jan", label: "Jan", ollama: false, unsloth: None },
    Kind { port: 5001, id: "koboldcpp", label: "KoboldCpp", ollama: false, unsloth: None },
];

/// Where Unsloth's API key is read from: this environment variable, else the file
/// `~/.trio/unsloth.key`. OpenCode gets it as `{env:UNSLOTH_API_KEY}` (OpenCode 1.19.6
/// substitutes `{env:NAME}` in config text, `config/variable.ts`), so the key itself is never
/// written to room.toml, Trio's OpenCode configs, a log or `trio doctor`'s output.
pub const UNSLOTH_KEY_ENV: &str = "UNSLOTH_API_KEY";
/// How to give Trio the key (Unsloth shows a key once, when it is made:
/// https://unsloth.ai/docs/basics/api).
pub const UNSLOTH_KEY_FIX: &str = "create a key in Unsloth (your avatar > Settings > API), then set UNSLOTH_API_KEY to it, or save it alone in ~/.trio/unsloth.key readable only by you";

const CONNECT: Duration = Duration::from_millis(300);
/// The whole request, connect to last byte.
const REQUEST: Duration = Duration::from_millis(1500);
const BODY_CAP: usize = 1 << 20;
/// Models taken from one server, and agents offered in all: a server listing thousands would
/// otherwise mean thousands of config files before `trio doctor` can answer.
const MODELS_CAP: usize = 40;
const AGENTS_CAP: usize = 80;
/// Per-model files kept beyond the latest scan's (newest first), and the most of any config
/// file Trio reads back.
const FILES_KEEP: usize = 40;
const CONFIG_CAP: usize = 1 << 20;
/// Entries of `models/` looked at per prune, at most (Trio writes far fewer).
const PRUNE_SCAN: usize = 4096;
/// OpenCode's provider ids for Trio's servers start with this.
pub const PREFIX: &str = "trio-";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Server {
    /// `trio-ollama`: the OpenCode provider id.
    pub provider: String,
    pub label: String,
    /// `http://127.0.0.1:11434/v1`.
    pub base: String,
    pub port: u16,
    pub models: Vec<String>,
    /// Each model's context limit in tokens, where the server reports one (`context_limits`).
    pub context: std::collections::BTreeMap<String, u64>,
    /// It answered with Unsloth's API key: OpenCode sends it too (`{env:UNSLOTH_API_KEY}`).
    pub keyed: bool,
    /// Unsloth answered 401 and Trio has no key it accepts: found, but nothing to run yet.
    pub needs_key: bool,
}

/// Every known port that answers with a model list, checked in parallel.
pub fn discover() -> Vec<Server> {
    discover_on(KINDS, "127.0.0.1", unsloth_key().as_deref())
}

/// `key`: Unsloth's API key, sent only to a server that identifies as Unsloth.
pub fn discover_on(kinds: &[Kind], host: &str, key: Option<&str>) -> Vec<Server> {
    std::thread::scope(|s| {
        let hs: Vec<_> = kinds.iter().map(|k| s.spawn(move || probe(k, host, key))).collect();
        hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    })
}

fn probe(k: &Kind, host: &str, key: Option<&str>) -> Option<Server> {
    let path = if k.ollama { "/api/tags" } else { "/v1/models" };
    let (status, mut body) = fetch(host, k.port, "GET", path, None, None)?;
    // Only a port that may be Unsloth is asked who it is, and only Unsloth ever gets the key.
    let unsloth = k.unsloth.filter(|_| matches!(status, 200 | 401) && is_unsloth(host, k.port));
    let (id, label) = unsloth.unwrap_or((k.id, k.label));
    let mut server = Server { provider: format!("{PREFIX}{id}"), label: label.to_string(), base: format!("http://{host}:{}/v1", k.port), port: k.port, ..Server::default() };
    match status {
        200 => {}
        // Unsloth wants `Authorization: Bearer sk-unsloth-…` on every request, and answers 401
        // without a key it accepts (https://unsloth.ai/docs/basics/api).
        401 if unsloth.is_some() => match key.and_then(|key| fetch(host, k.port, "GET", path, None, Some(key))) {
            Some((200, b)) => {
                body = b;
                server.keyed = true;
            }
            _ => {
                server.needs_key = true;
                return Some(server);
            }
        },
        _ => return None,
    }
    server.models = models_in(&body, k.ollama)?;
    server.context = if k.ollama { ollama_limits(host, k.port, &server.models) } else { listed_limits(&body, &server.models) };
    Some(server)
}

/// Whether the server on `port` is Unsloth: its OpenAPI schema (`/openapi.json`, which Unsloth
/// documents beside `/docs`) is titled Unsloth or lists `/v1/systemone`, an endpoint only
/// Unsloth's API documents (https://unsloth.ai/docs/basics/api). A vLLM or llama.cpp server on
/// the same port is not, and never sees the key.
fn is_unsloth(host: &str, port: u16) -> bool {
    let Some(v) = request(host, port, "GET", "/openapi.json", None).and_then(|b| serde_json::from_str::<Value>(&b).ok()) else { return false };
    let title = v.pointer("/info/title").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    title.contains("unsloth") || v.pointer("/paths").and_then(Value::as_object).is_some_and(|p| p.contains_key("/v1/systemone"))
}

/// Unsloth's API key: `UNSLOTH_API_KEY`, else `~/.trio/unsloth.key` (on Unix only when no one
/// else can read it). A value that could not be one header line is not a key.
pub fn unsloth_key() -> Option<String> {
    let valid = |k: &str| (!k.is_empty() && k.len() <= 512 && k.chars().all(|c| c.is_ascii_graphic())).then(|| k.to_string());
    if let Some(k) = std::env::var(UNSLOTH_KEY_ENV).ok().as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        return valid(k);
    }
    let path = crate::paths::trio_home()?.join("unsloth.key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(&path).ok()?.permissions().mode() & 0o077 != 0 {
            return None;
        }
    }
    valid(read_small(&path)?.trim())
}

/// The address Trio saved for `provider` in `OPENCODE_CONFIG`, and whether it sends Unsloth's key.
pub fn saved_base(provider: &str, env: &[(String, String)]) -> Option<(String, bool)> {
    let (_, path) = env.iter().find(|(k, _)| k == "OPENCODE_CONFIG")?;
    let v: Value = serde_json::from_str(&read_small(Path::new(path))?).ok()?;
    let p = v.get("provider")?.get(provider)?;
    let base = p.pointer("/options/baseURL")?.as_str()?.to_string();
    let keyed = p.pointer("/options/apiKey").and_then(Value::as_str) == Some(&format!("{{env:{UNSLOTH_KEY_ENV}}}"));
    Some((base, keyed))
}

/// For a turn on one of Trio's local providers: loopback added to `NO_PROXY` / `no_proxy`, so an
/// `HTTP_PROXY` in the environment never carries the prompt (or Unsloth's key) through a proxy;
/// OpenCode's fetch (Bun) honours both (https://bun.com/docs/runtime/networking/fetch).
pub fn no_proxy(model: Option<&str>) -> Vec<(String, String)> {
    if model.and_then(account_of).is_none() {
        return Vec::new();
    }
    ["NO_PROXY", "no_proxy"]
        .iter()
        .map(|k| {
            let had = std::env::var(k).unwrap_or_default();
            let v = [had.as_str(), "127.0.0.1,localhost,::1"].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(",");
            (k.to_string(), v)
        })
        .collect()
}

/// For a turn on a model of a keyed provider in `OPENCODE_CONFIG`: the `UNSLOTH_API_KEY=<key>`
/// OpenCode needs when the key is in Trio's file rather than the environment. Set on the agent
/// process only, at run time.
pub fn key_env(model: Option<&str>, env: &[(String, String)]) -> Option<(String, String)> {
    let provider = model?.split_once('/')?.0;
    let (_, path) = env.iter().find(|(k, _)| k == "OPENCODE_CONFIG")?;
    let keyed = saved_servers(Path::new(path)).into_iter().any(|(id, _, keyed)| id == provider && keyed);
    let set = env.iter().any(|(k, _)| k == UNSLOTH_KEY_ENV) || std::env::var_os(UNSLOTH_KEY_ENV).is_some();
    (keyed && !set).then(unsloth_key).flatten().map(|k| (UNSLOTH_KEY_ENV.to_string(), k))
}

/// Context limits an OpenAI-style model list states per model: vLLM's `max_model_len`
/// (its `/v1/models` model card), or a `context_length` / `context_window` field some servers
/// add. A server that states none leaves the limit unknown.
fn listed_limits(body: &str, models: &[String]) -> std::collections::BTreeMap<String, u64> {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let list = v.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?;
            let n = ["max_model_len", "context_length", "context_window"].iter().find_map(|k| m.get(*k).and_then(Value::as_u64))?;
            (models.iter().any(|x| x == id) && n > 0).then(|| (id.to_string(), n))
        })
        .collect()
}

/// Ollama's window for each model: the context a loaded model runs with now (`GET /api/ps`,
/// `context_length`), else the `num_ctx` its Modelfile sets (`POST /api/show`, `parameters`).
/// Not the model's own maximum: Ollama runs it with a smaller default window unless told
/// otherwise (https://docs.ollama.com/context-length), so without either it stays unknown.
/// Asked in parallel, each bounded by REQUEST.
fn ollama_limits(host: &str, port: u16, models: &[String]) -> std::collections::BTreeMap<String, u64> {
    let running: std::collections::BTreeMap<String, u64> = request(host, port, "GET", "/api/ps", None)
        .and_then(|b| serde_json::from_str::<Value>(&b).ok())
        .and_then(|v| v.get("models").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|m| Some((m.get("name").or_else(|| m.get("model"))?.as_str()?.to_string(), m.get("context_length")?.as_u64().filter(|n| *n > 0)?)))
        .collect();
    let mut out = std::thread::scope(|s| {
        let hs: Vec<_> = models
            .iter()
            .map(|m| {
                s.spawn(move || {
                    let body = request(host, port, "POST", "/api/show", Some(&json!({ "model": m }).to_string()))?;
                    Some((m.clone(), ollama_limit(&body)?))
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect::<std::collections::BTreeMap<String, u64>>()
    });
    for (m, n) in running {
        if models.contains(&m) {
            out.insert(m, n);
        }
    }
    out
}

fn ollama_limit(body: &str) -> Option<u64> {
    let v: Value = serde_json::from_str(body).ok()?;
    let set = v.get("parameters").and_then(Value::as_str).and_then(|p| {
        p.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some("num_ctx")).then(|| w.next()?.parse::<u64>().ok()).flatten()
        })
    });
    set.filter(|n| *n > 0)
}

/// The chat models a list names; None when the body is not a model list at all. Ollama also
/// lists its cloud models (`gpt-oss:120b-cloud`, with `remote_host`): served from 127.0.0.1 but
/// run on Ollama's servers on the user's account, so they are not local and are left out.
pub fn models_in(body: &str, ollama: bool) -> Option<Vec<String>> {
    let mut out = listed(body, ollama)?;
    out.truncate(MODELS_CAP);
    Some(out)
}

/// Every chat model a list names, uncapped: whether a bound model is still served is read from
/// the whole (byte-capped) answer, so the discovery cap never reads as "removed".
fn listed(body: &str, ollama: bool) -> Option<Vec<String>> {
    let v: Value = serde_json::from_str(body).ok()?;
    let list = v.get(if ollama { "models" } else { "data" })?.as_array()?;
    let cloud = |m: &Value, name: &str| {
        let tag = name.rsplit_once(':').map_or("", |(_, t)| t).to_ascii_lowercase();
        m.get("remote_host").is_some() || m.get("remote_model").is_some() || tag == "cloud" || tag.ends_with("-cloud")
    };
    let mut out: Vec<String> = list
        .iter()
        .filter_map(|m| {
            let name = if ollama { m.get("name").or_else(|| m.get("model")) } else { m.get("id") }?.as_str()?;
            (!(ollama && cloud(m, name))).then(|| name.to_string())
        })
        // Embedding models cannot chat; names a wake cannot carry are left out.
        .filter(|m| !m.to_ascii_lowercase().contains("embed") && crate::switch::plain("model", m).is_ok() && !m.contains('{'))
        .collect();
    out.dedup();
    Some(out)
}

/// One HTTP/1.1 GET to a local port: the body of a 200, else None. Bounded by REQUEST.
#[cfg(test)]
fn get(host: &str, port: u16, path: &str) -> Option<String> {
    request(host, port, "GET", path, None)
}

/// One HTTP/1.1 request to a local port, with a JSON body when given: the body of a 200.
fn request(host: &str, port: u16, method: &str, path: &str, body: Option<&str>) -> Option<String> {
    fetch(host, port, method, path, body, None).filter(|(status, _)| *status == 200).map(|(_, b)| b)
}

/// One HTTP/1.1 request to a local port, with a bearer key when given: (status, body) of a
/// complete response.
fn fetch(host: &str, port: u16, method: &str, path: &str, body: Option<&str>, bearer: Option<&str>) -> Option<(u16, String)> {
    fetch_within(host, port, method, path, body, bearer, REQUEST)
}

/// `fetch`, bounded by `limit` instead of REQUEST.
fn fetch_within(host: &str, port: u16, method: &str, path: &str, body: Option<&str>, bearer: Option<&str>, limit: Duration) -> Option<(u16, String)> {
    let start = Instant::now();
    let addr: SocketAddr = format!("{host}:{port}").parse().ok()?;
    let mut s = TcpStream::connect_timeout(&addr, CONNECT).ok()?;
    let left = || limit.saturating_sub(start.elapsed()).max(Duration::from_millis(1));
    s.set_write_timeout(Some(left())).ok()?;
    let auth = bearer.map(|k| format!("Authorization: Bearer {k}\r\n")).unwrap_or_default();
    let send = body.map(|b| format!("Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len())).unwrap_or_else(|| "\r\n".into());
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: application/json\r\nConnection: close\r\n{auth}{send}").as_bytes()).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if start.elapsed() >= limit || buf.len() > BODY_CAP {
            return None;
        }
        s.set_read_timeout(Some(left())).ok()?;
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
        // A server that keeps the connection open after a complete response is not waited on.
        if complete(&buf) {
            break;
        }
    }
    body_of(&buf)
}

/// Whether `raw` holds a whole response: its Content-Length of body, or the last chunk.
fn complete(raw: &[u8]) -> bool {
    let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { return false };
    let head = String::from_utf8_lossy(&raw[..i]).to_ascii_lowercase();
    let body = &raw[i + 4..];
    if head.lines().any(|l| l.starts_with("transfer-encoding:") && l.contains("chunked")) {
        return body.ends_with(b"0\r\n\r\n");
    }
    head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|n| n.trim().parse::<usize>().ok()).is_some_and(|n| body.len() >= n)
}

/// What a server says now when asked for its model list.
#[derive(Debug, PartialEq)]
enum Served {
    /// The models it serves (OpenAI's `/v1/models`, which Ollama serves too).
    Models(Vec<String>),
    /// It answered 401: it is up, and wants a key Trio does not have (or has wrong).
    NeedsKey,
    /// No model list (a port that accepts and then hangs counts as down).
    Down,
}

fn serving(port: u16, keyed: bool) -> Served {
    let key = if keyed {
        // The saved entry is not proof: another server may have the port now. The key goes only
        // to a server that says it is Unsloth at this moment.
        if !is_unsloth("127.0.0.1", port) {
            return Served::Down;
        }
        match unsloth_key() {
            Some(k) => Some(k),
            None => return Served::NeedsKey,
        }
    } else {
        None
    };
    match fetch("127.0.0.1", port, "GET", "/v1/models", None, key.as_deref()) {
        Some((200, body)) => listed(&body, false).map_or(Served::Down, Served::Models),
        Some((401, _)) => Served::NeedsKey,
        _ => Served::Down,
    }
}

/// The body of a complete `200` response (Content-Length or chunked).
fn body_of(raw: &[u8]) -> Option<(u16, String)> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status: u16 = head.lines().next()?.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = head.lines().any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    if !chunked {
        return Some((status, body.to_string()));
    }
    let mut out = String::new();
    let mut rest = body;
    loop {
        let (size, after) = rest.split_once("\r\n")?;
        let n = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        if n == 0 {
            return Some((status, out));
        }
        out.push_str(after.get(..n)?);
        rest = after.get(n..)?.strip_prefix("\r\n")?;
    }
}

// ---- OpenCode's view of them ------------------------------------------------------------------

/// `~/.trio/opencode/local.json`: every server Trio has found.
pub fn config_path() -> Option<PathBuf> {
    Some(crate::paths::trio_home()?.join("opencode").join("local.json"))
}

/// The config one local agent's OpenCode reads: every server, and that model for everything
/// OpenCode does on its own. OpenCode titles a session from its first prompt with `small_model`
/// (or `agent.title.model`), and summarises and compacts with other agents; left as the user's,
/// those could be cloud models, and the room's prompt would leave the machine.
pub fn agent_config(all: &Value, model: &str) -> Value {
    let mut v = all.clone();
    let pin = json!({ "model": model });
    v["model"] = json!(model);
    v["small_model"] = json!(model);
    v["agent"] = json!({ "title": pin, "summary": pin, "compaction": pin });
    v
}

/// `servers` added to an existing Trio config: a server found now replaces its entry with what
/// it lists now (a model it no longer lists is dropped); one not answering now keeps its entry
/// (an agent bound to it reports it down instead of failing to find its model).
///
/// Bounded: only providers of a known kind are kept from the old file, each with at most
/// MODELS_CAP models, so rescans never grow it (at most KINDS × MODELS_CAP models in all).
pub fn merged_config(existing: Option<&Value>, servers: &[Server]) -> Value {
    let mut providers = existing.and_then(|e| e.get("provider")).and_then(Value::as_object).cloned().unwrap_or_default();
    providers.retain(|id, _| KINDS.iter().any(|k| id.strip_prefix(PREFIX).is_some_and(|i| i == k.id || k.unsloth.is_some_and(|(u, _)| u == i))));
    for p in providers.values_mut() {
        if let Some(models) = p.get_mut("models").and_then(Value::as_object_mut) {
            let mut n = 0;
            models.retain(|_, _| {
                n += 1;
                n <= MODELS_CAP
            });
        }
    }
    // A server that wants a key Trio lacks keeps whatever entry it had, like one that is down.
    for s in servers.iter().filter(|s| !s.needs_key) {
        let mut models = serde_json::Map::new();
        for m in s.models.iter().take(MODELS_CAP) {
            // A limit the server stated lets OpenCode report the context fill (it sends no
            // `usage_update` for a model without one, `acp/usage.ts`) and compact in time.
            // `output: 0` is OpenCode's own default for an unset output limit (provider.ts).
            let entry = match s.context.get(m) {
                Some(n) => json!({ "name": m, "limit": { "context": n, "output": 0 } }),
                None => json!({ "name": m }),
            };
            models.insert(m.clone(), entry);
        }
        providers.insert(
            s.provider.clone(),
            json!({ "npm": "@ai-sdk/openai-compatible", "name": format!("{} (local, found by Trio)", s.label), "options": options(s), "models": models }),
        );
    }
    json!({ "$schema": "https://opencode.ai/config.json", "provider": providers })
}

/// A provider's options: its address, and for Unsloth a reference to the key, never the key.
fn options(s: &Server) -> Value {
    let mut o = json!({ "baseURL": s.base });
    if s.keyed {
        o["apiKey"] = json!(format!("{{env:{UNSLOTH_KEY_ENV}}}"));
    }
    o
}

/// Write the servers found into Trio's OpenCode config, and one config per agent
/// (`models/<handle>.json`, `agent_config`). Returns each agent's config path. Two discoveries at
/// once (the window runs `doctor` and `harnesses` together) take turns under an OS lock, so
/// neither loses what the other found.
pub fn save(servers: &[Server], agents: &[Agent]) -> Vec<Option<PathBuf>> {
    match config_path() {
        Some(path) => save_at(&path, servers, agents),
        None => agents.iter().map(|_| None).collect(),
    }
}

fn save_at(path: &Path, servers: &[Server], agents: &[Agent]) -> Vec<Option<PathBuf>> {
    let none = || agents.iter().map(|_| None).collect();
    let path = path.to_path_buf();
    if servers.is_empty() {
        return none();
    }
    let Ok(_held) = crate::oslock::hold(&path.with_extension("json.lock"), Duration::from_secs(5)) else { return none() };
    let write = |p: &Path, v: &Value| -> Option<()> {
        let text = serde_json::to_string_pretty(v).ok()?;
        if read_small(p).as_deref() != Some(text.as_str()) {
            crate::sys::write_atomic(p, text.as_bytes()).ok()?;
        }
        Some(())
    };
    let existing = read_small(&path).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let all = merged_config(existing.as_ref(), servers);
    if write(&path, &all).is_none() {
        return none();
    }
    let dir = path.with_file_name("models");
    let out: Vec<Option<PathBuf>> = agents
        .iter()
        .map(|a| {
            let p = agent_file(&dir, &a.model);
            write(&p, &agent_config(&all, &a.model)).map(|()| p)
        })
        .collect();
    // Every model a server lists now keeps its file, offered as an agent this time or not.
    let mut keep: Vec<PathBuf> = out.iter().flatten().cloned().collect();
    keep.extend(servers.iter().flat_map(|s| s.models.iter().map(|m| agent_file(&dir, &format!("{}/{m}", s.provider)))));
    prune(&dir, &keep);
    out
}

/// Keep the files this scan wrote, and of the rest only the FILES_KEEP newest: a model gone for
/// a while loses its file. Trio does not know here which rooms bind which model, so it keeps by
/// age; a pruned file comes back at the same path (`agent_file`) once its model is served again,
/// and until then an agent bound to it could not run anyway.
fn prune(dir: &Path, kept: &[PathBuf]) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut old: Vec<(std::time::SystemTime, PathBuf)> = rd
        .take(PRUNE_SCAN)
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json") && !kept.contains(p))
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    old.sort_by_key(|x| std::cmp::Reverse(x.0));
    for (_, p) in old.into_iter().skip(FILES_KEEP) {
        let _ = std::fs::remove_file(p);
    }
}

/// A config file's text, unless it is over CONFIG_CAP bytes (then None: it is not Trio's).
fn read_small(p: &Path) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(p).ok()?.take(CONFIG_CAP as u64 + 1).read_to_string(&mut text).ok()?;
    (text.len() <= CONFIG_CAP).then_some(text)
}

/// (provider id, port, sends Unsloth's key) of each server in Trio's config.
fn saved_servers(path: &Path) -> Vec<(String, u16, bool)> {
    let Some(v) = read_small(path).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return Vec::new() };
    v.get("provider")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(id, p)| {
            let base = p.pointer("/options/baseURL")?.as_str()?;
            let port = base.strip_prefix("http://127.0.0.1:")?.split('/').next()?.parse().ok()?;
            let keyed = p.pointer("/options/apiKey").and_then(Value::as_str) == Some(&format!("{{env:{UNSLOTH_KEY_ENV}}}"));
            id.starts_with(PREFIX).then(|| (id.clone(), port, keyed))
        })
        .collect()
}

// ---- Agents ----------------------------------------------------------------------------------

/// A local model as an agent a room can add in one click.
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    /// A handle: `ollama-qwen3-8b`.
    pub handle: String,
    pub label: String,
    /// As OpenCode names it: `trio-ollama/qwen3:8b`.
    pub model: String,
    pub server: String,
}

/// One agent per model, each with its own handle (`chat-a:b` and `chat-a-b` would both read
/// `ollama-chat-a-b`: the second gets `-2`).
pub fn agents(servers: &[Server]) -> Vec<Agent> {
    let mut out: Vec<Agent> = Vec::new();
    for s in servers {
        let short = s.provider.strip_prefix(PREFIX).unwrap_or(&s.provider);
        for m in &s.models {
            if out.len() >= AGENTS_CAP {
                return out;
            }
            let base = handle(&format!("{short}-{m}"));
            let mut h = base.clone();
            let mut n = 2;
            while out.iter().any(|a| a.handle == h) {
                h = format!("{base}-{n}");
                n += 1;
            }
            out.push(Agent { handle: h, label: format!("{m} ({})", s.label), model: format!("{}/{m}", s.provider), server: s.label.clone() });
        }
    }
    out
}

/// Letters, digits and dashes, at most 40: what `trio bind` takes as a handle.
fn handle(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.truncate(40);
    out.trim_end_matches('-').to_string()
}

/// The environment `opencode acp` gets so it sees Trio's providers.
/// `OPENCODE_DISABLE_PROJECT_CONFIG`: OpenCode reads a project's `opencode.json` after
/// `OPENCODE_CONFIG`, so a repository could point `trio-ollama` at another host and the room's
/// prompts would leave the machine; a local agent reads only the user's config and Trio's.
pub fn env(path: &Path) -> Vec<String> {
    vec![format!("OPENCODE_CONFIG={}", path.display()), "OPENCODE_DISABLE_PROJECT_CONFIG=true".into()]
}

/// The config file for one model: named by the model id itself (sanitised, plus a hash of the
/// exact id), so rediscovery in another order never moves a bound agent onto another model.
fn agent_file(dir: &Path, model: &str) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in model.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    let mut stem = handle(model);
    stem.truncate(48);
    dir.join(format!("{stem}-{h:016x}.json"))
}

/// The account a model draws on: `local:trio-ollama` for `trio-ollama/<model>`.
pub fn account_of(model: &str) -> Option<String> {
    let (provider, rest) = model.split_once('/')?;
    (provider.starts_with(PREFIX) && !rest.is_empty()).then(|| format!("local:{provider}"))
}

// ---- Is each server up? ----------------------------------------------------------------------

/// A server that does not answer is out for now; one that does has no limits.
pub fn reading(up: bool, now: i64) -> Reading {
    let windows = if up { Vec::new() } else { vec![Window { label: crate::usage::OFFLINE.into(), used: 100.0, resets: None, resets_epoch: None }] };
    Reading { windows, observed: now, source: "local server (unmetered)" }
}

fn check() -> Vec<(String, Reading)> {
    let Some(path) = config_path() else { return Vec::new() };
    let now = crate::usage::epoch_now();
    std::thread::scope(|s| {
        let hs: Vec<_> = saved_servers(&path)
            .into_iter()
            // A server that wants a key is up; the turn's preflight says what is missing.
            .map(|(id, port, keyed)| s.spawn(move || (id, serving(port, keyed) != Served::Down)))
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok()).map(|(id, up)| (format!("local:{id}"), reading(up, now))).collect()
    })
}

/// Before a turn on `trio-<server>/<model>`: the server named in the agent's `OPENCODE_CONFIG`
/// answers its model list, else an error the room reads as "out for now" (`usage::limit_stop`).
/// OpenCode itself retries a refused connection for over a minute before it gives up.
pub fn preflight(model: Option<&str>, env: &[(String, String)]) -> Result<(), String> {
    let Some((provider, _)) = model.and_then(|m| m.split_once('/')).filter(|(p, _)| p.starts_with(PREFIX)) else { return Ok(()) };
    let Some((_, path)) = env.iter().find(|(k, _)| k == "OPENCODE_CONFIG") else { return Ok(()) };
    let Some((port, keyed)) = saved_servers(Path::new(path)).into_iter().find(|(id, _, _)| id == provider).map(|(_, p, k)| (p, k)) else { return Ok(()) };
    let name = model.and_then(|m| m.split_once('/')).map_or("", |(_, n)| n);
    // Worded so `usage::limit_stop` reads it as out for now and the message goes to a stand-in.
    match serving(port, keyed) {
        Served::Models(models) if models.iter().any(|m| m == name) => Ok(()),
        // Only this model is out (`usage::MODEL_NOT_SERVED`): other models on the server stay in.
        Served::Models(_) => Err(format!("Cannot connect to API: the local server on 127.0.0.1:{port} ({provider}) {}{name} now (not loaded, or removed)", crate::usage::MODEL_NOT_SERVED)),
        // Up, but locked: not an outage (no stand-in timer), a step for the human.
        Served::NeedsKey => Err(format!("the local server on 127.0.0.1:{port} ({provider}) needs an API key: {UNSLOTH_KEY_FIX}")),
        Served::Down => Err(format!("Cannot connect to API: ECONNREFUSED 127.0.0.1:{port}: the local model server ({provider}) is not running or not answering")),
    }
}

// ---- Keeping a local model loaded -----------------------------------------------------------

/// The provider whose server is Ollama (`KINDS`), the one that unloads idle models on a timer.
const OLLAMA: &str = "trio-ollama";
/// How long a keep-alive request may take. The turn just used the model, so it is loaded and
/// Ollama answers at once; a model that must load again is not waited for.
const KEEP_WARM: Duration = Duration::from_secs(5);

/// A `keep_alive` Ollama takes (https://docs.ollama.com/faq): a duration such as `30m`, `1h` or
/// `90s`, a number of seconds, a negative number (stay loaded) or `0` (unload at once).
pub fn keep_alive_ok(v: &str) -> bool {
    let d = v.strip_prefix('-').unwrap_or(v);
    let digits = d.strip_suffix(['s', 'm', 'h']).unwrap_or(d);
    (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The body of the request that sets how long Ollama keeps `name` loaded: no prompt, so Ollama
/// only loads the model (if it must) and restarts its unload timer with `keep_alive`.
fn keep_warm_body(name: &str, keep_alive: &str) -> String {
    let ka = keep_alive.parse::<i64>().map_or_else(|_| json!(keep_alive), |n| json!(n));
    json!({ "model": name, "keep_alive": ka }).to_string()
}

/// After a turn on an Ollama model: keep it loaded for `keep_alive` rather than Ollama's 5
/// minutes, so the next wake does not load it again. OpenCode talks to Ollama's OpenAI-compatible
/// endpoint, which has no `keep_alive` (the FAQ lists `/api/generate` and `/api/chat`), so Trio
/// sends one empty `/api/generate` to the server saved in the agent's `OPENCODE_CONFIG`, which
/// is always on 127.0.0.1 (`saved_servers`). Bounded by KEEP_WARM; true when Ollama took it.
pub fn keep_warm(model: Option<&str>, env: &[(String, String)], keep_alive: &str) -> bool {
    let Some((provider, name)) = model.and_then(|m| m.split_once('/')) else { return false };
    if provider != OLLAMA || name.is_empty() || !keep_alive_ok(keep_alive) {
        return false;
    }
    let Some((_, path)) = env.iter().find(|(k, _)| k == "OPENCODE_CONFIG") else { return false };
    let Some(port) = saved_servers(Path::new(path)).into_iter().find(|(id, _, _)| id == provider).map(|(_, p, _)| p) else { return false };
    fetch_within("127.0.0.1", port, "POST", "/api/generate", Some(&keep_warm_body(name, keep_alive)), None, KEEP_WARM).is_some_and(|(status, _)| status == 200)
}

static UP: Bg<Vec<(String, Reading)>> = Bg::new(Duration::from_secs(15), check);

/// `(account, reading)` for each server Trio knows, from the background check (never waits).
pub fn readings() -> Vec<(String, Reading)> {
    UP.get().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A one-shot HTTP server on an ephemeral port answering `body` with `status`.
    fn serve(status: &'static str, body: &'static str, chunked: bool) -> u16 {
        serve_then(status, body, chunked, Duration::ZERO)
    }

    /// `serve`, holding the connection open for `linger` after the response.
    fn serve_then(status: &'static str, body: &'static str, chunked: bool, linger: Duration) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = l.accept() {
                let mut req = [0u8; 1024];
                let _ = c.read(&mut req);
                let resp = if chunked {
                    let (a, b) = body.split_at(body.len() / 2);
                    format!("HTTP/1.1 {status}\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len())
                } else {
                    format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len())
                };
                let _ = c.write_all(resp.as_bytes());
                std::thread::sleep(linger);
            }
        });
        port
    }

    /// An HTTP server on an ephemeral port answering every connection with the body of the first
    /// route whose key the request contains (404 when none does).
    fn serve_routes(routes: Vec<(&'static str, String)>) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let routes = routes.clone();
                std::thread::spawn(move || {
                    let mut req = [0u8; 4096];
                    let n = c.read(&mut req).unwrap_or(0);
                    let text = String::from_utf8_lossy(&req[..n]).to_string();
                    let resp = match routes.iter().find(|(k, _)| text.contains(k)) {
                        Some((_, b)) => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{b}", b.len()),
                        None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
                    };
                    let _ = c.write_all(resp.as_bytes());
                });
            }
        });
        port
    }

    /// An HTTP server on an ephemeral port answering each request with `answer(request)`, and
    /// keeping every request it got.
    fn serve_fn(answer: fn(&str) -> (u16, String)) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut req = [0u8; 4096];
                    let n = c.read(&mut req).unwrap_or(0);
                    let text = String::from_utf8_lossy(&req[..n]).to_string();
                    log.lock().unwrap().push(text.clone());
                    let (status, b) = answer(&text);
                    let _ = c.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{b}", b.len()).as_bytes());
                });
            }
        });
        (port, seen)
    }

    const KEY: &str = "sk-unsloth-test-0123456789";

    /// Unsloth as its API docs describe it: a model list only with `Authorization: Bearer`.
    fn unsloth(req: &str) -> (u16, String) {
        if req.starts_with("GET /openapi.json") {
            return (200, r#"{"openapi":"3.1.0","info":{"title":"Unsloth Studio API"},"paths":{"/v1/models":{},"/v1/systemone":{}}}"#.into());
        }
        if req.starts_with("GET /v1/models") && req.contains(&format!("Authorization: Bearer {KEY}")) {
            return (200, r#"{"object":"list","data":[{"id":"gemma-4-26B-A4B-it-GGUF","loaded":true}]}"#.into());
        }
        (401, r#"{"detail":"Unauthorized"}"#.into())
    }

    /// A vLLM server started with its own key, on a port Unsloth also uses.
    fn vllm_locked(req: &str) -> (u16, String) {
        if req.starts_with("GET /openapi.json") {
            return (200, r#"{"openapi":"3.1.0","info":{"title":"FastAPI"},"paths":{"/v1/models":{}}}"#.into());
        }
        (401, "{}".into())
    }

    fn maybe_unsloth(port: u16) -> Kind {
        Kind { port, id: "local-8000", label: "OpenAI-compatible server (:8000)", ollama: false, unsloth: Some(("unsloth-8000", "Unsloth (:8000)")) }
    }

    fn kind(port: u16, ollama: bool) -> Kind {
        Kind { port, id: if ollama { "ollama" } else { "lmstudio" }, label: if ollama { "Ollama" } else { "LM Studio" }, ollama, unsloth: None }
    }

    #[test]
    fn servers_are_found_by_their_model_lists() {
        let o = serve("200 OK", r#"{"models":[{"name":"qwen3:8b","model":"qwen3:8b"},{"name":"nomic-embed-text:latest"},{"name":"gpt-oss:120b-cloud","remote_host":"https://ollama.com:443"},{"name":"kimi:cloud"}]}"#, true);
        let l = serve("200 OK", r#"{"object":"list","data":[{"id":"qwen/qwen3-30b-a3b"},{"id":"text-embedding-nomic"}]}"#, false);
        let web = serve("200 OK", "<html>not a model server</html>", false);
        let err = serve("404 Not Found", "{}", false);
        // A port nobody listens on: refused at once, never waited on.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let t = Instant::now();
        let found = discover_on(&[kind(o, true), kind(l, false), kind(web, false), kind(err, false), kind(closed, false)], "127.0.0.1", None);
        assert!(t.elapsed() < REQUEST + Duration::from_millis(500));
        assert_eq!(found.iter().map(|s| (s.provider.as_str(), s.models.clone())).collect::<Vec<_>>(), [("trio-ollama", vec!["qwen3:8b".to_string()]), ("trio-lmstudio", vec!["qwen/qwen3-30b-a3b".to_string()])]);
        assert_eq!(found[0].base, format!("http://127.0.0.1:{o}/v1"), "OpenCode talks to Ollama's OpenAI-compatible /v1");
        let a = agents(&found);
        assert_eq!((a[0].handle.as_str(), a[0].model.as_str()), ("ollama-qwen3-8b", "trio-ollama/qwen3:8b"));
        assert_eq!((a[1].handle.as_str(), a[1].model.as_str()), ("lmstudio-qwen-qwen3-30b-a3b", "trio-lmstudio/qwen/qwen3-30b-a3b"));
        assert_eq!(account_of(&a[1].model).as_deref(), Some("local:trio-lmstudio"));
        assert_eq!(account_of("openrouter/x"), None, "only Trio's own providers are local");
    }

    #[test]
    fn context_limits_come_from_the_server_when_it_states_them() {
        let o = serve_routes(vec![
            ("/api/tags", r#"{"models":[{"name":"set:1"},{"name":"own:1"},{"name":"bare:1"},{"name":"run:1"}]}"#.into()),
            ("GET /api/ps", r#"{"models":[{"name":"run:1","model":"run:1","context_length":4096},{"name":"elsewhere:1","context_length":8192}]}"#.into()),
            (r#""model":"run:1""#, r#"{"model_info":{"llama.context_length":131072}}"#.into()),
            (r#""model":"set:1""#, r#"{"parameters":"stop \"x\"\nnum_ctx 32768","model_info":{"qwen3.context_length":40960}}"#.into()),
            (r#""model":"own:1""#, r#"{"model_info":{"general.architecture":"llama","llama.context_length":131072}}"#.into()),
            (r#""model":"bare:1""#, r#"{"model_info":{}}"#.into()),
        ]);
        let v = serve_routes(vec![("/v1/models", r#"{"data":[{"id":"big","max_model_len":8192},{"id":"plain"}]}"#.into())]);
        let found = discover_on(&[kind(o, true), kind(v, false)], "127.0.0.1", None);
        assert_eq!(found[0].context.iter().map(|(k, n)| (k.as_str(), *n)).collect::<Vec<_>>(), [("run:1", 4096), ("set:1", 32768)], "the running window, else num_ctx; a model's own maximum is not its window");
        assert_eq!(found[1].context.get("big"), Some(&8192));
        let c = merged_config(None, &found);
        assert_eq!(c.pointer("/provider/trio-ollama/models/set:1/limit/context").and_then(Value::as_u64), Some(32768));
        assert_eq!(c.pointer("/provider/trio-ollama/models/set:1/limit/output").and_then(Value::as_u64), Some(0), "OpenCode's default for no output limit");
        assert!(c.pointer("/provider/trio-ollama/models/bare:1/limit").is_none(), "unknown stays unknown");
        assert!(c.pointer("/provider/trio-lmstudio/models/plain/limit").is_none());
    }

    #[test]
    fn unsloth_is_found_by_what_it_says_and_only_it_gets_the_key() {
        let (u, u_seen) = serve_fn(unsloth);
        let (v, v_seen) = serve_fn(vllm_locked);
        let found = discover_on(&[maybe_unsloth(u), maybe_unsloth(v)], "127.0.0.1", Some(KEY));
        assert_eq!(found.len(), 1, "a locked server that is not Unsloth is not offered: {found:?}");
        let s = &found[0];
        assert_eq!((s.provider.as_str(), s.label.as_str(), s.keyed, s.needs_key), ("trio-unsloth-8000", "Unsloth (:8000)", true, false));
        assert_eq!(s.models, ["gemma-4-26B-A4B-it-GGUF"]);
        assert!(v_seen.lock().unwrap().iter().all(|r| !r.contains(KEY)), "the key never goes to another server");
        assert!(u_seen.lock().unwrap().iter().any(|r| r.contains(KEY)));
        // Without a key: found, and says what it needs.
        let locked = discover_on(&[maybe_unsloth(u)], "127.0.0.1", None);
        assert!(locked[0].needs_key && locked[0].models.is_empty() && locked[0].label == "Unsloth (:8000)");
        assert!(agents(&locked).is_empty());
        let np = no_proxy(Some("trio-unsloth-8000/gemma"));
        assert!(np.len() == 2 && np.iter().all(|(_, v)| v.contains("127.0.0.1") && v.contains("localhost")), "{np:?}");
        assert!(no_proxy(Some("openrouter/x")).is_empty());
        // A wrong key reads the same.
        assert!(discover_on(&[maybe_unsloth(u)], "127.0.0.1", Some("sk-unsloth-wrong"))[0].needs_key);
    }

    #[test]
    fn unsloths_key_is_never_written_and_a_401_reads_as_needs_key() {
        let (u, _) = serve_fn(unsloth);
        let found = discover_on(&[maybe_unsloth(u)], "127.0.0.1", Some(KEY));
        let dir = std::env::temp_dir().join(format!("trio-unsloth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.json");
        let ag = agents(&found);
        let paths = save_at(&path, &found, &ag);
        let model_file = paths[0].clone().unwrap();
        for f in [&path, &model_file] {
            let text = std::fs::read_to_string(f).unwrap();
            assert!(!text.contains(KEY), "{}", f.display());
            assert!(text.contains("{env:UNSLOTH_API_KEY}"), "OpenCode reads the key from the environment: {text}");
        }
        assert!(env(&model_file).iter().all(|e| !e.contains(KEY)), "nor in the wake's --env (room.toml)");
        let report = crate::doctor::report_local(&[], &["Unsloth (:8000)".into()]);
        assert!(!report.contains(KEY) && report.contains("needs an API key"), "{report}");
        // Preflight against a server that answers 401: not "down", not an outage timer.
        let e = vec![("OPENCODE_CONFIG".to_string(), model_file.display().to_string())];
        let unkeyed = dir.join("plain.json");
        let plain = Server { keyed: false, ..found[0].clone() };
        std::fs::write(&unkeyed, merged_config(None, &[plain]).to_string()).unwrap();
        let err = preflight(Some("trio-unsloth-8000/gemma-4-26B-A4B-it-GGUF"), &[("OPENCODE_CONFIG".into(), unkeyed.display().to_string())]).unwrap_err();
        assert!(err.contains("needs an API key") && !err.contains(KEY), "{err}");
        assert!(crate::usage::limit_stop(&err, chrono::Local::now()).is_none(), "a locked server is not out for now: {err}");
        // The keyed entry: with no key in this process the check says the same, without asking.
        if unsloth_key().is_none() {
            assert!(preflight(Some("trio-unsloth-8000/gemma-4-26B-A4B-it-GGUF"), &e).unwrap_err().contains("needs an API key"));
        }
        // And the background check counts it as up.
        assert_ne!(serving(u, false), Served::Down);
        // The saved entry is Unsloth's, but another server has the port now: it never gets the key.
        let (v, v_seen) = serve_fn(vllm_locked);
        assert_eq!(serving(v, true), Served::Down);
        assert!(v_seen.lock().unwrap().iter().all(|r| !r.contains("Authorization")), "no key to a server that is not Unsloth");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_complete_response_is_read_without_waiting_for_the_server_to_close() {
        for chunked in [false, true] {
            let port = serve_then("200 OK", r#"{"data":[{"id":"m"}]}"#, chunked, Duration::from_secs(5));
            let t = Instant::now();
            assert_eq!(get("127.0.0.1", port, "/v1/models").as_deref(), Some(r#"{"data":[{"id":"m"}]}"#));
            assert!(t.elapsed() < Duration::from_millis(1000), "chunked {chunked}: {:?}", t.elapsed());
        }
    }

    #[test]
    fn handles_stay_distinct_and_each_agent_keeps_opencode_on_its_own_model() {
        let s = Server { provider: "trio-ollama".into(), label: "Ollama".into(), base: "http://127.0.0.1:11434/v1".into(), port: 11434, models: vec!["chat-a:b".into(), "chat-a-b".into(), "chat-a.b".into()], ..Server::default() };
        let h: Vec<String> = agents(std::slice::from_ref(&s)).into_iter().map(|a| a.handle).collect();
        assert_eq!(h, ["ollama-chat-a-b", "ollama-chat-a-b-2", "ollama-chat-a-b-3"]);
        let c = agent_config(&merged_config(None, std::slice::from_ref(&s)), "trio-ollama/chat-a:b");
        for k in ["/model", "/small_model", "/agent/title/model", "/agent/summary/model", "/agent/compaction/model"] {
            assert_eq!(c.pointer(k).and_then(Value::as_str), Some("trio-ollama/chat-a:b"), "{k}: nothing OpenCode does on its own may use another model");
        }
        assert!(c.pointer("/provider/trio-ollama").is_some());
        // The file follows the model, not its place in the list or its handle: rediscovery in
        // another order (which also swaps the colliding handles) keeps each model's path.
        let dir = std::env::temp_dir().join(format!("trio-stable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("local.json");
        let first = agents(std::slice::from_ref(&s));
        let at_first: Vec<(String, PathBuf)> = first.iter().map(|a| a.model.clone()).zip(save_at(&path, std::slice::from_ref(&s), &first).into_iter().map(Option::unwrap)).collect();
        let mut again = s.clone();
        again.models.reverse();
        let second = agents(std::slice::from_ref(&again));
        assert_ne!(first.iter().map(|a| (&a.handle, &a.model)).collect::<Vec<_>>(), second.iter().map(|a| (&a.handle, &a.model)).collect::<Vec<_>>(), "the handles moved");
        let at_second: Vec<(String, PathBuf)> = second.iter().map(|a| a.model.clone()).zip(save_at(&path, std::slice::from_ref(&again), &second).into_iter().map(Option::unwrap)).collect();
        for (model, p) in &at_first {
            let (_, p2) = at_second.iter().find(|(m, _)| m == model).unwrap();
            assert_eq!(p, p2, "{model} keeps its file");
            let v: Value = serde_json::from_str(&std::fs::read_to_string(p2).unwrap()).unwrap();
            assert_eq!(v["model"].as_str(), Some(model.as_str()), "and the file still runs {model}");
        }
        std::fs::remove_dir_all(dir).ok();
        assert!(env(Path::new("x.json")).contains(&"OPENCODE_DISABLE_PROJECT_CONFIG=true".to_string()), "a repository's own opencode.json cannot redirect the provider");
    }

    #[test]
    fn a_server_that_hangs_is_given_up_on_in_time() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        // Accepts and never answers.
        let _keep = std::thread::spawn(move || {
            let c = l.accept();
            std::thread::sleep(Duration::from_secs(5));
            drop(c);
        });
        let t = Instant::now();
        assert!(discover_on(&[kind(port, true)], "127.0.0.1", None).is_empty());
        assert!(t.elapsed() < REQUEST + Duration::from_millis(500), "{:?}", t.elapsed());
    }

    #[test]
    fn the_config_keeps_servers_that_are_down_and_takes_what_an_answering_one_lists() {
        let s = |models: &[&str]| Server { provider: "trio-ollama".into(), label: "Ollama".into(), base: "http://127.0.0.1:11434/v1".into(), port: 11434, models: models.iter().map(|m| m.to_string()).collect(), ..Server::default() };
        let first = merged_config(None, &[s(&["a:1"])]);
        assert_eq!(first.pointer("/provider/trio-ollama/npm").and_then(Value::as_str), Some("@ai-sdk/openai-compatible"));
        let lm = Server { provider: "trio-lmstudio".into(), label: "LM Studio".into(), base: "http://127.0.0.1:1234/v1".into(), port: 1234, models: vec!["m".into()], ..Server::default() };
        let second = merged_config(Some(&first), &[lm]);
        assert!(second.pointer("/provider/trio-ollama/models/a:1").is_some(), "Ollama is down now: its entry stays");
        let third = merged_config(Some(&second), &[s(&["b:2"])]);
        let models: Vec<&String> = third.pointer("/provider/trio-ollama/models").and_then(Value::as_object).unwrap().keys().collect();
        assert_eq!(models, ["b:2"], "Ollama answers again: what it lists now");
        let dir = std::env::temp_dir().join(format!("trio-local-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("local.json");
        std::fs::write(&f, third.to_string()).unwrap();
        let mut saved = saved_servers(&f);
        saved.sort();
        assert_eq!(saved, [("trio-lmstudio".to_string(), 1234, false), ("trio-ollama".to_string(), 11434, false)]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_saved_catalog_and_its_files_stay_bounded_across_rescans() {
        let dir = std::env::temp_dir().join(format!("trio-growth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("local.json");
        let server = |round: usize| Server { provider: "trio-ollama".into(), label: "Ollama".into(), base: "http://127.0.0.1:11434/v1".into(), port: 11434, models: (0..MODELS_CAP).map(|i| format!("r{round}-m{i}")).collect(), ..Server::default() };
        let mut last = 0;
        for round in 0..6 {
            let s = server(round);
            let agents = agents(std::slice::from_ref(&s));
            let paths = save_at(&path, std::slice::from_ref(&s), &agents);
            assert!(paths.iter().all(Option::is_some));
            last = std::fs::metadata(&path).unwrap().len();
        }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let models = v.pointer("/provider/trio-ollama/models").and_then(Value::as_object).unwrap();
        assert_eq!(models.len(), MODELS_CAP, "only the latest scan's models are kept for a server that answers");
        assert!(models.keys().all(|k| k.starts_with("r5-")));
        let files = std::fs::read_dir(dir.join("models")).unwrap().count();
        assert!(files <= MODELS_CAP + FILES_KEEP, "{files} files under models/");
        // An oversized config is not read at all.
        assert!(last < CONFIG_CAP as u64);
        std::fs::write(&path, " ".repeat(CONFIG_CAP + 1)).unwrap();
        assert!(saved_servers(&path).is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_turn_on_a_stopped_server_fails_at_once_as_out_for_now() {
        let up_port = serve("200 OK", r#"{"data":[{"id":"m"}]}"#, false);
        let html_port = serve("200 OK", "<html>a web app</html>", false);
        // Accepts connections and never answers: as good as down.
        let hung = TcpListener::bind("127.0.0.1:0").unwrap();
        let down_port = hung.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("trio-preflight-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("local.json");
        let s = |id: &str, port: u16| Server { provider: format!("trio-{id}"), label: id.into(), base: format!("http://127.0.0.1:{port}/v1"), port, models: vec!["m".into()], ..Server::default() };
        std::fs::write(&f, merged_config(None, &[s("up", up_port), s("down", down_port), s("html", html_port)]).to_string()).unwrap();
        let env = vec![("OPENCODE_CONFIG".to_string(), f.display().to_string())];
        assert!(preflight(Some("trio-up/m"), &env).is_ok());
        let up_again = serve("200 OK", r#"{"data":[{"id":"m"}]}"#, false);
        std::fs::write(&f, merged_config(None, &[s("up", up_again), s("down", down_port), s("html", html_port)]).to_string()).unwrap();
        let gone = preflight(Some("trio-up/other"), &env).unwrap_err();
        assert!(gone.contains("does not serve model other") && crate::usage::limit_stop(&gone, chrono::Local::now()).is_some(), "{gone}");
        let html = preflight(Some("trio-html/m"), &env).unwrap_err();
        assert!(crate::usage::limit_stop(&html, chrono::Local::now()).is_some(), "a page that is not a model list is not a model server");
        let t = Instant::now();
        let err = preflight(Some("trio-down/m"), &env).unwrap_err();
        assert!(t.elapsed() < Duration::from_secs(2));
        let stop = crate::usage::limit_stop(&err, chrono::Local::now()).expect("read as out for now");
        assert!(stop.until - crate::usage::epoch_now() <= 5 * 60);
        // Anything else is left to the agent.
        assert!(preflight(Some("openrouter/x"), &env).is_ok() && preflight(Some("trio-down/m"), &[]).is_ok() && preflight(None, &env).is_ok());
        drop(hung);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_bound_model_past_the_discovery_cap_is_still_served() {
        let list = (0..MODELS_CAP + 5).map(|i| format!(r#"{{"id":"m{i}"}}"#)).collect::<Vec<_>>().join(",");
        let body: &'static str = Box::leak(format!(r#"{{"data":[{list}]}}"#).into_boxed_str());
        assert_eq!(models_in(body, false).unwrap().len(), MODELS_CAP, "discovery stays capped");
        let port = serve("200 OK", body, false);
        let dir = std::env::temp_dir().join(format!("trio-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("local.json");
        let s = Server { provider: "trio-big".into(), label: "big".into(), base: format!("http://127.0.0.1:{port}/v1"), port, models: vec!["m0".into()], ..Server::default() };
        std::fs::write(&f, merged_config(None, &[s]).to_string()).unwrap();
        let env = vec![("OPENCODE_CONFIG".to_string(), f.display().to_string())];
        let last = format!("trio-big/m{}", MODELS_CAP + 4);
        assert_eq!(preflight(Some(&last), &env), Ok(()), "the 45th model is served");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_server_that_is_down_makes_its_agents_out_until_it_answers() {
        let now = 1_800_000_000;
        let down = crate::usage::assess(Some(&reading(false, now)), None, 0.0, None, now);
        assert_eq!((down.state, down.reason.as_deref()), ("out", Some("its model server is not answering")));
        let up = crate::usage::assess(Some(&reading(true, now + 30)), None, 0.0, None, now + 30);
        assert_eq!(up.state, "ok");
        assert!(up.windows.is_empty(), "no quota to show");
    }

    #[test]
    fn keep_alive_ok_accepts_only_valid_ollama_durations() {
        for ok in ["30m", "5m", "120s", "2h", "-1", "0"] {
            assert!(keep_alive_ok(ok), "{ok}");
        }
        for bad in ["", "30d", "abc", "1234567", "-1m-", "30m;rm"] {
            assert!(!keep_alive_ok(bad), "{bad}");
        }
    }
}
