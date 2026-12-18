//! Shared dependency and build artifact cache across Trio worktrees.
//!
//! Injects `CARGO_HOME`, `pnpm_config_store_dir`, `UV_CACHE_DIR`, `PIP_CACHE_DIR`,
//! and `GOCACHE` into agent runs unless the user already configured them or set
//! `shared_cache = false` in `.trio/room.toml`.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct CacheEntry {
    pub env: &'static str,
    pub path: String,
    pub exists: bool,
    pub scope: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheStatus {
    pub room: String,
    pub enabled: bool,
    pub root: String,
    pub entries: Vec<CacheEntry>,
}

fn cache_base() -> Option<PathBuf> {
    let home = crate::paths::trio_home()?;
    let abs_home = if home.is_absolute() {
        home
    } else {
        std::env::current_dir().ok()?.join(home)
    };
    Some(abs_home.join("cache"))
}

fn raw_entries(base: &Path) -> [(&'static str, &'static str, PathBuf, &'static str); 5] {
    [
        ("CARGO_HOME", "CARGO_HOME", base.join("cargo-home"), "global"),
        ("pnpm_config_store_dir", "PNPM_STORE_DIR", base.join("pnpm-store"), "global"),
        ("UV_CACHE_DIR", "UV_CACHE_DIR", base.join("uv-cache"), "global"),
        ("PIP_CACHE_DIR", "PIP_CACHE_DIR", base.join("pip-cache"), "global"),
        ("GOCACHE", "GOCACHE", base.join("go-build"), "global"),
    ]
}

/// Environment variables to inject into an agent subprocess for shared worktree caching.
/// Respects `user(key)` so explicit OS overrides (including empty values) always win.
pub fn cache_env(
    _room_root: &Path,
    enabled: bool,
    user: impl Fn(&str) -> bool,
) -> Vec<(&'static str, PathBuf)> {
    if !enabled {
        return Vec::new();
    }
    let Some(base) = cache_base() else {
        return Vec::new();
    };
    raw_entries(&base)
        .into_iter()
        .filter(|(k, alt, _, _)| !user(k) && !user(alt))
        .map(|(k, _, p, _)| (k, p))
        .collect()
}

/// Report shared cache configuration and directory presence for `room_root`.
pub fn status(room_root: &Path) -> Result<CacheStatus, String> {
    let cfg = crate::spend::read_room_cfg(room_root)?;
    let enabled = cfg.shared_cache.unwrap_or(true);
    let base = cache_base().ok_or_else(|| "cannot resolve TRIO_HOME".to_string())?;
    let entries = raw_entries(&base)
        .into_iter()
        .map(|(env, _, path, scope)| CacheEntry {
            env,
            exists: path.is_dir(),
            path: path.display().to_string(),
            scope,
        })
        .collect();
    Ok(CacheStatus {
        room: room_root.display().to_string(),
        enabled,
        root: base.display().to_string(),
        entries,
    })
}

/// CLI entry point for `trio cache [room-dir] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with('-') => return Err("usage: trio cache [room-dir] [--json]".into()),
            _ if room_arg.is_none() => room_arg = Some(a.clone()),
            _ => return Err("usage: trio cache [room-dir] [--json]".into()),
        }
    }
    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let st = status(&root)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&st).map_err(|e| e.to_string())?);
    } else {
        println!(
            "shared_cache: {} (root: {})",
            if st.enabled { "enabled" } else { "disabled" },
            st.root
        );
        for e in &st.entries {
            println!(
                "  {} [{}] = {} ({})",
                e.env,
                e.scope,
                e.path,
                if e.exists { "ready" } else { "on-demand" }
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_env_respects_enabled_and_user_overrides() {
        let room = Path::new("repo-a");
        assert!(cache_env(room, false, |_| false).is_empty());

        let all = cache_env(room, true, |_| false);
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|(_, p)| p.is_absolute()));

        let filtered = cache_env(room, true, |k| k == "PNPM_STORE_DIR" || k == "UV_CACHE_DIR");
        assert_eq!(filtered.len(), 3);
        assert!(!filtered
            .iter()
            .any(|(k, _)| *k == "pnpm_config_store_dir" || *k == "UV_CACHE_DIR"));
    }
}
