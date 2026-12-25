//! Tool servers (MCP) for the whole team: yours, the project's, those in the settings of Claude Code,
//! Codex, Antigravity and Cursor, and what your editor hands over. Trio passes them on and keeps no copy of any key.
//!
//! A server is a program somebody wrote, so none is used before you say yes to exactly that one: a
//! changed command, address or variable asks again. One that only reads gets none, for Trio cannot
//! tell which tools change something.

use super::hub::Hub;
use super::store;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Your own list, in the form everybody uses: `{"mcpServers": {"name": {"command": …}}}`.
pub const FILE: &str = "mcp.json";
const MOST: usize = 50;
static ONE: Mutex<()> = Mutex::new(());

#[derive(Serialize, Clone, Debug)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub from: &'static str,
    /// What runs, or where it is.
    pub what: String,
    pub on: bool,
    pub problem: Option<String>,
    #[serde(skip)]
    def: Value,
}

fn read(file: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(file) {
        Ok(t) if t.trim().is_empty() => Ok(Value::Null),
        Ok(t) => serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|e| format!("{} cannot be read: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

fn claude_file() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(crate::base::paths::home).map(|d| d.join(".claude.json"))
}

/// Codex's own list, in the words the others use.
fn codex() -> Result<Value, String> {
    let Some(file) = std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| crate::base::paths::home().map(|h| h.join(".codex"))).map(|d| d.join("config.toml")) else { return Ok(Value::Null) };
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    // The error of the reader would quote the line, and a key may stand in it.
    let all: Value = toml::from_str(&text).map_err(|_| format!("{} cannot be read", file.display()))?;
    let one = |d: &Value| {
        let mut d = d.clone();
        let mut heads = d["http_headers"].as_object().cloned().unwrap_or_default();
        heads.extend(d["env_http_headers"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), json!(format!("${{{}}}", v.as_str()?))))));
        if let Some(v) = d["bearer_token_env_var"].as_str() {
            heads.insert("Authorization".into(), json!(format!("Bearer ${{{v}}}")));
        }
        if d["url"].is_string() {
            d["headers"] = Value::Object(heads);
        }
        // Nothing but what every agent knows. Its own folder is one thing only Codex can give it.
        let folder = d["cwd"].is_string();
        if let Some(o) = d.as_object_mut() {
            o.retain(|k, _| ["command", "args", "env", "url", "headers"].contains(&k.as_str()));
            if folder { o.insert("folder".into(), json!(true)); }
        }
        d
    };
    Ok(Value::Object(all["mcp_servers"].as_object().into_iter().flatten().filter(|(_, d)| d["enabled"] != false).map(|(n, d)| (n.clone(), one(d))).collect()))
}

/// Where Antigravity keeps its list, and one for each plugin it has.
fn antigravity() -> Vec<PathBuf> {
    let Some(home) = crate::base::paths::home().map(|h| h.join(".gemini")) else { return Vec::new() };
    let mut plugins: Vec<PathBuf> = std::fs::read_dir(home.join("config").join("plugins")).into_iter().flatten().flatten().map(|d| d.path().join("mcp_config.json")).filter(|f| f.is_file()).collect();
    plugins.sort();
    [home.join("config").join("mcp_config.json"), home.join("antigravity").join("mcp_config.json")].into_iter().chain(plugins).collect()
}

/// The list an agent reads by itself, so that it does not get those servers twice.
fn itself(agent: &str) -> &'static str {
    match agent { super::claude::KEY => "claude", "codex-acp" => "codex", "antigravity-acp" => "antigravity", "cursor" => "cursor", _ => "" }
}

fn same_folder(a: &str, b: &str) -> bool {
    let f = |s: &str| { let s = s.replace('\\', "/"); let s = s.trim_end_matches('/'); if cfg!(windows) { s.to_lowercase() } else { s.to_string() } };
    f(a) == f(b)
}

/// `${NAME}` and `${NAME:-else}`, from the environment. Err: the name that is not set.
fn fill(s: &str) -> Result<String, String> {
    let (mut out, mut rest) = (String::new(), s);
    while let Some(i) = rest.find("${") {
        let Some(end) = rest[i..].find('}') else { break };
        let (name, other) = rest[i + 2..i + end].split_once(":-").map_or((&rest[i + 2..i + end], None), |(n, o)| (n, Some(o)));
        out += &rest[..i];
        match std::env::var(name).ok().filter(|v| !v.is_empty()).or(other.map(str::to_string)) {
            Some(v) => out += &v,
            None => return Err(name.to_string()),
        }
        rest = &rest[i + end + 1..];
    }
    Ok(out + rest)
}

fn pairs(v: &Value) -> Result<Vec<Value>, String> {
    let one = |v: &Value| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
    v.as_object().into_iter().flatten().map(|(k, v)| Ok(json!({ "name": k, "value": fill(&one(v))? }))).collect()
}

/// As ACP has it, ready to use.
fn ready(name: &str, def: &Value) -> Result<Value, String> {
    let unset = |n: String| format!("The variable {n} is not set");
    if let Some(url) = def["url"].as_str().or(def["serverUrl"].as_str()) {
        let url = fill(url).map_err(unset)?;
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Err("Its address is no web address".into());
        }
        let kind = if def["type"] == "sse" { "sse" } else { "http" };
        return Ok(json!({ "type": kind, "name": name, "url": url, "headers": pairs(&def["headers"]).map_err(unset)? }));
    }
    if def["folder"] == true {
        return Err("It has to start in a folder of its own, which only Codex can do".into());
    }
    let command = fill(def["command"].as_str().filter(|c| !c.trim().is_empty()).ok_or("It has no command and no address")?).map_err(unset)?;
    let program = if Path::new(&command).is_absolute() { Some(PathBuf::from(&command)).filter(|p| p.is_file()) } else { crate::agents::registry::which(&command) };
    let program = program.ok_or_else(|| format!("{command} was not found on this computer"))?;
    let args = def["args"].as_array().into_iter().flatten().map(|a| a.as_str().ok_or_else(|| "Its arguments are not text".to_string()).and_then(|a| fill(a).map_err(unset))).collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "name": name, "command": program, "args": args, "env": pairs(&def["env"]).map_err(unset)? }))
}

/// Every agent takes these names. Trio's own begins with "trio", and what begins so needs no question.
fn good_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 48 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !n.to_ascii_lowercase().starts_with("trio")
}

fn allowed() -> Result<BTreeSet<String>, String> {
    let v = read(&store::home()?.join("tools.json"))?;
    Ok(v["on"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect())
}

/// What could be used in this folder, and what is wrong with the lists themselves.
pub fn look(cwd: &str) -> Result<(Vec<Tool>, Vec<String>), String> {
    let (mut out, mut wrong): (Vec<Tool>, Vec<String>) = (Vec::new(), Vec::new());
    let on = allowed()?;
    let mut take = |from: &'static str, at: &str, all: &Value| {
        for (name, def) in all.as_object().into_iter().flatten().take(MOST) {
            let id = crate::base::sha::sha256_hex(format!("{from}\n{at}\n{name}\n{def}").as_bytes());
            let args: Vec<&str> = def["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let what = def["url"].as_str().or(def["serverUrl"].as_str()).map_or_else(|| format!("{} {}", def["command"].as_str().unwrap_or("?"), args.join(" ")), str::to_string);
            let problem = if !good_name(name) { Some("Rename it: letters, digits, - and _ only, and not trio…".into()) } else { ready(name, def).err() };
            out.push(Tool { on: on.contains(&id) && good_name(name), id, name: name.clone(), from, what: store::short(what.trim(), 300), problem, def: def.clone() });
        }
    };
    let mut from = |file: Option<PathBuf>| file.map_or(Value::Null, |f| read(&f).unwrap_or_else(|e| { wrong.push(e); Value::Null }));
    take("yours", "", &from(Some(store::home()?.join(FILE)))["mcpServers"]);
    if !cwd.is_empty() {
        take("project", cwd, &from(Some(Path::new(cwd).join(".mcp.json")))["mcpServers"]);
    }
    let claude = from(claude_file());
    take("claude", "", &claude["mcpServers"]);
    for (p, v) in claude["projects"].as_object().into_iter().flatten().filter(|(p, _)| same_folder(p, cwd)) {
        take("claude", p, &v["mcpServers"]);
    }
    for f in antigravity() {
        take("antigravity", &f.to_string_lossy(), &from(Some(f.clone()))["mcpServers"]);
    }
    take("cursor", "", &from(crate::base::paths::home().map(|h| h.join(".cursor").join("mcp.json")))["mcpServers"]);
    let codex = codex().unwrap_or_else(|e| { wrong.push(e); Value::Null });
    take("codex", "", &codex);
    Ok((out, wrong))
}

/// The same server from two places is used once; the first one counts.
fn chosen(cwd: &str, given: &[Value]) -> Vec<(Option<&'static str>, String, Value)> {
    let mut had = BTreeSet::new();
    let mut out = Vec::new();
    for g in given {
        let name = g["name"].as_str().unwrap_or("").to_string();
        if good_name(&name) && had.insert(name.to_lowercase()) {
            out.push((None, name, g.clone()));
        }
    }
    for t in look(cwd).map(|l| l.0).unwrap_or_default().into_iter().filter(|t| t.on && t.problem.is_none()) {
        if had.insert(t.name.to_lowercase()) {
            out.push((Some(t.from), t.name, t.def));
        }
    }
    out
}

/// For `agent`, over ACP. `given`: what the editor handed over, in that form already.
pub fn acp(agent: &str, cwd: &str, given: &[Value]) -> Vec<Value> {
    let own = itself(agent);
    chosen(cwd, given).into_iter().filter(|(from, ..)| *from != Some(own)).filter_map(|(from, name, def)| if from.is_none() { Some(def) } else { ready(&name, &def).ok() }).collect()
}

/// For Claude Code, which reads its own list and fills in variables itself: so no key is written down.
pub fn claude(cwd: &str, given: &[Value]) -> Map<String, Value> {
    let list = |v: &Value| -> Map<String, Value> { v.as_array().into_iter().flatten().filter_map(|e| Some((e["name"].as_str()?.to_string(), e["value"].clone()))).collect() };
    chosen(cwd, given).into_iter().filter(|(from, ..)| *from != Some(itself(super::claude::KEY))).map(|(from, name, mut d)| {
        if from.is_none() {
            d = if d["url"].is_string() { json!({ "type": d["type"].as_str().unwrap_or("http"), "url": d["url"], "headers": list(&d["headers"]) }) } else { json!({ "command": d["command"], "args": d["args"], "env": list(&d["env"]) }) };
        } else if let Some(url) = d["url"].as_str().or(d["serverUrl"].as_str()).map(str::to_string) {
            if !d["type"].is_string() {
                d["type"] = json!("http");
            }
            // Antigravity's name for it.
            d["url"] = json!(url);
            d.as_object_mut().map(|o| o.remove("serverUrl"));
        }
        (name, d)
    }).collect()
}

/// Start it the way an agent would, and count its tools. Only for one that is a program.
pub fn try_it(cwd: &str, id: &str) -> Result<String, String> {
    const LONG: Duration = Duration::from_secs(90);
    let t = look(cwd)?.0.into_iter().find(|t| t.id == id).ok_or("It changed. Look again.")?;
    if let Some(p) = t.problem {
        return Err(p);
    }
    let s = ready(&t.name, &t.def)?;
    let Some(program) = s["command"].as_str() else { return Err("Each agent connects to a web address itself, and may ask you to sign in there.".into()) };
    let mut c = crate::base::sys::command(program);
    c.args(s["args"].as_array().into_iter().flatten().filter_map(Value::as_str)).envs(s["env"].as_array().into_iter().flatten().filter_map(|e| Some((e["name"].as_str()?, e["value"].as_str()?))));
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if Path::new(cwd).is_dir() {
        c.current_dir(cwd);
    }
    let (mut child, tree) = crate::base::proctree::spawn_std(&mut c).map_err(|e| format!("It could not start: {e}"))?;
    let (mut to, from) = (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || BufReader::new(from).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok()).all(|m| tx.send(m).is_ok()));
    let until = Instant::now() + LONG;
    let mut ask = |id: u64, method: &str, params: Value| -> Result<Value, String> {
        writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).map_err(|_| "It stopped right away")?;
        loop {
            let m = rx.recv_timeout(until.saturating_duration_since(Instant::now())).map_err(|e| if e == std::sync::mpsc::RecvTimeoutError::Timeout { format!("It did not answer in {} s", LONG.as_secs()) } else { "It stopped before it answered".to_string() })?;
            if m["id"] == id {
                if method == "initialize" {
                    let _ = writeln!(to, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
                }
                return if m["error"].is_object() { Err(store::short(m["error"]["message"].as_str().unwrap_or("It answered with an error"), 200)) } else { Ok(m["result"].clone()) };
            }
        }
    };
    let r = ask(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "trio", "version": env!("CARGO_PKG_VERSION") } })).and_then(|_| ask(2, "tools/list", json!({})));
    drop(ask);
    drop(tree);
    let _ = child.kill();
    let _ = child.wait();
    let n = r?["tools"].as_array().map_or(0, Vec::len);
    Ok(format!("Works: {n} tool{}", if n == 1 { "" } else { "s" }))
}

impl Hub {
    /// Use a server in every chat where it is offered, or stop using it. Holds from each agent's next turn on.
    pub fn use_tool(&self, cwd: &str, id: &str, on: bool) -> Result<(), String> {
        let t = look(cwd)?.0.into_iter().find(|t| t.id == id).ok_or("It changed. Look again.")?;
        if on && !good_name(&t.name) {
            return Err(t.problem.unwrap_or_default());
        }
        {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let mut all = allowed()?;
            if on { all.insert(t.id) } else { all.remove(&t.id) };
            let dir = store::home()?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            crate::base::sys::write_atomic(&dir.join("tools.json"), json!({ "on": all }).to_string().as_bytes()).map_err(|e| e.to_string())?;
        }
        let mut idle = Vec::new();
        for d in self.lock().rooms.values_mut().flat_map(|r| r.desks.values_mut()) {
            d.renew |= d.working;
            if !d.working {
                idle.extend(d.agent.take());
            }
        }
        idle.iter().for_each(|a| a.stop());
        Ok(())
    }

    /// What the editor hands to a chat. Kept in memory only: it can hold keys.
    pub(super) fn hand(&self, chat: &str, servers: &Value) {
        let all: Vec<Value> = servers.as_array().into_iter().flatten().take(MOST).filter(|s| s["name"].is_string()).cloned().collect();
        let mut i = self.lock();
        if all.is_empty() { i.given.remove(chat); } else { i.given.insert(chat.into(), all); }
    }

    pub(super) fn handed(&self, chat: &str) -> Vec<Value> {
        self.lock().given.get(chat).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_filled_in_or_named() {
        assert_eq!(fill("a ${TRIO_NOT_SET:-b} c ${"), Ok("a b c ${".into()));
        assert_eq!(fill("${TRIO_NOT_SET}"), Err("TRIO_NOT_SET".into()));
        assert_eq!(fill("é${TRIO_NOT_SET:-}ü"), Ok("éü".into()));
    }

    #[test]
    fn nothing_can_pass_for_trio() {
        for bad in ["trio", "Trio", "trio__give", "TRIO-x", "", "a b", "a.b", "é"] {
            assert!(!good_name(bad), "{bad}");
        }
        assert!(good_name("context7") && good_name("my-db_2"));
    }

    #[test]
    fn a_server_that_cannot_run_says_why() {
        for (def, why) in [(json!({}), "no command"), (json!({ "command": 5 }), "no command"), (json!({ "command": "no-such-program-xyz" }), "not found"), (json!({ "url": "file:///x" }), "no web address"), (json!({ "url": "https://x/${TRIO_NOT_SET}" }), "TRIO_NOT_SET"), (json!("x"), "no command")] {
            assert!(ready("x", &def).unwrap_err().contains(why), "{def}");
        }
        assert_eq!(ready("x", &json!({ "url": "https://x", "headers": { "A": "b" } })).unwrap(), json!({ "type": "http", "name": "x", "url": "https://x", "headers": [{ "name": "A", "value": "b" }] }));
    }
}
