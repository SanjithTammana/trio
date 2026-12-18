//! Deterministic task routing advisor (`trio route [room-dir] "<task>" [--json]`).
//!
//! Routes tasks across 3 tiers to minimize frontier-model spend:
//! 1. `deterministic_tool` — zero-token local CLI (`rg`, `biome`, `ruff`, `trio verify`, etc.)
//! 2. `small_model` — fast/cheap tier (`haiku`, `flash`, local model)
//! 3. `frontier_model` — high-reasoning model paired with `trio context` trait slicing

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct RouteDecision {
    pub task: String,
    pub tier: &'static str,
    pub recommended: String,
    pub reason: String,
    pub est_token_class: &'static str,
}

fn has_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// Deterministically classify `task` into `deterministic_tool`, `small_model`, or `frontier_model`.
pub fn route_task(room_root: &Path, task: &str) -> Result<RouteDecision, String> {
    let trimmed = task.trim();
    if trimmed.is_empty() {
        return Err("task description must not be empty".into());
    }
    let low = trimmed.to_ascii_lowercase();
    let inv = crate::tools::inventory(room_root).ok();
    let tool_ready = |name: &str| {
        inv.as_ref()
            .and_then(|i| i.tools.iter().find(|t| t.name == name))
            .is_some_and(|t| t.enabled && t.installed)
    };

    if has_any(
        &low,
        &[
            "architect",
            "security review",
            "concurrency",
            "race condition",
            "formal proof",
            "kani",
            "refactor across",
            "migration plan",
            "design",
            "without editing",
            "review ",
        ],
    ) {
        return Ok(RouteDecision {
            task: trimmed.into(),
            tier: "frontier_model",
            recommended: "Opus / Pro / GPT-6.2 + `trio context` slice".into(),
            reason: "High-consequence reasoning benefits from a frontier model with tightly scoped context.".into(),
            est_token_class: "2k-8k tok",
        });
    }

    if has_any(&low, &["lint", "clippy", "format", "fmt", "typecheck", "autofix"]) {
        let cmd = if tool_ready("biome") {
            "trio optimize --apply (uses biome)"
        } else if tool_ready("ruff") {
            "trio optimize --apply (uses ruff)"
        } else {
            "trio optimize --dry-run (or trio verify --stage lint)"
        };
        return Ok(RouteDecision {
            task: trimmed.into(),
            tier: "deterministic_tool",
            recommended: cmd.into(),
            reason: "Mechanical lint/format fixes need zero LLM tokens.".into(),
            est_token_class: "0 tok",
        });
    }
    if has_any(&low, &["grep", "search files", "find file", "locate symbol"]) {
        let cmd = if tool_ready("rg") {
            "rg / fd"
        } else {
            "trio context \"<query>\""
        };
        return Ok(RouteDecision {
            task: trimmed.into(),
            tier: "deterministic_tool",
            recommended: cmd.into(),
            reason: "Exact code search is instant and free with local index/CLI tools.".into(),
            est_token_class: "0 tok",
        });
    }
    if has_any(&low, &["secret scan", "cve", "dependency audit", "security scan", "gitleaks"]) {
        return Ok(RouteDecision {
            task: trimmed.into(),
            tier: "deterministic_tool",
            recommended: "trio verify --stage security".into(),
            reason: "Run deterministic offline scanners before waking an LLM for triage.".into(),
            est_token_class: "0 tok",
        });
    }
    if has_any(&low, &["pr status", "ci status", "spend", "cost summary", "storage usage", "cache status"]) {
        return Ok(RouteDecision {
            task: trimmed.into(),
            tier: "deterministic_tool",
            recommended: "trio pr status / trio spend / trio storage / trio cache".into(),
            reason: "Status inspection is built directly into Trio's CLI and Harness tab.".into(),
            est_token_class: "0 tok",
        });
    }

    if has_any(
        &low,
        &["typo", "rename", "readme", "docstring", "comment", "summarize", "boilerplate", "fixture", "changelog"],
    ) {
        return Ok(RouteDecision {
            task: trimmed.into(),
            tier: "small_model",
            recommended: "Haiku / Flash / local model".into(),
            reason: "Routine bounded edits and summaries perform well on fast, low-cost models.".into(),
            est_token_class: "500-2k tok",
        });
    }

    Ok(RouteDecision {
        task: trimmed.into(),
        tier: "small_model",
        recommended: "Sonnet / Flash first; escalate to frontier only on failure".into(),
        reason: "Default to cost-efficient tier and escalate only when complexity warrants it.".into(),
        est_token_class: "1k-4k tok",
    })
}

/// CLI entry point for `trio route [room-dir] "<task>" [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut positionals = Vec::new();
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with('-') => return Err("usage: trio route [room-dir] \"<task>\" [--json]".into()),
            _ => positionals.push(a.clone()),
        }
    }
    let (root, task) = match positionals.as_slice() {
        [t] => (std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?, t.clone()),
        [dir, t] => (PathBuf::from(dir), t.clone()),
        _ => return Err("usage: trio route [room-dir] \"<task>\" [--json]".into()),
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let decision = route_task(&root, &task)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&decision).map_err(|e| e.to_string())?);
    } else {
        println!("[{}] ({}) -> {}", decision.tier, decision.est_token_class, decision.recommended);
        println!("  {}", decision.reason);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_deterministic_small_and_frontier_tiers() {
        let dir = std::env::temp_dir().join(format!("trio-route-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        assert_eq!(route_task(&dir, "fix lint and format issues").unwrap().tier, "deterministic_tool");
        assert_eq!(route_task(&dir, "fix typo in README").unwrap().tier, "small_model");
        assert_eq!(route_task(&dir, "security review of concurrency race condition").unwrap().tier, "frontier_model");
        assert_eq!(route_task(&dir, "review concurrency in the formatter without editing").unwrap().tier, "frontier_model");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
