//! Auto-discovery and environment propagation for project toolchains & interpreters.
//!
//! Supports Python (`.venv`/`venv`/`uv`/`python`), Rust (`rustup`/`rustc`),
//! Node (`node`/`bun`/`deno`), Go (`go`), Java (`JAVA_HOME`/`javac`), and C/C++
//! (`clang`/`gcc`/`cl`). Selections live in `.trio/room.toml` under `[toolchains]`
//! and are automatically injected into the embedded terminal and LSP servers.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolchainCfg {
    #[serde(default)]
    pub python: Option<String>,
    #[serde(default)]
    pub rust: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub go: Option<String>,
    #[serde(default)]
    pub java: Option<String>,
    #[serde(default)]
    pub cc: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectedToolchain {
    pub kind: &'static str,
    pub label: String,
    pub path: String,
    pub version: String,
    pub source: &'static str,
}

fn validate_opt(raw: Option<String>, field: &str) -> Result<Option<String>, String> {
    let Some(s) = raw else { return Ok(None) };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 512 || trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("invalid toolchain value for `{field}`"));
    }
    Ok(Some(trimmed.to_string()))
}

impl ToolchainCfg {
    pub fn validate(self) -> Result<Self, String> {
        Ok(Self {
            python: validate_opt(self.python, "python")?,
            rust: validate_opt(self.rust, "rust")?,
            node: validate_opt(self.node, "node")?,
            go: validate_opt(self.go, "go")?,
            java: validate_opt(self.java, "java")?,
            cc: validate_opt(self.cc, "cc")?,
        })
    }
}

fn probe_first_line(bin: &Path, args: &[&str]) -> String {
    let mut cmd = crate::sys::hidden(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(mut child) = cmd.spawn() else {
        return String::new();
    };
    let out_pipe = child.stdout.take();
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let exited = loop {
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break false,
        }
    };
    if !exited {
        return String::new();
    }
    let mut buf = Vec::new();
    if let Some(r) = out_pipe {
        let _ = r.take(4096).read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(80)
        .collect()
}

fn push_if_exists(
    out: &mut Vec<DetectedToolchain>,
    kind: &'static str,
    label: &str,
    path: PathBuf,
    version_args: &[&str],
    source: &'static str,
) {
    if !path.is_file() {
        return;
    }
    let norm = path.to_string_lossy().replace('\\', "/");
    if out.iter().any(|t| t.kind == kind && t.path.eq_ignore_ascii_case(&norm)) {
        return;
    }
    let version = probe_first_line(&path, version_args);
    out.push(DetectedToolchain {
        kind,
        label: label.to_string(),
        path: norm,
        version,
        source,
    });
}

/// Discover installed interpreters, compilers, and runtimes for `room_root`.
pub fn discover(room_root: &Path) -> Vec<DetectedToolchain> {
    let mut out = Vec::new();

    // Python: project venvs first, then PATH
    for venv in [".venv", "venv"] {
        let base = room_root.join(venv);
        #[cfg(windows)]
        let py = base.join("Scripts").join("python.exe");
        #[cfg(not(windows))]
        let py = base.join("bin").join("python");
        push_if_exists(&mut out, "python", &format!("Project {venv}"), py, &["--version"], "venv");
    }
    for bin in ["python3", "python", "uv"] {
        if let Some(p) = crate::pty::find_on_path(bin) {
            push_if_exists(&mut out, "python", bin, p, &["--version"], "PATH");
        }
    }

    // Rust: rustup toolchains + rustc on PATH
    if let Some(rustup) = crate::pty::find_on_path("rustup") {
        let mut cmd = crate::sys::hidden(&rustup);
        cmd.args(["toolchain", "list"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Ok(output) = cmd.output()
            && output.status.success()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines().take(12) {
                let name = line.split_whitespace().next().unwrap_or("").trim();
                if !name.is_empty() {
                    out.push(DetectedToolchain {
                        kind: "rust",
                        label: name.to_string(),
                        path: name.to_string(),
                        version: if line.contains("default") { "default".into() } else { "installed".into() },
                        source: "rustup",
                    });
                }
            }
        }
    } else if let Some(p) = crate::pty::find_on_path("rustc") {
        push_if_exists(&mut out, "rust", "rustc", p, &["--version"], "PATH");
    }

    // Node / JS runtimes
    for (bin, args) in [("node", &["--version"][..]), ("bun", &["--version"][..]), ("deno", &["--version"][..])] {
        if let Some(p) = crate::pty::find_on_path(bin) {
            push_if_exists(&mut out, "node", bin, p, args, "PATH");
        }
    }

    // Go
    if let Some(p) = crate::pty::find_on_path("go") {
        push_if_exists(&mut out, "go", "go", p, &["version"], "PATH");
    }

    // Java
    if let Some(p) = crate::pty::find_on_path("javac") {
        push_if_exists(&mut out, "java", "javac", p, &["-version"], "PATH");
    }

    // C / C++ compilers
    for (bin, args) in [("clang", &["--version"][..]), ("gcc", &["--version"][..]), ("cl", &[][..])] {
        if let Some(p) = crate::pty::find_on_path(bin) {
            push_if_exists(&mut out, "cc", bin, p, args, "PATH");
        }
    }

    out
}

/// Convert a room's `[toolchains]` configuration into env vars injected into PTY and LSP processes.
pub fn toolchain_env(cfg: &ToolchainCfg) -> Vec<(String, String)> {
    let mut env = Vec::new();
    let mut path_prefixes: Vec<String> = Vec::new();

    if let Some(ref py) = cfg.python {
        let p = Path::new(py);
        if let Some(bin_dir) = p.parent() {
            path_prefixes.push(bin_dir.to_string_lossy().into_owned());
            if let Some(venv_dir) = bin_dir.parent() {
                let name = venv_dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.eq_ignore_ascii_case(".venv") || name.eq_ignore_ascii_case("venv") {
                    env.push(("VIRTUAL_ENV".to_string(), venv_dir.to_string_lossy().into_owned()));
                }
            }
        }
    }

    if let Some(ref rust) = cfg.rust
        && !rust.is_empty()
    {
        env.push(("RUSTUP_TOOLCHAIN".to_string(), rust.clone()));
    }

    if let Some(ref node) = cfg.node
        && let Some(bin_dir) = Path::new(node).parent()
    {
        path_prefixes.push(bin_dir.to_string_lossy().into_owned());
    }

    if let Some(ref go) = cfg.go
        && let Some(bin_dir) = Path::new(go).parent()
    {
        path_prefixes.push(bin_dir.to_string_lossy().into_owned());
    }

    if let Some(ref java) = cfg.java
        && let Some(bin_dir) = Path::new(java).parent()
    {
        path_prefixes.push(bin_dir.to_string_lossy().into_owned());
        if let Some(java_home) = bin_dir.parent() {
            env.push(("JAVA_HOME".to_string(), java_home.to_string_lossy().into_owned()));
        }
    }

    if let Some(ref cc) = cfg.cc
        && !cc.is_empty()
    {
        env.push(("CC".to_string(), cc.clone()));
    }

    if !path_prefixes.is_empty() {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let existing = std::env::var("PATH").unwrap_or_default();
        let combined = if existing.is_empty() {
            path_prefixes.join(sep)
        } else {
            format!("{}{sep}{existing}", path_prefixes.join(sep))
        };
        env.push(("PATH".to_string(), combined));
    }

    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolchain_env_builds_venv_rust_and_cc() {
        let cfg = ToolchainCfg {
            python: Some("C:/proj/.venv/Scripts/python.exe".into()),
            rust: Some("1.89-x86_64-pc-windows-msvc".into()),
            node: None,
            go: None,
            java: None,
            cc: Some("clang".into()),
        };
        let envs = toolchain_env(&cfg);
        assert!(envs.iter().any(|(k, v)| k == "VIRTUAL_ENV" && v.ends_with(".venv")));
        assert!(envs.iter().any(|(k, v)| k == "RUSTUP_TOOLCHAIN" && v == "1.89-x86_64-pc-windows-msvc"));
        assert!(envs.iter().any(|(k, v)| k == "CC" && v == "clang"));
        assert!(envs.iter().any(|(k, v)| k == "PATH" && v.contains(".venv")));
    }

    #[test]
    fn validate_rejects_control_chars() {
        let bad = ToolchainCfg {
            python: Some("python\nrm -rf /".into()),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
    }
}
