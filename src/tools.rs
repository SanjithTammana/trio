//! Composable developer tool registry following flat capability traits.
//!
//! Each tool is declared once with its binary, category, purpose, and install hint,
//! and can be disabled per room via `disabled_tools = [...]` in `.trio/room.toml`.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub name: &'static str,
    pub bin: &'static str,
    pub category: &'static str,
    pub purpose: &'static str,
    pub install_hint: &'static str,
}

pub const CATALOG: &[ToolSpec] = &[
    ToolSpec { name: "rg", bin: "rg", category: "search", purpose: "Fast regex code search (replaces slow LLM file reads)", install_hint: "cargo install ripgrep" },
    ToolSpec { name: "fd", bin: "fd", category: "search", purpose: "Fast file discovery respecting .gitignore", install_hint: "cargo install fd-find" },
    ToolSpec { name: "ast-grep", bin: "ast-grep", category: "search", purpose: "Deterministic Tree-sitter structural search and codemods", install_hint: "cargo install ast-grep" },
    ToolSpec { name: "cargo", bin: "cargo", category: "lint", purpose: "Rust clippy, check, and test runner", install_hint: "install Rust toolchain" },
    ToolSpec { name: "biome", bin: "biome", category: "lint", purpose: "Fast JS/TS formatter and linter", install_hint: "npm i -D @biomejs/biome" },
    ToolSpec { name: "oxlint", bin: "oxlint", category: "lint", purpose: "Ultra-fast JS/TS linter", install_hint: "npm i -D oxlint" },
    ToolSpec { name: "ruff", bin: "ruff", category: "lint", purpose: "Fast Python linter and formatter", install_hint: "uv tool install ruff" },
    ToolSpec { name: "gitleaks", bin: "gitleaks", category: "security", purpose: "Secret and API key scanner", install_hint: "winget install Gitleaks.Gitleaks" },
    ToolSpec { name: "osv-scanner", bin: "osv-scanner", category: "security", purpose: "Offline/lockfile dependency vulnerability scanner", install_hint: "go install github.com/google/osv-scanner/v2/cmd/osv-scanner@latest" },
    ToolSpec { name: "opengrep", bin: "opengrep", category: "security", purpose: "Local YAML-rule static security analysis", install_hint: "install OpenGrep / Semgrep CE" },
    ToolSpec { name: "trivy", bin: "trivy", category: "security", purpose: "Container, filesystem, and IaC vulnerability scanner", install_hint: "winget install AquaSecurity.Trivy" },
    ToolSpec { name: "cargo-kani", bin: "cargo-kani", category: "prove", purpose: "Bounded model checking for Rust", install_hint: "cargo install --locked kani-verifier" },
    ToolSpec { name: "cargo-mutants", bin: "cargo-mutants", category: "prove", purpose: "Mutation testing to verify test suite strength", install_hint: "cargo install cargo-mutants" },
    ToolSpec { name: "hyperfine", bin: "hyperfine", category: "perf", purpose: "Statistical CLI benchmarking for PIE-style speedups", install_hint: "cargo install hyperfine" },
    ToolSpec { name: "sccache", bin: "sccache", category: "perf", purpose: "Shared Rust/C++ compiler artifact cache", install_hint: "cargo install sccache" },
    ToolSpec { name: "just", bin: "just", category: "task", purpose: "Deterministic project command runner (replaces repeated prompts)", install_hint: "cargo install just" },
    ToolSpec { name: "gh", bin: "gh", category: "task", purpose: "GitHub CLI for PRs, CI runs, and repo screening", install_hint: "winget install GitHub.cli" },
    ToolSpec { name: "uv", bin: "uv", category: "task", purpose: "Fast Python package & venv manager with hardlinked cache", install_hint: "powershell -ExecutionPolicy ByPass -c \"irm https://astral.sh/uv/install.ps1 | iex\"" },
    ToolSpec { name: "pnpm", bin: "pnpm", category: "task", purpose: "Content-addressable Node package manager", install_hint: "corepack enable pnpm" },
    ToolSpec { name: "agent-browser", bin: "agent-browser", category: "automation", purpose: "Browser automation (host MCP / CLI; compose separately, not embedded in Trio)", install_hint: "npm i -g agent-browser" },
    ToolSpec { name: "agent-desktop", bin: "agent-desktop", category: "automation", purpose: "Accessibility-tree native desktop control (host MCP / CLI; compose separately)", install_hint: "configure agent-desktop MCP in host" },
];

#[derive(Debug, Clone, Serialize)]
pub struct ToolStatus {
    pub name: &'static str,
    pub bin: &'static str,
    pub category: &'static str,
    pub purpose: &'static str,
    pub install_hint: &'static str,
    pub enabled: bool,
    pub installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolInventory {
    pub room: String,
    pub disabled_tools: Vec<String>,
    pub tools: Vec<ToolStatus>,
}

pub fn is_disabled(disabled: &[String], name: &str) -> bool {
    disabled.iter().any(|d| d.trim().eq_ignore_ascii_case(name))
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// Resolve `bin` on `PATH` to an absolute executable path, preferring `.exe`/`.cmd`/`.bat` on Windows.
pub fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let cwd = std::env::current_dir().ok();
    for dir in std::env::split_paths(&path_var) {
        let abs_dir = if dir.is_absolute() {
            dir
        } else if let Some(ref c) = cwd {
            c.join(dir)
        } else {
            continue;
        };
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = abs_dir.join(format!("{bin}.{ext}"));
                if is_executable_file(&with_ext) {
                    return Some(with_ext);
                }
            }
        }
        let candidate = abs_dir.join(bin);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Inspect the developer tool catalog for `room_root`, honoring `disabled_tools` in `room.toml`.
pub fn inventory(room_root: &Path) -> Result<ToolInventory, String> {
    let cfg = crate::spend::read_room_cfg(room_root)?;
    let tools = CATALOG
        .iter()
        .map(|spec| {
            let enabled = !is_disabled(&cfg.disabled_tools, spec.name);
            let resolved = find_in_path(spec.bin);
            ToolStatus {
                name: spec.name,
                bin: spec.bin,
                category: spec.category,
                purpose: spec.purpose,
                install_hint: spec.install_hint,
                enabled,
                installed: resolved.is_some(),
                resolved_path: resolved.map(|p| p.display().to_string()),
            }
        })
        .collect();
    Ok(ToolInventory {
        room: room_root.display().to_string(),
        disabled_tools: cfg.disabled_tools,
        tools,
    })
}

/// CLI entry point for `trio tools [room-dir] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with('-') => return Err("usage: trio tools [room-dir] [--json]".into()),
            _ if room_arg.is_none() => room_arg = Some(a.clone()),
            _ => return Err("usage: trio tools [room-dir] [--json]".into()),
        }
    }
    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let inv = inventory(&root)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&inv).map_err(|e| e.to_string())?);
    } else {
        for t in &inv.tools {
            let state = if !t.enabled {
                "disabled"
            } else if t.installed {
                "ready"
            } else {
                "missing"
            };
            println!("  [{state:8}] {:14} ({}) - {}", t.name, t.category, t.purpose);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_tools_are_matched_case_insensitively() {
        let disabled = vec!["Gitleaks".to_string(), " cargo-mutants ".to_string()];
        assert!(is_disabled(&disabled, "gitleaks"));
        assert!(is_disabled(&disabled, "cargo-mutants"));
        assert!(!is_disabled(&disabled, "rg"));
    }

    #[test]
    fn inventory_reads_disabled_tools_from_room_toml() {
        let dir = std::env::temp_dir().join(format!("trio-tools-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir .trio");
        std::fs::write(
            dir.join(".trio").join("room.toml"),
            "disabled_tools = [\"gitleaks\", \"hyperfine\"]\n",
        )
        .expect("write room.toml");

        let inv = inventory(&dir).expect("inventory");
        let gl = inv.tools.iter().find(|t| t.name == "gitleaks").expect("gitleaks");
        let hf = inv.tools.iter().find(|t| t.name == "hyperfine").expect("hyperfine");
        let rg = inv.tools.iter().find(|t| t.name == "rg").expect("rg");
        assert!(!gl.enabled);
        assert!(!hf.enabled);
        assert!(rg.enabled);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
