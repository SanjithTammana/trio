//! Usage-aware routing (V3 amendment E2). Each agent is `ok`, `low` or `out`, from sources that
//! are documented or observed, never guessed:
//! - Claude: the status-line JSON (`rate_limits.five_hour` / `seven_day`, each with
//!   `used_percentage` and `resets_at`; documented for Pro, Max and Ultra), which `trio statusline`
//!   copies to `~/.trio/usage/claude.json`. Only interactive sessions render a status line, so
//!   the reading is as fresh as the last one; its age is shown with it.
//! - Codex: `token_count` events in its session logs (`rate_limits.primary` / `secondary`, each
//!   with `used_percent`, `window_minutes` and `resets_at`). Observed, not documented.
//! - A run that fails on a usage limit: out until the reset it reports. When the user runs Claude
//!   with its retry watchdog on, a limit comes as a `system`/`api_retry` event with
//!   `usage_limit.resets_at` and `rate_limit_type`; otherwise the reset its message names, else
//!   a cooldown. Trio does not turn the watchdog on: it changes how a run waits, and on a limit
//!   further off than its cap the run fails without the event anyway.
//! - Spend per run: Claude's `total_cost_usd` (`--output-format json`), and Codex's
//!   `turn.completed.usage` tokens times the published per-token rate (an estimate). The room's
//!   `[budget]` caps a day.

use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A window at or above this share used makes the agent `low`.
pub const LOW_AT: f64 = 85.0;
/// How long a limit stop lasts when its message names no reset time.
const COOLDOWN_MIN: i64 = 60;
/// How long an agent whose model server refused it stays out before it is tried again.
const UNREACHABLE_MIN: i64 = 5;
/// The window a local model server's reading uses when it does not answer (`local.rs`).
pub const OFFLINE: &str = "server";
/// Session-log bytes read from the end when looking for the latest Codex reading.
const TAIL_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Window {
    /// "5h", "7d", "weekly", …
    pub label: String,
    /// Percent of the window used, 0 to 100.
    pub used: f64,
    /// When the window resets, on the ledger clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets: Option<String>,
    #[serde(skip)]
    pub resets_epoch: Option<i64>,
}

/// One reading of an agent's windows and where it came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub windows: Vec<Window>,
    /// Epoch seconds when the source recorded it.
    pub observed: i64,
    pub source: &'static str,
}

/// A run that hit a usage limit: out until `until` (epoch seconds).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stop {
    pub until: i64,
    pub reason: String,
    /// Only this agent's model is out (its server answers, but does not serve it): agents on
    /// other models of the same server stay in. Otherwise the whole account is out.
    pub model_only: bool,
}

/// What the island shows and routing reads.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Usage {
    /// ok | low | out
    pub state: &'static str,
    /// When `out` ends, on the ledger clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub windows: Vec<Window>,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub source: &'static str,
    /// When the window reading was taken, on the ledger clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed: Option<String>,
    /// Dollars spent today by this room's runs (estimated for Codex).
    pub spent_today: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
}

impl Usage {
    pub fn out(&self) -> bool {
        self.state == "out"
    }
    /// "out until 15:00 (5h window used up)", for status lines.
    pub fn why(&self) -> String {
        let until = self.until.as_deref().map(|u| format!(" until {}", hhmm(u))).unwrap_or_default();
        let reason = self.reason.as_deref().map(|r| format!(" ({r})")).unwrap_or_default();
        format!("{}{until}{reason}", self.state)
    }
}

/// `2026-11-24T15:00` -> `15:00`.
pub fn hhmm(at: &str) -> &str {
    at.split_once('T').map_or(at, |(_, t)| t)
}

pub fn clock(epoch: i64) -> String {
    Local.timestamp_opt(epoch, 0).single().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).unwrap_or_default()
}

pub fn epoch_now() -> i64 {
    Local::now().timestamp()
}

/// Combine a window reading, a limit stop, today's spend and the budget into one state.
pub fn assess(reading: Option<&Reading>, stop: Option<&Stop>, spent: f64, budget: Option<f64>, now: i64) -> Usage {
    // A window whose reset has passed is empty again, whatever the stale reading says. A full
    // window that names no reset is trusted for COOLDOWN_MIN after it was read, no longer.
    let windows: Vec<Window> = reading
        .map(|r| {
            r.windows
                .iter()
                .map(|w| {
                    let ends = w.resets_epoch.or_else(|| (w.used >= 100.0).then_some(r.observed + COOLDOWN_MIN * 60));
                    if ends.is_some_and(|t| t <= now) { Window { used: 0.0, resets: None, resets_epoch: None, ..w.clone() } } else { Window { resets_epoch: ends, resets: ends.map(clock), ..w.clone() } }
                })
                .collect()
        })
        .unwrap_or_default();
    let full = windows.iter().filter(|w| w.used >= 100.0).max_by_key(|w| w.resets_epoch.unwrap_or(i64::MAX));
    let high = windows.iter().filter(|w| w.used >= LOW_AT).max_by(|a, b| a.used.total_cmp(&b.used));
    let (state, until, reason) = if let Some(s) = stop.filter(|s| s.until > now) {
        ("out", Some(s.until), Some(s.reason.clone()))
    } else if let Some(w) = full {
        let why = if w.label == OFFLINE { "its model server is not answering".to_string() } else { format!("{} window used up", w.label) };
        ("out", w.resets_epoch, Some(why))
    } else if let Some(b) = budget.filter(|b| spent >= *b) {
        ("out", next_midnight(now), Some(format!("today's ${b:.2} budget is spent")))
    } else if let Some(w) = high {
        ("low", None, Some(format!("{} window at {:.0}%", w.label, w.used)))
    } else {
        ("ok", None, None)
    };
    Usage {
        state,
        until: until.map(clock),
        reason,
        windows,
        source: reading.map_or("", |r| r.source),
        observed: reading.map(|r| clock(r.observed)),
        spent_today: (spent * 100.0).round() / 100.0,
        budget,
    }
}

fn next_midnight(now: i64) -> Option<i64> {
    let d = Local.timestamp_opt(now, 0).single()?.date_naive().succ_opt()?;
    Local.from_local_datetime(&d.and_time(NaiveTime::MIN)).earliest().map(|t| t.timestamp())
}

// ---- Claude: the status-line copy ---------------------------------------------------------

/// `~/.trio/usage/claude.json`, or under `TRIO_HOME` when set (as the hook store does).
pub fn claude_file() -> Option<PathBuf> {
    let trio = crate::paths::trio_home()?;
    Some(trio.join("usage").join("claude.json"))
}

/// What `trio statusline` stores: the epoch it ran and the status line's `rate_limits` as given.
#[derive(Serialize, Deserialize)]
pub struct ClaudeCopy {
    pub at: i64,
    pub rate_limits: serde_json::Value,
}

/// Read `rate_limits` from a status-line JSON object (the documented field names): the
/// subscription windows, and the spend limit a Claude apps gateway sets.
pub fn claude_windows(rate_limits: &serde_json::Value) -> Vec<Window> {
    [("five_hour", "5h"), ("seven_day", "7d"), ("spend_limit", "spend")]
        .iter()
        .filter_map(|(key, label)| {
            let w = rate_limits.get(key)?;
            let used = w.get("used_percentage").and_then(serde_json::Value::as_f64)?;
            let resets_epoch = w.get("resets_at").and_then(epoch_of);
            let label = match w.get("period").and_then(serde_json::Value::as_str) {
                Some(p) if *key == "spend_limit" => format!("{p} spend"),
                _ => label.to_string(),
            };
            Some(Window { label, used: used.clamp(0.0, 100.0), resets: resets_epoch.map(clock), resets_epoch })
        })
        .collect()
}

/// Epoch seconds from a number (seconds, or milliseconds when that large) or an RFC 3339 string.
fn epoch_of(v: &serde_json::Value) -> Option<i64> {
    if let Some(n) = v.as_f64() {
        let n = n as i64;
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    DateTime::parse_from_rfc3339(v.as_str()?).ok().map(|d| d.timestamp())
}

pub fn claude_reading(path: &Path) -> Option<Reading> {
    let c: ClaudeCopy = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let windows = claude_windows(&c.rate_limits);
    (!windows.is_empty()).then_some(Reading { windows, observed: c.at, source: "Claude status line" })
}

// ---- Codex: session logs ------------------------------------------------------------------

/// The newest session log under `~/.codex/sessions/YYYY/MM/DD/`, by name order then mtime. Reads
/// three directory levels newest first, so the cost does not grow with history.
pub fn codex_latest_log(sessions: &Path) -> Option<PathBuf> {
    let newest_dir = |p: &Path| -> Option<PathBuf> {
        // Only the dated YYYY / MM / DD folders: anything else would sort after the digits.
        let dated = |p: &Path| p.file_name().is_some_and(|n| !n.is_empty() && n.to_string_lossy().bytes().all(|b| b.is_ascii_digit()));
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir() && dated(p)).collect();
        v.sort();
        v.pop()
    };
    let day = newest_dir(&newest_dir(&newest_dir(sessions)?)?)?;
    std::fs::read_dir(day)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("rollout-") && e.file_name().to_string_lossy().ends_with(".jsonl"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// The latest `token_count` reading with rate limits in a session log's tail.
pub fn codex_reading(log: &Path) -> Option<Reading> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(log).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    // Skip a line cut by the tail start; read newest first.
    let lines = text.lines().skip(usize::from(start > 0));
    lines.collect::<Vec<_>>().into_iter().rev().find_map(codex_line)
}

fn codex_line(line: &str) -> Option<Reading> {
    // Only event records whose payload is a token count; chat text is never parsed.
    let mut cut = line.len().min(256);
    while !line.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = &line[..cut];
    if !head.contains("\"event_msg\"") || !head.contains("\"token_count\"") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v.get("type")?.as_str()? != "event_msg" || v.pointer("/payload/type")?.as_str()? != "token_count" {
        return None;
    }
    let observed = DateTime::parse_from_rfc3339(v.get("timestamp")?.as_str()?).ok()?.timestamp();
    let rate = v.pointer("/payload/rate_limits")?;
    let windows: Vec<Window> = ["primary", "secondary"]
        .iter()
        .filter_map(|k| {
            let w = rate.get(k)?;
            let used = w.get("used_percent")?.as_f64()?;
            let minutes = w.get("window_minutes").and_then(serde_json::Value::as_i64);
            let resets_epoch = w.get("resets_at").and_then(epoch_of);
            Some(Window { label: minutes.map_or_else(|| k.to_string(), span), used: used.clamp(0.0, 100.0), resets: resets_epoch.map(clock), resets_epoch })
        })
        .collect();
    (!windows.is_empty()).then_some(Reading { windows, observed, source: "Codex session log" })
}

/// The session log of Codex thread `id`: `rollout-<time>-<id>.jsonl` under a dated folder,
/// searched newest day first, at most `DAYS_SEARCHED` days back.
pub fn codex_log_of(sessions: &Path, id: &str) -> Option<PathBuf> {
    const DAYS_SEARCHED: usize = 400;
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return None;
    }
    let dated = |p: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).ok().into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| !n.is_empty() && n.to_string_lossy().bytes().all(|b| b.is_ascii_digit()))).collect();
        v.sort();
        v.reverse();
        v
    };
    let suffix = format!("-{id}.jsonl");
    dated(sessions)
        .iter()
        .flat_map(|y| dated(y))
        .flat_map(|m| dated(&m))
        .take(DAYS_SEARCHED)
        .find_map(|d| std::fs::read_dir(d).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("rollout-") && n.ends_with(&suffix) })))
}

/// The context of a Codex session after its latest turn, from its log's last `token_count`:
/// (`last_token_usage.total_tokens`, `model_context_window`).
pub fn codex_context(log: &Path) -> Option<(u64, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(log).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines().skip(usize::from(start > 0)).collect::<Vec<_>>().into_iter().rev().find_map(|line| {
        let mut cut = line.len().min(256);
        while !line.is_char_boundary(cut) {
            cut -= 1;
        }
        if !line[..cut].contains("\"token_count\"") {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if v.pointer("/payload/type")?.as_str()? != "token_count" {
            return None;
        }
        let info = v.pointer("/payload/info")?;
        Some((info.pointer("/last_token_usage/total_tokens")?.as_u64()?, info.get("model_context_window")?.as_u64()?))
    })
}

/// 300 -> "5h", 10080 -> "7d".
fn span(minutes: i64) -> String {
    match minutes {
        m if m % 1440 == 0 => format!("{}d", m / 1440),
        m if m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

// ---- Run output ---------------------------------------------------------------------------

/// What a run's stdout says, when it is structured (Claude `--output-format json`, Codex
/// `--json`). Plain text output is left as the reply, unparsed.
#[derive(Debug, Default, PartialEq)]
pub struct RunOut {
    pub structured: bool,
    pub reply: Option<String>,
    pub cost: Option<f64>,
    pub error: bool,
    /// Error text the output carried, for limit detection.
    pub error_text: String,
    /// A usage limit the run reported in structured form: (resets at, epoch seconds; which window).
    pub limit: Option<(i64, Option<String>)>,
    /// Tokens and context fill, as reported (see `Totals` for which numbers are session totals).
    pub tokens: Option<Tokens>,
    /// What a resumed session reports as running totals: Claude's `total_cost_usd`, Codex's
    /// `turn.completed.usage` (observed 2026-12-17: both grow across `--resume` / `exec resume`
    /// runs of one session). The room subtracts the previous run's to get this run's.
    pub totals: Option<Totals>,
    /// The session the run reports it ran in (Claude's `session_id`, Codex's `thread_id`).
    pub session: Option<String>,
}

/// One run's tokens and how full the session's context is after it. Every field is optional:
/// a harness that does not report one leaves it unknown, never zero.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    /// Input not read from the prompt cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_5m: Option<u64>,
    /// Tokens in the context after the run (its last request plus its answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    /// The model's context window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

impl Tokens {
    /// Context used, percent of the window, when both are known.
    pub fn fill(&self) -> Option<f64> {
        match (self.context, self.window) {
            (Some(c), Some(w)) if w > 0 => Some(c as f64 * 100.0 / w as f64),
            _ => None,
        }
    }
    fn is_empty(&self) -> bool {
        *self == Tokens::default()
    }
}

/// A session's running totals as a run reported them, and the session they belong to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// Codex: input (cached included), cached input and output tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
}

/// This run's share of running totals: `now` minus the previous run's `before` in the same
/// session. A total that went down (a new session, a reset) or has no earlier reading counts
/// whole, so spend is over-counted rather than lost.
pub fn per_run(now: &Totals, before: Option<&Totals>) -> Totals {
    // The counters are one sample: if any went down (a reset), none of them can be trusted as a
    // base, and the whole reading counts.
    let fell = |x: Option<u64>, b: Option<u64>| matches!((x, b), (Some(x), Some(b)) if x < b);
    let before = before.filter(|b| b.session == now.session).filter(|b| {
        !(fell(now.input, b.input) || fell(now.cached, b.cached) || fell(now.output, b.output) || matches!((now.cost, b.cost), (Some(x), Some(c)) if x < c))
    });
    let n = |x: Option<u64>, b: Option<u64>| x.map(|x| b.filter(|b| *b <= x).map_or(x, |b| x - b));
    Totals {
        session: now.session.clone(),
        cost: now.cost.map(|c| before.and_then(|b| b.cost).filter(|b| *b <= c).map_or(c, |b| c - b)),
        input: n(now.input, before.and_then(|b| b.input)),
        cached: n(now.cached, before.and_then(|b| b.cached)),
        output: n(now.output, before.and_then(|b| b.output)),
    }
}

/// Dollars for Codex tokens at `(input, cached input, output)` per-million rates.
pub fn price((i, c, o): (f64, f64, f64), input: u64, cached: u64, output: u64) -> f64 {
    ((input.saturating_sub(cached)) as f64 * i + cached as f64 * c + output as f64 * o) / 1_000_000.0
}

/// The usage limit a Claude stream-json run was stopped by: `{"type":"system","subtype":"api_retry",
/// "usage_limit":{"resets_at":<epoch s>,"rate_limit_type":"seven_day"}}` (documented, v2.1.348+),
/// counted only when nothing but the result came after it: a run that waited, recovered and then
/// failed for another reason was not stopped by the limit.
pub fn claude_limit(lines: &[serde_json::Value]) -> Option<(i64, Option<String>)> {
    let last = lines.iter().rev().find(|v| v.get("type").and_then(|t| t.as_str()) != Some("result"))?;
    std::iter::once(last).find_map(|v| {
        if v.get("type")?.as_str()? != "system" || v.get("subtype")?.as_str()? != "api_retry" {
            return None;
        }
        let u = v.get("usage_limit")?;
        let at = u.get("resets_at")?.as_i64().or_else(|| u.get("resets_at")?.as_f64().map(|f| f as i64))?;
        Some((at, u.get("rate_limit_type").and_then(|t| t.as_str()).map(str::to_string)))
    })
}

/// A structured limit as a stop: "Claude's seven-day limit" until its reset.
pub fn stop_from_limit((until, kind): (i64, Option<String>)) -> Stop {
    let window = match kind.as_deref() {
        Some("five_hour") => "5-hour limit".to_string(),
        Some("seven_day") => "weekly limit".to_string(),
        Some(k) => format!("{} limit", k.replace('_', "-")),
        None => "usage limit".to_string(),
    };
    Stop { until, reason: format!("hit its {window}; resets {}", clock(until)), model_only: false }
}

/// Dollars per million tokens: (input, cached input, output), from the published price list.
pub fn codex_rates(model: &str) -> Option<(f64, f64, f64)> {
    match model {
        "gpt-6.2-sol" => Some(CODEX_TOP_RATES),
        _ => None,
    }
}

/// The highest known Codex price: what a Codex run on a model without a known price is counted
/// at, so switching models never takes runs out of the daily budget (an over-count, never under).
pub const CODEX_TOP_RATES: (f64, f64, f64) = (2.0, 0.10, 10.0);

/// The model a wake template names (`-m x` or `-c model="x"`).
pub fn model_of(wake: &[String]) -> Option<String> {
    wake.iter().position(|a| a == "-m" || a == "--model").and_then(|i| wake.get(i + 1)).cloned().or_else(|| {
        wake.iter().find_map(|a| a.strip_prefix("model=").map(|m| m.trim_matches('"').to_string()))
    })
}

pub fn parse_output(stdout: &str, rates: Option<(f64, f64, f64)>) -> RunOut {
    let t = stdout.trim();
    // Antigravity (`agy -p --output-format json`): one object with `status` and `response`.
    if t.starts_with('{')
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(t)
        && v.get("conversation_id").is_some()
        && let Some(status) = v.get("status").and_then(|x| x.as_str())
    {
        let error = status != "SUCCESS";
        let response = v.get("response").and_then(|x| x.as_str()).map(str::to_string);
        let error_text = if error {
            let detail = v.get("error").map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())).unwrap_or_default();
            format!("{status} {detail} {}", response.clone().unwrap_or_default())
        } else {
            String::new()
        };
        return RunOut { structured: true, reply: response.filter(|r| !error && !r.trim().is_empty()), cost: None, error, error_text, limit: None, ..RunOut::default() };
    }
    // Claude: one JSON object (JSON lines fail to parse as one value and fall through).
    if t.starts_with('{')
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(t)
        && (v.get("type").and_then(|x| x.as_str()) == Some("result") || v.get("result").is_some())
    {
        return claude_result(&v);
    }
    // Claude stream-json: the last `result` line is the outcome; a usage limit may come before it,
    // or end the run with no result at all.
    let lines: Vec<serde_json::Value> = t.lines().filter(|l| !l.trim().is_empty()).map_while(|l| serde_json::from_str::<serde_json::Value>(l.trim()).ok()).collect();
    if !lines.is_empty() && lines.len() == t.lines().filter(|l| !l.trim().is_empty()).count() {
        let limit = claude_limit(&lines);
        if let Some(v) = lines.iter().rev().find(|v| v.get("type").and_then(|x| x.as_str()) == Some("result")) {
            return RunOut { limit, ..claude_result(v) };
        }
        // Ended while waiting on a limit, with no result: an error only if the exit code says so.
        if limit.is_some() {
            return RunOut { structured: true, limit, ..RunOut::default() };
        }
    }
    codex_lines(t, rates)
}

/// Claude's result object: the reply, the cost and any error.
fn claude_result(v: &serde_json::Value) -> RunOut {
    let error = v.get("is_error").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let result = v.get("result").and_then(|x| x.as_str()).map(str::to_string);
    RunOut {
        structured: true,
        // An error payload may carry `errors: [..]` instead of a `result` string.
        error_text: if error {
            result.clone().filter(|r| !r.trim().is_empty()).unwrap_or_else(|| {
                let errs = v.get("errors").and_then(|e| e.as_array()).map(|a| a.iter().map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())).collect::<Vec<_>>().join("; "));
                errs.unwrap_or_default()
            })
        } else {
            String::new()
        },
        reply: result.filter(|_| !error),
        cost: v.get("total_cost_usd").and_then(serde_json::Value::as_f64),
        error,
        limit: None,
        session: v.get("session_id").and_then(|x| x.as_str()).map(str::to_string),
        tokens: claude_tokens(v),
        totals: v.get("total_cost_usd").and_then(serde_json::Value::as_f64).map(|c| Totals { cost: Some(c), ..Totals::default() }),
    }
}

/// A Claude result's tokens: `usage` is this run's own (its `iterations` are the requests, the
/// last of which is the context now); `modelUsage` is the session's per model, and gives the
/// window of the model that carried most of it. `trio acp-run` results carry `context_used` and
/// `context_window` from the agent's `usage_update`.
fn claude_tokens(v: &serde_json::Value) -> Option<Tokens> {
    let n = |x: &serde_json::Value, k: &str| x.get(k).and_then(serde_json::Value::as_u64);
    let mut t = Tokens { context: n(v, "context_used"), window: n(v, "context_window"), ..Tokens::default() };
    if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
        t.input = n(u, "input_tokens");
        t.output = n(u, "output_tokens");
        t.cache_read = n(u, "cache_read_input_tokens");
        t.cache_write = n(u, "cache_creation_input_tokens");
        if let Some(cc) = u.get("cache_creation").and_then(|c| c.as_object()) {
            t.cache_write_1h = cc.get("ephemeral_1h_input_tokens").and_then(serde_json::Value::as_u64);
            t.cache_write_5m = cc.get("ephemeral_5m_input_tokens").and_then(serde_json::Value::as_u64);
        }
        let last = u.get("iterations").and_then(|i| i.as_array()).and_then(|a| a.last());
        // Without per-request numbers a one-request run's totals are its context; a longer run's
        // are not, so they are left unknown.
        let single = u.get("iterations").is_none() && v.get("num_turns").and_then(serde_json::Value::as_u64).is_some_and(|n| n <= 1);
        if let Some(x) = last.or(single.then_some(u)) {
            let parts = [n(x, "input_tokens"), n(x, "cache_read_input_tokens"), n(x, "cache_creation_input_tokens"), n(x, "output_tokens")];
            if parts.iter().any(Option::is_some) {
                t.context = Some(parts.iter().map(|p| p.unwrap_or(0)).sum());
            }
        }
        let main = v.get("modelUsage").and_then(|m| m.as_object()).and_then(|m| {
            m.values().max_by_key(|x| ["inputTokens", "cacheReadInputTokens", "cacheCreationInputTokens"].iter().map(|k| n(x, k).unwrap_or(0)).sum::<u64>())
        });
        t.window = t.window.or_else(|| main.and_then(|x| n(x, "contextWindow")));
    }
    (!t.is_empty()).then_some(t)
}

/// Codex: JSON lines with typed events.
fn codex_lines(t: &str, rates: Option<(f64, f64, f64)>) -> RunOut {
    let mut out = RunOut::default();
    let (mut input, mut cached, mut output) = (0u64, 0u64, 0u64);
    for line in t.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
        let Some(kind) = v.get("type").and_then(|x| x.as_str()) else { continue };
        match kind {
            "thread.started" => {
                out.structured = true;
                out.session = v.get("thread_id").and_then(|x| x.as_str()).map(str::to_string);
            }
            "turn.started" | "item.started" | "item.updated" => out.structured = true,
            "item.completed" => {
                out.structured = true;
                if v.pointer("/item/type").and_then(|x| x.as_str()) == Some("agent_message") {
                    out.reply = v.pointer("/item/text").and_then(|x| x.as_str()).map(str::to_string);
                }
            }
            "turn.completed" => {
                out.structured = true;
                let n = |k: &str| v.pointer(&format!("/usage/{k}")).and_then(serde_json::Value::as_u64).unwrap_or(0);
                input += n("input_tokens");
                cached += n("cached_input_tokens");
                output += n("output_tokens");
            }
            "turn.failed" | "error" => {
                out.structured = true;
                out.error = true;
                let msg = v.pointer("/error/message").or_else(|| v.get("message")).and_then(|x| x.as_str()).unwrap_or("");
                out.error_text.push_str(msg);
                out.error_text.push('\n');
            }
            _ => {}
        }
    }
    if out.structured && input + output > 0 {
        out.cost = rates.map(|r| price(r, input, cached, output));
        out.tokens = Some(Tokens { input: Some(input.saturating_sub(cached)), output: Some(output), cache_read: Some(cached), ..Tokens::default() });
        out.totals = Some(Totals { input: Some(input), cached: Some(cached), output: Some(output), ..Totals::default() });
    }
    if out.error {
        out.reply = None;
    }
    out
}

/// A usage-limit stop from a failed run's text, if it names one. The reset time is read from
/// "resets 3:45pm" / "try again at 15:00" (optionally after a weekday); without one the stop
/// lasts COOLDOWN_MIN minutes.
pub fn limit_stop(text: &str, now: DateTime<Local>) -> Option<Stop> {
    let lower = text.to_ascii_lowercase();
    // The preflight's own verdict comes first: a model id can contain quota words.
    if lower.contains(MODEL_NOT_SERVED) {
        return unreachable(text, &lower, now);
    }
    let hit = lower.contains("usage limit") || (lower.contains("hit your") && lower.contains("limit")) || lower.contains("limit reached") || lower.contains("rate_limit_exceeded") || lower.contains("rate limit exceeded") || lower.contains("quota exceeded") || lower.contains("resource_exhausted") || lower.contains("resource has been exhausted")
        // Out of paid credit (OpenAI-compatible servers: Ollama Cloud's 402, OpenAI's insufficient_quota, OpenRouter).
        || lower.contains("usage credits")
        || lower.contains("insufficient_quota")
        || lower.contains("insufficient credits")
        || lower.contains("out of credits")
        || lower.contains("payment required");
    if !hit {
        return unreachable(text, &lower, now);
    }
    let line = text.lines().find(|l| l.to_ascii_lowercase().contains("limit")).unwrap_or(text).trim();
    let reason: String = line.chars().take(100).collect();
    let reset = ["resets at ", "resets ", "try again at "].iter().find_map(|k| lower.find(k).and_then(|i| reset_time(&lower[i + k.len()..], now)));
    let until = reset.map(|t| t.timestamp()).unwrap_or(now.timestamp() + COOLDOWN_MIN * 60);
    Some(Stop { until, reason: if reset.is_some() { reason } else { format!("{reason} (no reset time given; retry in {COOLDOWN_MIN} min)") }, model_only: false })
}

/// What `local::preflight` says when the server answers without the agent's model.
pub const MODEL_NOT_SERVED: &str = "does not serve model ";

/// A run that failed because its model server took no connection (a local server that is not
/// running, a network that is down): out for UNREACHABLE_MIN, then tried again.
fn unreachable(text: &str, lower: &str, now: DateTime<Local>) -> Option<Stop> {
    let hit = ["econnrefused", "connection refused", "cannot connect to api"].iter().any(|k| lower.contains(k));
    if !hit {
        return None;
    }
    // The server answered but does not serve this model (`local::preflight`): only the model
    // is out, not every agent on the server.
    if lower.contains(MODEL_NOT_SERVED) {
        let name = text.lines().find_map(|l| l.split_once(MODEL_NOT_SERVED).map(|(_, n)| n.split_whitespace().next().unwrap_or("").to_string())).unwrap_or_default();
        let name: String = name.chars().take(80).collect();
        return Some(Stop { until: now.timestamp() + UNREACHABLE_MIN * 60, reason: format!("its server does not serve {name} now (retry in {UNREACHABLE_MIN} min)"), model_only: true });
    }
    let line = text.lines().find(|l| ["refused", "connect"].iter().any(|k| l.to_ascii_lowercase().contains(k))).unwrap_or(text).trim();
    let line: String = line.chars().take(80).collect();
    Some(Stop { until: now.timestamp() + UNREACHABLE_MIN * 60, reason: format!("its model server did not answer: {line} (retry in {UNREACHABLE_MIN} min)"), model_only: false })
}

/// "3:45pm", "3pm", "15:00", "3:45 pm", "mon 9am" -> the next such local time after `now`.
/// "nov 25th, 2026 12:05 am" (how Codex names a reset on another day) -> that time.
fn reset_time(s: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let mut words = s.split_whitespace();
    let mut w = words.next()?.trim_end_matches([',', '.', ')']);
    let day = w.parse::<chrono::Weekday>().ok();
    let mut on: Option<chrono::NaiveDate> = None;
    if day.is_some() {
        w = words.next()?.trim_end_matches([',', '.', ')']);
    } else if let Ok(month) = w.parse::<chrono::Month>() {
        let d = words.next()?.trim_end_matches(',').trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok()?;
        w = words.next()?.trim_end_matches([',', '.', ')']);
        // "Dec 1 2026 9am", or with no year "Dec 1, 9am": this year, else next if it has passed.
        let year = w.parse::<i32>().ok().filter(|y| *y > 1000);
        if year.is_some() {
            w = words.next()?.trim_end_matches([',', '.', ')']);
        }
        let y = year.unwrap_or(now.year());
        let mut date = chrono::NaiveDate::from_ymd_opt(y, month.number_from_month(), d)?;
        if year.is_none() && date < now.date_naive() {
            date = chrono::NaiveDate::from_ymd_opt(y + 1, month.number_from_month(), d)?;
        }
        on = Some(date);
    }
    if w == "at" {
        w = words.next()?.trim_end_matches([',', '.', ')']);
    }
    let mut t = w.to_string();
    if !t.ends_with("am") && !t.ends_with("pm")
        && let Some(n) = words.next().map(|n| n.trim_end_matches([',', '.', ')']))
        && (n == "am" || n == "pm")
    {
        t.push_str(n);
    }
    let (num, pm) = match (t.strip_suffix("am"), t.strip_suffix("pm")) {
        (Some(x), _) => (x, Some(false)),
        (_, Some(x)) => (x, Some(true)),
        _ => (t.as_str(), None),
    };
    // A bare number ("resets 5") is not a time.
    if pm.is_none() && !num.contains(':') {
        return None;
    }
    let (h, m) = match num.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (num.parse::<u32>().ok()?, 0),
    };
    let h = match pm {
        Some(true) if h < 12 => h + 12,
        Some(false) if h == 12 => 0,
        _ => h,
    };
    let time = NaiveTime::from_hms_opt(h, m, 0)?;
    if let Some(date) = on {
        return Local.from_local_datetime(&date.and_time(time)).earliest();
    }
    let mut date = now.date_naive();
    if let Some(d) = day {
        while date.weekday() != d {
            date = date.succ_opt()?;
        }
    }
    let mut at = Local.from_local_datetime(&date.and_time(time)).earliest()?;
    if at <= now {
        at += Duration::days(if day.is_some() { 7 } else { 1 });
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 24, h, m, 0).single().unwrap()
    }

    #[test]
    fn limit_messages_give_a_stop_until_the_named_reset() {
        let now = at(13, 0);
        let s = limit_stop("You've hit your session limit \u{b7} resets 3:45pm", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-24T15:45");
        let s = limit_stop("Error: usage limit reached. Try again at 9:05 AM.", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-25T09:05", "already past today: tomorrow");
        let s = limit_stop("You've hit your weekly limit \u{b7} resets Mon 9am", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-30T09:00");
        let late = Local.with_ymd_and_hms(2026, 11, 24, 23, 58, 0).single().unwrap();
        let s = limit_stop("You\u{2019}ve hit your usage limit. Upgrade to Pro, or try again at Nov 25th, 2026 12:05 AM.", late).unwrap();
        assert_eq!(clock(s.until), "2026-11-25T00:05", "a reset on another day names its date");
        let s = limit_stop("You\u{2019}ve hit your usage limit. Try again at Dec 1st, 2026 9:30 AM.", now).unwrap();
        assert_eq!(clock(s.until), "2026-12-01T09:30");
        let s = limit_stop("You've hit your weekly limit \u{b7} resets Dec 1, 9am", now).unwrap();
        assert_eq!(clock(s.until), "2026-12-01T09:00", "no year: this year");
        let s = limit_stop("Usage limit reached; resets Nov 25 at 2pm", now).unwrap();
        assert_eq!(clock(s.until), "2026-11-25T14:00", "'at' before the time");
        let s = limit_stop("Usage limit reached; resets Jan 3, 9am", now).unwrap();
        assert_eq!(clock(s.until), "2027-01-03T09:00", "a date already past this year is next year's");
        assert!(limit_stop("429: Rate limit exceeded", now).is_some());
        let s = limit_stop("stream error: usage limit exceeded", now).unwrap();
        assert_eq!(s.until, now.timestamp() + 3600, "no time named: a cooldown");
        assert!(s.reason.contains("retry in 60 min"));
        assert_eq!(limit_stop("tests failed: 3 of 70", now), None);
        // Out of paid credit, as an ACP agent on Ollama Cloud reported it.
        let s = limit_stop(r#"session/prompt: Internal error ({"details":"402 Add usage credits or subscribe and save up to 66%: https://ollama.com/plans"})"#, now).unwrap();
        assert_eq!(s.until, now.timestamp() + 3600);
        assert!(limit_stop("Error 429: insufficient_quota", now).is_some());
        // A local server that is not running: out for a few minutes, not an hour.
        let m = limit_stop("Cannot connect to API: the local server on 127.0.0.1:8000 (trio-x) does not serve model rate_limit_exceeded-7b now", now).unwrap();
        assert!(m.model_only, "a model id with quota words is still only that model: {m:?}");
        let s = limit_stop("session/prompt: Internal error (Cannot connect to API: connect ECONNREFUSED 127.0.0.1:11434)", now).unwrap();
        assert_eq!(s.until, now.timestamp() + 300);
        assert!(s.reason.starts_with("its model server did not answer"), "{}", s.reason);
    }

    #[test]
    fn windows_decide_ok_low_and_out() {
        let now = at(13, 0).timestamp();
        let w = |used: f64, resets: i64| Window { label: "5h".into(), used, resets: Some(clock(resets)), resets_epoch: Some(resets) };
        let r = |used, resets| Reading { windows: vec![w(used, resets)], observed: now - 60, source: "Claude status line" };
        assert_eq!(assess(Some(&r(40.0, now + 3600)), None, 0.0, None, now).state, "ok");
        let low = assess(Some(&r(90.0, now + 3600)), None, 0.0, None, now);
        assert_eq!((low.state, low.reason.as_deref()), ("low", Some("5h window at 90%")));
        let out = assess(Some(&r(100.0, now + 3600)), None, 0.0, None, now);
        assert_eq!((out.state, out.until.as_deref()), ("out", Some("2026-11-24T14:00")));
        assert_eq!(assess(Some(&r(100.0, now - 60)), None, 0.0, None, now).state, "ok", "the window has reset since the reading");
        let stop = Stop { until: now + 600, reason: "session limit".into(), model_only: false };
        assert_eq!(assess(None, Some(&stop), 0.0, None, now).why(), "out until 13:10 (session limit)");
        let no_reset = Reading { windows: vec![Window { label: "5h".into(), used: 100.0, resets: None, resets_epoch: None }], observed: now - 60, source: "Claude status line" };
        assert_eq!(assess(Some(&no_reset), None, 0.0, None, now).state, "out");
        assert_eq!(assess(Some(&no_reset), None, 0.0, None, now + 3600).state, "ok", "a full window with no reset expires");
        let broke = assess(None, None, 5.2, Some(5.0), now);
        assert_eq!((broke.state, broke.until.as_deref()), ("out", Some("2026-11-25T00:00")));
    }

    #[test]
    fn claude_status_line_fields_are_read_as_documented() {
        let v = serde_json::json!({ "five_hour": { "used_percentage": 42.5, "resets_at": "2026-11-24T15:00:00Z" }, "seven_day": { "used_percentage": 18, "resets_at": 1795600000 } });
        let w = claude_windows(&v);
        assert_eq!(w.iter().map(|w| (w.label.as_str(), w.used)).collect::<Vec<_>>(), vec![("5h", 42.5), ("7d", 18.0)]);
        assert_eq!(w[0].resets_epoch, Some(DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap().timestamp()));
        assert_eq!(w[1].resets_epoch, Some(1_795_600_000));
        let gateway = serde_json::json!({ "spend_limit": { "used_percentage": 104.0, "resets_at": 1795600000, "period": "monthly" } });
        let w = claude_windows(&gateway);
        assert_eq!((w[0].label.as_str(), w[0].used), ("monthly spend", 100.0), "a gateway spend limit is a window too");
    }

    #[test]
    fn codex_session_logs_yield_the_latest_window_reading() {
        let line = |used: f64| format!(r#"{{"timestamp":"2026-11-24T12:00:00.000Z","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"primary":{{"used_percent":{used},"window_minutes":300,"resets_at":1795600000}},"secondary":{{"used_percent":12.0,"window_minutes":10080,"resets_at":1796000000}}}}}}}}"#);
        let dir = std::env::temp_dir().join(format!("trio-usage-{}", std::process::id()));
        let day = dir.join("2026").join("11").join("24");
        std::fs::create_dir_all(&day).unwrap();
        let log = day.join("rollout-2026-11-24T12-00-00-abc.jsonl");
        let chat = r#"{"type":"response_item","payload":{"text":"\"token_count\" in a message"}}"#;
        // A multibyte character across byte 256 of a line must not stop the read.
        let wide = format!(r#"{{"type":"response_item","payload":{{"text":"{}"}}}}"#, "\u{e9}".repeat(200));
        std::fs::write(&log, format!("{}\n{}\n{chat}\n{wide}\n", line(30.0), line(55.0))).unwrap();
        assert_eq!(codex_latest_log(&dir).as_deref(), Some(log.as_path()));
        let r = codex_reading(&log).unwrap();
        assert_eq!(r.windows.iter().map(|w| (w.label.as_str(), w.used)).collect::<Vec<_>>(), vec![("5h", 55.0), ("7d", 12.0)]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn structured_run_output_gives_reply_cost_and_errors() {
        let claude = r#"{"type":"result","subtype":"success","is_error":false,"result":"XF1 passes.","total_cost_usd":0.0712}"#;
        let o = parse_output(claude, None);
        assert_eq!((o.reply.as_deref(), o.cost, o.error), (Some("XF1 passes."), Some(0.0712), false));
        let limited = r#"{"type":"result","is_error":true,"result":"You've hit your session limit · resets 3:45pm"}"#;
        let o = parse_output(limited, None);
        assert!(o.error && o.reply.is_none() && o.error_text.contains("session limit"));
        let codex = "{\"type\":\"thread.started\",\"thread_id\":\"t\"}\n{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"Looks right.\"}}\n{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":1000000,\"cached_input_tokens\":500000,\"output_tokens\":100000}}\n";
        let o = parse_output(codex, codex_rates("gpt-6.2-sol"));
        assert_eq!(o.reply.as_deref(), Some("Looks right."));
        assert!((o.cost.unwrap() - (0.5 * 2.0 + 0.5 * 0.10 + 0.1 * 10.0)).abs() < 1e-9);
        let plain = parse_output("ready", None);
        assert!(!plain.structured && plain.reply.is_none());
        assert_eq!(model_of(&["@codex".into(), "exec".into(), "-m".into(), "gpt-6.2-sol".into()]).as_deref(), Some("gpt-6.2-sol"));
    }

    #[test]
    fn claude_and_codex_report_tokens_context_and_running_totals() {
        // A resumed Claude run, as observed 2026-12-17: `usage` is the run's own, `modelUsage`
        // and `total_cost_usd` are the session's so far.
        let claude = r#"{"type":"result","is_error":false,"result":"eight","total_cost_usd":0.0211,"num_turns":1,
            "usage":{"input_tokens":2,"cache_creation_input_tokens":150,"cache_read_input_tokens":9008,"output_tokens":4,
              "iterations":[{"input_tokens":2,"output_tokens":4,"cache_read_input_tokens":9008,"cache_creation_input_tokens":150}]},
            "modelUsage":{"claude-haiku-5-5":{"inputTokens":14,"cacheReadInputTokens":54683,"cacheCreationInputTokens":5114,"contextWindow":1000000},
                          "claude-sonnet-5-5":{"inputTokens":2,"cacheReadInputTokens":4159,"cacheCreationInputTokens":4760,"contextWindow":200000}}}"#;
        let o = parse_output(claude, None);
        let t = o.tokens.unwrap();
        assert_eq!((t.input, t.output, t.cache_read, t.cache_write), (Some(2), Some(4), Some(9008), Some(150)));
        assert_eq!((t.context, t.window), (Some(9164), Some(1_000_000)), "the last request plus its answer, of the session's main model");
        assert_eq!(o.totals.unwrap().cost, Some(0.0211));
        // Several requests: only the last one is the context now.
        let multi = r#"{"type":"result","result":"x","usage":{"input_tokens":10,"cache_read_input_tokens":300,"cache_creation_input_tokens":0,"output_tokens":20,
            "iterations":[{"input_tokens":5,"cache_read_input_tokens":100,"output_tokens":10},{"input_tokens":5,"cache_read_input_tokens":200,"output_tokens":10}]},"num_turns":2}"#;
        assert_eq!(parse_output(multi, None).tokens.unwrap().context, Some(215));
        let unknown = r#"{"type":"result","result":"x","usage":{"input_tokens":10,"output_tokens":20},"num_turns":3}"#;
        assert_eq!(parse_output(unknown, None).tokens.unwrap().context, None, "per-request numbers missing: unknown, not a guess");
        assert_eq!(parse_output(r#"{"type":"result","result":"x"}"#, None).tokens, None);

        // Codex `exec resume` reports the thread's totals; the room takes this run's share.
        let codex = |i: u64, c: u64, o: u64| format!("{{\"type\":\"turn.completed\",\"usage\":{{\"input_tokens\":{i},\"cached_input_tokens\":{c},\"output_tokens\":{o}}}}}\n");
        let first = parse_output(&codex(20938, 13184, 5), Some(CODEX_TOP_RATES)).totals.unwrap();
        let second = Totals { session: "t".into(), ..parse_output(&codex(44348, 34119, 10), Some(CODEX_TOP_RATES)).totals.unwrap() };
        let share = per_run(&second, Some(&Totals { session: "t".into(), ..first.clone() }));
        assert_eq!((share.input, share.cached, share.output), (Some(23410), Some(20935), Some(5)));
        assert_eq!(per_run(&second, Some(&first)).input, Some(44348), "another session's totals are not subtracted");
        let c = Totals { session: "s".into(), cost: Some(0.0211), ..Totals::default() };
        assert!((per_run(&c, Some(&Totals { cost: Some(0.0201), ..c.clone() })).cost.unwrap() - 0.001).abs() < 1e-9);
        assert_eq!(per_run(&c, Some(&Totals { cost: Some(0.5), ..c.clone() })).cost, Some(0.0211), "a total that fell counts whole");
        assert_eq!(per_run(&c, None).cost, Some(0.0211));
        let reset = Totals { session: "t".into(), input: Some(200), cached: Some(100), output: Some(120), ..Totals::default() };
        let high = Totals { session: "t".into(), input: Some(1000), cached: Some(900), output: Some(100), ..Totals::default() };
        let r = per_run(&reset, Some(&high));
        assert_eq!((r.input, r.cached, r.output), (Some(200), Some(100), Some(120)), "one counter fell: the reading counts whole");
    }

    #[test]
    fn a_codex_threads_context_comes_from_its_session_log() {
        let dir = std::env::temp_dir().join(format!("trio-codex-ctx-{}-{}", std::process::id(), line!()));
        let day = dir.join("2026").join("12").join("17");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::create_dir_all(dir.join("2026").join("12").join("18")).unwrap();
        let id = "01a286ea-cf56-76b3-81ac-90795ceb2960";
        let log = day.join(format!("rollout-2026-12-17T20-11-05-{id}.jsonl"));
        let tc = |total: u64| format!(r#"{{"timestamp":"2026-12-18T02:11:18.191Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":44358}},"last_token_usage":{{"input_tokens":23410,"total_tokens":{total}}},"model_context_window":475000}},"rate_limits":null}}}}"#);
        std::fs::write(&log, format!("{}\n{}\n{}\n", tc(100), tc(23415), r#"{"type":"response_item","payload":{"text":"\"token_count\""}}"#)).unwrap();
        std::fs::write(day.join("rollout-2026-12-17T20-00-00-other.jsonl"), tc(1)).unwrap();
        assert_eq!(codex_log_of(&dir, id).as_deref(), Some(log.as_path()));
        assert_eq!(codex_log_of(&dir, "../x"), None);
        assert_eq!(codex_context(&log), Some((23415, 475000)));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_claude_limit_event_names_its_window_and_reset() {
        // The documented system/api_retry shape (headless docs), then a failed result.
        let run = concat!(
            r#"{"type":"system","subtype":"init","session_id":"s"}"#, "\n",
            r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":60000,"error_status":429,"error":"rate_limit","usage_limit":{"resets_at":1797600000,"rate_limit_type":"seven_day"},"uuid":"u","session_id":"s"}"#, "\n",
            r#"{"type":"result","subtype":"success","is_error":true,"result":"API Error: usage limit","session_id":"s"}"#, "\n",
        );
        let out = parse_output(run, None);
        assert!(out.error);
        assert_eq!(out.limit, Some((1_797_600_000, Some("seven_day".into()))));
        let stop = stop_from_limit(out.limit.unwrap());
        assert_eq!(stop.until, 1_797_600_000);
        assert!(stop.reason.starts_with("hit its weekly limit; resets "), "{}", stop.reason);
        // A watchdog that gave up before any result line still reports the limit; the exit code,
        // not the parser, says whether the run failed.
        let cut = parse_output(&run.lines().take(2).collect::<Vec<_>>().join("\n"), None);
        assert!(!cut.error && cut.limit.is_some());
        // A wait the run recovered from is history, not the reason it stopped.
        let recovered = format!("{}\n{}\n{}", run.lines().nth(1).unwrap(), r#"{"type":"assistant","message":{}}"#, r#"{"type":"result","is_error":true,"result":"API Error: 500"}"#);
        assert_eq!(parse_output(&recovered, None).limit, None);
        // An ordinary run has none, and a retry on an overloaded server is not a usage limit.
        let busy = r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":500,"error_status":529,"error":"overloaded"}"#;
        assert_eq!(parse_output(&format!("{busy}\n{}", r#"{"type":"result","is_error":false,"result":"ok"}"#), None).limit, None);
        assert_eq!(stop_from_limit((5, Some("five_hour".into()))).reason.split(';').next(), Some("hit its 5-hour limit"));
    }

    #[test]
    fn claude_tokens_parses_1h_and_5m_cache_creation() {
        let row = r#"{"type":"result","is_error":false,"result":"ok","session_id":"s","usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":500,"cache_creation_input_tokens":300,"cache_creation":{"ephemeral_1h_input_tokens":250,"ephemeral_5m_input_tokens":50}}}"#;
        let out = parse_output(row, None);
        let tk = out.tokens.unwrap();
        assert_eq!(tk.cache_write, Some(300));
        assert_eq!(tk.cache_write_1h, Some(250));
        assert_eq!(tk.cache_write_5m, Some(50));
    }
}
