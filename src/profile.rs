//! Adaptive user profile (`.trio/profile.json`) and zero-loss deterministic handoff (`trio handoff`).
//!
//! Closes the adaptation loop mechanically instead of growing prose rules:
//! - Git co-change pairs surface related files that are frequently edited together.
//! - Ledger run outcomes track per-agent reliability and average runtime.
//! - Repeat failures and interrupts emit executable preflight check proposals.
//! - `trio handoff` produces a zero-token continuation snapshot from ledger + git state.

use crate::model::Body;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const PROFILE_REL: &str = ".trio/profile.json";
const MAX_PROFILE_BYTES: u64 = 512 * 1024;
const HALF_LIFE_DAYS: f64 = 14.0;
const MAX_COCHANGE_PAIRS: usize = 25;
const MAX_FILES_PER_COMMIT: usize = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoChangePair {
    pub a: String,
    pub b: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentPrior {
    pub agent: String,
    pub runs: usize,
    pub failures: usize,
    pub avg_secs: u64,
    pub success_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserProfile {
    pub version: u32,
    pub half_life_days: f64,
    pub cochange_pairs: Vec<CoChangePair>,
    pub agent_priors: Vec<AgentPrior>,
    pub controls_recorded: usize,
    pub preflight_proposals: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HandoffSnapshot {
    pub branch: String,
    pub head_sha: String,
    pub dirty_files: Vec<String>,
    pub recent_commits: Vec<String>,
    pub recent_messages: Vec<String>,
    pub active_constraints: Vec<String>,
    pub preflight_proposals: Vec<String>,
}

/// Exponential decay weight with a 14-day half-life: `0.5^(age_days / HALF_LIFE_DAYS)`.
pub fn decay_weight(age_days: f64) -> f64 {
    if !age_days.is_finite() || age_days <= 0.0 {
        return 1.0;
    }
    0.5_f64.powf(age_days / HALF_LIFE_DAYS)
}

fn git_stdout(repo: &Path, args: &[&str]) -> Option<String> {
    let git = crate::tools::find_in_path("git")?;
    let out = crate::sys::safe_git_command(&git, repo)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Mine co-change file pairs from the last 100 commits with commit-age decay.
fn mine_cochanges(repo: &Path) -> Vec<CoChangePair> {
    let Some(raw) = git_stdout(repo, &["log", "--name-only", "--pretty=format:---COMMIT---", "-n", "100"]) else {
        return Vec::new();
    };
    let mut scores: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut commit_idx = 0usize;
    for block in raw.split("---COMMIT---") {
        let mut files: Vec<String> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| l.replace('\\', "/"))
            .collect();
        files.sort();
        files.dedup();
        if files.len() < 2 || files.len() > MAX_FILES_PER_COMMIT {
            continue;
        }
        // Approximate age smoothly across recent commits so newer habits outweigh stale ones.
        let weight = decay_weight(commit_idx as f64 * 0.5);
        commit_idx += 1;
        for i in 0..files.len() {
            for j in (i + 1)..files.len() {
                let key = (files[i].clone(), files[j].clone());
                *scores.entry(key).or_insert(0.0) += weight;
            }
        }
    }
    let mut pairs: Vec<CoChangePair> = scores
        .into_iter()
        .map(|((a, b), score)| CoChangePair {
            a,
            b,
            score: (score * 100.0).round() / 100.0,
        })
        .collect();
    pairs.sort_by(|x, y| y.score.total_cmp(&x.score).then_with(|| x.a.cmp(&y.a)));
    pairs.truncate(MAX_COCHANGE_PAIRS);
    pairs
}

pub fn load(root: &Path) -> UserProfile {
    let p = root.join(PROFILE_REL);
    let Ok(raw) = crate::sys::read_file_bounded(&p, MAX_PROFILE_BYTES) else {
        return UserProfile {
            version: 1,
            half_life_days: HALF_LIFE_DAYS,
            ..Default::default()
        };
    };
    serde_json::from_str(&raw).unwrap_or(UserProfile {
        version: 1,
        half_life_days: HALF_LIFE_DAYS,
        ..Default::default()
    })
}

pub fn refresh(root: &Path) -> Result<UserProfile, String> {
    let cochange_pairs = mine_cochanges(root);
    let ledger = root.join(".trio").join("room.jsonl");
    let events = crate::spend::read_ledger_events(&ledger)?.unwrap_or_default();

    let mut per_agent: BTreeMap<String, (usize, usize, u64)> = BTreeMap::new();
    let mut controls_recorded = 0usize;
    for ev in &events {
        match &ev.body {
            Body::RunFinished { agent, exit, secs, .. } => {
                let e = per_agent.entry(agent.clone()).or_insert((0, 0, 0));
                e.0 += 1;
                if *exit != 0 {
                    e.1 += 1;
                }
                e.2 = e.2.saturating_add(*secs);
            }
            Body::Control { .. } => {
                controls_recorded += 1;
            }
            _ => {}
        }
    }

    let mut preflight_proposals = Vec::new();
    let agent_priors: Vec<AgentPrior> = per_agent
        .into_iter()
        .map(|(agent, (runs, failures, total_secs))| {
            let success_rate = if runs > 0 {
                (((runs - failures) as f64 / runs as f64) * 1000.0).round() / 1000.0
            } else {
                1.0
            };
            if runs >= 3 && failures >= 2 {
                preflight_proposals.push(format!(
                    "Agent `{agent}` had {failures}/{runs} non-zero runs: add a deterministic preflight command before waking `{agent}`."
                ));
            }
            AgentPrior {
                agent,
                runs,
                failures,
                avg_secs: if runs > 0 { total_secs / runs as u64 } else { 0 },
                success_rate,
            }
        })
        .collect();

    if controls_recorded >= 3 {
        preflight_proposals.push(format!(
            "{controls_recorded} manual hold/constrain overrides recorded: consider promoting recurring constraints into room.toml or a preflight script."
        ));
    }

    let profile = UserProfile {
        version: 1,
        half_life_days: HALF_LIFE_DAYS,
        cochange_pairs,
        agent_priors,
        controls_recorded,
        preflight_proposals,
    };
    let trio_dir = root.join(".trio");
    if crate::sys::is_reparse_or_symlink(&trio_dir) {
        return Err("refusing to write profile through linked .trio directory".into());
    }
    let bytes = serde_json::to_vec_pretty(&profile).map_err(|e| e.to_string())?;
    crate::sys::write_atomic_nofollow(&root.join(PROFILE_REL), &bytes).map_err(|e| e.to_string())?;
    Ok(profile)
}

/// Produce a zero-loss, zero-token handoff snapshot from git + `.trio/room.jsonl`.
pub fn handoff(root: &Path) -> Result<HandoffSnapshot, String> {
    let branch = git_stdout(root, &["branch", "--show-current"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "detached".to_string());
    let head_sha = git_stdout(root, &["rev-parse", "--short", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let dirty_files = git_stdout(root, &["status", "--porcelain"])
        .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).take(25).collect())
        .unwrap_or_default();
    let recent_commits = git_stdout(root, &["log", "--oneline", "-n", "8"])
        .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();

    let ledger = root.join(".trio").join("room.jsonl");
    let events = crate::spend::read_ledger_events(&ledger)?.unwrap_or_default();
    let mut recent_messages = Vec::new();
    let mut held_items: BTreeMap<String, String> = BTreeMap::new();
    let mut item_notes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ev in &events {
        match &ev.body {
            Body::Message { summary, .. } => {
                recent_messages.push(format!("[{}] {}: {}", ev.at, ev.from, summary));
            }
            Body::Control { verb, item, text, summary } => match verb.as_str() {
                "hold" => {
                    held_items.insert(item.clone(), summary.clone());
                }
                "resume" => {
                    held_items.remove(item);
                }
                "constrain" => {
                    let note = text.as_deref().unwrap_or(summary.as_str()).to_string();
                    item_notes.entry(item.clone()).or_default().push(note);
                }
                "clear" => {
                    item_notes.remove(item);
                }
                _ => {}
            },
            _ => {}
        }
    }
    let mut active_constraints: Vec<String> = Vec::new();
    for (item, summary) in held_items {
        active_constraints.push(format!("hold {item}: {summary}"));
    }
    for (item, notes) in item_notes {
        for n in notes {
            active_constraints.push(format!("constrain {item}: {n}"));
        }
    }
    if recent_messages.len() > 10 {
        recent_messages = recent_messages.split_off(recent_messages.len() - 10);
    }
    if active_constraints.len() > 10 {
        active_constraints = active_constraints.split_off(active_constraints.len() - 10);
    }

    let profile = load(root);
    Ok(HandoffSnapshot {
        branch,
        head_sha,
        dirty_files,
        recent_commits,
        recent_messages,
        active_constraints,
        preflight_proposals: profile.preflight_proposals,
    })
}

/// CLI entrypoint: `trio profile [room-dir] [refresh|show] [--json]`.
pub fn cmd_profile(args: &[String]) -> Result<(), String> {
    let mut positional: Vec<String> = Vec::new();
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => positional.push(s.to_string()),
        }
    }
    let is_sub = |s: &str| matches!(s, "refresh" | "show");
    let (root, rest) = if let Some(first) = positional.first() {
        if is_sub(first) {
            (std::env::current_dir().map_err(|e| e.to_string())?, &positional[..])
        } else {
            (PathBuf::from(first), &positional[1..])
        }
    } else {
        (std::env::current_dir().map_err(|e| e.to_string())?, &positional[..])
    };
    let sub = rest.first().map(String::as_str).unwrap_or("refresh");
    let profile = match sub {
        "show" => load(&root),
        "refresh" => refresh(&root)?,
        other => return Err(format!("unknown profile subcommand: {other}")),
    };
    if as_json {
        println!("{}", serde_json::to_string_pretty(&profile).map_err(|e| e.to_string())?);
    } else {
        println!("profile (half-life {}d): {} co-change pairs, {} agent priors",
            profile.half_life_days, profile.cochange_pairs.len(), profile.agent_priors.len());
        for p in profile.cochange_pairs.iter().take(5) {
            println!("  co-change {:>5.2}  {} <-> {}", p.score, p.a, p.b);
        }
        for a in &profile.agent_priors {
            println!("  agent {:10} runs={} fail={} avg={}s ok={:.0}%",
                a.agent, a.runs, a.failures, a.avg_secs, a.success_rate * 100.0);
        }
        for prop in &profile.preflight_proposals {
            println!("  proposal: {prop}");
        }
    }
    Ok(())
}

/// Format a `HandoffSnapshot` as clean Markdown (shared by `trio handoff` and `GET /api/handoff`).
pub fn format_handoff_markdown(snap: &HandoffSnapshot) -> String {
    let mut out = format!("# Trio Handoff ({} @ {})\n", snap.branch, snap.head_sha);
    if !snap.dirty_files.is_empty() {
        out.push_str("\n## Dirty Files\n");
        for f in &snap.dirty_files {
            out.push_str(&format!("- {f}\n"));
        }
    }
    if !snap.recent_commits.is_empty() {
        out.push_str("\n## Recent Commits\n");
        for c in &snap.recent_commits {
            out.push_str(&format!("- {c}\n"));
        }
    }
    if !snap.active_constraints.is_empty() {
        out.push_str("\n## Active Constraints\n");
        for c in &snap.active_constraints {
            out.push_str(&format!("- {c}\n"));
        }
    }
    if !snap.recent_messages.is_empty() {
        out.push_str("\n## Recent Messages\n");
        for m in &snap.recent_messages {
            out.push_str(&format!("- {m}\n"));
        }
    }
    if !snap.preflight_proposals.is_empty() {
        out.push_str("\n## Preflight Proposals\n");
        for p in &snap.preflight_proposals {
            out.push_str(&format!("- {p}\n"));
        }
    }
    out
}

/// CLI entrypoint: `trio handoff [room-dir] [--json]`.
pub fn cmd_handoff(args: &[String]) -> Result<(), String> {
    let mut room_dir: Option<PathBuf> = None;
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => {
                if room_dir.is_some() {
                    return Err("usage: trio handoff [room-dir] [--json]".into());
                }
                room_dir = Some(PathBuf::from(s));
            }
        }
    }
    let root = room_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let snap = handoff(&root)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?);
    } else {
        print!("{}", format_handoff_markdown(&snap));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Event;
    use crate::source::append;

    #[test]
    fn decay_weight_halves_at_half_life() {
        assert!((decay_weight(0.0) - 1.0).abs() < 1e-9);
        assert!((decay_weight(HALF_LIFE_DAYS) - 0.5).abs() < 1e-9);
        assert!((decay_weight(HALF_LIFE_DAYS * 2.0) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn refresh_and_handoff_capture_failures_and_constraints() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-profile-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join(".trio")).unwrap();
        let ledger = root.join(".trio").join("room.jsonl");
        for i in 0..3 {
            append(
                &ledger,
                &Event {
                    id: format!("r{i}"),
                    at: "2026-12-18T12:00".into(),
                    from: "codex".into(),
                    body: Body::RunFinished {
                        agent: "codex".into(),
                        exit: if i < 2 { 1 } else { 0 },
                        secs: 10,
                        cost: None,
                        tokens: None,
                        totals: None,
                    },
                },
            )
            .unwrap();
        }
        append(
            &ledger,
            &Event {
                id: "c1".into(),
                at: "2026-12-18T12:01".into(),
                from: "you".into(),
                body: Body::Control {
                    verb: "constrain".into(),
                    item: "t1".into(),
                    text: Some("no push".into()),
                    summary: "keep local".into(),
                },
            },
        )
        .unwrap();
        append(
            &ledger,
            &Event {
                id: "s1".into(),
                at: "2026-12-18T12:02".into(),
                from: "you".into(),
                body: Body::Message {
                    summary: "ship phase 5".into(),
                    detail: None,
                    mentions: vec![],
                    items: vec![],
                },
            },
        )
        .unwrap();

        let p = refresh(&root).unwrap();
        assert_eq!(p.agent_priors.len(), 1);
        assert_eq!(p.agent_priors[0].failures, 2);
        assert!(!p.preflight_proposals.is_empty());

        let h = handoff(&root).unwrap();
        assert_eq!(h.recent_messages.len(), 1);
        assert!(h.recent_messages[0].contains("ship phase 5"));
        assert_eq!(h.active_constraints.len(), 1);
        assert!(h.active_constraints[0].contains("no push"));

        // Clearing the constraint must remove it from effective active_constraints.
        append(
            &ledger,
            &Event {
                id: "c2".into(),
                at: "2026-12-18T12:03".into(),
                from: "you".into(),
                body: Body::Control {
                    verb: "clear".into(),
                    item: "t1".into(),
                    text: None,
                    summary: "cleared".into(),
                },
            },
        )
        .unwrap();
        let h2 = handoff(&root).unwrap();
        assert!(h2.active_constraints.is_empty(), "cleared constraint leaked: {:?}", h2.active_constraints);
        let _ = std::fs::remove_dir_all(root);
    }
}
