//! Finding ACP agents: the registry, launch commands and installed adapters.

use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

pub(crate) fn program(name: &str) -> Option<(PathBuf, Vec<String>)> {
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
        Launch { argv: crate::base::text::split_argv(agent)?, env: Vec::new() }
    } else {
        let registry = match registry() {
            Ok(r) => r,
            // Offline or no curl: a one-word command on PATH still works.
            Err(_) if which(agent).is_some() => json!({ "agents": [] }),
            Err(e) => return Err(e),
        };
        match registry
            .get("agents")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(agent)))
        {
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

pub(super) fn from_entry(entry: &Value) -> Result<Launch, String> {
    let id = entry.get("id").and_then(Value::as_str).unwrap_or("agent");
    let dist = entry.get("distribution").ok_or_else(|| format!("{id}: no distribution"))?;
    let args = |d: &Value| -> Vec<String> {
        d.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect()
    };
    let env = |d: &Value| -> Vec<(String, String)> {
        d.get("env")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect()
    };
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
            return Err(format!(
                "{id} is a download: install it ({home}) so `{stem}` is on PATH, or give its command with --agent \"<command> <args>\""
            ));
        }
        let mut argv = vec![stem];
        argv.extend(args(target));
        return Ok(Launch { argv, env: env(target) });
    }
    Err(format!("{id}: unknown distribution"))
}

pub(crate) fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "aarch64") => "windows-aarch64",
        ("windows", _) => "windows-x86_64",
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", _) => "darwin-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => "linux-x86_64",
    }
}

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

impl Found {}

/// Registry adapters for the CLIs Trio drives natively (its own presets do more: hooks, usage
/// limits, write runs), so they are not offered twice.
pub(super) const NATIVE_ADAPTERS: &[&str] = &["claude-acp", "codex-acp", "antigravity-acp"];

/// Too generic to be taken as an agent's command on their own.
pub(super) const GENERIC: &[&str] = &["cli", "code", "agent", "acp", "app", "run", "bin"];

/// The installed agents the registry knows, each once.
pub fn installed() -> Result<Vec<Found>, String> {
    Ok(installed_in(&cached_registry()?, &which))
}

/// `find` looks a command up (PATH in use; a folder in tests).
pub(super) fn installed_in(registry: &Value, find: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<Found> {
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
pub(super) fn local(entry: &Value, which: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Found> {
    let id = entry.get("id").and_then(Value::as_str)?.to_string();
    let name = entry.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
    let dist = entry.get("distribution")?;
    let args = |d: &Value| -> Vec<String> {
        d.get("args").and_then(Value::as_array).into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect()
    };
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
pub(super) fn npm_commands(package: &str, id: &str) -> Vec<String> {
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
pub(super) fn npm_owns(path: &Path, package: &str) -> bool {
    let Some(dir) = path.parent() else { return false };
    let rel: PathBuf = package.split('/').collect();
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let inside =
        real.components().collect::<Vec<_>>().windows(rel.components().count() + 1).any(|w| {
            w[0].as_os_str() == "node_modules" && w[1..].iter().map(|c| c.as_os_str()).eq(rel.components().map(|c| c.as_os_str()))
        });
    inside
        || [dir.join("node_modules"), dir.join("..").join("lib").join("node_modules")]
            .iter()
            .any(|m| m.join(&rel).join("package.json").is_file())
}

/// How long a fetched registry is used before it is fetched again.
pub(super) const REGISTRY_FRESH: Duration = Duration::from_secs(24 * 3600);

/// The registry for finding installed agents: Trio's cached copy while it is a day old or less,
/// else fetched and cached; an older copy when the fetch fails (offline).
pub(crate) fn cached_registry() -> Result<Value, String> {
    if std::env::var_os("TRIO_ACP_REGISTRY").is_some() {
        return registry();
    }
    let file = crate::base::paths::trio_home_or_err()?.join("cache").join("acp-registry.json");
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
                let tmp = file.with_extension(format!(
                    "{}.{}.tmp",
                    std::process::id(),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
                ));
                let wrote = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)
                    .and_then(|mut f| f.write_all(v.to_string().as_bytes()));
                if wrote.is_err() || crate::base::sys::replace(&tmp, &file).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
            Ok(v)
        }
        Err(e) => cached().ok_or(e),
    }
}

/// The registry: `TRIO_ACP_REGISTRY` (a file, for tests and offline use), else fetched with curl.
pub(super) fn registry() -> Result<Value, String> {
    let text = match std::env::var_os("TRIO_ACP_REGISTRY") {
        Some(p) => std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", PathBuf::from(p).display()))?,
        None => {
            // -q first: the user's .curlrc (which could add output files) is not read.
            let out = crate::base::sys::command("curl")
                .args(["-q", "-fsSL", "-m", "30", REGISTRY_URL])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("curl: {e} (give the agent's command with --agent \"<command> <args>\")"))?;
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
        let bin =
            json!({ "id": "x", "distribution": { "binary": { platform(): { "cmd": "./dist\\nope-agent-zz.exe", "args": ["acp"] } } } });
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
}
