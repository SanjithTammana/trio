//! Reusable token spend, cache efficiency, and optimization-hint analytics for Trio rooms.
//!
//! Used by both `trio spend [room-dir] [--json]` and the `spend_summary` MCP tool.

use crate::model::{Body, Event};
use crate::room::RoomCfg;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_CFG_BYTES: u64 = 1024 * 1024;
const MAX_LEDGER_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Default, Clone, Serialize)]
pub struct AgentSpend {
    pub runs: u64,
    pub failed_runs: u64,
    pub secs: u64,
    pub cost_usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_hit_ratio: f64,
    pub cache_write_ratio: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpendReport {
    pub room: String,
    pub total_runs: u64,
    pub total_failed_runs: u64,
    pub total_secs: u64,
    pub total_cost_usd: f64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_cache_write_tokens: u64,
    pub cache_hit_ratio: f64,
    pub cache_write_ratio: f64,
    pub agents: BTreeMap<String, AgentSpend>,
    pub hints: Vec<String>,
}

/// CLI entry point for `trio spend [room-dir] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with('-') => return Err("usage: trio spend [room-dir] [--json]".into()),
            _ if room_arg.is_none() => room_arg = Some(a.clone()),
            _ => return Err("usage: trio spend [room-dir] [--json]".into()),
        }
    }
    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let report = summarize(&root)?;
    if json_out {
        let out = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        println!("{out}");
    } else {
        print_human(&report);
    }
    Ok(())
}

fn print_human(r: &SpendReport) {
    println!(
        "{}: {} runs ({} failed), {}s, ${:.4}, cache hit {:.1}%",
        r.room,
        r.total_runs,
        r.total_failed_runs,
        r.total_secs,
        r.total_cost_usd,
        r.cache_hit_ratio * 100.0
    );
    for (agent, a) in &r.agents {
        println!(
            "  {agent}: {} runs ({} failed), {}s, ${:.4}, in={} out={} cache_read={} ({:.1}% hit)",
            a.runs,
            a.failed_runs,
            a.secs,
            a.cost_usd,
            a.input_tokens,
            a.output_tokens,
            a.cache_read_tokens,
            a.cache_hit_ratio * 100.0
        );
    }
    if !r.hints.is_empty() {
        println!("hints:");
        for h in &r.hints {
            println!("  - {h}");
        }
    }
}

fn ensure_regular_file(path: &Path) -> Result<bool, String> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(format!("{} is not a regular file", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// Read `.trio/room.toml` (capped at 1 MiB) without replaying the room ledger.
pub fn read_room_cfg(room_root: &Path) -> Result<RoomCfg, String> {
    let toml_path = room_root.join(".trio").join("room.toml");
    if !ensure_regular_file(&toml_path)? {
        return Ok(RoomCfg::default());
    }
    let file = File::open(&toml_path).map_err(|e| e.to_string())?;
    let mut raw = String::new();
    file.take(MAX_CFG_BYTES + 1)
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    if raw.len() as u64 > MAX_CFG_BYTES {
        return Err(format!("{} exceeded {MAX_CFG_BYTES} byte limit", toml_path.display()));
    }
    toml::from_str::<RoomCfg>(&raw).map_err(|e| e.to_string())
}

pub(crate) fn read_ledger_events(ledger_path: &Path) -> Result<Option<Vec<Event>>, String> {
    if !ensure_regular_file(ledger_path)? {
        return Ok(None);
    }
    let mut last_err = None;
    for attempt in 0..5 {
        match File::open(ledger_path) {
            Ok(f) => {
                let mut reader = BufReader::new(f.take(MAX_LEDGER_BYTES + 1));
                let mut events = Vec::new();
                let mut bytes = 0_u64;
                let mut line = String::new();
                let mut io_err = None;
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(n) => {
                            bytes += n as u64;
                            if bytes > MAX_LEDGER_BYTES {
                                return Err(format!(
                                    "ledger {} exceeded {MAX_LEDGER_BYTES} byte read limit",
                                    ledger_path.display()
                                ));
                            }
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if let Ok(ev) = serde_json::from_str::<Event>(trimmed) {
                                events.push(ev);
                            }
                        }
                        Err(e) => {
                            io_err = Some(e.to_string());
                            break;
                        }
                    }
                }
                if let Some(e) = io_err {
                    last_err = Some(e);
                } else {
                    return Ok(Some(events));
                }
            }
            Err(e) => last_err = Some(e.to_string()),
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    Err(format!(
        "failed to read ledger {}: {}",
        ledger_path.display(),
        last_err.unwrap_or_else(|| "unknown error".into())
    ))
}

fn ratio(cache_read: u64, input: u64, cache_write: u64) -> f64 {
    let denom = cache_read + input + cache_write;
    if denom == 0 {
        0.0
    } else {
        cache_read as f64 / denom as f64
    }
}

/// Summarize token/cost spend and deterministic optimization hints for `room_root`.
pub fn summarize(room_root: &Path) -> Result<SpendReport, String> {
    let cfg = read_room_cfg(room_root)?;
    let ledger_path = room_root.join(".trio").join("room.jsonl");
    let events = read_ledger_events(&ledger_path)?.unwrap_or_default();
    Ok(summarize_from_events(room_root, &cfg, &events))
}

pub(crate) fn summarize_from_events(
    room_root: &Path,
    cfg: &RoomCfg,
    events: &[Event],
) -> SpendReport {

    let mut agents: BTreeMap<String, AgentSpend> = BTreeMap::new();
    let mut total_cost = 0.0_f64;
    let mut total_runs = 0_u64;
    let mut total_failed = 0_u64;
    let mut total_secs = 0_u64;
    let mut total_in = 0_u64;
    let mut total_out = 0_u64;
    let mut total_cache_read = 0_u64;
    let mut total_cache_write = 0_u64;

    for ev in events {
        if let Body::RunFinished { agent, exit, secs, cost, tokens, .. } = &ev.body {
            let entry = agents.entry(agent.clone()).or_default();
            entry.runs += 1;
            total_runs += 1;
            if *exit != 0 {
                entry.failed_runs += 1;
                total_failed += 1;
            }
            entry.secs += *secs;
            total_secs += *secs;
            if let Some(c) = cost {
                entry.cost_usd += *c;
                total_cost += *c;
            }
            if let Some(t) = tokens {
                let inp = t.input.unwrap_or(0);
                let out = t.output.unwrap_or(0);
                let cr = t.cache_read.unwrap_or(0);
                let cw = t.cache_write.unwrap_or(0);
                entry.input_tokens += inp;
                entry.output_tokens += out;
                entry.cache_read_tokens += cr;
                entry.cache_write_tokens += cw;
                total_in += inp;
                total_out += out;
                total_cache_read += cr;
                total_cache_write += cw;
            }
        }
    }

    for entry in agents.values_mut() {
        entry.cache_hit_ratio = ratio(entry.cache_read_tokens, entry.input_tokens, entry.cache_write_tokens);
        entry.cache_write_ratio = ratio(entry.cache_write_tokens, entry.input_tokens, entry.cache_read_tokens);
    }
    let overall_hit = ratio(total_cache_read, total_in, total_cache_write);
    let overall_write = ratio(total_cache_write, total_in, total_cache_read);

    let mut hints = Vec::new();
    let total_prompt = total_in + total_cache_read + total_cache_write;
    if total_prompt > 10_000 && overall_hit < 0.30 {
        hints.push(format!(
            "low prompt cache hit ratio ({:.1}%): keep system/skill prefixes stable and avoid mid-session context churn",
            overall_hit * 100.0
        ));
    }
    if total_prompt > 10_000 && overall_write > 0.15 {
        hints.push(format!(
            "high cache-write churn ({:.1}%): consider stabilizing prefixes or tuning `cache_ttl`/`compact_at`",
            overall_write * 100.0
        ));
    }
    if total_runs >= 50 {
        hints.push(format!(
            "high room run count ({total_runs} runs): compact or start a fresh branch room to keep cache-read volume low"
        ));
    }
    if total_runs >= 4 && (total_failed as f64 / total_runs as f64) > 0.25 {
        hints.push(format!(
            "high run failure rate ({total_failed}/{total_runs}): configure a deterministic check_cmd/lint gate before LLM retries"
        ));
    }
    if total_cost > 0.10 && agents.len() > 1 {
        for (name, a) in &agents {
            let share = a.cost_usd / total_cost;
            if share > 0.70 {
                hints.push(format!(
                    "{name} accounts for {:.0}% of room spend (${:.2}): consider routing routine checks to a smaller model or deterministic tool",
                    share * 100.0,
                    a.cost_usd
                ));
            }
        }
    }

    let room = if cfg.name.trim().is_empty() {
        room_root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("room")
            .to_string()
    } else {
        cfg.name.clone()
    };

    SpendReport {
        room,
        total_runs,
        total_failed_runs: total_failed,
        total_secs,
        total_cost_usd: total_cost,
        total_input_tokens: total_in,
        total_output_tokens: total_out,
        total_cache_read_tokens: total_cache_read,
        total_cache_write_tokens: total_cache_write,
        cache_hit_ratio: overall_hit,
        cache_write_ratio: overall_write,
        agents,
        hints,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Tokens;
    use std::io::Write;

    #[test]
    fn summarize_computes_cache_ratios_and_hints() {
        let dir = std::env::temp_dir().join(format!("trio-spend-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir .trio");

        let mut f = File::create(dir.join(".trio").join("room.jsonl")).expect("create ledger");
        for (i, (agent, exit, cost, inp, cr)) in [
            ("claude", 0, 0.80, 12_000, 1_000),
            ("claude", 1, 0.20, 5_000, 500),
            ("codex", 1, 0.05, 1_000, 200),
            ("codex", 0, 0.05, 1_000, 300),
        ]
        .into_iter()
        .enumerate()
        {
            let ev = Event {
                id: format!("l{i}"),
                at: "2026-12-18T00:00:00Z".into(),
                from: agent.into(),
                body: Body::RunFinished {
                    agent: agent.into(),
                    exit,
                    secs: 5,
                    cost: Some(cost),
                    tokens: Some(Tokens {
                        input: Some(inp),
                        output: Some(100),
                        cache_read: Some(cr),
                        cache_write: Some(50),
                        ..Default::default()
                    }),
                    totals: None,
                },
            };
            writeln!(f, "{}", serde_json::to_string(&ev).expect("json")).expect("write");
        }

        let report = summarize(&dir).expect("summarize");
        assert_eq!(report.total_runs, 4);
        assert_eq!(report.total_failed_runs, 2);
        // 2000 / (2000 + 19000 + 200) = 2000 / 21200
        assert!((report.cache_hit_ratio - (2000.0 / 21200.0)).abs() < 1e-6);
        assert!(report.hints.iter().any(|h| h.contains("low prompt cache hit ratio")));
        assert!(report.hints.iter().any(|h| h.contains("high run failure rate")));
        assert!(report.hints.iter().any(|h| h.contains("claude accounts for")));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
