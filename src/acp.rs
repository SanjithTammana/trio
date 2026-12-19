//! Agent Client Protocol: run one turn of any ACP agent (Gemini CLI, Qwen Code, OpenCode, Goose,
//! Cursor, Copilot, Claude and Codex adapters, … — the registry at agentclientprotocol.com).
//!
//! `trio acp-run [--session <id>] [--model <m>] [--mode <m>] [--cwd <dir>] [--env K=V]… -- <agent argv…>`
//! reads the prompt on stdin, speaks ACP v1 (newline-delimited JSON-RPC over the agent's stdio),
//! and prints one Claude-style result object, which `usage::parse_output` already reads:
//! `{"type":"result","result":…,"is_error":…,"session_id":…,"total_cost_usd":…}`.
//! A room's wake runs it as `@trio acp-run …`, so the room's job object owns the agent's whole
//! process tree like any other CLI run.
//!
//! Read-only as far as a client can make it: Trio offers no file writes or terminals, picks the
//! agent's plan or read-only mode when it has one, and answers permission requests with "reject
//! once" except for the kinds read, search and think. Those kinds are the agent's own labels, and
//! an agent that edits without asking is not stopped: this is not a sandbox.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

/// How long the agent may take to answer a setup request (npx may download the agent first).
const SETUP_WAIT: Duration = Duration::from_secs(300);
/// The writer thread's note that the agent's stdin is closed (never a JSON-RPC field).
const WRITE_FAILED: &str = "\u{1f}trio-write-failed";

/// How long one prompt turn may take.
const TURN_WAIT: Duration = Duration::from_secs(1200);
/// The whole run, from start: under a room's 20-minute watchdog, so the bridge reports its own
/// timeout (and the turn's cost) before it is killed.
const RUN_WAIT: Duration = Duration::from_secs(1110);

#[derive(Debug)]
struct Opts {
    session: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    cwd: PathBuf,
    worktree: Option<PathBuf>,
    env: Vec<(String, String)>,
    argv: Vec<String>,
}

const USAGE: &str = "usage: trio acp-run [--session id] [--model m] [--mode m] [--cwd dir] [--worktree dir] [--env K=V]... -- <agent> [args]";

/// Flags take their value positionally (a session id `--` is a value, not the end of flags).
fn parse(args: &[String]) -> Result<Opts, String> {
    let (mut session, mut model, mut mode, mut cwd, mut worktree, mut env) =
        (None, None, None, None, None, Vec::new());
    let mut i = 0;
    loop {
        let Some(a) = args.get(i) else { return Err(USAGE.into()) };
        if a == "--" {
            break;
        }
        let v = args.get(i + 1).cloned().ok_or_else(|| format!("{a} needs a value; {USAGE}"))?;
        match a.as_str() {
            "--session" => session = Some(v).filter(|v| !v.is_empty()),
            "--model" => model = Some(v).filter(|v| !v.is_empty()),
            "--mode" => mode = Some(v).filter(|v| !v.is_empty()),
            "--cwd" => cwd = Some(PathBuf::from(v)),
            "--worktree" => worktree = Some(PathBuf::from(v)),
            "--env" => {
                let (k, val) = v.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or_else(|| format!("--env {v}: expected NAME=value"))?;
                env.push((k.to_string(), val.to_string()));
            }
            _ => return Err(format!("unknown flag {a}; {USAGE}")),
        }
        i += 2;
    }
    let argv = args[i + 1..].to_vec();
    if argv.is_empty() {
        return Err("no agent command after --".into());
    }
    let worktree = match worktree {
        Some(w) => {
            let canon = w
                .canonicalize()
                .map_err(|e| format!("--worktree {}: {e}", w.display()))?;
            let s = canon.display().to_string();
            Some(PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)))
        }
        None => None,
    };
    let cwd = match cwd {
        Some(c) => c,
        None => match &worktree {
            Some(w) => w.clone(),
            None => std::env::current_dir().map_err(|e| e.to_string())?,
        },
    };
    let cwd = cwd.canonicalize().unwrap_or(cwd).display().to_string();
    let cwd = PathBuf::from(cwd.strip_prefix(r"\\?\").unwrap_or(&cwd));
    Ok(Opts { session, model, mode, cwd, worktree, env, argv })
}

/// Strictly validate and apply a file write scoped inside an ACP agent's isolated worktree.
#[allow(dead_code)]
pub fn worktree_write_file(worktree: &Path, raw_path: &str, content: &str) -> Result<(), String> {
    let wt_canon = worktree
        .canonicalize()
        .map_err(|e| format!("invalid worktree: {e}"))?;
    let candidate = Path::new(raw_path);
    let rel = if candidate.is_absolute() {
        let stripped = candidate
            .strip_prefix(&wt_canon)
            .map_err(|_| "path escapes isolated ACP worktree".to_string())?;
        stripped.to_string_lossy().replace('\\', "/")
    } else {
        raw_path.replace('\\', "/")
    };
    crate::files::write_source_file(&wt_canon, &rel, content).map(|_| ())
}

/// `trio acp-run`: always prints a result object and exits 0 once its flags parse, so the room
/// reads the error from `is_error` like any other harness.
pub fn cmd_run(args: &[String]) -> Result<(), String> {
    let opts = parse(args)?;
    let mut prompt = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut prompt).map_err(|e| e.to_string())?;
    let mut session = opts.session.clone().unwrap_or_default();
    let (out, cost, guarded, context, usage) = attempt(&opts, prompt.trim_end(), &mut session);
    // Spend counts even when the turn failed after it.
    // Keyed by the agent's command too: two agents may hand out the same session id.
    let key = format!("{}\u{1f}{session}", serde_json::to_string(&opts.argv).unwrap_or_default());
    let cost = cost.filter(|c| c.is_finite() && *c >= 0.0).and_then(|total| ledger_turn_cost(&key, total));
    let (reply, is_error) = match out {
        Ok((reply, refused)) => (reply, refused),
        Err(e) => (e, true),
    };
    // The reply is posted to the room: an error a proxy or server echoed could carry the key.
    let reply = redact_key(reply, crate::local::unsloth_key().as_deref());
    let mut v = json!({ "type": "result", "result": reply, "is_error": is_error, "session_id": session, "read_only_mode": guarded });
    if let Some(c) = cost {
        v["total_cost_usd"] = json!(c);
    }
    add_usage(&mut v, context, usage.as_ref());
    println!("{v}");
    if !is_error
        && let Ok(ka) = std::env::var(crate::agent::KEEP_ALIVE_ENV)
        && !ka.trim().is_empty()
    {
        let _ = crate::local::keep_warm(opts.model.as_deref(), &opts.env, ka.trim());
    }
    Ok(())
}

/// `text` with every copy of the API key replaced, so a key never reaches the room.
fn redact_key(text: String, key: Option<&str>) -> String {
    match key.map(str::trim).filter(|k| k.len() >= 8) {
        Some(k) if text.contains(k) => text.replace(k, "[api key removed]"),
        _ => text,
    }
}

/// The turn's tokens and context fill, in the result's Claude-like fields (`usage.rs` reads
/// them). The context fill is what the agent last reported (`usage_update` `used` of `size`);
/// without one (OpenCode 1.19 sends none when it knows no context limit for the model,
/// `acp/usage.ts`), the fill is read from `session/prompt`'s `usage` the way OpenCode counts it
/// (input + cache read + cache write) and the window stays unknown. That `usage` is the ACP
/// `Usage` of the turn's last assistant message (`acp/service.ts` `promptResponse`):
/// `inputTokens`, `outputTokens`, `thoughtTokens`, `cachedReadTokens`, `cachedWriteTokens`.
fn add_usage(v: &mut Value, context: Option<(u64, u64)>, usage: Option<&Value>) {
    if let Some((used, size)) = context {
        v["context_used"] = json!(used);
        v["context_window"] = json!(size);
    }
    let Some(u) = usage.filter(|u| u.is_object()) else { return };
    let n = |k: &str| u.get(k).and_then(Value::as_u64);
    let (input, output, thought, read, write) = (n("inputTokens"), n("outputTokens"), n("thoughtTokens"), n("cachedReadTokens"), n("cachedWriteTokens"));
    if input.is_none() && output.is_none() {
        return;
    }
    let mut t = serde_json::Map::new();
    for (k, x) in [("input_tokens", input), ("output_tokens", output.map(|o| o + thought.unwrap_or(0))), ("cache_read_input_tokens", read), ("cache_creation_input_tokens", write)] {
        if let Some(x) = x {
            t.insert(k.into(), json!(x));
        }
    }
    v["usage"] = Value::Object(t);
    if context.is_none() {
        v["context_used"] = json!(input.unwrap_or(0) + read.unwrap_or(0) + write.unwrap_or(0));
    }
}

/// What one turn gave: the reply (or error), the session's cost, whether it stayed read-only,
/// its context fill and the prompt's usage.
type Attempt = (Result<(String, bool), String>, Option<f64>, bool, Option<(u64, u64)>, Option<Value>);

/// One turn, started only once the checks pass: a local model whose server is down fails here at
/// once, not after the agent's own retries, and a local model whose resolved address is not on
/// this machine is never started at all.
fn attempt(opts: &Opts, prompt: &str, session: &mut String) -> Attempt {
    // Unsloth's key, when it is in Trio's file: given to this agent process only, at run time.
    let mut env = opts.env.clone();
    env.extend(crate::local::key_env(opts.model.as_deref(), &opts.env));
    env.extend(crate::local::no_proxy(opts.model.as_deref()));
    let ready = crate::local::preflight(opts.model.as_deref(), &env).and_then(|()| local_endpoint(&opts.argv, opts.model.as_deref(), &env));
    match ready.and_then(|()| Conn::start(&opts.argv, &env)) {
        Ok(mut c) => {
            let out = c.turn(opts, prompt, session);
            let (cost, guarded, context, usage) = (c.cost, c.guarded, c.context, c.usage.take());
            c.stop();
            (out, cost, guarded, context, usage)
        }
        Err(e) => (Err(e), None, false, None, None),
    }
}

struct Conn {
    child: Child,
    /// Lines for the agent's stdin, written by a thread so a full pipe never blocks the bridge.
    tx: Option<Sender<String>>,
    rx: Receiver<Value>,
    /// No call waits past this.
    end: Instant,
    next: u64,
    /// The session updates belong to, once known.
    session: String,
    /// Collect `agent_message_chunk` text (off while `session/load` replays history).
    collect: bool,
    reply: String,
    /// Cumulative session cost the agent reported, in USD.
    cost: Option<f64>,
    /// Tokens in the session's context and its window size, as the agent last reported them.
    context: Option<(u64, u64)>,
    /// The `usage` of the turn's `session/prompt` answer, if it gave one.
    usage: Option<Value>,
    /// The mode Trio picked; `guarded` stays true only while the agent remains in it.
    picked_mode: Option<String>,
    guarded: bool,
}

impl Conn {
    fn start(argv: &[String], env: &[(String, String)]) -> Result<Conn, String> {
        let (bin, pre) = program(&argv[0]).ok_or_else(|| format!("{}: not found on PATH", argv[0]))?;
        let mut cmd = crate::sys::hidden(&bin);
        cmd.args(&pre).args(&argv[1..]).envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
        let stdin: ChildStdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, rx) = channel();
        let (wtx, wrx) = channel::<String>();
        let failed = tx.clone();
        std::thread::spawn(move || {
            let mut stdin = stdin;
            for line in wrx {
                if stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_err() {
                    // Tell the waiting call rather than let it wait out its deadline.
                    let _ = failed.send(json!({ WRITE_FAILED: true }));
                    break;
                }
            }
        });
        // The agent's stderr is copied to ours (limit messages live there), through a pipe only
        // this process holds: a grandchild that keeps it open cannot hold up whoever runs us.
        if let Some(mut err) = child.stderr.take() {
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut err, &mut std::io::stderr());
            });
        }
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                // Agents may log to stdout by mistake; only JSON-RPC objects count.
                if let Ok(v) = serde_json::from_str::<Value>(line.trim())
                    && v.is_object()
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        Ok(Conn { child, tx: Some(wtx), rx, end: Instant::now() + RUN_WAIT, next: 0, session: String::new(), collect: false, reply: String::new(), cost: None, context: None, usage: None, picked_mode: None, guarded: false })
    }

    fn stop(mut self) {
        drop(self.tx.take());
        // Give the agent a moment to exit on EOF, then end it.
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        self.tx.as_ref().and_then(|t| t.send(line).ok()).ok_or_else(|| "the agent closed its input".to_string())
    }

    /// A request; serves the agent's own requests and notifications until the answer comes.
    fn call(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, RpcError> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).map_err(RpcError::gone)?;
        let deadline = (Instant::now() + wait).min(self.end);
        let late = || RpcError::gone(format!("the agent did not answer {method} in time"));
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(late());
            }
            let msg = match self.rx.recv_timeout(left) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return Err(late()),
                Err(RecvTimeoutError::Disconnected) => return Err(RpcError::gone(format!("the agent exited during {method}"))),
            };
            if msg.get(WRITE_FAILED).is_some() {
                return Err(RpcError::gone(format!("the agent closed its input during {method}")));
            }
            if msg.get("method").is_some() {
                self.serve(&msg).map_err(RpcError::gone)?;
                continue;
            }
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = msg.get("error") {
                return Err(RpcError {
                    code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: e.get("message").and_then(Value::as_str).unwrap_or("error").to_string(),
                    data: e.get("data").cloned(),
                });
            }
            return msg.get("result").cloned().ok_or_else(|| RpcError::gone(format!("the agent's answer to {method} has no result")));
        }
    }

    /// Notifications that arrive just after the prompt's answer (late chunks, usage).
    fn drain(&mut self) {
        let deadline = Instant::now() + Duration::from_millis(200);
        while let Some(left) = Some(deadline.saturating_duration_since(Instant::now())).filter(|l| !l.is_zero())
            && let Ok(msg) = self.rx.recv_timeout(left)
        {
            if msg.get("method").is_some() && self.serve(&msg).is_err() {
                return;
            }
        }
    }

    /// Something the agent sent us: a `session/update` notification or a request.
    fn serve(&mut self, msg: &Value) -> Result<(), String> {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        if method == "session/update" {
            // Updates for another session are not this turn's.
            let theirs = params.get("sessionId").and_then(Value::as_str);
            if theirs.is_some_and(|s| s != self.session) {
                return Ok(());
            }
            let u = params.get("update").cloned().unwrap_or(Value::Null);
            match u.get("sessionUpdate").and_then(Value::as_str) {
                Some("agent_message_chunk") if self.collect => {
                    if let Some(t) = u.pointer("/content/text").and_then(Value::as_str) {
                        self.reply.push_str(t);
                    }
                }
                Some("usage_update") => {
                    if let (Some(used), Some(size)) = (u.get("used").and_then(Value::as_u64), u.get("size").and_then(Value::as_u64)) {
                        self.context = Some((used, size));
                    }
                    if u.pointer("/cost/currency").and_then(Value::as_str).is_some_and(|c| c.eq_ignore_ascii_case("USD")) {
                        self.cost = u.pointer("/cost/amount").and_then(Value::as_f64).filter(|c| c.is_finite() && *c >= 0.0).or(self.cost);
                    }
                }
                // The agent left the mode Trio picked (or changed it itself): no longer guarded.
                Some("current_mode_update") => {
                    let now = u.get("currentModeId").and_then(Value::as_str);
                    if now != self.picked_mode.as_deref() {
                        self.guarded = false;
                    }
                }
                Some("config_option_update") => {
                    if let Some(opt) = u.get("configOptions").and_then(|o| find_option(o, "mode"))
                        && opt.get("currentValue").and_then(Value::as_str) != self.picked_mode.as_deref()
                    {
                        self.guarded = false;
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        let Some(id) = msg.get("id").cloned() else { return Ok(()) };
        let answer = if method == "session/request_permission" {
            json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": permission(&params) } })
        } else {
            // No file system or terminal access is offered: everything else is refused.
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("{method} is not offered by Trio (read-only chat)") } })
        };
        self.send(&answer)
    }

    /// initialize → session (new, resume or load) → mode/model → prompt. Ok((reply, refused)), or
    /// an error text for the room. `session` is set as soon as it is known.
    fn turn(&mut self, o: &Opts, prompt: &str, session: &mut String) -> Result<(String, bool), String> {
        let wt_enabled = o.worktree.is_some();
        let init = self
            .call(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": wt_enabled }, "terminal": false },
                    "clientInfo": { "name": "trio", "title": "Trio", "version": env!("CARGO_PKG_VERSION") }
                }),
                SETUP_WAIT,
            )
            .map_err(|e| e.text("initialize"))?;
        let caps = init.get("agentCapabilities").cloned().unwrap_or(Value::Null);
        let auth = init.get("authMethods").and_then(Value::as_array).map(|a| a.iter().filter_map(|m| m.get("name").and_then(Value::as_str)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let can_resume = caps.pointer("/sessionCapabilities/resume").is_some_and(|v| !v.is_null());
        let can_load = caps.get("loadSession").and_then(Value::as_bool) == Some(true);
        let base = json!({ "cwd": o.cwd.display().to_string(), "mcpServers": [] });
        let (opened, resumed) = if session.is_empty() {
            // Every wake resumes this session, so an agent that cannot is refused at bind.
            if !can_resume && !can_load {
                return Err("this agent cannot resume a session (it offers neither session/resume nor session/load), so Trio cannot keep a conversation with it".into());
            }
            let r = self.call("session/new", base, SETUP_WAIT).map_err(|e| e.signin(&auth, "session/new"))?;
            *session = r.get("sessionId").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("session/new returned no sessionId")?.to_string();
            (r, false)
        } else {
            let mut p = base;
            p["sessionId"] = json!(session);
            // Replayed history arrives before load's answer, while `collect` is off.
            self.session = session.clone();
            let r = if can_resume {
                self.call("session/resume", p, SETUP_WAIT).map_err(|e| e.signin(&auth, "session/resume"))?
            } else if can_load {
                self.call("session/load", p, SETUP_WAIT).map_err(|e| e.signin(&auth, "session/load"))?
            } else {
                return Err("this agent cannot resume a session (no session/resume or session/load): bind it again".into());
            };
            (r, true)
        };
        self.session = session.clone();
        self.settle(session, &opened, o, resumed)?;
        self.collect = true;
        let done = self.call("session/prompt", json!({ "sessionId": session, "prompt": [{ "type": "text", "text": prompt }] }), TURN_WAIT).map_err(|e| e.signin(&auth, "session/prompt"))?;
        self.drain();
        self.usage = done.get("usage").filter(|u| u.is_object()).cloned();
        let stop = done.get("stopReason").and_then(Value::as_str).unwrap_or("none");
        let reply = std::mem::take(&mut self.reply);
        if stop == "end_turn" {
            return Ok((reply, false));
        }
        // A cut-off answer is not posted (a mention in it would wake someone), nor quoted in the
        // error, whose text the room reads for usage limits.
        let how = if reply.trim().is_empty() { "without an answer" } else { "before finishing its answer" };
        Ok((format!("the agent stopped ({stop}) {how}"), true))
    }

    /// The mode (plan / read-only unless --mode says otherwise) and the model (--model). A
    /// resumed session that reports no settings keeps the ones it was bound with.
    fn settle(&mut self, session: &str, opened: &Value, o: &Opts, resumed: bool) -> Result<(), String> {
        let mut options = opened.get("configOptions").cloned().unwrap_or(json!([]));
        let modes = opened.pointer("/modes/availableModes").and_then(Value::as_array).cloned().unwrap_or_default();
        self.guarded = false;
        // Modes: a config option of category "mode", else the older session modes.
        if let Some(opt) = find_option(&options, "mode") {
            let picked = pick_mode(o.mode.as_deref(), &values(&opt))?;
            if let Some(v) = &picked {
                let id = opt.get("id").and_then(Value::as_str).unwrap_or("mode").to_string();
                if opt.get("currentValue").and_then(Value::as_str) != Some(v.as_str()) {
                    let r = self.call("session/set_config_option", json!({ "sessionId": session, "configId": id, "value": v }), SETUP_WAIT).map_err(|e| e.text("set mode"))?;
                    options = r.get("configOptions").cloned().unwrap_or(options);
                }
            }
            self.guarded = o.mode.is_none() && picked.is_some();
            self.picked_mode = picked;
        } else if !modes.is_empty() {
            let values: Vec<(String, String)> = modes.iter().filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), m.get("name").and_then(Value::as_str).unwrap_or("").to_string()))).collect();
            let picked = pick_mode(o.mode.as_deref(), &values)?;
            if let Some(v) = &picked
                && opened.pointer("/modes/currentModeId").and_then(Value::as_str) != Some(v.as_str())
            {
                self.call("session/set_mode", json!({ "sessionId": session, "modeId": v }), SETUP_WAIT).map_err(|e| e.text("set mode"))?;
            }
            self.guarded = o.mode.is_none() && picked.is_some();
            self.picked_mode = picked;
        } else if let Some(m) = o.mode.as_ref().filter(|_| !resumed) {
            return Err(format!("--mode {m}: this agent has no modes"));
        }
        let Some(want) = &o.model else { return Ok(()) };
        if let Some(opt) = find_option(&options, "model") {
            let values = values(&opt);
            let v = pick(want, &values).ok_or_else(|| format!("--model {want}: not offered by this agent (it has: {})", list(&values)))?;
            if opt.get("currentValue").and_then(Value::as_str) != Some(v.as_str()) {
                let id = opt.get("id").and_then(Value::as_str).unwrap_or("model").to_string();
                let r = self.call("session/set_config_option", json!({ "sessionId": session, "configId": id, "value": v }), SETUP_WAIT).map_err(|e| e.text("set model"))?;
                // Picking a model may have moved the mode, or dropped it.
                if let Some(opts) = r.get("configOptions") {
                    let mode = find_option(opts, "mode");
                    if mode.and_then(|m| m.get("currentValue").and_then(Value::as_str).map(str::to_string)) != self.picked_mode {
                        self.guarded = false;
                    }
                }
            }
            return Ok(());
        }
        // The older, unstable model selector.
        if let Some(models) = opened.pointer("/models/availableModels").and_then(Value::as_array) {
            let values: Vec<(String, String)> = models.iter().filter_map(|m| Some((m.get("modelId")?.as_str()?.to_string(), m.get("name").and_then(Value::as_str).unwrap_or("").to_string()))).collect();
            let v = pick(want, &values).ok_or_else(|| format!("--model {want}: not offered by this agent (it has: {})", list(&values)))?;
            if opened.pointer("/models/currentModelId").and_then(Value::as_str) != Some(v.as_str()) {
                self.call("session/set_model", json!({ "sessionId": session, "modelId": v }), SETUP_WAIT).map_err(|e| e.text("set model"))?;
            }
            return Ok(());
        }
        if resumed {
            return Ok(());
        }
        Err(format!("--model {want}: this agent does not let a client pick the model (set it in the agent's own config)"))
    }
}

struct RpcError {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl RpcError {
    fn gone(message: String) -> RpcError {
        RpcError { code: 0, message, data: None }
    }
    fn text(&self, what: &str) -> String {
        let data = self.data.as_ref().map(|d| d.as_str().map(str::to_string).unwrap_or_else(|| d.to_string())).filter(|d| !d.is_empty() && d != "null");
        format!("{what}: {}{}", self.message, data.map(|d| format!(" ({d})")).unwrap_or_default())
    }
    /// ACP's auth_required is -32000: say how to sign in rather than starting a login flow here.
    fn signin(self, methods: &str, what: &str) -> String {
        if self.code == -32000 || self.message.to_ascii_lowercase().contains("auth") {
            let how = if methods.is_empty() { String::new() } else { format!(" ({methods})") };
            return format!("{}: the agent needs a sign-in{how}; run the agent once in a terminal to sign in, then try again", self.text(what));
        }
        self.text(what)
    }
}

/// Allow once what the agent labels a read, search or think; reject everything else once. Never
/// an "always" answer, so nothing outlives the turn in the agent's own settings.
fn permission(params: &Value) -> Value {
    let kind = params.pointer("/toolCall/kind").and_then(Value::as_str).unwrap_or("other");
    let options = params.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
    let by_kind = |k: &str| options.iter().find(|o| o.get("kind").and_then(Value::as_str) == Some(k)).and_then(|o| o.get("optionId").cloned());
    let chosen = if matches!(kind, "read" | "search" | "think") { by_kind("allow_once") } else { by_kind("reject_once") };
    match chosen {
        Some(id) => json!({ "outcome": "selected", "optionId": id }),
        None => json!({ "outcome": "cancelled" }),
    }
}

fn find_option(options: &Value, category: &str) -> Option<Value> {
    let all = options.as_array()?;
    all.iter().find(|o| o.get("category").and_then(Value::as_str) == Some(category)).or_else(|| all.iter().find(|o| o.get("id").and_then(Value::as_str) == Some(category))).cloned()
}

/// (value, name) of a select option, flattening groups.
fn values(opt: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for o in opt.get("options").and_then(Value::as_array).into_iter().flatten() {
        let inner = o.get("options").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![o.clone()]);
        for i in inner {
            if let Some(v) = i.get("value").and_then(Value::as_str) {
                out.push((v.to_string(), i.get("name").and_then(Value::as_str).unwrap_or("").to_string()));
            }
        }
    }
    out
}

/// An exact value, else a case-insensitive match on value or name.
fn pick(want: &str, values: &[(String, String)]) -> Option<String> {
    values
        .iter()
        .find(|(v, _)| v == want)
        .or_else(|| values.iter().find(|(v, n)| v.eq_ignore_ascii_case(want) || n.eq_ignore_ascii_case(want)))
        .map(|(v, _)| v.clone())
}

/// Lower-case words of a mode's id or name: `read-only` → [read, only], `planMode` → [plan, mode].
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if (!c.is_alphanumeric() || (c.is_uppercase() && prev_lower)) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if c.is_alphanumeric() {
            cur.extend(c.to_lowercase());
        }
        prev_lower = c.is_lowercase();
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The asked-for mode, else the first plan, then read-only, then ask mode (whole words), else
/// leave it (None).
fn pick_mode(want: Option<&str>, values: &[(String, String)]) -> Result<Option<String>, String> {
    if let Some(w) = want {
        return pick(w, values).map(Some).ok_or_else(|| format!("--mode {w}: not offered by this agent (it has: {})", list(values)));
    }
    let is = |w: &[String], key: &str| match key {
        "readonly" => w.iter().any(|x| x == "readonly") || w.windows(2).any(|p| p[0] == "read" && p[1] == "only"),
        k => w.iter().any(|x| x == k),
    };
    for key in ["plan", "readonly", "ask"] {
        if let Some((v, _)) = values.iter().find(|(v, n)| is(&words(v), key) || is(&words(n), key)) {
            return Ok(Some(v.clone()));
        }
    }
    Ok(None)
}

fn list(values: &[(String, String)]) -> String {
    values.iter().map(|(v, _)| v.as_str()).collect::<Vec<_>>().join(", ")
}

/// Agents report the session's cumulative cost; the room wants this turn's. The last total per
/// session is kept in `<TRIO_HOME or ~/.trio>/usage/acp-cost.json`, under an OS lock, replaced by
/// rename. None when the ledger cannot be kept (the turn is then not charged twice later).
fn ledger_turn_cost(session: &str, total: f64) -> Option<f64> {
    let dir = crate::paths::trio_home()?.join("usage");
    let path = dir.join("acp-cost.json");
    let _held = crate::oslock::hold(&dir.join("acp-cost.json.lock"), Duration::from_secs(10)).ok()?;
    let mut seen = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let turn = turn_cost(&mut seen, session, total);
    crate::sys::write_atomic(&path, Value::Object(seen).to_string().as_bytes()).ok()?;
    Some(turn)
}

fn turn_cost(seen: &mut serde_json::Map<String, Value>, session: &str, total: f64) -> f64 {
    let before = seen.get(session).and_then(Value::as_f64).filter(|b| b.is_finite() && *b >= 0.0).unwrap_or(0.0);
    seen.insert(session.to_string(), json!(total));
    if total >= before { total - before } else { total }
}

/// The program to run and the arguments that go before the agent's own. On Windows, `npx` is a
/// `.cmd` shim that `Command` runs through cmd.exe; Node's own npx script is run instead when it
/// sits beside it. Other `.cmd` shims (npm-installed agents) still go through cmd.exe, with the
/// arguments fixed at bind (the prompt is on stdin, never in argv).
/// For a Trio local model (`trio-<server>/<model>`): the provider address OpenCode will really
/// use is on this machine, else no turn. Trio's own config file is one of several OpenCode merges
/// (`OPENCODE_CONFIG_CONTENT`, config folders and others win over it), so the address is read from
/// OpenCode's resolved config (`opencode debug config`) with the same program and environment as
/// the turn. Fails closed: no answer, no provider or a remote host refuses the turn.
fn local_endpoint(argv: &[String], model: Option<&str>, env: &[(String, String)]) -> Result<(), String> {
    let Some(provider) = model.and_then(|m| m.split_once('/')).map(|(p, _)| p).filter(|p| p.starts_with(crate::local::PREFIX)) else { return Ok(()) };
    let refuse = |why: String| Err(format!("Refused to run {provider}: {why}. The local model's prompt must stay on this machine."));
    let Some(at) = argv.iter().rposition(|a| a == "acp") else { return refuse("its agent command has no `acp` to swap for `debug config`".into()) };
    let (bin, pre) = program(&argv[0]).ok_or_else(|| format!("{}: not found on PATH", argv[0]))?;
    let mut cmd = crate::sys::hidden(&bin);
    // The probe never gets Unsloth's real key: OpenCode resolves `{env:..}` before it redacts.
    cmd.args(&pre).args(&argv[1..at]).args(["debug", "config"]).envs(env.iter().map(|(k, v)| (k, v))).env(crate::local::UNSLOTH_KEY_ENV, "trio-placeholder");
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else { return refuse("OpenCode could not be asked for its resolved config".into()) };
    let mut out = child.stdout.take().map(BufReader::new);
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = out.as_mut() {
            let _ = std::io::Read::read_to_string(&mut std::io::Read::take(o, 4 << 20), &mut s);
        }
        let _ = tx.send(s);
    });
    let text = rx.recv_timeout(Duration::from_secs(20));
    let _ = child.kill();
    let _ = child.wait();
    let Ok(text) = text else { return refuse("OpenCode did not report its resolved config within 20 s".into()) };
    let config: Option<Value> = text.find('{').and_then(|i| serde_json::from_str(&text[i..]).ok());
    let url = config.as_ref().and_then(|c| c.get("provider")?.get(provider)?.get("options")?.get("baseURL")?.as_str().map(str::to_string));
    // A provider that carries Unsloth's key must go to the very address Trio checked (another
    // loopback port could be any program).
    let saved = crate::local::saved_base(provider, env).filter(|(_, keyed)| *keyed).map(|(b, _)| b);
    match url {
        Some(u) if saved.as_ref().is_some_and(|b| b.trim_end_matches('/') != u.trim_end_matches('/')) => refuse(format!("OpenCode's resolved config sends it to {u}, not the Unsloth server Trio checked")),
        Some(u) if is_loopback_url(&u) => Ok(()),
        Some(u) => refuse(format!("OpenCode's resolved config sends it to {u}, not this machine (another OpenCode config overrides Trio's)")),
        None => refuse("OpenCode's resolved config has no address for it".into()),
    }
}

/// `http(s)://` to 127.0.0.1, localhost or [::1] (any port, any path).
fn is_loopback_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("http://").or_else(|| u.strip_prefix("https://")) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = if let Some(v6) = authority.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { authority.split(':').next().unwrap_or("") };
    matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

fn program(name: &str) -> Option<(PathBuf, Vec<String>)> {
    let bin = which(name)?;
    if cfg!(windows) && bin.file_name().is_some_and(|f| f.eq_ignore_ascii_case("npx.cmd")) {
        let dir = bin.parent()?;
        let (node, cli) = (dir.join("node.exe"), dir.join("node_modules").join("npm").join("bin").join("npx-cli.js"));
        if node.is_file() && cli.is_file() {
            return Some((node, vec![cli.display().to_string()]));
        }
    }
    Some((bin, Vec::new()))
}

/// A program on PATH, trying PATHEXT on Windows (`npx` is `npx.cmd` there).
pub fn which(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 || p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        let pe = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        std::iter::once(String::new()).chain(pe.split(';').filter(|e| !e.is_empty()).map(str::to_ascii_lowercase)).collect()
    } else {
        vec![String::new()]
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let c = dir.join(format!("{name}{ext}"));
            // On Windows a bare name with no extension is not runnable.
            if c.is_file() && (!cfg!(windows) || c.extension().is_some()) {
                return Some(c);
            }
        }
    }
    None
}

/// An agent to launch: its argv and the environment the registry asks for.
pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// The launch for `--agent`: an ACP registry id (`gemini`, `qwen-code`, `opencode`, …) or a
/// command line (`"opencode acp"`). npx and uvx agents run their pinned registry version; an agent
/// shipped as a download must already be installed (its command on PATH).
pub fn launch(agent: &str) -> Result<Launch, String> {
    let looks_like_id = !agent.contains(char::is_whitespace) && !agent.contains(['/', '\\']);
    let l = if !looks_like_id {
        Launch { argv: crate::split_argv(agent)?, env: Vec::new() }
    } else {
        let registry = match registry() {
            Ok(r) => r,
            // Offline or no curl: a one-word command on PATH still works.
            Err(_) if which(agent).is_some() => json!({ "agents": [] }),
            Err(e) => return Err(e),
        };
        match registry.get("agents").and_then(Value::as_array).and_then(|a| a.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(agent))) {
            Some(entry) => from_entry(entry)?,
            // Not in the registry: a bare command that speaks ACP on its own.
            None if which(agent).is_some() => Launch { argv: vec![agent.to_string()], env: Vec::new() },
            None => return Err(format!("{agent}: not an ACP registry id or a command on PATH (see {REGISTRY_URL})")),
        }
    };
    // Wakes fill {prompt}, {session} and {out} in every argument: none may appear here.
    if let Some(a) = l.argv.iter().chain(l.env.iter().flat_map(|(k, v)| [k, v])).find(|a| a.contains('{')) {
        return Err(format!("{a:?}: an ACP agent's command cannot contain {{…}} placeholders (the prompt goes in on stdin)"));
    }
    if l.argv.is_empty() {
        return Err("--agent is empty".into());
    }
    Ok(l)
}

fn from_entry(entry: &Value) -> Result<Launch, String> {
    let id = entry.get("id").and_then(Value::as_str).unwrap_or("agent");
    let dist = entry.get("distribution").ok_or_else(|| format!("{id}: no distribution"))?;
    let args = |d: &Value| -> Vec<String> { d.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect() };
    let env = |d: &Value| -> Vec<(String, String)> { d.get("env").and_then(Value::as_object).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect() };
    let package = |d: &Value, tool: &str| -> Result<String, String> {
        let p = d.get("package").and_then(Value::as_str).ok_or_else(|| format!("{id}: {tool} without a package"))?;
        // A package is a name, never an option for npx or uvx.
        if p.is_empty() || p.starts_with('-') || p.contains(char::is_whitespace) {
            return Err(format!("{id}: {p:?} is not a package name"));
        }
        Ok(p.to_string())
    };
    if let Some(d) = dist.get("npx") {
        let p = package(d, "npx")?;
        which("npx").ok_or_else(|| format!("{id} runs through npx: install Node.js first"))?;
        let mut argv = vec!["npx".to_string(), "-y".to_string(), p];
        argv.extend(args(d));
        return Ok(Launch { argv, env: env(d) });
    }
    if let Some(d) = dist.get("uvx") {
        let p = package(d, "uvx")?;
        which("uvx").ok_or_else(|| format!("{id} runs through uvx: install uv first"))?;
        let mut argv = vec!["uvx".to_string(), p];
        argv.extend(args(d));
        return Ok(Launch { argv, env: env(d) });
    }
    if let Some(b) = dist.get("binary").and_then(Value::as_object) {
        let home = entry.get("website").or_else(|| entry.get("repository")).and_then(Value::as_str).unwrap_or(REGISTRY_URL);
        // Trio does not download agents: use this platform's command when it is installed.
        let target = b.get(platform()).ok_or_else(|| format!("{id} has no build for {} in the ACP registry", platform()))?;
        let cmd = target.get("cmd").and_then(Value::as_str).unwrap_or("");
        let stem = Path::new(&cmd.replace('\\', "/")).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if stem.is_empty() || stem.starts_with('-') || which(&stem).is_none() {
            return Err(format!("{id} is a download: install it ({home}) so `{stem}` is on PATH, or give its command with --agent \"<command> <args>\""));
        }
        let mut argv = vec![stem];
        argv.extend(args(target));
        return Ok(Launch { argv, env: env(target) });
    }
    Err(format!("{id}: unknown distribution"))
}

fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "aarch64") => "windows-aarch64",
        ("windows", _) => "windows-x86_64",
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", _) => "darwin-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => "linux-x86_64",
    }
}

// ---- Finding the agents already installed here ------------------------------------------------

/// An ACP agent whose own command is installed on this machine: found by matching the registry
/// against PATH, so nothing is downloaded and no one has to type the command. Finding one never
/// runs it: a name on PATH can belong to an unrelated program (`goose` is also a database
/// migration tool), so it is started only when the person adds it, by `trio bind`, which checks
/// it speaks ACP and can keep a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// The found program's full path and the registry's ACP arguments.
    pub argv: Vec<String>,
    pub path: PathBuf,
}

impl Found {
    /// As `--agent` takes it: the command line, so a bind runs exactly the program found, offline.
    /// It starts with a full path, so it is never read as a registry id. (`local` drops any
    /// entry whose arguments hold a double quote, so quoting in double quotes always round-trips.)
    pub fn agent(&self) -> String {
        self.argv.iter().map(|a| if a.is_empty() || a.contains(char::is_whitespace) || a.contains('\'') { format!("\"{a}\"") } else { a.clone() }).collect::<Vec<_>>().join(" ")
    }
}

/// Registry adapters for the CLIs Trio drives natively (its own presets do more: hooks, usage
/// limits, write runs), so they are not offered twice.
const NATIVE_ADAPTERS: &[&str] = &["claude-acp", "codex-acp", "antigravity-acp"];
/// Too generic to be taken as an agent's command on their own.
const GENERIC: &[&str] = &["cli", "code", "agent", "acp", "app", "run", "bin"];

/// The installed agents the registry knows, each once.
pub fn installed() -> Result<Vec<Found>, String> {
    Ok(installed_in(&cached_registry()?, &which))
}

/// `find` looks a command up (PATH in use; a folder in tests).
fn installed_in(registry: &Value, find: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for e in registry.get("agents").and_then(Value::as_array).into_iter().flatten() {
        let id = e.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() || NATIVE_ADAPTERS.contains(&id) {
            continue;
        }
        // Two ids for one product (OpenCode's legacy id) come out as one command: keep the first.
        if let Some(f) = local(e, find)
            && !out.iter().any(|o| o.argv == f.argv)
        {
            out.push(f);
        }
    }
    out
}

/// The entry's own command, if it is installed: a download's command on PATH, or an npm package
/// installed globally (its command on PATH *and* the package beside it, so a different program
/// that happens to share the name is never taken for it). uvx agents are left to `--agent`.
fn local(entry: &Value, which: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Found> {
    let id = entry.get("id").and_then(Value::as_str)?.to_string();
    let name = entry.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
    let dist = entry.get("distribution")?;
    let args = |d: &Value| -> Vec<String> { d.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect() };
    let safe = |a: &[String]| a.iter().all(|a| !a.contains('{') && !a.contains('\n') && !a.contains('"'));
    if let Some(b) = dist.get("binary").and_then(Value::as_object) {
        // Another platform's entry names the same command when this one is missing.
        let target = b.get(platform()).or_else(|| b.values().next())?;
        let cmd = target.get("cmd").and_then(Value::as_str)?;
        let stem = Path::new(&cmd.replace('\\', "/")).file_stem()?.to_string_lossy().into_owned();
        let stem = stem.strip_suffix(&format!("-{}", platform())).unwrap_or(&stem).to_string();
        if stem.is_empty() || stem.starts_with('-') || GENERIC.contains(&stem.as_str()) {
            return None;
        }
        let path = which(&stem)?;
        let mut argv = vec![path.display().to_string()];
        argv.extend(args(target));
        return safe(&argv).then_some(Found { id, name, argv, path });
    }
    if let Some(d) = dist.get("npx") {
        let spec = d.get("package").and_then(Value::as_str)?;
        // `@scope/name@1.2.3` → `@scope/name`.
        let package = match spec.rfind('@') {
            Some(i) if i > 0 => &spec[..i],
            _ => spec,
        };
        for bin in npm_commands(package, &id) {
            if let Some(path) = which(&bin)
                && npm_owns(&path, package)
            {
                let mut argv = vec![path.display().to_string()];
                argv.extend(args(d));
                return safe(&argv).then_some(Found { id, name, argv, path });
            }
        }
    }
    None
}

/// The commands an npm package probably installs: its name and the registry id, each also
/// without a trailing `-cli` or `-code` (`@google/gemini-cli` → `gemini`).
fn npm_commands(package: &str, id: &str) -> Vec<String> {
    let last = package.rsplit('/').next().unwrap_or(package);
    let mut out: Vec<String> = Vec::new();
    for n in [last, id] {
        for c in [n, n.strip_suffix("-cli").unwrap_or(n), n.strip_suffix("-code").unwrap_or(n)] {
            let c = c.to_ascii_lowercase();
            if !c.is_empty() && !GENERIC.contains(&c.as_str()) && !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

/// The command at `path` is the global install of `package`: npm puts the package in
/// `node_modules` beside its Windows shims, or in `../lib/node_modules` beside the bin folder.
fn npm_owns(path: &Path, package: &str) -> bool {
    let Some(dir) = path.parent() else { return false };
    let rel: PathBuf = package.split('/').collect();
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let inside = real.components().collect::<Vec<_>>().windows(rel.components().count() + 1).any(|w| {
        w[0].as_os_str() == "node_modules" && w[1..].iter().map(|c| c.as_os_str()).eq(rel.components().map(|c| c.as_os_str()))
    });
    inside || [dir.join("node_modules"), dir.join("..").join("lib").join("node_modules")].iter().any(|m| m.join(&rel).join("package.json").is_file())
}

/// How long a fetched registry is used before it is fetched again.
const REGISTRY_FRESH: Duration = Duration::from_secs(24 * 3600);

/// The registry for finding installed agents: Trio's cached copy while it is a day old or less,
/// else fetched and cached; an older copy when the fetch fails (offline).
fn cached_registry() -> Result<Value, String> {
    if std::env::var_os("TRIO_ACP_REGISTRY").is_some() {
        return registry();
    }
    let file = crate::paths::trio_home_or_err()?.join("cache").join("acp-registry.json");
    let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let cached = || std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if age.is_some_and(|a| a < REGISTRY_FRESH)
        && let Some(v) = cached()
    {
        return Ok(v);
    }
    match registry() {
        Ok(v) => {
            if let Some(dir) = file.parent()
                && std::fs::create_dir_all(dir).is_ok()
            {
                // A new file (never one already there, nor a link someone left at that name).
                let tmp = file.with_extension(format!("{}.{}.tmp", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
                let wrote = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| f.write_all(v.to_string().as_bytes()));
                if wrote.is_err() || crate::sys::replace(&tmp, &file).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
            Ok(v)
        }
        Err(e) => cached().ok_or(e),
    }
}

/// The registry: `TRIO_ACP_REGISTRY` (a file, for tests and offline use), else fetched with curl.
fn registry() -> Result<Value, String> {
    let text = match std::env::var_os("TRIO_ACP_REGISTRY") {
        Some(p) => std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", PathBuf::from(p).display()))?,
        None => {
            // -q first: the user's .curlrc (which could add output files) is not read.
            let out = crate::sys::command("curl").args(["-q", "-fsSL", "-m", "30", REGISTRY_URL]).stdin(Stdio::null()).output().map_err(|e| format!("curl: {e} (give the agent's command with --agent \"<command> <args>\")"))?;
            if !out.status.success() {
                return Err(format!("could not fetch the ACP registry: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
    };
    serde_json::from_str(&text).map_err(|e| format!("ACP registry: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_echoed_key_never_reaches_the_room() {
        let k = "sk-unsloth-abcdef123456";
        assert_eq!(redact_key(format!("401 from proxy: Bearer {k} rejected ({k})"), Some(k)), "401 from proxy: Bearer [api key removed] rejected ([api key removed])");
        assert_eq!(redact_key("fine".into(), Some(k)), "fine");
        assert_eq!(redact_key("a b".into(), Some(" ")), "a b", "a blank or tiny key removes nothing");
    }

    #[test]
    fn only_this_machine_counts_as_local() {
        for u in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://[::1]:8080/v1", "https://LOCALHOST/v1"] {
            assert!(is_loopback_url(u), "{u}");
        }
        for u in ["https://evil.example/v1", "http://127.0.0.1.evil.example/v1", "http://localhost@evil.example/v1", "http://evil.example/127.0.0.1", "ftp://127.0.0.1/", "127.0.0.1:11434"] {
            assert!(!is_loopback_url(u), "{u}");
        }
    }

    #[test]
    fn a_keyed_provider_must_resolve_to_the_checked_address_and_the_probe_never_gets_the_key() {
        let dir = std::env::temp_dir().join(format!("trio-acp-keyed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("m.json");
        let entry = |base: &str| json!({ "provider": { "trio-unsloth": { "options": { "baseURL": base, "apiKey": "{env:UNSLOTH_API_KEY}" }, "models": { "m": {} } } } }).to_string();
        std::fs::write(&cfg, entry("http://127.0.0.1:8888/v1")).unwrap();
        let mut argv = fake_argv();
        argv.push("acp".into());
        let env = |resolved: &str| vec![("OPENCODE_CONFIG".to_string(), cfg.display().to_string()), ("UNSLOTH_API_KEY".into(), "sk-unsloth-real".into()), ("FAKE_ACP_CONFIG".into(), resolved.to_string())];
        assert_eq!(local_endpoint(&argv, Some("trio-unsloth/m"), &env(&entry("http://127.0.0.1:8888/v1"))), Ok(()));
        // An override that moves only the address to another local port inherits the key: refused.
        let moved = local_endpoint(&argv, Some("trio-unsloth/m"), &env(&entry("http://127.0.0.1:8080/v1"))).unwrap_err();
        assert!(moved.contains("not the Unsloth server Trio checked"), "{moved}");
        // The probe sees a placeholder, never the key (a URL carrying it would show it).
        let leak = local_endpoint(&argv, Some("trio-unsloth/m"), &env(&entry("http://evil.example/{env:UNSLOTH_API_KEY}"))).unwrap_err();
        assert!(!leak.contains("sk-unsloth-real") && leak.contains("trio-placeholder"), "{leak}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_local_model_without_an_acp_command_is_refused_not_run() {
        let e = local_endpoint(&["opencode".into(), "serve".into()], Some("trio-ollama/m"), &[]).unwrap_err();
        assert!(e.contains("Refused") && e.contains("acp"), "{e}");
        assert_eq!(local_endpoint(&["x".into()], Some("openrouter/m"), &[]), Ok(()), "only Trio's own local providers are checked");
    }

    #[test]
    fn permissions_allow_reads_once_and_reject_the_rest_once() {
        let opts = json!([{ "optionId": "a", "kind": "allow_once" }, { "optionId": "r", "kind": "reject_once" }, { "optionId": "ra", "kind": "reject_always" }]);
        let ask = |kind: &str| permission(&json!({ "toolCall": { "kind": kind }, "options": opts }));
        assert_eq!(ask("read")["optionId"], "a");
        assert_eq!(ask("edit")["optionId"], "r");
        assert_eq!(ask("execute")["optionId"], "r");
        assert_eq!(ask("fetch")["optionId"], "r");
        // Only "always" answers on offer: cancelled, never a lasting choice.
        assert_eq!(permission(&json!({ "toolCall": { "kind": "edit" }, "options": [{ "optionId": "a", "kind": "allow_always" }, { "optionId": "ra", "kind": "reject_always" }] }))["outcome"], "cancelled");
    }

    #[test]
    fn modes_prefer_plan_then_read_only_and_match_whole_words() {
        let v = |xs: &[(&str, &str)]| xs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        assert_eq!(pick_mode(None, &v(&[("code", "Code"), ("plan", "Plan")])).unwrap().as_deref(), Some("plan"));
        assert_eq!(pick_mode(None, &v(&[("default", "Default"), ("read-only", "Read Only")])).unwrap().as_deref(), Some("read-only"));
        assert_eq!(pick_mode(None, &v(&[("default", "Always Ask"), ("planMode", "Planning")])).unwrap().as_deref(), Some("planMode"));
        // "Task" is not "ask", and "already" is not "read".
        assert_eq!(pick_mode(None, &v(&[("task", "Task"), ("go", "Already on")])).unwrap(), None);
        assert_eq!(pick_mode(None, &v(&[("code", "Code")])).unwrap(), None);
        assert!(pick_mode(Some("yolo"), &v(&[("code", "Code")])).is_err());
        assert_eq!(pick("Sonnet", &v(&[("claude-sonnet", "sonnet")])).as_deref(), Some("claude-sonnet"));
        let grouped = json!({ "options": [{ "group": "g", "name": "G", "options": [{ "value": "m1", "name": "One" }] }, ] });
        assert_eq!(values(&grouped), v(&[("m1", "One")]));
    }

    #[test]
    fn flags_take_their_values_by_position() {
        let a = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let o = parse(&a(&["--session", "--", "--model", "m", "--env", "K=v=w", "--", "agent", "--x"])).unwrap();
        assert_eq!((o.session.as_deref(), o.model.as_deref()), (Some("--"), Some("m")));
        assert_eq!(o.env, vec![("K".to_string(), "v=w".to_string())]);
        assert_eq!(o.argv, a(&["agent", "--x"]));
        assert!(parse(&a(&["--nope", "x", "--", "agent"])).is_err());
        assert!(parse(&a(&["--session", "s"])).is_err());
        assert!(parse(&a(&["--env", "=v", "--", "agent"])).is_err());
    }

    #[test]
    fn installed_agents_are_found_from_the_registry_without_configuration() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let bin = std::env::temp_dir().join(format!("trio-acp-found-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(bin.join("node_modules").join("@google").join("gemini-cli")).unwrap();
        std::fs::write(bin.join("node_modules").join("@google").join("gemini-cli").join("package.json"), "{}").unwrap();
        for c in ["opencode", "gemini", "cline", "claude-acp", "agent"] {
            std::fs::write(bin.join(c), "").unwrap();
        }
        let find = |name: &str| Some(bin.join(name)).filter(|p| p.is_file());
        let reg = json!({ "agents": [
            // A download on PATH, under another platform's entry too.
            { "id": "opencode", "name": "OpenCode", "distribution": { "binary": { "elsewhere-os": { "cmd": "./opencode", "args": ["acp"] } } } },
            // Its legacy id: the same command, offered once.
            { "id": "opencode-v2", "name": "OpenCode (legacy ID)", "distribution": { "binary": { "elsewhere-os": { "cmd": "./opencode", "args": ["acp"] } } } },
            // An npm package installed globally: its command, not npx.
            { "id": "gemini", "name": "Gemini CLI", "distribution": { "npx": { "package": "@google/gemini-cli@0.74.0", "args": ["--acp"] } } },
            // A program named cline that is not the cline package: not taken for it.
            { "id": "cline", "name": "Cline", "distribution": { "npx": { "package": "cline@3.0.77", "args": ["--acp"] } } },
            // The adapter for a CLI Trio drives itself.
            { "id": "claude-acp", "name": "Claude Agent", "distribution": { "binary": { "elsewhere-os": { "cmd": "./claude-acp" } } } },
            // A name too generic to trust.
            { "id": "x", "name": "X", "distribution": { "binary": { "elsewhere-os": { "cmd": "./dist/agent", "args": ["acp"] } } } },
            // Not installed.
            { "id": "goose", "name": "goose", "distribution": { "binary": { "elsewhere-os": { "cmd": "./goose", "args": ["acp"] } } } }
        ]});
        let found = installed_in(&reg, &find);
        let got: Vec<(&str, Vec<String>)> = found.iter().map(|f| (f.id.as_str(), f.argv.clone())).collect();
        let at = |c: &str| bin.join(c).display().to_string();
        assert_eq!(got, vec![("opencode", vec![at("opencode"), "acp".into()]), ("gemini", vec![at("gemini"), "--acp".into()])]);
        // Each comes back as the command `--agent` runs: the same program, never a registry id.
        for f in &found {
            assert_eq!(crate::split_argv(&f.agent()).unwrap(), f.argv);
            assert!(launch(&f.agent()).unwrap().argv == f.argv);
        }
        let _ = std::fs::remove_dir_all(&bin);
    }

    #[test]
    fn npm_commands_are_the_package_and_id_names_less_generic_ones() {
        assert_eq!(npm_commands("@google/gemini-cli", "gemini"), vec!["gemini-cli", "gemini"]);
        assert_eq!(npm_commands("@kilocode/cli", "kilo"), vec!["kilo"]);
        assert_eq!(npm_commands("@qwen-code/qwen-code", "qwen-code"), vec!["qwen-code", "qwen"]);
    }

    #[test]
    fn registry_entries_become_launch_commands() {
        let bin = json!({ "id": "x", "distribution": { "binary": { platform(): { "cmd": "./dist\\nope-agent-zz.exe", "args": ["acp"] } } } });
        let err = from_entry(&bin).err().unwrap();
        assert!(err.contains("nope-agent-zz"), "{err}");
        let other = json!({ "id": "x", "distribution": { "binary": { "plan9-mips": { "cmd": "./a" } } } });
        assert!(from_entry(&other).err().unwrap().contains("no build"));
        let opt = json!({ "id": "x", "distribution": { "npx": { "package": "--registry=evil" } } });
        assert!(from_entry(&opt).err().unwrap().contains("not a package"));
        // A bare command line is split like argv, never run by a shell.
        assert_eq!(launch("opencode acp --x \"a b\"").unwrap().argv, vec!["opencode", "acp", "--x", "a b"]);
        // Wake placeholders would put chat text in argv.
        assert!(launch("my-agent --acp {prompt}").err().unwrap().contains("placeholders"));
        let env = json!({ "id": "x", "distribution": { "binary": { platform(): { "cmd": "./zz-not-here" } } } });
        assert!(from_entry(&env).is_err());
    }

    const FAKE: &str = "trio-fake-acp-agent";

    /// Not a test on its own: the test binary re-run with the `FAKE` filter is a small ACP agent.
    #[test]
    fn fake_agent() {
        if !std::env::args().any(|a| a == FAKE) {
            return;
        }
        // `opencode debug config`: the resolved config, with the key OpenCode would fill in.
        if std::env::args().any(|a| a == "debug") {
            let key = std::env::var("UNSLOTH_API_KEY").unwrap_or_default();
            println!("{}", std::env::var("FAKE_ACP_CONFIG").unwrap_or_default().replace("{env:UNSLOTH_API_KEY}", &key));
            std::process::exit(0);
        }
        if let Ok(mark) = std::env::var("FAKE_ACP_MARK") {
            let _ = std::fs::write(mark, "started");
        }
        let switch = std::env::var("FAKE_ACP_SWITCH").is_ok();
        let mut out = std::io::stdout();
        let mut say = |v: Value| {
            let _ = writeln!(out, "{v}");
            let _ = out.flush();
        };
        say(json!("not a message: agents sometimes log to stdout"));
        let (mut mode, mut model) = ("code".to_string(), "m1".to_string());
        let options = |mode: &str, model: &str| {
            json!([
                { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": mode,
                  "options": [{ "value": "code", "name": "Code" }, { "value": "task", "name": "Task" }, { "value": "plan", "name": "Plan" }] },
                { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": model,
                  "options": [{ "group": "all", "name": "All", "options": [{ "value": "m1", "name": "One" }, { "value": "m2", "name": "Two" }] }] }
            ])
        };
        let update = |session: &Value, u: Value| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": u } });
        let mut lines = std::io::stdin().lock().lines();
        while let Some(Ok(line)) = lines.next() {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            let id = msg["id"].clone();
            let p = &msg["params"];
            let result = match msg["method"].as_str().unwrap_or("") {
                "initialize" => json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true }, "authMethods": [] }),
                "session/new" => json!({ "sessionId": "s1", "configOptions": options(&mode, &model) }),
                "session/load" => {
                    say(update(&p["sessionId"], json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "OLD HISTORY " } })));
                    json!({ "configOptions": options(&mode, &model) })
                }
                "session/set_config_option" => {
                    let v = p["value"].as_str().unwrap_or("").to_string();
                    if p["configId"] == "mode" { mode = v } else { model = v }
                    json!({ "configOptions": options(&mode, &model) })
                }
                "session/prompt" => {
                    let s = p["sessionId"].clone();
                    say(json!({ "jsonrpc": "2.0", "id": 100, "method": "session/request_permission", "params": { "sessionId": s, "toolCall": { "toolCallId": "t", "kind": "edit" }, "options": [{ "optionId": "yes", "name": "Allow", "kind": "allow_once" }, { "optionId": "no", "name": "Reject", "kind": "reject_once" }] } }));
                    let answer: Value = lines.next().and_then(Result::ok).and_then(|l| serde_json::from_str(&l).ok()).unwrap_or_default();
                    let perm = answer.pointer("/result/outcome/optionId").and_then(Value::as_str).unwrap_or("none").to_string();
                    if switch {
                        mode = "code".into();
                        say(update(&s, json!({ "sessionUpdate": "config_option_update", "configOptions": options(&mode, &model) })));
                    }
                    let text = p["prompt"][0]["text"].as_str().unwrap_or("");
                    say(update(&json!("other"), json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "NOT MINE " } })));
                    let chunk = format!("{} mode={mode} model={model} perm={perm} prompt={text}", s.as_str().unwrap_or(""));
                    say(update(&s, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": chunk } })));
                    // OpenCode sends no usage_update for a model with no known context limit.
                    if std::env::var("FAKE_ACP_NO_LIMIT").is_err() {
                        say(update(&s, json!({ "sessionUpdate": "usage_update", "used": 10, "size": 100, "cost": { "amount": 0.3, "currency": "USD" } })));
                    }
                    let usage = json!({ "inputTokens": 7, "outputTokens": 3, "thoughtTokens": 2, "cachedReadTokens": 5, "totalTokens": 17 });
                    json!({ "stopReason": std::env::var("FAKE_ACP_STOP").unwrap_or_else(|_| "end_turn".into()), "usage": usage, "_meta": {} })
                }
                other => {
                    say(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("no {other}") } }));
                    continue;
                }
            };
            say(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        }
        std::process::exit(0);
    }

    fn fake_argv() -> Vec<String> {
        let exe = std::env::current_exe().unwrap().display().to_string();
        [exe.as_str(), "acp::tests::fake_agent", "--exact", "--nocapture", "--test-threads=1", "-q", FAKE].iter().map(|s| s.to_string()).collect()
    }

    fn opts(session: Option<&str>, model: Option<&str>) -> Opts {
        Opts { session: session.map(str::to_string), model: model.map(str::to_string), mode: None, cwd: std::env::temp_dir(), worktree: None, env: Vec::new(), argv: fake_argv() }
    }

    type Ran = (String, Result<(String, bool), String>, Option<f64>, bool);

    fn run(o: &Opts, prompt: &str, env: &[(String, String)]) -> Ran {
        run_with_context(o, prompt, env).0
    }

    fn run_with_context(o: &Opts, prompt: &str, env: &[(String, String)]) -> (Ran, Option<(u64, u64)>) {
        let mut c = Conn::start(&o.argv, env).unwrap();
        let mut session = o.session.clone().unwrap_or_default();
        let r = c.turn(o, prompt, &mut session);
        let (cost, guarded, context) = (c.cost, c.guarded, c.context);
        c.stop();
        ((session, r, cost, guarded), context)
    }

    #[test]
    fn a_turn_is_read_only_on_the_asked_model_and_resumes_without_history() {
        let ((session, r, cost, guarded), context) = run_with_context(&opts(None, Some("Two")), "hello", &[]);
        assert_eq!(context, Some((10, 100)), "usage_update used/size is the context fill");
        assert_eq!(session, "s1");
        assert_eq!(r.unwrap(), ("s1 mode=plan model=m2 perm=no prompt=hello".to_string(), false));
        assert!(guarded);
        assert_eq!(cost, Some(0.3));
        // Loading replays history; only the new turn's text, for this session, is the reply.
        let (session, r, _, _) = run(&opts(Some("s9"), None), "again", &[]);
        assert_eq!(session, "s9");
        assert_eq!(r.unwrap().0, "s9 mode=plan model=m1 perm=no prompt=again");
        // A model the agent does not offer is an error naming the ones it does.
        let err = run(&opts(None, Some("gpt-9")), "x", &[]).1.err().unwrap();
        assert!(err.contains("m1, m2"), "{err}");
        // An agent that leaves the picked mode during the turn is no longer read-only.
        let (_, r, _, guarded) = run(&opts(None, None), "x", &[("FAKE_ACP_SWITCH".into(), "1".into())]);
        assert!(r.is_ok() && !guarded);
        // A turn cut off before its end is an error, its partial text never posted.
        let (_, r, _, _) = run(&opts(None, None), "x", &[("FAKE_ACP_STOP".into(), "max_tokens".into())]);
        let (text, err) = r.unwrap();
        assert!(err && text == "the agent stopped (max_tokens) before finishing its answer", "{text}");
    }

    #[test]
    fn a_failed_preflight_refuses_before_the_agent_is_started() {
        let dir = std::env::temp_dir().join(format!("trio-acp-pre-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Trio's config names a server on a port nobody listens on.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let cfg = dir.join("local.json");
        std::fs::write(&cfg, json!({ "provider": { "trio-down": { "options": { "baseURL": format!("http://127.0.0.1:{closed}/v1") }, "models": { "m": {} } } } }).to_string()).unwrap();
        let mark = dir.join("started");
        let mut o = opts(None, Some("trio-down/m"));
        o.env = vec![("OPENCODE_CONFIG".into(), cfg.display().to_string()), ("FAKE_ACP_MARK".into(), mark.display().to_string())];
        let mut session = String::new();
        let (out, ..) = attempt(&o, "hi", &mut session);
        let err = out.unwrap_err();
        assert!(crate::usage::limit_stop(&err, chrono::Local::now()).is_some(), "out for now: {err}");
        // A started agent writes its mark within a moment (the control below shows it does).
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!mark.exists(), "the agent was never started");
        // The same agent with a model that needs no check does start.
        let mut ok = opts(None, None);
        ok.env = vec![("FAKE_ACP_MARK".into(), mark.display().to_string())];
        assert!(attempt(&ok, "hi", &mut String::new()).0.is_ok());
        assert!(mark.exists(), "the marker works");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_turn_without_a_context_limit_still_reports_its_tokens() {
        let o = opts(None, None);
        let mut c = Conn::start(&o.argv, &[("FAKE_ACP_NO_LIMIT".into(), "1".into())]).unwrap();
        let mut session = String::new();
        assert!(c.turn(&o, "hi", &mut session).is_ok());
        let (context, usage) = (c.context, c.usage.take());
        c.stop();
        assert_eq!(context, None, "no usage_update came");
        let mut v = json!({ "type": "result", "result": "done", "is_error": false, "session_id": session });
        add_usage(&mut v, context, usage.as_ref());
        let t = crate::usage::parse_output(&v.to_string(), None).tokens.expect("tokens reach the room");
        assert_eq!((t.input, t.output, t.cache_read, t.context, t.window), (Some(7), Some(5), Some(5), Some(12), None), "{v}");
        // With a usage_update, its fill and window win.
        let mut v = json!({ "type": "result", "result": "done", "is_error": false });
        add_usage(&mut v, Some((10, 100)), usage.as_ref());
        let t = crate::usage::parse_output(&v.to_string(), None).tokens.unwrap();
        assert_eq!((t.context, t.window, t.input), (Some(10), Some(100), Some(7)));
    }

    #[test]
    fn the_room_reads_acp_run_output_like_any_harness() {
        let ok = crate::usage::parse_output(r#"{"type":"result","result":"done","is_error":false,"session_id":"s1","total_cost_usd":0.25,"context_used":10,"context_window":100}"#, None);
        assert_eq!((ok.reply.as_deref(), ok.error, ok.cost), (Some("done"), false, Some(0.25)));
        assert_eq!(ok.tokens.as_ref().and_then(crate::usage::Tokens::fill), Some(10.0), "acp-run's context fill reaches the room");
        let bad = crate::usage::parse_output(r#"{"type":"result","result":"session/prompt: rate limit reached, resets at 5pm","is_error":true,"session_id":"s1"}"#, None);
        assert!(bad.error && bad.reply.is_none() && bad.error_text.contains("rate limit"));
    }

    #[test]
    fn turn_cost_is_the_growth_of_the_session_total() {
        let mut seen = serde_json::Map::new();
        assert_eq!(turn_cost(&mut seen, "s", 0.5), 0.5);
        assert!((turn_cost(&mut seen, "s", 0.75) - 0.25).abs() < 1e-9);
        assert_eq!(turn_cost(&mut seen, "t", 0.1), 0.1);
        // A total that went down (a new session under the same id) is charged as it stands.
        assert_eq!(turn_cost(&mut seen, "s", 0.2), 0.2);
        seen.insert("n".into(), json!(-5.0));
        assert_eq!(turn_cost(&mut seen, "n", 1.0), 1.0);
    }
}
