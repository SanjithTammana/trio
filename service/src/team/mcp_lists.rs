//! Where the tool servers of other programs are written down.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) fn read(file: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(file) {
        Ok(t) if t.trim().is_empty() => Ok(Value::Null),
        Ok(t) => serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|e| format!("{} cannot be read: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

pub(super) fn claude_file() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(crate::base::paths::home)
        .map(|d| d.join(".claude.json"))
}

/// Codex's own list, in the words the others use.
pub(super) fn codex() -> Result<Value, String> {
    let Some(file) = std::env::var_os("CODEX_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::base::paths::home().map(|h| h.join(".codex")))
        .map(|d| d.join("config.toml"))
    else {
        return Ok(Value::Null);
    };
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
        heads.extend(
            d["env_http_headers"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), json!(format!("${{{}}}", v.as_str()?))))),
        );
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
            if folder {
                o.insert("folder".into(), json!(true));
            }
        }
        d
    };
    Ok(Value::Object(
        all["mcp_servers"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, d)| d["enabled"] != false)
            .map(|(n, d)| (n.clone(), one(d)))
            .collect(),
    ))
}

/// Where Antigravity keeps its list, and one for each plugin it has.
pub(super) fn antigravity() -> Vec<PathBuf> {
    let Some(home) = crate::base::paths::home().map(|h| h.join(".gemini")) else { return Vec::new() };
    let mut plugins: Vec<PathBuf> = std::fs::read_dir(home.join("config").join("plugins"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| d.path().join("mcp_config.json"))
        .filter(|f| f.is_file())
        .collect();
    plugins.sort();
    [home.join("config").join("mcp_config.json"), home.join("antigravity").join("mcp_config.json")].into_iter().chain(plugins).collect()
}
