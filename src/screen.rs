//! GitHub repository screener (`trio screen <owner/repo> [--json]`).
//!
//! Fetches public repository metadata via `gh api` (pinned to `github.com`) plus
//! optional OpenSSF `scorecard`, and emits a deterministic integration recommendation.

use serde::Serialize;
use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

const SCREEN_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_JSON_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct RepoMeta {
    pub full_name: String,
    pub description: Option<String>,
    pub license: Option<String>,
    pub stars: u64,
    pub archived: bool,
    pub disabled: bool,
    pub language: Option<String>,
    pub pushed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScreenVerdict {
    pub repo: String,
    pub verdict: &'static str,
    pub score: u32,
    pub scorecard_score: Option<f64>,
    pub meta: RepoMeta,
    pub reasons: Vec<String>,
    pub integration_plan: &'static str,
}

/// Validate `owner/repo` against strict ASCII slug rules (no `..`, no leading `-`).
pub fn validate_repo_slug(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    let Some((owner, repo)) = s.split_once('/') else {
        return Err("expected <owner>/<repo>".into());
    };
    if repo.contains('/') {
        return Err("expected <owner>/<repo> with a single slash".into());
    }
    let valid_part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && !p.starts_with('-')
            && !p.contains("..")
            && p.bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.'))
    };
    if !valid_part(owner) || !valid_part(repo) {
        return Err(format!("invalid GitHub repository slug `{s}`"));
    }
    Ok(format!("{owner}/{repo}"))
}

fn is_stale_push(pushed_at: Option<&str>) -> bool {
    let Some(ts) = pushed_at else {
        return false;
    };
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(ts) else {
        return false;
    };
    let age = chrono::Utc::now().signed_duration_since(parsed.with_timezone(&chrono::Utc));
    age > chrono::Duration::days(365)
}

/// Deterministic repository posture & integration evaluator (no network/LLM needed).
pub fn evaluate_repo(meta: &RepoMeta, scorecard: Option<f64>) -> ScreenVerdict {
    if meta.archived || meta.disabled {
        return ScreenVerdict {
            repo: meta.full_name.clone(),
            verdict: "skip_archived_or_stale",
            score: 0,
            scorecard_score: scorecard,
            meta: meta.clone(),
            reasons: vec!["repository is archived or disabled".into()],
            integration_plan: "Skip adopting directly; only inspect specific algorithms if needed.",
        };
    }

    let stale = is_stale_push(meta.pushed_at.as_deref());
    let mut score: u32 = 0;
    let mut reasons = Vec::new();

    if stale {
        reasons.push("repository has not been pushed in > 365 days (stale)".into());
    } else if meta.pushed_at.is_some() {
        score += 1;
        reasons.push("recently maintained (pushed within 365 days)".into());
    }

    let license_ok = matches!(
        meta.license.as_deref(),
        Some("MIT" | "Apache-2.0" | "BSD-2-Clause" | "BSD-3-Clause" | "ISC" | "MPL-2.0")
    );
    if license_ok {
        score += 3;
        reasons.push(format!("permissive/compatible license ({})", meta.license.as_deref().unwrap_or("")));
    } else if let Some(lic) = &meta.license {
        score += 1;
        reasons.push(format!("check license compatibility ({lic}) before vendoring"));
    } else {
        reasons.push("no SPDX license detected".into());
    }

    if meta.stars >= 500 {
        score += 2;
        reasons.push(format!("widely adopted ({} stars)", meta.stars));
    } else if meta.stars >= 50 {
        score += 1;
        reasons.push(format!("moderate adoption ({} stars)", meta.stars));
    }

    let scorecard_strong = scorecard.is_some_and(|s| s >= 7.0);
    if let Some(sc) = scorecard {
        if sc >= 7.0 {
            score += 3;
            reasons.push(format!("strong OpenSSF Scorecard ({sc:.1}/10)"));
        } else if sc >= 5.0 {
            score += 2;
            reasons.push(format!("adequate OpenSSF Scorecard ({sc:.1}/10)"));
        } else {
            reasons.push(format!("low OpenSSF Scorecard ({sc:.1}/10)"));
        }
    } else {
        reasons.push("OpenSSF Scorecard unavailable (install `scorecard` to verify supply-chain score)".into());
    }

    let (verdict, integration_plan) = if stale {
        ("skip_archived_or_stale", "Repository appears stale (> 1 year without pushes); skip or borrow only isolated ideas.")
    } else if !license_ok {
        ("caution_license", "Do not vendor source; wrap as external CLI or re-implement cleanly.")
    } else if scorecard_strong && score >= 7 {
        ("adopt_or_wrap_cli", "Wrap as an optional single-binary CLI in `src/tools.rs` or vendor core crate after lockfile review.")
    } else {
        ("borrow_pattern", "Borrow the core algorithm/pattern cleanly rather than adding an unverified runtime dependency.")
    };

    ScreenVerdict {
        repo: meta.full_name.clone(),
        verdict,
        score,
        scorecard_score: scorecard,
        meta: meta.clone(),
        reasons,
        integration_plan,
    }
}

fn run_bounded_json(bin: &PathBuf, args: &[&str], env_host: Option<&str>) -> Result<serde_json::Value, String> {
    let mut cmd = crate::sys::command(bin);
    if let Some(host) = env_host {
        cmd.env("GH_HOST", host);
    }
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_h = std::thread::spawn(move || {
        let Some(r) = stdout else { return Vec::new() };
        let mut buf = Vec::new();
        let _ = r.take((MAX_JSON_BYTES + 1) as u64).read_to_end(&mut buf);
        buf
    });
    let err_h = std::thread::spawn(move || {
        let Some(r) = stderr else { return Vec::new() };
        let mut buf = Vec::new();
        let _ = r.take(16 * 1024).read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + SCREEN_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} timed out after {}s", bin.display(), SCREEN_TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => break Err(e.to_string()),
        }
    }?;
    let raw = out_h.join().unwrap_or_default();
    let _err = err_h.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("{} exited with status {status}", bin.display()));
    }
    if raw.len() > MAX_JSON_BYTES {
        return Err(format!("{} response exceeded {MAX_JSON_BYTES} bytes", bin.display()));
    }
    serde_json::from_slice(&raw).map_err(|e| format!("parse json: {e}"))
}

/// Screen a GitHub repository `<owner>/<repo>` on `github.com` using `gh api` and optional `scorecard`.
pub fn screen_repo(raw_slug: &str) -> Result<ScreenVerdict, String> {
    let slug = validate_repo_slug(raw_slug)?;
    let gh = crate::tools::find_in_path("gh")
        .ok_or_else(|| "`gh` CLI not found on PATH (install GitHub CLI and run `gh auth login`)".to_string())?;
    let endpoint = format!("repos/{slug}");
    let json = run_bounded_json(&gh, &["api", "--hostname", "github.com", &endpoint], Some("github.com"))?;
    let resolved_slug = json["full_name"].as_str().unwrap_or(&slug).to_string();

    let meta = RepoMeta {
        full_name: resolved_slug.clone(),
        description: json["description"].as_str().map(str::to_string),
        license: json["license"]["spdx_id"]
            .as_str()
            .filter(|s| *s != "NOASSERTION")
            .map(str::to_string),
        stars: json["stargazers_count"].as_u64().unwrap_or(0),
        archived: json["archived"].as_bool().unwrap_or(false),
        disabled: json["disabled"].as_bool().unwrap_or(false),
        language: json["language"].as_str().map(str::to_string),
        pushed_at: json["pushed_at"].as_str().map(str::to_string),
    };

    let repo_arg = format!("--repo=github.com/{resolved_slug}");
    let scorecard = crate::tools::find_in_path("scorecard")
        .and_then(|sc_bin| run_bounded_json(&sc_bin, &[&repo_arg, "--format=json"], None).ok())
        .and_then(|v| v["score"].as_f64());

    Ok(evaluate_repo(&meta, scorecard))
}

/// CLI entry point for `trio screen <owner/repo> [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut slug: Option<String> = None;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with('-') => return Err("usage: trio screen <owner/repo> [--json]".into()),
            _ if slug.is_none() => slug = Some(a.clone()),
            _ => return Err("usage: trio screen <owner/repo> [--json]".into()),
        }
    }
    let slug = slug.ok_or("usage: trio screen <owner/repo> [--json]")?;
    let verdict = screen_repo(&slug)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&verdict).map_err(|e| e.to_string())?);
    } else {
        println!(
            "{}: {} (score {}/9) — {}",
            verdict.repo, verdict.verdict, verdict.score, verdict.integration_plan
        );
        for r in &verdict.reasons {
            println!("  - {r}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_repo_slug_accepts_clean_and_rejects_traversal() {
        assert_eq!(validate_repo_slug("SanjithTammana/trio").unwrap(), "SanjithTammana/trio");
        assert!(validate_repo_slug("bad").is_err());
        assert!(validate_repo_slug("../evil/repo").is_err());
        assert!(validate_repo_slug("owner/repo/extra").is_err());
        assert!(validate_repo_slug("-owner/repo").is_err());
        assert!(validate_repo_slug("owner/repo;rm").is_err());
    }

    #[test]
    fn evaluate_repo_classifies_archived_stale_unscored_and_healthy() {
        let base = RepoMeta {
            full_name: "egraphs-good/egg".into(),
            description: Some("e-graphs".into()),
            license: Some("MIT".into()),
            stars: 2000,
            archived: false,
            disabled: false,
            language: Some("Rust".into()),
            pushed_at: Some(chrono::Utc::now().to_rfc3339()),
        };
        assert_eq!(evaluate_repo(&base, Some(7.5)).verdict, "adopt_or_wrap_cli");
        assert_eq!(evaluate_repo(&base, None).verdict, "borrow_pattern");

        let mut stale = base.clone();
        stale.pushed_at = Some("2020-01-01T00:00:00Z".into());
        assert_eq!(evaluate_repo(&stale, Some(8.0)).verdict, "skip_archived_or_stale");

        let mut archived = base.clone();
        archived.archived = true;
        assert_eq!(evaluate_repo(&archived, None).verdict, "skip_archived_or_stale");

        let mut unlicensed = base.clone();
        unlicensed.license = None;
        assert_eq!(evaluate_repo(&unlicensed, None).verdict, "caution_license");
    }
}
