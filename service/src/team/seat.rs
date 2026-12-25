//! The agent in a seat, started on its first message: a process that speaks ACP (here), or Claude
//! Code in a terminal (`claude`).

use super::claude::{self, Claude};
use super::{choose, modes, setup};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Setup can include a download.
const SETUP: Duration = Duration::from_secs(300);

/// What the agent sends besides answers. Both are called on its reader thread, in order.
pub trait Ears: Send + Sync {
    fn update(&self, update: &Value);
    /// A question for the person. Its answer goes to `Agent::reply`.
    fn permission(&self, id: Value, params: &Value);
    /// That question was answered somewhere else.
    fn settled(&self, _id: &Value, _ok: bool) {}
    /// The person wrote to the agent in its own window. `fresh`: a turn started with it.
    /// The person typed this in the agent's own window. Answers whether that began a turn here.
    fn typed(&self, _text: &str, _fresh: bool) -> bool {
        false
    }
    /// Something the person should know.
    fn note(&self, _text: &str) {}
}

pub trait Agent: Send + Sync {
    /// Continue `earlier` when the agent can, else open a new session.
    fn session(self: Arc<Self>, earlier: Option<&str>, tools: Value, wanted: Option<&str>) -> Result<Session, String>;
    /// One turn. Returns why it ended.
    fn prompt(&self, session: &str, text: &str) -> Result<String, String>;
    fn cancel(&self, session: &str);
    fn reply(&self, id: &Value, outcome: Value);
    fn alive(&self) -> bool;
    fn stop(&self);
    /// The person already started the turn that `prompt` is about to be called for.
    fn begun(&self) -> bool {
        false
    }
    /// Somebody has its window open.
    fn watched(&self) -> bool {
        false
    }
    fn terminal(self: Arc<Self>) -> Option<Arc<Claude>> {
        None
    }
    /// The session it is on now, when that can change.
    fn now_on(&self) -> Option<String> {
        None
    }
}

/// Start `key` and open a session, without a message: that costs nothing, and tells whether it is
/// installed and signed in.
pub fn check(key: &str) -> Result<(), String> {
    struct Deaf;
    impl Ears for Deaf {
        fn update(&self, _: &Value) {}
        fn permission(&self, _: Value, _: &Value) {}
    }
    if key == claude::KEY {
        claude::program().ok_or("Claude Code is not installed on this computer")?;
        return if setup::signed_in() {
            Ok(())
        } else {
            Err("Claude Code is not signed in. Run `claude` in a terminal once and sign in there.".into())
        };
    }
    // An empty folder: nothing of a project is read.
    let dir = super::store::home()?.join("check");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let a = Acp::start(key, &Place { chat: "", seat: "", cwd: &dir.display().to_string(), mode: modes::READ }, Arc::new(Deaf))?;
    let r = a.greet().and_then(|()| a.call("session/new", json!({ "cwd": a.cwd, "mcpServers": [] }), Some(SETUP))).map(|_| ());
    a.stop();
    r
}

/// Who sits where: what an agent needs to know to start.
pub struct Place<'a> {
    pub chat: &'a str,
    pub seat: &'a str,
    pub cwd: &'a str,
    pub mode: &'a str,
}

/// The agent `key` names, ready to open a session.
pub fn start(key: &str, at: &Place, ears: Arc<dyn Ears>) -> Result<Arc<dyn Agent>, String> {
    if key == claude::KEY {
        return Ok(Claude::new(at.cwd, at.chat, at.seat, at.mode, ears));
    }
    Ok(Acp::start(key, at, ears)?)
}

pub struct Acp {
    cwd: String,
    mode: String,
    /// It got its mode when it was started.
    told: bool,
    out: Sender<String>,
    waiting: Mutex<Option<HashMap<u64, Sender<Value>>>>,
    next: AtomicU64,
    tree: Mutex<crate::base::proctree::Tree>,
    said: Arc<Mutex<String>>,
    name: String,
    can: Mutex<Value>,
}

pub struct Session {
    pub id: String,
    /// False when the earlier session could not be continued.
    pub continued: bool,
    pub model: Option<String>,
    /// Said when Trio moved it off a metered model.
    pub moved: Option<String>,
    /// The agent's own name for the mode it is in. None: it has no such setting.
    pub own: Option<String>,
}

impl Acp {
    fn start(key: &str, at: &Place, ears: Arc<dyn Ears>) -> Result<Arc<Self>, String> {
        let s = choose::start(key)?;
        let name = choose::name(key);
        let mut c = crate::base::sys::command(&s.program);
        let program = s.program.display().to_string();
        let words: Vec<&str> = std::iter::once(program.as_str()).chain(s.args.iter().map(String::as_str)).collect();
        let mode = modes::environment(&words, at.mode);
        let told = mode.is_some();
        c.args(&s.args).envs(s.env).envs(mode).current_dir(at.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for k in setup::left_out(setup::variables()) {
            c.env_remove(k);
        }
        let (mut child, tree) = crate::base::proctree::spawn_std(&mut c).map_err(|e| format!("{name} could not start: {e}"))?;
        let (mut stdin, stdout, stderr) =
            (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
        let (out, lines) = channel::<String>();
        std::thread::spawn(move || {
            for l in lines {
                if stdin.write_all(l.as_bytes()).and_then(|()| stdin.write_all(b"\n")).and_then(|()| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        let said = Arc::new(Mutex::new(String::new()));
        let keep = said.clone();
        std::thread::spawn(move || {
            for l in lines_of(stderr).filter(|l| !l.trim().is_empty()) {
                *keep.lock().unwrap() = l;
            }
        });
        let agent = Arc::new(Self {
            cwd: at.cwd.into(),
            mode: at.mode.into(),
            told,
            out,
            waiting: Mutex::new(Some(HashMap::new())),
            next: AtomicU64::new(1),
            tree: Mutex::new(tree),
            said,
            name,
            can: Mutex::new(Value::Null),
        });
        let me = agent.clone();
        std::thread::spawn(move || {
            for l in lines_of(stdout) {
                if let Ok(m) = serde_json::from_str::<Value>(&l) {
                    me.heard(m, &*ears);
                }
            }
            // Dropping the senders wakes everyone who still waits for an answer.
            me.waiting.lock().unwrap().take();
            let _ = child.wait();
        });
        Ok(agent)
    }

    /// The first words with it. Apart from starting it, so that Stop reaches it meanwhile.
    fn greet(&self) -> Result<(), String> {
        if !self.can.lock().unwrap().is_null() {
            return Ok(());
        }
        let init = self
            .call(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
                    "clientInfo": { "name": "trio", "title": "Trio", "version": env!("CARGO_PKG_VERSION") },
                }),
                Some(SETUP),
            )
            .inspect_err(|_| self.stop())?;
        *self.can.lock().unwrap() = init["agentCapabilities"].clone();
        Ok(())
    }

    fn heard(&self, m: Value, ears: &dyn Ears) {
        let method = m.get("method").and_then(Value::as_str);
        match (method, m.get("id")) {
            (None, Some(id)) => {
                let to = id.as_u64().and_then(|id| self.waiting.lock().unwrap().as_mut()?.remove(&id));
                if let Some(to) = to {
                    let _ = to.send(m);
                }
            }
            (Some("session/update"), _) => ears.update(&m["params"]["update"]),
            (Some("session/request_permission"), Some(id)) => ears.permission(id.clone(), &m["params"]),
            (Some(other), Some(id)) => self.send(
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Trio does not offer {other}") } }),
            ),
            _ => {}
        }
    }

    fn send(&self, m: Value) {
        let _ = self.out.send(m.to_string());
    }

    fn gone(&self) -> String {
        let last = self.said.lock().unwrap().clone();
        if last.is_empty() {
            format!("{} stopped", self.name)
        } else {
            format!("{} stopped: {}", self.name, super::store::short(&last, 300))
        }
    }

    fn ask(&self, method: &str, params: Value) -> Result<Receiver<Value>, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        self.waiting.lock().unwrap().as_mut().ok_or_else(|| self.gone())?.insert(id, tx);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        Ok(rx)
    }

    fn call(&self, method: &str, params: Value, wait: Option<Duration>) -> Result<Value, String> {
        let rx = self.ask(method, params)?;
        let m = match wait {
            Some(w) => rx.recv_timeout(w).map_err(|e| {
                if e == RecvTimeoutError::Timeout { format!("{} did not answer in {} s", self.name, w.as_secs()) } else { self.gone() }
            })?,
            None => rx.recv().map_err(|_| self.gone())?,
        };
        match m.get("error") {
            None => Ok(m["result"].clone()),
            Some(e) if e["code"] == -32000 => {
                Err(format!("{} is not signed in. Open it once in Air or in its own app and sign in there.", self.name))
            }
            Some(e) => {
                let detail = e["data"].as_str().or_else(|| e["data"]["message"].as_str()).or_else(|| e["data"]["details"].as_str());
                Err(format!("{}: {}", self.name, detail.or_else(|| e["message"].as_str()).unwrap_or("an unknown problem")))
            }
        }
    }

    fn open(&self, earlier: Option<&str>, tools: &Value, wanted: Option<&str>) -> Result<Session, String> {
        let cwd = &self.cwd;
        let can = self.can.lock().unwrap().clone();
        // Every agent can start a program; a web address only some can use.
        let (mut tools, cannot): (Vec<Value>, Vec<Value>) = tools
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .partition(|t| t["type"].as_str().is_none_or(|k| k == "stdio" || can["mcpCapabilities"][k] == true));
        let mut without = (!cannot.is_empty()).then(|| {
            format!(
                "{} cannot use {}: it takes no tool servers at a web address.",
                self.name,
                cannot.iter().filter_map(|t| t["name"].as_str()).collect::<Vec<_>>().join(", ")
            )
        });
        let mut got = None;
        if let Some(id) = earlier {
            let resume = can["sessionCapabilities"].get("resume").is_some_and(|r| !r.is_null());
            // `session/load` would replay everything into the record a second time, so only resume is used.
            if resume && let Ok(r) = self.call("session/resume", json!({ "sessionId": id, "cwd": cwd, "mcpServers": tools }), Some(SETUP)) {
                got = Some((id.to_string(), r, true));
            }
        }
        let (id, info, continued) = match got {
            Some(g) => g,
            None => {
                let mut r = self.call("session/new", json!({ "cwd": cwd, "mcpServers": tools }), Some(SETUP));
                // A tool server that does not work must not keep the agent from working.
                if let Err(e) = &r
                    && tools.len() > 1
                    && self.alive()
                    && !e.contains("is not signed in")
                {
                    let why = format!("{} did not start with your tool servers, so it goes on without them. {e}", self.name);
                    tools.truncate(1);
                    r = self.call("session/new", json!({ "cwd": cwd, "mcpServers": tools }), Some(SETUP));
                    without = Some(why);
                }
                let r = r?;
                (r["sessionId"].as_str().ok_or_else(|| format!("{} opened no session", self.name))?.to_string(), r, false)
            }
        };
        let (model, moved) = self.settle_model(&id, &info, wanted)?;
        let moved = moved.into_iter().chain(without).reduce(|a, b| format!("{a}\n{b}"));
        let own = self.settle_mode(&id, &info)?;
        // An agent that cannot be told to only read may change files without asking anybody.
        if self.mode == modes::READ && own.is_none() && !self.told {
            return Err(format!(
                "{} has no read-only setting, so Trio cannot keep it from changing files. Set it to Ask, or pick another agent.",
                self.name
            ));
        }
        Ok(Session { id, continued, model, moved, own })
    }

    /// Put the session on the mode the seat has, in the agent's own words.
    fn settle_mode(&self, session: &str, info: &Value) -> Result<Option<String>, String> {
        let option = info["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == "mode" || o["id"] == "mode");
        let (now, all) = match option {
            Some(o) => (o["currentValue"].as_str(), choices(&o["options"])),
            None => (
                info["modes"]["currentModeId"].as_str(),
                info["modes"]["availableModes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m["id"].as_str().map(str::to_string))
                    .collect(),
            ),
        };
        let Some(to) = modes::pick(&self.mode, &all) else { return Ok(None) };
        if now != Some(to) {
            match option {
                Some(o) => {
                    self.call("session/set_config_option", json!({ "sessionId": session, "configId": o["id"], "value": to }), Some(SETUP))?
                }
                None => self.call("session/set_mode", json!({ "sessionId": session, "modeId": to }), Some(SETUP))?,
            };
        }
        Ok(Some(to.to_string()))
    }

    /// Put the session on the model the person picked. With none picked, keep the agent's own
    /// default, but never a metered one: those are only used when somebody asks for them.
    fn settle_model(&self, session: &str, info: &Value, wanted: Option<&str>) -> Result<(Option<String>, Option<String>), String> {
        let option = info["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == "model" || o["id"] == "model");
        let (now, all): (Option<String>, Vec<String>) = match option {
            Some(o) => (o["currentValue"].as_str().map(str::to_string), choices(&o["options"])),
            None => (
                info["models"]["currentModelId"].as_str().map(str::to_string),
                info["models"]["availableModels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m["modelId"].as_str().map(str::to_string))
                    .collect(),
            ),
        };
        let Some(now) = now else { return Ok((None, None)) };
        let metered = |m: &str| crate::agents::metered::family(m).is_some();
        let to = match wanted {
            Some(w) if w == now => return Ok((Some(now), None)),
            Some(w) => w.to_string(),
            None if !metered(&now) => return Ok((Some(now), None)),
            None => all
                .iter()
                .find(|m| !metered(m))
                .cloned()
                .ok_or_else(|| format!("{} only offers {now}, a metered model. Pick a model for it first.", self.name))?,
        };
        match option {
            Some(o) => {
                self.call("session/set_config_option", json!({ "sessionId": session, "configId": o["id"], "value": to }), Some(SETUP))?
            }
            None => self.call("session/set_model", json!({ "sessionId": session, "modelId": to }), Some(SETUP))?,
        };
        let moved = wanted.is_none().then(|| format!("Using {to} instead of {now}, which is a metered model."));
        Ok((Some(to), moved))
    }
}

impl Agent for Acp {
    fn session(self: Arc<Self>, earlier: Option<&str>, tools: Value, wanted: Option<&str>) -> Result<Session, String> {
        self.greet()?;
        self.open(earlier, &tools, wanted)
    }

    fn prompt(&self, session: &str, text: &str) -> Result<String, String> {
        let r = self.call("session/prompt", json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] }), None)?;
        Ok(r["stopReason"].as_str().unwrap_or("end_turn").to_string())
    }

    fn cancel(&self, session: &str) {
        self.send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } }));
    }

    fn reply(&self, id: &Value, outcome: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } }));
    }

    fn alive(&self) -> bool {
        self.waiting.lock().unwrap().is_some()
    }

    fn stop(&self) {
        self.tree.lock().unwrap().kill();
        // It counts as gone at once, and nobody waits for its answers any more.
        self.waiting.lock().unwrap().take();
    }
}

/// Line by line. A letter that is no proper text does not end it.
fn lines_of(r: impl std::io::Read) -> impl Iterator<Item = String> {
    BufReader::new(r).split(b'\n').map_while(Result::ok).map(|l| String::from_utf8_lossy(&l).into_owned())
}

/// The values of a select option, whose choices can be in groups.
fn choices(options: &Value) -> Vec<String> {
    options
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|o| match o["options"].as_array() {
            Some(_) => choices(&o["options"]),
            None => o["value"].as_str().map(str::to_string).into_iter().collect(),
        })
        .collect()
}
