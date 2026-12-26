//! Which agents of the registry are on this computer already.

use crate::agents::registry::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
}
