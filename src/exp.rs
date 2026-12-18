//! Thin-worktree experiment runner (`trio exp`).
//!
//! Solves worktree storage bloat without risking target data:
//! - Prefers shared environment caches (`CARGO_TARGET_DIR` + `crate::cache`) before linking.
//! - Uses optional zero-copy directory links for heavy untracked `link_dirs` (e.g. `data`,
//!   `models`, `node_modules`) and records every link in `.trio/experiments/<name>/<variant>.links.json`.
//! - Enforces a mandatory reparse-point pre-removal guard: unlinks recorded links first and
//!   **hard-refuses** `git worktree remove` if any symlink or Windows reparse point remains.
//! - Stamps every run with `base_sha`, `git_dirty_before`, `git_dirty_after`, `exit_code`, and
//!   `duration_ms` (`--sealed` rejects mid-run dirtiness).
//! - Archives variant state to `refs/trio/exp/<name>/<variant>` and auto-prunes the worktree
//!   unless `--keep` is passed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;

const EXP_DIR_REL: &str = ".trio/experiments";
const MAX_SPEC_BYTES: u64 = 128 * 1024;
const MAX_REPARSE_SCAN: usize = 50_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpSpec {
    pub name: String,
    #[serde(default = "default_base_ref")]
    pub base_ref: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub link_dirs: Vec<String>,
    #[serde(default)]
    pub sparse_paths: Vec<String>,
    #[serde(default = "default_true")]
    pub shared_target: bool,
    #[serde(default)]
    pub sealed: bool,
    #[serde(default)]
    pub variants: Vec<VariantSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantSpec {
    pub name: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub cmd: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantResult {
    pub variant: String,
    pub base_sha: String,
    pub archived_ref: Option<String>,
    pub git_dirty_before: bool,
    pub git_dirty_after: bool,
    pub sealed_violation: bool,
    pub exit_code: i32,
    pub duration_ms: u64,
    pub linked_dirs: Vec<String>,
    pub worktree_kept: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpResults {
    pub name: String,
    pub base_sha: String,
    pub results: Vec<VariantResult>,
}

fn default_base_ref() -> String {
    "HEAD".to_string()
}

fn default_true() -> bool {
    true
}

fn sanitize_name(s: &str) -> Result<String, String> {
    if s.is_empty()
        || s.len() > 64
        || !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("invalid experiment/variant name: {s:?} (use [A-Za-z0-9_-]+)"));
    }
    Ok(s.to_string())
}

fn exp_dir(root: &Path, name: &str) -> PathBuf {
    root.join(EXP_DIR_REL).join(name)
}

fn spec_path(root: &Path, name: &str) -> PathBuf {
    root.join(EXP_DIR_REL).join(format!("{name}.toml"))
}

fn results_path(root: &Path, name: &str) -> PathBuf {
    exp_dir(root, name).join("results.json")
}

fn links_record_path(root: &Path, name: &str, variant: &str) -> PathBuf {
    exp_dir(root, name).join(format!("{variant}.links.json"))
}

fn worktree_root(root: &Path, name: &str, variant: &str) -> PathBuf {
    // Nested segments prevent collisions such as ("latency-test","baseline") vs ("latency","test-baseline").
    root.join(".trio").join("worktrees").join("exp").join(name).join(variant)
}

fn git_ok(repo: &Path, args: &[&str]) -> Result<String, String> {
    let git = crate::tools::find_in_path("git").ok_or("git not found on PATH")?;
    let out = crate::sys::safe_git_command(&git, repo)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("git spawn failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("git {:?} exited {}", args, out.status)
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn git_is_dirty(repo: &Path) -> Result<bool, String> {
    git_ok(repo, &["status", "--porcelain"]).map(|s| !s.is_empty())
}

/// Remove a directory link (junction on Windows, symlink on Unix) WITHOUT traversing its target.
pub fn unlink_dir_link(path: &Path) -> Result<(), String> {
    crate::sys::unlink_dir_link(path)
}

/// Verify every ancestor between `wt_path` and `rel` is a normal directory (not a symlink/reparse point).
fn resolve_safe_wt_link(wt_path: &Path, rel: &str) -> Result<PathBuf, String> {
    if !is_safe_rel_dir(rel) {
        return Err(format!("refusing unsafe recorded link path: {rel:?}"));
    }
    let mut cur = wt_path.to_path_buf();
    let comps: Vec<_> = Path::new(rel).components().collect();
    for (idx, c) in comps.iter().enumerate() {
        cur.push(c.as_os_str());
        let is_last = idx + 1 == comps.len();
        if !is_last && crate::sys::is_reparse_or_symlink(&cur) {
            return Err(format!(
                "refusing to traverse linked ancestor {} while unlinking {rel}",
                cur.display()
            ));
        }
    }
    Ok(cur)
}

/// Mandatory pre-removal guard: unlink validated relative recorded links (no ancestor traversal),
/// then fail closed if ANY symlink/reparse point remains or the scan cannot complete.
pub fn safe_remove_worktree(repo: &Path, wt_path: &Path, recorded_links: &[String]) -> Result<(), String> {
    if crate::sys::is_reparse_or_symlink(wt_path) {
        return Err(format!(
            "REFUSING to remove worktree {}: root itself is a symlink or reparse point",
            wt_path.display()
        ));
    }
    for rel in recorded_links {
        let link = resolve_safe_wt_link(wt_path, rel)?;
        if crate::sys::is_reparse_or_symlink(&link) {
            unlink_dir_link(&link)?;
        }
    }
    if wt_path.exists() {
        let remaining = crate::sys::has_reparse_points(wt_path, MAX_REPARSE_SCAN)
            .map_err(|e| format!("REFUSING to remove worktree {}: reparse scan failed: {e}", wt_path.display()))?;
        if !remaining.is_empty() {
            return Err(format!(
                "REFUSING to remove worktree {}: {} reparse point(s) still present (first: {})",
                wt_path.display(),
                remaining.len(),
                remaining[0].display()
            ));
        }
    }
    let wt_str = wt_path.to_string_lossy().to_string();
    git_ok(repo, &["worktree", "remove", "--force", &wt_str])?;
    Ok(())
}

pub fn scaffold_spec(root: &Path, name: &str) -> Result<PathBuf, String> {
    let name = sanitize_name(name)?;
    let path = spec_path(root, &name);
    if path.exists() {
        return Err(format!("experiment spec already exists: {}", path.display()));
    }
    let template = format!(
        "name = \"{name}\"\n\
base_ref = \"HEAD\"\n\
command = \"cargo test\"\n\
link_dirs = []\n\
sparse_paths = []\n\
shared_target = true\n\
sealed = false\n\
\n\
[[variants]]\n\
name = \"baseline\"\n\
\n\
[[variants]]\n\
name = \"candidate\"\n\
# branch = \"exp/candidate\"\n\
# cmd = \"cargo test --release\"\n"
    );
    crate::sys::write_atomic(&path, template.as_bytes()).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn load_spec(root: &Path, name: &str) -> Result<ExpSpec, String> {
    let name = sanitize_name(name)?;
    let path = spec_path(root, &name);
    let raw = crate::sys::read_file_bounded(&path, MAX_SPEC_BYTES)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let spec: ExpSpec = toml::from_str(&raw).map_err(|e| format!("invalid spec TOML: {e}"))?;
    sanitize_name(&spec.name)?;
    for v in &spec.variants {
        sanitize_name(&v.name)?;
    }
    Ok(spec)
}

fn load_recorded_links(root: &Path, name: &str, variant: &str) -> Vec<String> {
    let p = links_record_path(root, name, variant);
    let Ok(raw) = crate::sys::read_file_bounded(&p, 64 * 1024) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn save_recorded_links(root: &Path, name: &str, variant: &str, links: &[String]) -> Result<(), String> {
    let p = links_record_path(root, name, variant);
    let bytes = serde_json::to_vec(links).map_err(|e| e.to_string())?;
    crate::sys::write_atomic_nofollow(&p, &bytes).map_err(|e| e.to_string())
}

fn is_safe_rel_dir(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.starts_with('\\')
        && !rel.contains(':')
        && !Path::new(rel)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)))
}

pub fn run_experiment(root: &Path, name: &str, keep: bool, force_sealed: bool) -> Result<ExpResults, String> {
    let spec = load_spec(root, name)?;
    let base_sha = git_ok(root, &["rev-parse", &spec.base_ref])?;
    let sealed = spec.sealed || force_sealed;
    let shared_target_dir = root.join(".trio").join("cache").join("cargo-target");
    let _target_lock = if spec.shared_target {
        std::fs::create_dir_all(&shared_target_dir).map_err(|e| e.to_string())?;
        let lock_path = root.join(".trio").join("cache").join("cargo-target.lock");
        Some(crate::oslock::hold(&lock_path, std::time::Duration::from_secs(5))?)
    } else {
        None
    };

    let mut results = Vec::new();
    for v in &spec.variants {
        let wt = worktree_root(root, &spec.name, &v.name);
        let start_ref = v.branch.as_deref().unwrap_or(&base_sha);
        if wt.exists() {
            let old_links = load_recorded_links(root, &spec.name, &v.name);
            safe_remove_worktree(root, &wt, &old_links)?;
        }
        let wt_str = wt.to_string_lossy().to_string();
        if let Some(parent) = wt.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        git_ok(root, &["worktree", "add", "--detach", &wt_str, start_ref])?;

        if !spec.sparse_paths.is_empty() {
            git_ok(&wt, &["sparse-checkout", "init", "--cone"])?;
            let mut sc_args = vec!["sparse-checkout", "set"];
            let refs: Vec<&str> = spec.sparse_paths.iter().map(String::as_str).collect();
            sc_args.extend_from_slice(&refs);
            git_ok(&wt, &sc_args)?;
        }

        // Link requested read-only heavy untracked directories using relative records.
        let mut linked_labels = Vec::new();
        for rel in &spec.link_dirs {
            if !is_safe_rel_dir(rel) {
                return Err(format!("unsafe link_dir path: {rel:?}"));
            }
            let src = root.join(rel);
            let dst = wt.join(rel);
            if src.is_dir() && !dst.exists() {
                crate::sys::create_dir_link(&src, &dst)?;
                linked_labels.push(rel.clone());
            }
        }
        save_recorded_links(root, &spec.name, &v.name, &linked_labels)?;

        let dirty_before = git_is_dirty(&wt)?;
        if sealed && dirty_before {
            return Err(format!("sealed experiment `{}` variant `{}` is dirty before run", spec.name, v.name));
        }
        let mut exit_code = 0i32;
        let mut error = None;
        let t0 = Instant::now();
        if let Some(cmd_line) = v.cmd.as_deref().or(spec.command.as_deref()) {
            let mut cmd = crate::sys::user_shell_line(cmd_line);
            cmd.current_dir(&wt).stdin(Stdio::null());
            if spec.shared_target {
                cmd.env("CARGO_TARGET_DIR", &shared_target_dir);
            }
            for (k, val) in &v.env {
                cmd.env(k, val);
            }
            match cmd.status() {
                Ok(st) => exit_code = st.code().unwrap_or(-1),
                Err(e) => {
                    exit_code = -1;
                    error = Some(format!("command failed: {e}"));
                }
            }
        }
        let duration_ms = t0.elapsed().as_millis() as u64;
        let dirty_after = git_is_dirty(&wt)?;
        let sealed_violation = sealed && (dirty_before || dirty_after);

        // Archive variant HEAD to a tiny git ref; never substitute base_sha or drop unarchived/dirty work.
        let archived_ref = format!("refs/trio/exp/{}/{}", spec.name, v.name);
        let archive_res = git_ok(&wt, &["rev-parse", "HEAD"])
            .and_then(|var_sha| git_ok(root, &["update-ref", &archived_ref, &var_sha]));
        let archived_ok = archive_res.is_ok();
        if let Err(e) = archive_res {
            error = Some(format!("archive failed (keeping worktree): {e}"));
        }

        let can_prune = !keep && archived_ok && !dirty_after;
        let mut worktree_kept = !can_prune;
        if can_prune {
            match safe_remove_worktree(root, &wt, &linked_labels) {
                Ok(()) => {
                    let _ = std::fs::remove_file(links_record_path(root, &spec.name, &v.name));
                }
                Err(e) => {
                    worktree_kept = wt.exists();
                    error = Some(e);
                }
            }
        } else if !keep && dirty_after && error.is_none() {
            error = Some("uncommitted changes present (keeping worktree)".into());
        }

        results.push(VariantResult {
            variant: v.name.clone(),
            base_sha: base_sha.clone(),
            archived_ref: archived_ok.then_some(archived_ref),
            git_dirty_before: dirty_before,
            git_dirty_after: dirty_after,
            sealed_violation,
            exit_code,
            duration_ms,
            linked_dirs: linked_labels,
            worktree_kept,
            error,
        });
    }

    let summary = ExpResults {
        name: spec.name.clone(),
        base_sha,
        results,
    };
    let bytes = serde_json::to_vec_pretty(&summary).map_err(|e| e.to_string())?;
    crate::sys::write_atomic_nofollow(&results_path(root, &spec.name), &bytes).map_err(|e| e.to_string())?;
    if summary.results.iter().any(|r| r.sealed_violation) {
        return Err(format!("sealed experiment `{}` violated clean-tree invariant", spec.name));
    }
    Ok(summary)
}

pub fn load_results(root: &Path, name: &str) -> Result<ExpResults, String> {
    let name = sanitize_name(name)?;
    let p = results_path(root, &name);
    let raw = crate::sys::read_file_bounded(&p, 2 * 1024 * 1024)
        .map_err(|e| format!("no results for experiment {name}: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

/// CLI entrypoint: `trio exp [room-dir] new|run|compare|clean <name> [--keep] [--sealed] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut positional: Vec<String> = Vec::new();
    let mut keep = false;
    let mut sealed = false;
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--keep" => keep = true,
            "--sealed" => sealed = true,
            "--json" => as_json = true,
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => positional.push(s.to_string()),
        }
    }
    let is_sub = |s: &str| matches!(s, "new" | "run" | "compare" | "clean");
    let (root, rest) = if let Some(first) = positional.first() {
        if is_sub(first) {
            (std::env::current_dir().map_err(|e| e.to_string())?, &positional[..])
        } else {
            (PathBuf::from(first), &positional[1..])
        }
    } else {
        return Err("usage: trio exp [room-dir] new|run|compare|clean <name> [--keep] [--sealed] [--json]".into());
    };
    let sub = rest.first().map(String::as_str).unwrap_or("");
    let name = rest
        .get(1)
        .ok_or("usage: trio exp [room-dir] new|run|compare|clean <name> [--keep] [--sealed] [--json]")?;

    match sub {
        "new" => {
            let p = scaffold_spec(&root, name)?;
            println!("created {}", p.display());
        }
        "run" => {
            let res = run_experiment(&root, name, keep, sealed)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?);
            } else {
                print_results(&res);
            }
        }
        "compare" => {
            let res = load_results(&root, name)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?);
            } else {
                print_results(&res);
            }
        }
        "clean" => {
            let spec = load_spec(&root, name)?;
            for v in &spec.variants {
                let wt = worktree_root(&root, &spec.name, &v.name);
                if wt.exists() {
                    let links = load_recorded_links(&root, &spec.name, &v.name);
                    safe_remove_worktree(&root, &wt, &links)?;
                    let _ = std::fs::remove_file(links_record_path(&root, &spec.name, &v.name));
                    println!("removed {}", wt.display());
                }
            }
        }
        other => return Err(format!("unknown exp subcommand: {other}")),
    }
    Ok(())
}

fn print_results(res: &ExpResults) {
    println!("experiment: {} (base {})", res.name, &res.base_sha[..res.base_sha.len().min(8)]);
    for r in &res.results {
        let sealed_tag = if r.sealed_violation { " SEALED-VIOLATION" } else { "" };
        println!(
            "  {:16} exit={:<3} {:>6}ms dirty={}->{}{}",
            r.variant, r.exit_code, r.duration_ms, r.git_dirty_before, r.git_dirty_after, sealed_tag
        );
        if let Some(ref e) = r.error {
            println!("    error: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_and_load_spec_roundtrip() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-exp-spec-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let p = scaffold_spec(&root, "ab_test").unwrap();
        assert!(p.exists());
        let spec = load_spec(&root, "ab_test").unwrap();
        assert_eq!(spec.name, "ab_test");
        assert_eq!(spec.variants.len(), 2);
        assert!(spec.shared_target);
        assert!(sanitize_name("../evil").is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn safe_remove_worktree_refuses_untracked_reparse_point() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-exp-guard-{}-{nanos}", std::process::id()));
        let wt = root.join("wt");
        let target = root.join("target_data");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("precious.txt"), "keep me").unwrap();

        let link = wt.join("data");
        crate::sys::create_dir_link(&target, &link).unwrap();

        // Pass empty recorded_links so the unrecorded link triggers the hard refusal guard.
        let err = safe_remove_worktree(&root, &wt, &[]).unwrap_err();
        assert!(err.contains("REFUSING"), "expected refusal, got: {err}");
        assert!(target.join("precious.txt").exists(), "target data must remain untouched");

        // Unsafe relative recorded link must be refused before unlinking.
        let esc = resolve_safe_wt_link(&wt, "../escape");
        assert!(esc.is_err());

        // Non-colliding worktree paths.
        assert_ne!(
            worktree_root(&root, "latency-test", "baseline"),
            worktree_root(&root, "latency", "test-baseline")
        );

        // Now unlink safely and confirm target data is still intact.
        unlink_dir_link(&link).unwrap();
        assert!(target.join("precious.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shared_target_lock_excludes_concurrent_holder() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-exp-lock-{}-{nanos}", std::process::id()));
        let lock_path = root.join(".trio").join("cache").join("cargo-target.lock");
        let guard = crate::oslock::hold(&lock_path, std::time::Duration::ZERO).unwrap();
        assert!(crate::oslock::hold(&lock_path, std::time::Duration::from_millis(20)).is_err());
        drop(guard);
        assert!(crate::oslock::hold(&lock_path, std::time::Duration::ZERO).is_ok());
        let _ = std::fs::remove_dir_all(root);
    }
}
