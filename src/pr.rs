//! GitHub PR status, CI check rollup, review-comment sync, and PR creation for Trio rooms.
//!
//! Uses `git` and `gh` directly via `crate::sys::command` with explicit argv, scrubbed env,
//! EOF pipe draining, and bounded timeouts. `sync-reviews` defaults to dry-run (`--apply` posts).

use crate::model::Body;
use crate::room::Room;
use serde::Serialize;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const GIT_TIMEOUT: Duration = Duration::from_secs(10);
const GH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUT_BYTES: usize = 512 * 1024;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct CiSummary {
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrReviewNote {
    pub id: String,
    pub author: String,
    pub state: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PrStatus {
    pub open: bool,
    pub branch: String,
    pub number: Option<u64>,
    pub title: Option<String>,
    pub state: Option<String>,
    pub url: Option<String>,
    pub review_decision: Option<String>,
    pub ci: CiSummary,
    pub reviews: Vec<PrReviewNote>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncReport {
    pub branch: String,
    pub apply: bool,
    pub posted: usize,
    pub skipped_existing: usize,
    pub notes: Vec<PrReviewNote>,
}

pub fn is_protected_branch(branch: &str) -> bool {
    matches!(branch.trim(), "main" | "master" | "HEAD")
}

/// Drain a pipe to EOF while retaining only the first `cap + 1` bytes so we can detect truncation
/// without blocking the child on a full pipe.
fn drain_bounded<R: Read + Send + 'static>(pipe: Option<R>, cap: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let Some(mut r) = pipe else {
            return Vec::new();
        };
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

fn run_cmd(
    root: &Path,
    bin: &Path,
    args: &[&str],
    timeout: Duration,
    scrub_git_env: bool,
) -> Result<(bool, String, String), String> {
    let mut cmd = crate::sys::command(bin);
    if scrub_git_env {
        for var in [
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_SYSTEM",
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
        ] {
            cmd.env_remove(var);
        }
    }
    cmd.args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    let out_h = drain_bounded(child.stdout.take(), MAX_OUT_BYTES);
    let err_h = drain_bounded(child.stderr.take(), 64 * 1024);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} timed out after {}s", bin.display(), timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => break Err(e.to_string()),
        }
    }?;
    let raw_out = out_h.join().unwrap_or_default();
    let raw_err = err_h.join().unwrap_or_default();
    if raw_out.len() > MAX_OUT_BYTES {
        return Err(format!("{} output exceeded {MAX_OUT_BYTES} bytes", bin.display()));
    }
    Ok((
        status.success(),
        String::from_utf8_lossy(&raw_out).into_owned(),
        String::from_utf8_lossy(&raw_err).into_owned(),
    ))
}

fn current_branch(root: &Path) -> Result<String, String> {
    let git = crate::tools::find_in_path("git").ok_or("git not found on PATH")?;
    let (ok, out, err) = run_cmd(root, &git, &["rev-parse", "--abbrev-ref", "HEAD"], GIT_TIMEOUT, true)?;
    if !ok {
        return Err(err.lines().next().unwrap_or("git rev-parse failed").to_string());
    }
    let branch = out.trim().to_string();
    if branch.is_empty() {
        return Err("could not determine current git branch".into());
    }
    Ok(branch)
}

/// Parse `gh pr view --json ...` output into a typed `PrStatus`.
pub fn parse_pr_status(branch: &str, v: &serde_json::Value) -> PrStatus {
    let mut ci = CiSummary::default();
    if let Some(checks) = v.get("statusCheckRollup").and_then(serde_json::Value::as_array) {
        for c in checks {
            let conclusion = c
                .get("conclusion")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            let state = c
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            if matches!(conclusion.as_str(), "SUCCESS" | "NEUTRAL" | "SKIPPED")
                || state == "SUCCESS"
            {
                ci.passed += 1;
            } else if matches!(
                conclusion.as_str(),
                "FAILURE"
                    | "ERROR"
                    | "TIMED_OUT"
                    | "CANCELLED"
                    | "ACTION_REQUIRED"
                    | "STARTUP_FAILURE"
                    | "STALE"
            ) || matches!(state.as_str(), "FAILURE" | "ERROR")
            {
                ci.failed += 1;
            } else {
                ci.pending += 1;
            }
        }
    }

    let mut reviews = Vec::new();
    if let Some(arr) = v.get("reviews").and_then(serde_json::Value::as_array) {
        for (idx, r) in arr.iter().enumerate() {
            let body = r
                .get("body")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if body.is_empty() {
                continue;
            }
            let author = r
                .get("author")
                .and_then(|a| a.get("login"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("reviewer")
                .to_string();
            let state = r
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("COMMENTED")
                .to_string();
            let id = r
                .get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{author}-{state}-{idx}"));
            reviews.push(PrReviewNote {
                id,
                author,
                state,
                body: body.chars().take(1000).collect(),
            });
        }
    }

    let state = v.get("state").and_then(serde_json::Value::as_str).map(str::to_string);
    let open = state
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("OPEN"));

    PrStatus {
        open,
        branch: branch.to_string(),
        number: v.get("number").and_then(serde_json::Value::as_u64),
        title: v.get("title").and_then(serde_json::Value::as_str).map(str::to_string),
        state,
        url: v.get("url").and_then(serde_json::Value::as_str).map(str::to_string),
        review_decision: v
            .get("reviewDecision")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        ci,
        reviews,
    }
}

/// Filter out review notes whose `[pr-review:<id>]` tag already appears in `existing_summaries`.
pub fn dedupe_review_notes<'a>(
    notes: &'a [PrReviewNote],
    existing_summaries: &HashSet<String>,
) -> Vec<&'a PrReviewNote> {
    notes
        .iter()
        .filter(|n| {
            let tag = format!("[pr-review:{}]", n.id);
            !existing_summaries.iter().any(|s| s.contains(&tag))
        })
        .collect()
}

/// Inspect the GitHub PR and CI check rollup for the current branch in `root`.
pub fn status(root: &Path) -> Result<PrStatus, String> {
    let branch = current_branch(root)?;
    let gh = crate::tools::find_in_path("gh")
        .ok_or("`gh` CLI not found on PATH (install GitHub CLI and run `gh auth login`)")?;
    let (ok, out, err) = run_cmd(
        root,
        &gh,
        &[
            "pr",
            "view",
            "--json",
            "number,title,state,url,reviewDecision,statusCheckRollup,reviews",
        ],
        GH_TIMEOUT,
        false,
    )?;
    if !ok {
        let low = err.to_ascii_lowercase();
        if low.contains("no pull requests found")
            || low.contains("could not find pull request")
            || low.contains("no git remotes")
            || low.contains("none of the git remotes")
            || low.contains("not a git repository")
            || low.contains("no remote")
        {
            return Ok(PrStatus {
                open: false,
                branch,
                number: None,
                title: None,
                state: None,
                url: None,
                review_decision: None,
                ci: CiSummary::default(),
                reviews: Vec::new(),
            });
        }
        return Err(err.lines().next().unwrap_or("gh pr view failed").to_string());
    }
    let val: serde_json::Value =
        serde_json::from_str(&out).map_err(|e| format!("parse gh pr view json: {e}"))?;
    Ok(parse_pr_status(&branch, &val))
}

/// Pull PR review comments into the room ledger (dry-run by default; pass `apply = true` to post).
pub fn sync_reviews(root: &Path, apply: bool) -> Result<SyncReport, String> {
    let st = status(root)?;
    if !st.open {
        return Ok(SyncReport {
            branch: st.branch,
            apply,
            posted: 0,
            skipped_existing: 0,
            notes: Vec::new(),
        });
    }
    let _lock = if apply && root.join(".trio").is_dir() {
        Some(crate::oslock::hold(
            &root.join(".trio").join("pr-sync.lock"),
            Duration::from_secs(5),
        )?)
    } else {
        None
    };

    let ledger_path = root.join(".trio").join("room.jsonl");
    let events = crate::spend::read_ledger_events(&ledger_path)?.unwrap_or_default();
    let existing: HashSet<String> = events
        .into_iter()
        .filter_map(|ev| match ev.body {
            Body::Message { summary, .. } if ev.from == "github" => Some(summary),
            _ => None,
        })
        .collect();
    let fresh: Vec<PrReviewNote> = dedupe_review_notes(&st.reviews, &existing)
        .into_iter()
        .cloned()
        .collect();
    let skipped_existing = st.reviews.len().saturating_sub(fresh.len());

    let mut posted = 0usize;
    if apply && !fresh.is_empty() {
        let room = Room::open_to_post(root).map_err(|e| e.to_string())?;
        for note in &fresh {
            let safe_first = note
                .body
                .lines()
                .next()
                .unwrap_or("")
                .replace('@', "");
            let raw_summary = format!(
                "[pr-review:{}] {} ({}): {}",
                note.id, note.author, note.state, safe_first
            );
            let summary = crate::model::clip(&raw_summary, 140);
            // Post under `github` provenance (never room owner) so external text cannot spoof verdicts or wake agents.
            room.say("github", &summary, Some(note.body.clone()))?;
            posted += 1;
        }
        let _ = crate::hook::poke(root);
    }

    Ok(SyncReport {
        branch: st.branch,
        apply,
        posted,
        skipped_existing,
        notes: fresh,
    })
}

/// Create a GitHub PR for the current branch (refuses `main`/`master`/`HEAD`).
pub fn create_pr(root: &Path, title: &str, body: &str, draft: bool) -> Result<String, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("PR title must not be empty".into());
    }
    let branch = current_branch(root)?;
    if is_protected_branch(&branch) {
        return Err(format!("refusing to create PR from protected branch `{branch}`"));
    }
    let gh = crate::tools::find_in_path("gh")
        .ok_or("`gh` CLI not found on PATH (install GitHub CLI and run `gh auth login`)")?;
    let mut args = vec![
        "pr", "create", "--head", &branch, "--title", title, "--body", body,
    ];
    if draft {
        args.push("--draft");
    }
    let (ok, out, err) = run_cmd(root, &gh, &args, GH_TIMEOUT, true)?;
    if !ok {
        return Err(err.lines().next().unwrap_or("gh pr create failed").to_string());
    }
    Ok(out.trim().to_string())
}

/// CLI entry point for `trio pr [room-dir] status | sync-reviews [--apply] | create --title "<t>" [--body "<b>"] [--draft] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut json_out = false;
    let mut rest = Vec::new();
    for a in args {
        if a == "--json" {
            json_out = true;
        } else {
            rest.push(a.clone());
        }
    }
    let (root, sub_args) = match rest.first().map(String::as_str) {
        Some("status" | "sync-reviews" | "create") => (
            std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
            &rest[..],
        ),
        Some(dir) if rest.len() >= 2 => (PathBuf::from(dir), &rest[1..]),
        _ => return Err(usage().into()),
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;

    match sub_args.first().map(String::as_str) {
        Some("status") => {
            let st = status(&root)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&st).map_err(|e| e.to_string())?);
            } else if !st.open {
                println!("branch `{}`: no open pull request", st.branch);
            } else {
                println!(
                    "PR #{} ({}): {} | CI: {} pass, {} fail, {} pending",
                    st.number.unwrap_or(0),
                    st.state.as_deref().unwrap_or("OPEN"),
                    st.title.as_deref().unwrap_or(""),
                    st.ci.passed,
                    st.ci.failed,
                    st.ci.pending
                );
                if let Some(u) = st.url {
                    println!("  {u}");
                }
            }
        }
        Some("sync-reviews") => {
            let apply = sub_args[1..].iter().any(|a| a == "--apply");
            let rep = sync_reviews(&root, apply)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "sync-reviews ({}): {} new, {} skipped ({})",
                    rep.branch,
                    rep.notes.len(),
                    rep.skipped_existing,
                    if apply { format!("posted {}", rep.posted) } else { "dry-run; pass --apply".into() }
                );
            }
        }
        Some("create") => {
            let mut title = None;
            let mut body = String::new();
            let mut draft = false;
            let mut i = 1usize;
            while i < sub_args.len() {
                match sub_args[i].as_str() {
                    "--title" => {
                        i += 1;
                        title = Some(sub_args.get(i).ok_or("--title requires text")?.clone());
                    }
                    "--body" => {
                        i += 1;
                        body = sub_args.get(i).ok_or("--body requires text")?.clone();
                    }
                    "--draft" => draft = true,
                    _ => return Err(usage().into()),
                }
                i += 1;
            }
            let url = create_pr(&root, &title.ok_or(usage())?, &body, draft)?;
            if json_out {
                println!("{}", serde_json::json!({ "url": url }));
            } else {
                println!("{url}");
            }
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}

fn usage() -> &'static str {
    "usage: trio pr [room-dir] status | sync-reviews [--apply] | create --title \"<t>\" [--body \"<b>\"] [--draft] [--json]"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pr_status_counts_ci_and_dedupes_reviews() {
        let sample = serde_json::json!({
            "number": 42,
            "title": "Add PR sync",
            "state": "OPEN",
            "url": "https://github.com/SanjithTammana/trio/pull/42",
            "reviewDecision": "CHANGES_REQUESTED",
            "statusCheckRollup": [
                { "conclusion": "SUCCESS" },
                { "conclusion": "FAILURE" },
                { "status": "IN_PROGRESS" }
            ],
            "reviews": [
                { "id": "r1", "author": { "login": "alice" }, "state": "CHANGES_REQUESTED", "body": "Fix timeout." },
                { "id": "r2", "author": { "login": "bob" }, "state": "APPROVED", "body": "   " }
            ]
        });

        let st = parse_pr_status("feat/pr", &sample);
        assert!(st.open);
        assert_eq!(st.number, Some(42));
        assert_eq!(st.ci, CiSummary { passed: 1, failed: 1, pending: 1 });
        assert_eq!(st.reviews.len(), 1);
        assert_eq!(st.reviews[0].id, "r1");

        let mut existing = HashSet::new();
        assert_eq!(dedupe_review_notes(&st.reviews, &existing).len(), 1);
        existing.insert("[pr-review:r1] alice (CHANGES_REQUESTED): Fix timeout.".into());
        assert!(dedupe_review_notes(&st.reviews, &existing).is_empty());

        assert!(is_protected_branch("main"));
        assert!(is_protected_branch("master"));
        assert!(!is_protected_branch("feat/pr"));

        // Merged PR must report open = false, and STARTUP_FAILURE must count as failed.
        let merged = serde_json::json!({
            "number": 43,
            "state": "MERGED",
            "statusCheckRollup": [{ "conclusion": "STARTUP_FAILURE" }]
        });
        let m_st = parse_pr_status("old-branch", &merged);
        assert!(!m_st.open);
        assert_eq!(m_st.ci.failed, 1);
    }
}
