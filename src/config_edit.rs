//! Safe, comment-preserving editor for user-facing Harness settings in `.trio/room.toml`.
//!
//! Exposes and edits ONLY `shared_cache`, `hop_budget`, `cache_ttl`, `local_keep_alive`,
//! and `disabled_tools` under Trio's cross-process `room.toml.lock`. Agent commands,
//! env secrets, and wake templates stay untouched.

use crate::room::RoomCfg;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;
use toml_edit::{Array, DocumentMut, Item, Value};

const MAX_CFG_BYTES: u64 = 1024 * 1024;
const MAX_DISABLED_TOOLS: usize = 64;

#[derive(Debug, Clone, Serialize)]
pub struct SafeConfig {
    pub me: String,
    pub shared_cache: bool,
    pub eco_mode: bool,
    pub hop_budget: u32,
    pub cache_ttl: String,
    pub local_keep_alive: String,
    pub disabled_tools: Vec<String>,
    pub toolchains: crate::toolchains::ToolchainCfg,
    pub orchestration: crate::room::OrchestrationCfg,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ToggleTool {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SafeConfigPatch {
    pub me: Option<String>,
    pub shared_cache: Option<bool>,
    pub eco_mode: Option<bool>,
    pub hop_budget: Option<u32>,
    pub cache_ttl: Option<String>,
    pub local_keep_alive: Option<String>,
    pub disabled_tools: Option<Vec<String>>,
    pub toggle_tool: Option<ToggleTool>,
    pub toolchains: Option<crate::toolchains::ToolchainCfg>,
    pub orchestration: Option<crate::room::OrchestrationCfg>,
}

/// Read only safe Harness settings from `.trio/room.toml` (redacting TOML parse errors).
pub fn read_safe(room_root: &Path) -> Result<SafeConfig, String> {
    let cfg = crate::spend::read_room_cfg(room_root)
        .map_err(|_| "could not read or parse room.toml".to_string())?;
    Ok(safe_from_cfg(&cfg))
}

fn safe_from_cfg(cfg: &RoomCfg) -> SafeConfig {
    SafeConfig {
        me: cfg.me.clone(),
        shared_cache: cfg.shared_cache.unwrap_or(true),
        eco_mode: cfg.eco_mode.unwrap_or(false),
        hop_budget: cfg.hop_budget,
        cache_ttl: cfg
            .cache_ttl
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("1h")
            .to_string(),
        local_keep_alive: cfg
            .local_keep_alive
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("30m")
            .to_string(),
        disabled_tools: cfg.disabled_tools.clone(),
        toolchains: cfg.toolchains.clone(),
        orchestration: cfg.orchestration.clone(),
    }
}

fn validate_cache_ttl(raw: &str) -> Result<String, String> {
    let t = raw.trim().to_ascii_lowercase();
    match t.as_str() {
        "1h" | "5m" | "off" => Ok(t),
        _ => Err("cache_ttl must be one of: 1h, 5m, off".into()),
    }
}

fn validate_keep_alive(raw: &str) -> Result<String, String> {
    let k = raw.trim().to_ascii_lowercase();
    if matches!(k.as_str(), "-1" | "0" | "off") {
        return Ok(k);
    }
    let split = k.find(|c: char| !c.is_ascii_digit()).unwrap_or(k.len());
    let (num, unit) = k.split_at(split);
    let valid_unit = matches!(unit, "s" | "m" | "h");
    if !num.is_empty() && num.len() <= 8 && valid_unit {
        Ok(k)
    } else {
        Err("local_keep_alive must be a duration like 30m, 5m, 1h, or -1 / 0 / off".into())
    }
}

fn validate_tool_name(raw: &str) -> Result<String, String> {
    let name = raw.trim().to_ascii_lowercase();
    if name.is_empty() || name.len() > 64 {
        return Err("tool name must be 1..=64 characters".into());
    }
    if !name
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
    {
        return Err(format!("invalid tool name `{name}`"));
    }
    Ok(name)
}

fn validate_disabled_tools(list: Vec<String>) -> Result<Vec<String>, String> {
    if list.len() > MAX_DISABLED_TOOLS {
        return Err(format!("disabled_tools cannot exceed {MAX_DISABLED_TOOLS} entries"));
    }
    let mut set = BTreeSet::new();
    for item in list {
        set.insert(validate_tool_name(&item)?);
    }
    Ok(set.into_iter().collect())
}

fn set_preserving_decor(doc: &mut DocumentMut, key: &str, mut val: Value) {
    if let Some(old_decor) = doc.get(key).and_then(|i| i.as_value()).map(|v| v.decor().clone()) {
        *val.decor_mut() = old_decor;
    }
    doc[key] = Item::Value(val);
}

/// Atomically apply `patch` to `.trio/room.toml` under `room.toml.lock` while preserving
/// comments, line endings, and `[agents.*]`.
pub fn update_safe(room_root: &Path, patch: SafeConfigPatch) -> Result<SafeConfig, String> {
    let trio_dir = room_root.join(".trio");
    std::fs::create_dir_all(&trio_dir).map_err(|e| e.to_string())?;
    let toml_path = trio_dir.join("room.toml");
    let _lock = crate::oslock::hold(&toml_path.with_extension("toml.lock"), Duration::from_secs(5))?;

    let raw = match std::fs::symlink_metadata(&toml_path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err("room.toml must be a regular non-symlink file".into());
        }
        Ok(_) => {
            let f = File::open(&toml_path).map_err(|e| e.to_string())?;
            let mut s = String::new();
            f.take(MAX_CFG_BYTES + 1)
                .read_to_string(&mut s)
                .map_err(|e| e.to_string())?;
            if s.len() as u64 > MAX_CFG_BYTES {
                return Err("room.toml exceeded 1 MiB limit".into());
            }
            s
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };

    let use_crlf = raw.contains("\r\n");
    let mut doc: DocumentMut = raw
        .parse::<DocumentMut>()
        .map_err(|_| "existing room.toml has invalid TOML syntax".to_string())?;
    let current_cfg: RoomCfg = if raw.trim().is_empty() {
        RoomCfg::default()
    } else {
        toml::from_str(&raw).map_err(|_| "existing room.toml failed schema validation".to_string())?
    };

    if let Some(raw_me) = patch.me {
        let m = raw_me.trim();
        if m.is_empty()
            || m.len() > 32
            || !m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("me handle must be 1..=32 ASCII letters, digits, '-' or '_'".into());
        }
        set_preserving_decor(&mut doc, "me", Value::from(m));
    }
    if let Some(sc) = patch.shared_cache {
        set_preserving_decor(&mut doc, "shared_cache", Value::from(sc));
    }
    if let Some(orch) = patch.orchestration {
        let valid_recipe = match orch.recipe.as_str() {
            "free" | "plan-review" | "proposer-critic" | "parallel-worktrees" | "security-gate" => {
                orch.recipe.clone()
            }
            _ => return Err("unknown orchestration recipe".into()),
        };
        if !(1..=8).contains(&orch.max_concurrent_agents) {
            return Err("max_concurrent_agents must be between 1 and 8".into());
        }
        if orch.max_subagents > 16 {
            return Err("max_subagents must be between 0 and 16".into());
        }
        let mut tbl = toml_edit::Table::new();
        tbl["recipe"] = Item::Value(Value::from(valid_recipe));
        tbl["max_concurrent_agents"] = Item::Value(Value::from(i64::from(orch.max_concurrent_agents)));
        tbl["max_subagents"] = Item::Value(Value::from(i64::from(orch.max_subagents)));
        tbl["count_human_wake"] = Item::Value(Value::from(orch.count_human_wake));
        if !orch.allow_orchestrate.is_empty() {
            let mut allow_tbl = toml_edit::Table::new();
            for (src, targets) in orch.allow_orchestrate {
                let src_ok = validate_tool_name(&src)?;
                let mut arr = Array::new();
                for t in targets {
                    arr.push(validate_tool_name(&t)?);
                }
                allow_tbl[&src_ok] = Item::Value(Value::Array(arr));
            }
            tbl["allow_orchestrate"] = Item::Table(allow_tbl);
        }
        doc["orchestration"] = Item::Table(tbl);
    }
    if let Some(em) = patch.eco_mode {
        set_preserving_decor(&mut doc, "eco_mode", Value::from(em));
    }
    if let Some(tc) = patch.toolchains {
        let valid = tc.validate()?;
        let mut tbl = toml_edit::Table::new();
        for (k, v) in [
            ("python", valid.python),
            ("rust", valid.rust),
            ("node", valid.node),
            ("go", valid.go),
            ("java", valid.java),
            ("cc", valid.cc),
        ] {
            if let Some(val) = v {
                tbl[k] = Item::Value(Value::from(val));
            }
        }
        doc["toolchains"] = Item::Table(tbl);
    }
    if let Some(hb) = patch.hop_budget {
        if !(1..=50).contains(&hb) {
            return Err("hop_budget must be between 1 and 50".into());
        }
        set_preserving_decor(&mut doc, "hop_budget", Value::from(i64::from(hb)));
    }
    if let Some(ttl) = patch.cache_ttl {
        let valid = validate_cache_ttl(&ttl)?;
        set_preserving_decor(&mut doc, "cache_ttl", Value::from(valid));
    }
    if let Some(ka) = patch.local_keep_alive {
        let valid = validate_keep_alive(&ka)?;
        set_preserving_decor(&mut doc, "local_keep_alive", Value::from(valid));
    }

    let next_disabled = if let Some(dt) = patch.disabled_tools {
        Some(validate_disabled_tools(dt)?)
    } else if let Some(toggle) = patch.toggle_tool {
        let name = validate_tool_name(&toggle.name)?;
        let mut set: BTreeSet<String> = current_cfg
            .disabled_tools
            .iter()
            .filter_map(|s| validate_tool_name(s).ok())
            .collect();
        if toggle.enabled {
            set.remove(&name);
        } else {
            if set.len() >= MAX_DISABLED_TOOLS && !set.contains(&name) {
                return Err(format!("disabled_tools cannot exceed {MAX_DISABLED_TOOLS} entries"));
            }
            set.insert(name);
        }
        Some(set.into_iter().collect())
    } else {
        None
    };

    if let Some(valid) = next_disabled {
        let mut arr = Array::new();
        for name in valid {
            arr.push(name);
        }
        set_preserving_decor(&mut doc, "disabled_tools", Value::Array(arr));
    }

    let mut rendered = doc.to_string();
    if use_crlf {
        rendered = rendered.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if rendered.len() as u64 > MAX_CFG_BYTES {
        return Err("updated room.toml would exceed 1 MiB limit".into());
    }
    let parsed: RoomCfg = toml::from_str(&rendered)
        .map_err(|_| "updated room.toml failed schema validation".to_string())?;
    crate::sys::write_atomic(&toml_path, rendered.as_bytes()).map_err(|e| e.to_string())?;
    Ok(safe_from_cfg(&parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_safe_preserves_comments_crlf_and_agents_and_validates_inputs() {
        let dir = std::env::temp_dir().join(format!("trio-cfgedit-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir .trio");
        let original = "# Keep this comment\r\nme = \"sanjith\"\r\nhop_budget = 3 # preserve me\r\n\r\n[agents.claude]\r\nenabled = true\r\nsession = \"s1\"\r\n";
        std::fs::write(dir.join(".trio").join("room.toml"), original).expect("write room.toml");

        let updated = update_safe(
            &dir,
            SafeConfigPatch {
                shared_cache: Some(false),
                hop_budget: Some(7),
                cache_ttl: Some("5m".into()),
                local_keep_alive: Some("off".into()),
                disabled_tools: Some(vec!["Gitleaks".into(), "hyperfine".into(), "gitleaks".into()]),
                toggle_tool: None,
                ..Default::default()
            },
        )
        .expect("update_safe");

        assert!(!updated.shared_cache);
        assert_eq!(updated.hop_budget, 7);
        assert_eq!(updated.cache_ttl, "5m");
        assert_eq!(updated.local_keep_alive, "off");
        assert_eq!(updated.disabled_tools, vec!["gitleaks", "hyperfine"]);

        // Toggle one tool atomically without resending full array.
        let toggled = update_safe(
            &dir,
            SafeConfigPatch {
                toggle_tool: Some(ToggleTool { name: "gitleaks".into(), enabled: true }),
                ..Default::default()
            },
        )
        .expect("toggle_tool");
        assert_eq!(toggled.disabled_tools, vec!["hyperfine"]);

        let after = std::fs::read_to_string(dir.join(".trio").join("room.toml")).expect("read after");
        assert!(after.contains("# Keep this comment"));
        assert!(after.contains("hop_budget = 7 # preserve me"));
        assert!(after.contains("\r\n"));
        assert!(after.contains("[agents.claude]"));
        assert!(after.contains("session = \"s1\""));

        // Invalid hop_budget, duration, and bad tool names must be rejected without modifying file.
        assert!(update_safe(&dir, SafeConfigPatch { hop_budget: Some(0), ..Default::default() }).is_err());
        assert!(update_safe(&dir, SafeConfigPatch { local_keep_alive: Some("hm".into()), ..Default::default() }).is_err());
        assert!(update_safe(&dir, SafeConfigPatch { disabled_tools: Some(vec!["bad;cmd".into()]), ..Default::default() }).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(".trio").join("room.toml")).expect("read unchanged"), after);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
