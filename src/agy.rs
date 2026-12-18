//! Antigravity's usage windows, from `agy usage --json` (agy 1.6+): free, read-only, no model
//! turn. Observed shape (not documented): `command.data.groups[]`, each with a `name`, a
//! `description` listing its models ("Models within this group: Gemini 4 Neon, …") and
//! `buckets[]` of `{ id, window: "weekly" | "5h", remaining_fraction: 0..1, reset_time? }`.
//! Models in one group share its limits, so each group is its own account in Trio
//! (`antigravity:<group>`, the bucket ids' prefix: `gemini`, `3p`) and an agent's model picks
//! its group. The CLI takes about two seconds: it is read on a background thread and cached,
//! never on a wake's path. Signed in with an API key it reports no groups: no reading, the same
//! as a CLI without usage.

use crate::bgcache::Bg;
use crate::usage::{clock, Reading, Window};
use std::time::Duration;

/// One group of models sharing limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// The bucket ids' common prefix (`gemini`, `3p`): the account suffix.
    pub key: String,
    pub name: String,
    /// The group's model names as slugs (`Gemini 4 Neon` -> `gemini-4-neon`), to match model ids.
    pub models: Vec<String>,
    pub reading: Reading,
}

/// How long a reading is used before it is read again. The room re-reads every 30 s; Antigravity's
/// own windows move slowly, and each read is a process start.
const FRESH: Duration = Duration::from_secs(120);

static CACHE: Bg<Vec<Group>> = Bg::new(FRESH, read);

fn read() -> Vec<Group> {
    crate::models::probe(&["@agy", "usage", "--json"], "").ok().map(|out| parse(&out, crate::usage::epoch_now())).unwrap_or_default()
}

/// The cached groups, starting a background read when stale (never waits).
pub fn groups() -> Vec<Group> {
    CACHE.get().unwrap_or_default()
}

/// Read now (for `trio doctor`, which prints once).
pub fn groups_now() -> Vec<Group> {
    CACHE.now()
}

/// `(account, reading)` per group, for the room's usage refresh.
pub fn readings() -> Vec<(String, Reading)> {
    groups().into_iter().map(|g| (account(&g.key), g.reading)).collect()
}

pub fn account(key: &str) -> String {
    format!("antigravity:{key}")
}

/// The account an Antigravity agent on `model` draws on: its group's, from the last reading,
/// else by name (Gemini models in the `gemini` group, the others in the third-party one).
pub fn account_of(model: Option<&str>) -> String {
    let model = model.unwrap_or("gemini").to_ascii_lowercase();
    let groups = CACHE.peek().unwrap_or_default();
    let key = group_of(&groups, &model).map(|g| g.key.clone()).unwrap_or_else(|| if model.contains("gemini") { "gemini".into() } else { "3p".into() });
    account(&key)
}

/// The group a model id belongs to: a listed model's slug starts the id
/// (`gemini-4-hydrogen-high`), else Gemini ids (`gemini-pro-orchestrator`) go to the Gemini group.
pub fn group_of<'a>(groups: &'a [Group], model: &str) -> Option<&'a Group> {
    let m = model.to_ascii_lowercase();
    groups
        .iter()
        .find(|g| g.models.iter().any(|s| m == *s || m.starts_with(&format!("{s}-"))))
        .or_else(|| m.contains("gemini").then(|| groups.iter().find(|g| g.key.contains("gemini") || g.name.to_ascii_lowercase().contains("gemini"))).flatten())
}

/// `Claude Opus 5.5` -> `claude-opus-5-5`; `Orchestrator (Neon)` -> `orchestrator-neon`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The groups in `agy usage --json` output. Anything else (an error, an API-key sign-in with no
/// groups, a changed shape) is no groups.
pub fn parse(out: &str, now: i64) -> Vec<Group> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(out.trim()) else { return Vec::new() };
    let groups = v.pointer("/command/data/groups").and_then(|g| g.as_array()).cloned().unwrap_or_default();
    groups
        .iter()
        .filter_map(|g| {
            let name = g.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
            let desc = g.get("description").and_then(|d| d.as_str()).unwrap_or("");
            let list = desc.split_once(':').map_or(desc, |(_, l)| l);
            let models: Vec<String> = list.split(',').map(slug).filter(|s| !s.is_empty()).collect();
            let buckets = g.get("buckets")?.as_array()?;
            let mut ids: Vec<&str> = Vec::new();
            let windows: Vec<Window> = buckets
                .iter()
                .filter_map(|b| {
                    let left = b.get("remaining_fraction")?.as_f64()?;
                    if let Some(id) = b.get("id").and_then(|i| i.as_str()) {
                        ids.push(id);
                    }
                    let label = match b.get("window").and_then(|w| w.as_str()) {
                        Some("weekly") => "7d".to_string(),
                        Some(w) => w.to_string(),
                        None => "window".to_string(),
                    };
                    let resets_epoch = b.get("reset_time").and_then(|t| t.as_str()).and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|d| d.timestamp());
                    Some(Window { label, used: ((1.0 - left) * 100.0).clamp(0.0, 100.0), resets: resets_epoch.map(clock), resets_epoch })
                })
                .collect();
            if windows.is_empty() {
                return None;
            }
            // `gemini-weekly`, `gemini-5h` -> `gemini`; with no ids, the group's name as a slug.
            let key = ids.first().map(|id| id.rsplit_once('-').map_or(*id, |(p, _)| p).to_string()).filter(|k| !k.is_empty() && ids.iter().all(|i| i.starts_with(k.as_str()))).unwrap_or_else(|| slug(&name));
            Some(Group { key, name, models, reading: Reading { windows, observed: now, source: "agy usage" } })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `agy usage --json` as agy 1.6.0 printed it on a signed-in machine (2026-12-17).
    const REAL: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"Gemini Models\tWeekly Limit Remaining\t100%\t2026-12-25T02:09:20Z\n","duration_seconds":0,"num_turns":0,"usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},"command":{"name":"usage","data":{"description":"Within each group, models share a weekly limit and a 5-hour limit.","groups":[{"name":"Gemini Models","description":"Models within this group: Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen, Orchestrator (Neon), Orchestrator (Carbon)","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":0.4,"reset_time":"2026-12-25T02:09:20Z"},{"id":"gemini-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0,"reset_time":"2026-12-18T07:09:20Z"}]},{"name":"Claude and GPT models","description":"Models within this group: Claude Opus 5.5, Claude Sonnet 5.5","buckets":[{"id":"3p-weekly","name":"Weekly Limit Remaining","window":"weekly","remaining_fraction":1},{"id":"3p-5h","name":"Five Hour Limit Remaining","window":"5h","remaining_fraction":0.1}]}]}}}"#;

    #[test]
    fn groups_become_accounts_with_ok_low_and_out() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-17T12:00:00Z").unwrap().timestamp();
        let g = parse(REAL, now);
        assert_eq!(g.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(), ["gemini", "3p"]);
        assert_eq!(g[0].models[..3], ["gemini-4-neon", "gemini-4-carbon", "gemini-4-hydrogen"]);
        assert_eq!(g[1].models, ["claude-opus-5-5", "claude-sonnet-5-5"]);
        let w = &g[0].reading.windows;
        assert_eq!(w.iter().map(|w| (w.label.as_str(), w.used.round())).collect::<Vec<_>>(), [("7d", 60.0), ("5h", 100.0)]);
        // The 5-hour bucket is empty until its reset: out until then.
        let u = crate::usage::assess(Some(&g[0].reading), None, 0.0, None, now);
        assert_eq!((u.state, u.until.is_some()), ("out", true));
        assert_eq!(crate::usage::assess(Some(&g[1].reading), None, 0.0, None, now).state, "low", "90% of the 5h window used");
        // A model id picks its group.
        assert_eq!(group_of(&g, "gemini-4-hydrogen-high").map(|g| g.key.as_str()), Some("gemini"));
        assert_eq!(group_of(&g, "gemini-pro-orchestrator-neon").map(|g| g.key.as_str()), Some("gemini"));
        assert_eq!(group_of(&g, "claude-opus-5-5-high").map(|g| g.key.as_str()), Some("3p"));
        assert_eq!(group_of(&g, "claude-opus-5-55").map(|g| g.key.as_str()), None, "a slug must end at a dash");
    }

    #[test]
    fn anything_but_groups_is_no_reading() {
        for out in ["", "not json", r#"{"status":"ERROR","error":"usage is not available when signed in with an API key"}"#, r#"{"command":{"data":{"groups":[{"name":"x","buckets":[]}]}}}"#] {
            assert!(parse(out, 0).is_empty(), "{out}");
        }
        // With no reading yet, Gemini models and the rest still land in separate accounts.
        assert_eq!(account_of(Some("gemini-4-neon-high")), "antigravity:gemini");
        assert_eq!(account_of(Some("claude-sonnet-5-5-low")), "antigravity:3p");
    }
}
