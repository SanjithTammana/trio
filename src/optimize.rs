//! Deterministic programmatic optimizer (`trio optimize [room-dir] [--apply] [--json]`).
//!
//! Defaults to **dry-run** so inspecting a fresh clone never executes `build.rs` or modifies
//! files. Pass `--apply` in a trusted checkout to run zero-LLM autofix passes:
//! - Rust: `cargo clippy --fix --allow-dirty --allow-staged --all-targets`
//! - Node/TS: `biome check --write .`
//! - Python: `ruff check --fix .`
//! - Polyglot AST codemods: `ast-grep scan --update-all` (when `sgconfig.yml` exists)
//!
//! Respects `disabled_tools` in `.trio/room.toml` and fails closed on invalid config.

use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const OPT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_OUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct OptPass {
    pub tool: &'static str,
    pub ecosystem: &'static str,
    pub args: Vec<&'static str>,
    pub status: &'static str,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_hint: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptimizeReport {
    pub root: String,
    pub apply: bool,
    pub passed: bool,
    pub passes: Vec<OptPass>,
}

struct PassSpec {
    tool: &'static str,
    ecosystem: &'static str,
    args: &'static [&'static str],
    hint: &'static str,
}

fn plan_passes(root: &Path) -> Vec<PassSpec> {
    let mut specs = Vec::new();
    if root.join("Cargo.toml").is_file() {
        specs.push(PassSpec {
            tool: "cargo",
            ecosystem: "rust",
            args: &["clippy", "--fix", "--allow-dirty", "--allow-staged", "--all-targets"],
            hint: "install Rust toolchain",
        });
    }
    if root.join("package.json").is_file() {
        specs.push(PassSpec {
            tool: "biome",
            ecosystem: "node",
            args: &["check", "--write", "."],
            hint: "npm i -g @biomejs/biome",
        });
    }
    if root.join("pyproject.toml").is_file() || root.join("requirements.txt").is_file() {
        specs.push(PassSpec {
            tool: "ruff",
            ecosystem: "python",
            args: &["check", "--fix", "."],
            hint: "uv tool install ruff",
        });
    }
    if root.join("sgconfig.yml").is_file() {
        specs.push(PassSpec {
            tool: "ast-grep",
            ecosystem: "polyglot",
            args: &["scan", "--update-all"],
            hint: "cargo install ast-grep",
        });
    }
    specs
}

/// Drain a pipe to EOF so the child never hits SIGPIPE, retaining only the last `cap` bytes.
fn drain_tail<R: Read + Send + 'static>(pipe: Option<R>, cap: usize) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let Some(mut r) = pipe else {
            return String::new();
        };
        let mut tail = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = r.read(&mut chunk) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&chunk[..n]);
            if tail.len() > cap {
                let drop_n = tail.len() - cap;
                tail.drain(..drop_n);
            }
        }
        String::from_utf8_lossy(&tail).into_owned()
    })
}

fn run_bounded(root: &Path, bin: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let mut cmd = crate::sys::command(bin);
    cmd.args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let out_h = drain_tail(child.stdout.take(), MAX_OUT_BYTES);
    let err_h = drain_tail(child.stderr.take(), MAX_OUT_BYTES);

    let deadline = Instant::now() + OPT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {}s", OPT_TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => break Err(e.to_string()),
        }
    }?;
    let out = out_h.join().unwrap_or_default();
    let err = err_h.join().unwrap_or_default();
    if status.success() {
        return Ok((true, "ok".into()));
    }
    let tail_line = err
        .lines()
        .rev()
        .chain(out.lines().rev())
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no diagnostic output")
        .trim()
        .chars()
        .take(160)
        .collect::<String>();
    let code = status
        .code()
        .map(|c| format!("exit {c}"))
        .unwrap_or_else(|| "terminated".into());
    Ok((false, format!("{code}: {tail_line}")))
}

/// Plan (default) or run (`apply = true`) deterministic optimization passes in `root`.
pub fn run(root: &Path, apply: bool) -> Result<OptimizeReport, String> {
    let cfg = crate::spend::read_room_cfg(root)
        .map_err(|_| "could not read or parse room.toml".to_string())?;
    let disabled = &cfg.disabled_tools;
    let _lock = if apply && root.join(".trio").is_dir() {
        Some(crate::oslock::hold(
            &root.join(".trio").join("optimize.lock"),
            Duration::from_secs(5),
        )?)
    } else {
        None
    };

    let specs = plan_passes(root);
    let mut passes = Vec::new();

    for spec in specs {
        if crate::tools::is_disabled(disabled, spec.tool) {
            passes.push(OptPass {
                tool: spec.tool,
                ecosystem: spec.ecosystem,
                args: spec.args.to_vec(),
                status: "disabled",
                summary: format!("{} disabled in .trio/room.toml", spec.tool),
                install_hint: None,
            });
            continue;
        }
        let Some(resolved) = crate::tools::find_in_path(spec.tool) else {
            passes.push(OptPass {
                tool: spec.tool,
                ecosystem: spec.ecosystem,
                args: spec.args.to_vec(),
                status: "skipped",
                summary: format!("{} not found on PATH", spec.tool),
                install_hint: Some(spec.hint),
            });
            continue;
        };
        if !apply {
            passes.push(OptPass {
                tool: spec.tool,
                ecosystem: spec.ecosystem,
                args: spec.args.to_vec(),
                status: "planned",
                summary: format!("would run {} {}", spec.tool, spec.args.join(" ")),
                install_hint: None,
            });
            continue;
        }
        match run_bounded(root, &resolved, spec.args) {
            Ok((true, msg)) => passes.push(OptPass {
                tool: spec.tool,
                ecosystem: spec.ecosystem,
                args: spec.args.to_vec(),
                status: "passed",
                summary: msg,
                install_hint: None,
            }),
            Ok((false, msg)) | Err(msg) => passes.push(OptPass {
                tool: spec.tool,
                ecosystem: spec.ecosystem,
                args: spec.args.to_vec(),
                status: "failed",
                summary: msg,
                install_hint: None,
            }),
        }
    }

    let passed = !passes.iter().any(|p| p.status == "failed");
    Ok(OptimizeReport {
        root: root.display().to_string(),
        apply,
        passed,
        passes,
    })
}

/// CLI entry point for `trio optimize [room-dir] [--apply] [--dry-run] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut apply = false;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--apply" => apply = true,
            "--dry-run" => apply = false,
            "--json" => json_out = true,
            s if s.starts_with('-') => {
                return Err("usage: trio optimize [room-dir] [--apply|--dry-run] [--json]".into());
            }
            _ if room_arg.is_none() => room_arg = Some(a.clone()),
            _ => {
                return Err("usage: trio optimize [room-dir] [--apply|--dry-run] [--json]".into());
            }
        }
    }
    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let report = run(&root, apply)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else if report.passes.is_empty() {
        println!("{}: no recognized optimization targets", report.root);
    } else {
        println!(
            "{} ({}):",
            report.root,
            if !apply {
                "dry-run; pass --apply to execute"
            } else if report.passed {
                "PASS"
            } else {
                "FAIL"
            }
        );
        for p in &report.passes {
            println!("  [{}] {} ({}) — {}", p.status, p.tool, p.ecosystem, p.summary);
            if let Some(hint) = p.install_hint {
                println!("      install: {hint}");
            }
        }
    }
    if report.passed {
        Ok(())
    } else {
        Err("one or more optimize passes failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_shows_exact_apply_args_honors_disabled_and_fails_closed() {
        let dir = std::env::temp_dir().join(format!("trio-optimize-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir .trio");
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\nversion = \"0.1.0\"\n")
            .expect("write Cargo.toml");
        std::fs::write(dir.join("pyproject.toml"), "[project]\nname = \"x\"\n")
            .expect("write pyproject.toml");
        std::fs::write(dir.join("sgconfig.yml"), "ruleDirs: [rules]\n").expect("write sgconfig");
        std::fs::write(dir.join(".trio").join("room.toml"), "disabled_tools = [\"ruff\"]\n")
            .expect("write room.toml");

        let report = run(&dir, false).expect("dry run");
        assert!(report.passed);
        assert_eq!(report.passes.len(), 3);
        let cargo = report.passes.iter().find(|p| p.tool == "cargo").expect("cargo");
        assert!(cargo.args.contains(&"--fix"));
        let ruff = report.passes.iter().find(|p| p.tool == "ruff").expect("ruff");
        assert_eq!(ruff.status, "disabled");

        // Invalid room.toml must fail closed rather than ignoring disabled_tools.
        std::fs::write(dir.join(".trio").join("room.toml"), "disabled_tools = [broken\n")
            .expect("write bad toml");
        assert!(run(&dir, false).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
