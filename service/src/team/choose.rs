//! Which agents can take a seat: the ones you added to your JetBrains IDE (`~/.jetbrains/acp.json`)
//! and the ones in the ACP registry, and how each is started.
//!
//! Agents are set up the way Air does it: each version in a folder of its own, marked when it is
//! complete, npm packages started by Node directly, archives checked against the registry's sum.
//! Air's own finished copy is used when there is one, so nothing is downloaded twice; then what is
//! installed on this machine; else Trio sets up a copy in `~/.trio/agents` on first use.

use crate::team::claude;
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
pub struct Choice {
    /// `own:<name>` for one of yours, else the registry id.
    pub key: String,
    pub name: String,
    pub ready: bool,
    /// Already on this machine: listed first.
    pub here: bool,
    pub note: String,
}

pub struct Start {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

const CLAUDE: &str = "claude-acp";
const CLAUDE_KEY: &str = "ANTHROPIC_API_KEY";
/// Anthropic allows its subscriptions in its own apps only, so Air and Trio need a key here.
const CLAUDE_NOTE: &str =
    "needs an Anthropic API key (ANTHROPIC_API_KEY) here. With a Claude subscription, use Claude Code in its terminal";

fn own() -> Vec<(String, Value)> {
    let read = || -> Option<Value> {
        serde_json::from_str(&std::fs::read_to_string(crate::base::paths::home()?.join(".jetbrains").join("acp.json")).ok()?).ok()
    };
    let all = read().and_then(|v| v.get("agent_servers").and_then(Value::as_object).cloned()).unwrap_or_default();
    // Trio cannot sit in its own chat, and its test probe is no agent.
    all.into_iter().filter(|(k, _)| !k.to_ascii_lowercase().starts_with("trio")).collect()
}

/// Where JetBrains IDEs keep the agents Air downloaded, newest IDE first.
fn air_dirs() -> Vec<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        crate::base::paths::home().map(|h| h.join("Library/Caches"))
    } else {
        crate::base::paths::home().map(|h| h.join(".cache"))
    };
    let Some(all) = base.and_then(|b| std::fs::read_dir(b.join("JetBrains")).ok()) else { return Vec::new() };
    let mut out: Vec<PathBuf> = all.flatten().map(|d| d.path().join("acp-agents")).filter(|p| p.is_dir()).collect();
    out.sort();
    out.reverse();
    out
}

/// A complete copy of `id` at `version`: Trio's own or Air's.
fn copy(id: &str, version: &str) -> Option<PathBuf> {
    if !plain(id) || !plain(version) {
        return None;
    }
    ours().into_iter().chain(air_dirs()).map(|d| d.join(id).join(version)).find(|d| d.join(".installed").is_file())
}

/// `p` when it really is in `dir`, also through links.
fn inside(dir: &Path, p: PathBuf) -> Option<PathBuf> {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    real(&p)?.starts_with(real(dir)?).then_some(p)
}

/// The script an npm package in `dir` runs as.
fn npm_script(dir: &Path, spec: &str) -> Option<PathBuf> {
    let name = match spec.rfind('@') {
        Some(i) if i > 0 => &spec[..i],
        _ => spec,
    };
    let root = name.split('/').fold(dir.join("node_modules"), |d, p| d.join(p));
    let package: Value = serde_json::from_str(&std::fs::read_to_string(root.join("package.json")).ok()?).ok()?;
    let bin = &package["bin"];
    let last = name.rsplit('/').next()?;
    let script = bin.as_str().or_else(|| bin[last].as_str()).or_else(|| bin.as_object()?.values().next()?.as_str())?;
    inside(dir, root.join(script)).filter(|p| p.is_file())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect()
}
fn pairs(v: &Value) -> Vec<(String, String)> {
    v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()
}

fn ours() -> Option<PathBuf> {
    Some(crate::base::paths::trio_home()?.join("agents"))
}

fn plain(name: &str) -> bool {
    !name.is_empty() && name != "." && !name.contains("..") && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
}

fn run(c: &mut std::process::Command, what: &str) -> Result<(), String> {
    let out = c.stdin(std::process::Stdio::null()).output().map_err(|e| format!("{what}: {e}"))?;
    let said = String::from_utf8_lossy(&out.stderr);
    if out.status.success() { Ok(()) } else { Err(format!("{what}: {}", crate::team::store::short(&said, 300))) }
}

/// Set up a copy of a registry agent. It counts only once the marker is written.
fn install(e: &Value) -> Result<(), String> {
    let (id, version) = (e["id"].as_str().unwrap_or(""), e["version"].as_str().unwrap_or(""));
    if !plain(id) || !plain(version) {
        return Err(format!("{id:?} {version:?} is not a name Trio can use"));
    }
    let dir = ours().ok_or("no home folder")?.join(id).join(version);
    let _one = crate::base::oslock::hold(&dir.with_extension("lock"), std::time::Duration::from_secs(290))?;
    if dir.join(".installed").is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = e["name"].as_str().unwrap_or(id);
    if let Some(spec) = e["distribution"]["npx"]["package"].as_str() {
        if spec.starts_with('-') || spec.contains(char::is_whitespace) {
            return Err(format!("{spec:?} is not a package name"));
        }
        std::fs::write(dir.join("package.json"), r#"{"name":"acp-agent","version":"0.0.0","private":true}"#).map_err(|e| e.to_string())?;
        // Node runs npm's own script, as Trio does for npx: no .cmd in between.
        let (node, cli) = crate::agents::registry::program("npx")
            .and_then(|(n, a)| Some((n, PathBuf::from(a.first()?).with_file_name("npm-cli.js"))))
            .filter(|(_, c)| c.is_file())
            .map_or_else(
                || crate::agents::registry::which("npm").map(|n| (n, None)).ok_or("Install Node.js first"),
                |(n, c)| Ok((n, Some(c))),
            )?;
        run(
            crate::base::sys::hidden(node)
                .args(cli)
                .args(["install", "--no-audit", "--no-fund", "--loglevel=error", "--", spec])
                .current_dir(&dir),
            &format!("{name} could not be installed"),
        )?;
    } else {
        let t = &e["distribution"]["binary"][crate::agents::registry::platform()];
        let url = t["archive"]
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .ok_or_else(|| format!("{name} has no version for this computer"))?;
        let file = dir.join(url.rsplit('/').next().filter(|n| plain(n)).unwrap_or("download"));
        run(
            crate::base::sys::hidden("curl").args(["-q", "-fsSL", "--proto", "=https", "-m", "280", "-o"]).arg(&file).arg(url),
            &format!("{name} could not be downloaded"),
        )?;
        if let Some(sum) = t["sha256"].as_str() {
            let got = crate::base::sha::sha256_hex(&std::fs::read(&file).map_err(|e| e.to_string())?);
            if !got.eq_ignore_ascii_case(sum) {
                let _ = std::fs::remove_file(&file);
                return Err(format!("{name}: the download does not match the registry's checksum, so it was thrown away"));
            }
        }
        if [".zip", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2"].iter().any(|x| url.ends_with(x)) {
            // Windows' own tar opens zip files too.
            let tar = std::env::var_os("SystemRoot")
                .map(|r| PathBuf::from(r).join("System32").join("tar.exe"))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| "tar".into());
            // Linux' tar does not open them.
            let unzip = cfg!(target_os = "linux") && url.ends_with(".zip");
            let mut c = if unzip { crate::base::sys::hidden("unzip") } else { crate::base::sys::hidden(tar) };
            if unzip {
                c.args(["-q", "-o"]).arg(&file).arg("-d").arg(&dir)
            } else {
                c.arg("-xf").arg(&file).arg("-C").arg(&dir)
            };
            run(&mut c, &format!("{name} could not be unpacked"))?;
            let _ = std::fs::remove_file(&file);
        }
        #[cfg(unix)]
        if let Some(cmd) = t["cmd"].as_str().filter(|c| inside(&dir, dir.join(c.trim_start_matches("./"))).is_some()) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir.join(cmd.trim_start_matches("./")), std::fs::Permissions::from_mode(0o755));
        }
    }
    std::fs::write(dir.join(".installed"), "").map_err(|e| e.to_string())?;
    from_copy(e).map(|_| ()).ok_or_else(|| {
        let _ = std::fs::remove_file(dir.join(".installed"));
        format!("{name} was set up, but its program is not where the registry says")
    })
}

fn from_copy(e: &Value) -> Option<Start> {
    let dist = &e["distribution"];
    let dir = copy(e["id"].as_str()?, e["version"].as_str()?)?;
    if let Some(spec) = dist["npx"]["package"].as_str() {
        let mut args = vec![npm_script(&dir, spec)?.display().to_string()];
        args.extend(strings(&dist["npx"]["args"]));
        return Some(Start { program: crate::agents::registry::which("node")?, args, env: pairs(&dist["npx"]["env"]) });
    }
    let t = &dist["binary"][crate::agents::registry::platform()];
    let program = inside(&dir, dir.join(t["cmd"].as_str()?.trim_start_matches("./")))?;
    program.is_file().then(|| Start { program, args: strings(&t["args"]), env: pairs(&t["env"]) })
}

fn registry() -> Vec<Value> {
    crate::agents::registry::cached_registry().ok().and_then(|r| r["agents"].as_array().cloned()).unwrap_or_default()
}

/// What was found last, for a moment: looking takes seconds, and every chat asks.
static FOUND: std::sync::Mutex<Option<(std::time::Instant, Vec<Choice>)>> = std::sync::Mutex::new(None);

pub fn agents() -> Vec<Choice> {
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, all)) = found.as_ref()
        && at.elapsed() < std::time::Duration::from_secs(20)
    {
        return all.clone();
    }
    let all = find();
    *found = Some((std::time::Instant::now(), all.clone()));
    all
}

/// Look anew the next time: something was installed, or you asked.
pub fn forget() {
    *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn find() -> Vec<Choice> {
    let key = std::env::var_os(CLAUDE_KEY).is_some();
    let mut out: Vec<Choice> = own()
        .into_iter()
        .map(|(name, _)| Choice { key: format!("own:{name}"), name, ready: true, here: true, note: "yours, from Air".into() })
        .collect();
    let installed = crate::agents::installed::installed().unwrap_or_default();
    let has = |tool: &str| crate::agents::registry::which(tool).is_some();
    let (npx, uvx) = (has("npx"), has("uvx"));
    let mut rest = Vec::new();
    let here = claude::program().is_some();
    // Claude Code takes the key before the sign-in, and that is billed by use.
    let note = if here && key {
        "in a terminal; ANTHROPIC_API_KEY is set, so it bills that key"
    } else if here {
        "in a terminal, with your own sign-in"
    } else {
        "install Claude Code first"
    };
    rest.push(Choice { key: claude::KEY.into(), name: claude::NAME.into(), ready: here, here, note: note.into() });
    for e in registry() {
        let (Some(id), dist) = (e["id"].as_str(), &e["distribution"]) else { continue };
        let name = e["name"].as_str().unwrap_or(id).to_string();
        let here = e["version"].as_str().is_some_and(|v| copy(id, v).is_some()) || installed.iter().any(|f| f.id == id);
        // Without a key of the person's own, Claude is only there in its terminal.
        if id == CLAUDE && !key {
            continue;
        }
        let (ready, note) = if here {
            (true, "on this machine".into())
        } else if dist.get("npx").is_some() {
            if npx { (true, "downloads on first use".into()) } else { (false, "needs Node.js".into()) }
        } else if dist.get("uvx").is_some() {
            if uvx { (true, "downloads on first use".into()) } else { (false, "needs uv".into()) }
        } else if dist["binary"].get(crate::agents::registry::platform()).is_none() {
            (false, "no version for this computer".into())
        } else {
            let sum = dist["binary"][crate::agents::registry::platform()]["sha256"].is_string();
            (true, if sum { "downloads on first use" } else { "downloads on first use, without a checksum" }.into())
        };
        rest.push(Choice { key: id.to_string(), name, ready, here, note });
    }
    rest.sort_by_key(|c| (!c.ready, !c.here, c.name.to_ascii_lowercase()));
    out.extend(rest);
    out
}

/// The agent a new chat's lead gets when nobody chose one: yours, else one on this machine.
pub fn first() -> Result<String, String> {
    agents()
        .into_iter()
        .find(|a| a.ready && a.here)
        .map(|a| a.key)
        .ok_or_else(|| "No agent is ready on this computer. Add one in Air first.".into())
}

pub fn name(key: &str) -> String {
    if key == claude::KEY {
        return claude::NAME.into();
    }
    key.strip_prefix("own:")
        .map(str::to_string)
        .or_else(|| registry().iter().find(|e| e["id"] == key).and_then(|e| e["name"].as_str().map(str::to_string)))
        .unwrap_or_else(|| key.to_string())
}

/// How to start `key`. Its variables can hold secrets: never print or save them.
pub fn start(key: &str) -> Result<Start, String> {
    if let Some(name) = key.strip_prefix("own:") {
        let (_, e) = own().into_iter().find(|(n, _)| n == name).ok_or_else(|| format!("{name} is no longer in your agents in Air"))?;
        let command = e["command"].as_str().ok_or_else(|| format!("{name} has no command"))?;
        let program = crate::agents::registry::which(command).ok_or_else(|| format!("{command} was not found"))?;
        return Ok(Start { program, args: strings(&e["args"]), env: pairs(&e["env"]) });
    }
    if key == CLAUDE && std::env::var_os(CLAUDE_KEY).is_none() {
        return Err(format!("Claude {CLAUDE_NOTE}"));
    }
    if let Some(e) = registry().iter().find(|e| e["id"] == key) {
        if let Some(s) = from_copy(e) {
            return Ok(s);
        }
        if let Some(f) = crate::agents::installed::installed().unwrap_or_default().into_iter().find(|f| f.id == key) {
            return Ok(Start { program: f.path, args: f.argv.into_iter().skip(1).collect(), env: Vec::new() });
        }
        if e["distribution"].get("uvx").is_none() {
            install(e)?;
            forget();
            return from_copy(e).ok_or_else(|| format!("{} could not be started", name(key)));
        }
    }
    let l = crate::agents::registry::launch(key)?;
    let (program, mut args) = crate::agents::registry::program(&l.argv[0]).ok_or_else(|| format!("{} was not found", l.argv[0]))?;
    args.extend(l.argv.into_iter().skip(1));
    Ok(Start { program, args, env: l.env })
}
