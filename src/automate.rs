//! Deterministic automation miner over Trio room ledgers.
//!
//! Identifies repeated prompts/controls in `.trio/room.jsonl`, classifies them
//! into deterministic `check_cmd` / `justfile` / `script` / `skill_or_rule` targets,
//! and estimates saved LLM tokens and USD.

use crate::model::Body;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct AutomationSuggestion {
    pub pattern: String,
    pub count: usize,
    pub target: &'static str,
    pub recommendation: String,
    pub sample_summaries: Vec<String>,
    pub est_saved_tokens: u64,
    pub est_saved_usd: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutomateReport {
    pub room: String,
    pub min_count: usize,
    pub events_scanned: usize,
    pub suggestions: Vec<AutomationSuggestion>,
}

/// Normalize a prompt/control summary so repeated tasks with different numbers,
/// item IDs (e.g. `XF12`), or file paths cluster together.
pub fn normalize_pattern(text: &str) -> String {
    let mut tokens = Vec::new();
    for raw in text.split_whitespace() {
        let trimmed = raw.trim_matches(|c: char| matches!(c, ',' | '.' | ':' | ';' | '"' | '\'' | '(' | ')'));
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains('/') || trimmed.contains('\\') {
            tokens.push("<path>".to_string());
        } else if trimmed.chars().all(|c| c.is_ascii_digit()) {
            tokens.push("<num>".to_string());
        } else if is_item_id(trimmed) {
            tokens.push("<item>".to_string());
        } else {
            tokens.push(trimmed.to_ascii_lowercase());
        }
    }
    tokens.join(" ")
}

fn is_item_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    let letters = bytes.iter().take_while(|b| b.is_ascii_uppercase()).count();
    if letters == 0 {
        return false;
    }
    let rest = if bytes.get(letters) == Some(&b'-') {
        &bytes[letters + 1..]
    } else {
        &bytes[letters..]
    };
    !rest.is_empty() && rest.iter().all(|b| b.is_ascii_digit())
}

fn classify_target(pattern: &str) -> (&'static str, String) {
    let check_words = ["test", "lint", "clippy", "check", "build", "format", "fmt", "verify", "typecheck"];
    if check_words.iter().any(|w| pattern.contains(w)) {
        return (
            "check_cmd",
            "Move into `check_cmd` in `.trio/room.toml` or a `justfile` recipe so agents run it deterministically without LLM turns.".into(),
        );
    }
    let script_words = ["search", "scan", "export", "sync", "generate", "parse", "migrate", "release", "bump", "clean"];
    if script_words.iter().any(|w| pattern.contains(w)) {
        return (
            "script",
            "Extract a deterministic script (`scripts/` or `just` recipe) and invoke it via `just` / `trio verify` instead of prompting an LLM.".into(),
        );
    }
    (
        "skill_or_rule",
        "Capture as a thin `SKILL.md` or `constrain` rule so it loads just-in-time instead of being re-typed in chat.".into(),
    )
}

struct PatternBucket {
    count: usize,
    has_message: bool,
    samples: Vec<String>,
}

/// Analyze `.trio/room.jsonl` in `room_root` for repeated workflows occurring at least `min_count` times.
pub fn analyze(room_root: &Path, min_count: usize) -> Result<AutomateReport, String> {
    let min_count = min_count.clamp(2, 100);
    let cfg = crate::spend::read_room_cfg(room_root)?;
    let ledger_path = room_root.join(".trio").join("room.jsonl");
    let events = crate::spend::read_ledger_events(&ledger_path)?.unwrap_or_default();
    let spend = crate::spend::summarize_from_events(room_root, &cfg, &events);

    let avg_tokens_per_run = (spend.total_input_tokens + spend.total_output_tokens)
        .checked_div(spend.total_runs)
        .unwrap_or(0);
    let avg_cost_per_run = if spend.total_runs > 0 {
        spend.total_cost_usd / spend.total_runs as f64
    } else {
        0.0
    };

    let mut groups: BTreeMap<String, PatternBucket> = BTreeMap::new();
    let mut scanned = 0usize;

    for ev in events {
        let (summary, is_message) = match ev.body {
            Body::Message { summary, .. } => (summary, true),
            Body::Control { summary, .. } => (summary, false),
            _ => continue,
        };
        scanned += 1;
        let pat = normalize_pattern(&summary);
        if pat.is_empty() {
            continue;
        }
        let bucket = groups.entry(pat).or_insert_with(|| PatternBucket {
            count: 0,
            has_message: false,
            samples: Vec::new(),
        });
        bucket.count += 1;
        bucket.has_message |= is_message;
        if bucket.samples.len() < 3 && !bucket.samples.contains(&summary) {
            bucket.samples.push(summary);
        }
    }

    let mut suggestions: Vec<AutomationSuggestion> = groups
        .into_iter()
        .filter(|(_, b)| b.count >= min_count)
        .map(|(pattern, b)| {
            let avoided = if b.has_message { (b.count - 1) as u64 } else { 0 };
            let (target, recommendation) = classify_target(&pattern);
            AutomationSuggestion {
                pattern,
                count: b.count,
                target,
                recommendation,
                sample_summaries: b.samples,
                est_saved_tokens: avoided * avg_tokens_per_run,
                est_saved_usd: ((avoided as f64 * avg_cost_per_run) * 10000.0).round() / 10000.0,
            }
        })
        .collect();

    suggestions.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.pattern.cmp(&b.pattern)));
    suggestions.truncate(50);

    Ok(AutomateReport {
        room: spend.room,
        min_count,
        events_scanned: scanned,
        suggestions,
    })
}

/// CLI entry point for `trio automate [room-dir] [--min-count N] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut min_count = 2usize;
    let mut json_out = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_out = true,
            "--min-count" => {
                i += 1;
                let raw = args.get(i).ok_or("--min-count requires an integer")?;
                min_count = raw.parse::<usize>().map_err(|_| format!("invalid --min-count: {raw}"))?;
            }
            s if s.starts_with('-') => return Err("usage: trio automate [room-dir] [--min-count N] [--json]".into()),
            _ if room_arg.is_none() => room_arg = Some(args[i].clone()),
            _ => return Err("usage: trio automate [room-dir] [--min-count N] [--json]".into()),
        }
        i += 1;
    }
    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let report = analyze(&root, min_count)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else if report.suggestions.is_empty() {
        println!("{}: no repeated patterns (>= {}) found across {} events", report.room, report.min_count, report.events_scanned);
    } else {
        println!("{}: {} automation candidates ({} events scanned)", report.room, report.suggestions.len(), report.events_scanned);
        for s in &report.suggestions {
            println!("  [{}x -> {}] \"{}\" (est. save {} tok / ${:.4})", s.count, s.target, s.pattern, s.est_saved_tokens, s.est_saved_usd);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Event;
    use crate::usage::Tokens;
    use std::io::Write;

    #[test]
    fn normalize_and_cluster_repeated_prompts() {
        assert_eq!(
            normalize_pattern("Run clippy and tests on XF12 in src/main.rs"),
            "run clippy and tests on <item> in <path>"
        );

        let dir = std::env::temp_dir().join(format!("trio-automate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir .trio");
        let mut f = std::fs::File::create(dir.join(".trio").join("room.jsonl")).expect("create ledger");

        for (i, summary) in [
            "Run clippy and tests on XF1 in src/a.rs",
            "Run clippy and tests on XF2 in src/b.rs",
            "Export CSV report 1 to out/a.csv",
            "Export CSV report 2 to out/b.csv",
        ]
        .into_iter()
        .enumerate()
        {
            let ev = Event {
                id: format!("l{i}"),
                at: "2026-12-18T00:00:00Z".into(),
                from: "user".into(),
                body: Body::Message {
                    summary: summary.into(),
                    detail: None,
                    items: Vec::new(),
                    mentions: Vec::new(),
                },
            };
            writeln!(f, "{}", serde_json::to_string(&ev).expect("json")).expect("write");
        }
        let fin = Event {
            id: "l99".into(),
            at: "2026-12-18T00:00:00Z".into(),
            from: "claude".into(),
            body: Body::RunFinished {
                agent: "claude".into(),
                exit: 0,
                secs: 5,
                cost: Some(0.50),
                tokens: Some(Tokens { input: Some(1000), output: Some(200), ..Default::default() }),
                totals: None,
            },
        };
        writeln!(f, "{}", serde_json::to_string(&fin).expect("json")).expect("write");

        let report = analyze(&dir, 2).expect("analyze");
        assert_eq!(report.suggestions.len(), 2);
        assert!(report.suggestions.iter().any(|s| s.target == "check_cmd" && s.count == 2));
        assert!(report.suggestions.iter().any(|s| s.target == "script" && s.count == 2 && s.est_saved_tokens == 1200));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
