//! Deterministic pre-review gate and review-packet generator (`trio review-packet`).
//!
//! Runs cheap local checks (`git status`, `git diff --stat`, `git diff --check`, and offline
//! `verify --stage security`) in ~2s before spending minutes on a frontier reviewer.

use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const GIT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUT_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ReviewPacket {
    pub root: String,
    pub base_ref: Option<String>,
    pub changed_files: Vec<String>,
    pub diff_stat: String,
    pub whitespace_clean: bool,
    pub security_passed: bool,
    pub preflight_ok: bool,
    pub markdown: String,
}

/// Validate an optional git base ref strictly (no leading `-`, no whitespace/shell metachars).
pub fn validate_base_ref(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 128 || s.starts_with('-') || s.contains("..") {
        return Err(format!("invalid base ref `{s}`"));
    }
    if !s
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'/' | b'@' | b'^' | b'~' | b'-'))
    {
        return Err(format!("invalid character in base ref `{s}`"));
    }
    Ok(s.to_string())
}

fn drain_bounded<R: Read + Send + 'static>(pipe: Option<R>, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let Some(mut r) = pipe else { return Vec::new() };
        let mut kept = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = r.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if kept.len() <= cap {
                let need = (cap + 1).saturating_sub(kept.len()).min(n);
                kept.extend_from_slice(&chunk[..need]);
            }
        }
        kept
    })
}

fn run_git(root: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let git = crate::tools::find_in_path("git").ok_or("git not found on PATH")?;
    let mut cmd = crate::sys::command(&git);
    for var in [
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_EXTERNAL_DIFF",
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
    ] {
        cmd.env_remove(var);
    }
    let mut full_args = vec!["-c", "core.fsmonitor=false", "-c", "diff.external=", "-c", "diff.autoRefreshIndex=false"];
    full_args.extend_from_slice(args);
    cmd.args(&full_args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let out_h = drain_bounded(child.stdout.take(), MAX_OUT_BYTES);
    let err_h = drain_bounded(child.stderr.take(), 16 * 1024);
    let deadline = Instant::now() + GIT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git preflight timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => break Err(e.to_string()),
        }
    }?;
    let mut raw = out_h.join().unwrap_or_default();
    let _err = err_h.join().unwrap_or_default();
    if raw.len() > MAX_OUT_BYTES {
        raw.truncate(MAX_OUT_BYTES);
    }
    Ok((status.success(), String::from_utf8_lossy(&raw).into_owned()))
}

pub fn render_markdown(
    base_ref: Option<&str>,
    changed_files: &[String],
    diff_stat: &str,
    whitespace_clean: bool,
    security_passed: bool,
) -> String {
    let mut md = String::new();
    md.push_str("# Review Packet\n\n");
    if let Some(b) = base_ref {
        md.push_str(&format!("- **Base ref:** `{b}`\n"));
    }
    md.push_str(&format!(
        "- **Pre-flight whitespace (`git diff --check`):** {}\n",
        if whitespace_clean { "PASS" } else { "FAIL" }
    ));
    md.push_str(&format!(
        "- **Pre-flight offline security:** {}\n",
        if security_passed { "PASS" } else { "FAIL" }
    ));
    md.push_str(&format!("- **Changed files ({}):**\n", changed_files.len()));
    for f in changed_files.iter().take(100) {
        md.push_str(&format!("  - `{f}`\n"));
    }
    if !diff_stat.trim().is_empty() {
        md.push_str("\n## Diff Stat\n\n```text\n");
        md.push_str(diff_stat.trim());
        md.push_str("\n```\n");
    }
    md.push_str("\n## Review Focus\n\n");
    md.push_str("Please review the changed files for P1/P2 correctness, security, concurrency, and scope issues.\n");
    md
}

/// Build a deterministic pre-review packet for `root`.
pub fn generate(root: &Path, base_ref: Option<&str>) -> Result<ReviewPacket, String> {
    let validated_base = match base_ref {
        Some(b) => Some(validate_base_ref(b)?),
        None => None,
    };
    let (_, porcelain) = run_git(root, &["status", "--porcelain"])?;
    let changed_files: Vec<String> = porcelain
        .lines()
        .filter_map(|l| l.get(3..))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut stat_args = vec!["diff", "--no-ext-diff", "--no-textconv", "--stat"];
    let mut check_args = vec!["diff", "--no-ext-diff", "--no-textconv", "--check"];
    let mut names_args = vec!["diff", "--no-ext-diff", "--no-textconv", "--name-only"];
    if let Some(ref b) = validated_base {
        stat_args.push(b);
        stat_args.push("--");
        check_args.push(b);
        check_args.push("--");
        names_args.push(b);
        names_args.push("--");
    }
    let (diff_ok, diff_stat) = run_git(root, &stat_args)?;
    let (unstaged_clean, _) = run_git(root, &check_args)?;
    let staged_clean = if validated_base.is_none() {
        run_git(root, &["diff", "--cached", "--no-ext-diff", "--no-textconv", "--check"])?.0
    } else {
        true
    };
    let whitespace_clean = diff_ok && unstaged_clean && staged_clean;
    let changed_files = if validated_base.is_some() {
        let (_, names) = run_git(root, &names_args)?;
        names
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        changed_files
    };
    let sec = crate::verify::run_stages(root, Some("security"))?;
    let any_sec_ran = sec.stages.iter().any(|s| s.status == "passed" || s.status == "failed");
    let security_passed = sec.passed && any_sec_ran;
    let preflight_ok = whitespace_clean && sec.passed;
    let markdown = render_markdown(
        validated_base.as_deref(),
        &changed_files,
        &diff_stat,
        whitespace_clean,
        security_passed,
    );

    Ok(ReviewPacket {
        root: root.display().to_string(),
        base_ref: validated_base,
        changed_files,
        diff_stat,
        whitespace_clean,
        security_passed,
        preflight_ok,
        markdown,
    })
}

/// CLI entry point for `trio review-packet [room-dir] [--base <ref>] [--out <path>] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut base_ref: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut json_out = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_out = true,
            "--base" => {
                i += 1;
                base_ref = Some(args.get(i).ok_or("--base requires a git ref")?.clone());
            }
            "--out" => {
                i += 1;
                out_path = Some(args.get(i).ok_or("--out requires a path")?.clone());
            }
            s if s.starts_with('-') => {
                return Err("usage: trio review-packet [room-dir] [--base <ref>] [--out <path>] [--json]".into());
            }
            _ if room_arg.is_none() => room_arg = Some(args[i].clone()),
            _ => {
                return Err("usage: trio review-packet [room-dir] [--base <ref>] [--out <path>] [--json]".into());
            }
        }
        i += 1;
    }

    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let packet = generate(&root, base_ref.as_deref())?;

    if let Some(p) = out_path {
        let out = PathBuf::from(&p);
        if let Ok(meta) = std::fs::symlink_metadata(&out)
            && meta.file_type().is_symlink()
        {
            return Err("refusing to write review packet through a symlink".into());
        }
        crate::sys::write_atomic(&out, packet.markdown.as_bytes()).map_err(|e| e.to_string())?;
    }

    if json_out {
        println!("{}", serde_json::to_string_pretty(&packet).map_err(|e| e.to_string())?);
    } else {
        print!("{}", packet.markdown);
    }
    if packet.preflight_ok {
        Ok(())
    } else {
        Err("review preflight failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_base_ref_blocks_flags_and_injection() {
        assert_eq!(validate_base_ref("claude/v4").unwrap(), "claude/v4");
        assert_eq!(validate_base_ref("origin/main").unwrap(), "origin/main");
        assert!(validate_base_ref("--exec=bad").is_err());
        assert!(validate_base_ref("main..evil").is_err());
        assert!(validate_base_ref("main;id").is_err());
    }

    #[test]
    fn render_markdown_includes_preflight_checklist() {
        let md = render_markdown(
            Some("main"),
            &["src/main.rs".into()],
            " src/main.rs | 4 ++--",
            true,
            true,
        );
        assert!(md.contains("PASS"));
        assert!(md.contains("`src/main.rs`"));
        assert!(md.contains("Diff Stat"));
    }
}
