//! Model catalogs: what each harness offers, asked of the harness itself instead of a hand list.
//!
//! - Codex: the cache the Codex CLI keeps (`~/.codex/models_cache.json`). A file read, no process.
//! - Claude Code: the `initialize` control request over stream-json, run with `--bare` (no hooks,
//!   no plugins, no turn, so no usage). Only the model list is kept; the account fields in the
//!   same answer are dropped unread.
//! - Antigravity: `agy models`. Its ids carry the effort (`gemini-4-hydrogen-high`), so they are
//!   grouped into one model with efforts.
//!
//! Catalogs are cached in `~/.trio/models.json` for a day. The approach follows T3 Code (MIT),
//! which also asks each provider for its own list; no code is taken from it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Harnesses with a catalog.
pub const HARNESSES: &[&str] = &["claude", "codex", "antigravity"];
const EFFORTS: &[&str] = &["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
const MAX_AGE_HOURS: i64 = 24;
const PROBE_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Model {
    /// What the harness's `--model` takes (for Antigravity, without the effort suffix).
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// The full model an alias stands for (Claude: `opus` -> `claude-opus-5-5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolves_to: Option<String>,
    /// The effort is part of the id the CLI takes (`<id>-<effort>`), not a separate flag.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub effort_in_id: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Catalog {
    pub harness: String,
    pub fetched_at: String,
    pub source: String,
    pub models: Vec<Model>,
}

impl Catalog {
    /// The model `name` names, by id, alias target or (Antigravity) id with an effort suffix,
    /// and the effort that suffix carries.
    pub fn find(&self, name: &str) -> Option<(&Model, Option<String>)> {
        let n = name.trim().to_ascii_lowercase();
        // An exact id first; then an alias for the full name, never the moving `default` alias.
        if let Some(m) = self.models.iter().find(|m| m.id.eq_ignore_ascii_case(&n)).or_else(|| {
            self.models.iter().filter(|m| m.id != "default").find(|m| m.resolves_to.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(&n)))
        }) {
            return Some((m, None));
        }
        self.models.iter().filter(|m| m.effort_in_id).find_map(|m| {
            let e = n.strip_prefix(&m.id.to_ascii_lowercase())?.strip_prefix('-')?;
            m.efforts.iter().any(|x| x == e).then(|| (m, Some(e.to_string())))
        })
    }

    pub fn ids(&self) -> String {
        self.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", ")
    }
}

/// What `bind` uses: the model the CLI is given, and the model and effort the room records.
#[derive(Debug, PartialEq)]
pub struct Picked {
    /// As the CLI takes it (Antigravity: with the effort suffix).
    pub wake: String,
    /// As recorded in `[agents.<handle>]`: what was asked for, or for Antigravity the base id.
    pub model: String,
    pub effort: Option<String>,
}

/// Check `model` and `effort` against the catalog. An exact name is kept as given, so a
/// pinned `claude-opus-5-5` stays pinned rather than becoming the moving alias `opus`. When the
/// model id carries an effort (`gemini-4-hydrogen-low`) and a different `effort` is asked for,
/// `effort_wins` decides: true when the effort was given on purpose and the suffix only came
/// along with a stored or default model; otherwise the two disagree and that is an error.
pub fn pick(cat: &Catalog, model: &str, effort: Option<&str>, effort_wins: bool) -> Result<Picked, String> {
    let (m, from_id) = cat.find(model).ok_or_else(|| format!("{model}: {} offers no such model (one of: {})", cat.harness, cat.ids()))?;
    let effort = match (effort, from_id) {
        (Some(a), Some(b)) if a != b && !effort_wins => return Err(format!("{model} already says effort {b}; drop --effort {a} or the suffix")),
        (Some(a), _) => Some(a.to_string()),
        (None, b) => b,
    };
    if let Some(e) = &effort {
        if m.efforts.is_empty() {
            return Err(format!("{}: takes no effort setting; drop --effort {e}", m.id));
        }
        if !m.efforts.iter().any(|x| x == e) {
            return Err(format!("{}: effort {e} is not offered (one of: {})", m.id, m.efforts.join(", ")));
        }
    }
    if m.effort_in_id {
        let e = effort.or_else(|| m.default_effort.clone()).or_else(|| m.efforts.first().cloned());
        return Ok(Picked { wake: e.as_ref().map(|e| format!("{}-{e}", m.id)).unwrap_or_else(|| m.id.clone()), model: m.id.clone(), effort: e });
    }
    // Kept as asked for (a pinned `claude-opus-5-5` is not swapped for `opus`), in the list's
    // own spelling, so every reader matches it exactly.
    let given = if m.id.eq_ignore_ascii_case(model.trim()) { m.id.clone() } else { m.resolves_to.clone().filter(|r| r.eq_ignore_ascii_case(model.trim())).unwrap_or_else(|| model.trim().to_string()) };
    Ok(Picked { wake: given.clone(), model: given, effort })
}

// ---- parsers (pure) ----

pub fn parse_codex_cache(text: &str) -> Result<Vec<Model>, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("codex models cache: {e}"))?;
    let mut rows: Vec<(i64, Model)> = v
        .get("models")
        .and_then(|m| m.as_array())
        .ok_or("codex models cache: no models")?
        .iter()
        .filter(|m| m.get("visibility").and_then(|x| x.as_str()) != Some("hide"))
        .filter_map(|m| {
            let id = m.get("slug")?.as_str()?.to_string();
            let efforts = m
                .get("supported_reasoning_levels")
                .and_then(|l| l.as_array())
                .map(|l| l.iter().filter_map(|r| r.get("effort").and_then(|e| e.as_str()).map(str::to_string)).collect())
                .unwrap_or_default();
            Some((
                m.get("priority").and_then(|p| p.as_i64()).unwrap_or(i64::MAX),
                Model {
                    label: m.get("display_name").and_then(|x| x.as_str()).unwrap_or(&id).to_string(),
                    id,
                    efforts,
                    default_effort: m.get("default_reasoning_level").and_then(|x| x.as_str()).map(str::to_string),
                    resolves_to: None,
                    effort_in_id: false,
                },
            ))
        })
        .collect();
    rows.sort_by_key(|(p, _)| *p);
    Ok(rows.into_iter().map(|(_, m)| m).collect())
}

/// The `models` of the control response to `initialize`; everything else in it is ignored.
pub fn parse_claude_init(stdout: &str) -> Result<Vec<Model>, String> {
    let resp = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v.get("type").and_then(|t| t.as_str()) == Some("control_response"))
        .ok_or("claude answered no control_response")?;
    let models = resp
        .pointer("/response/response/models")
        .and_then(|m| m.as_array())
        .ok_or_else(|| format!("claude initialize failed: {}", clip(resp.pointer("/response/error").and_then(|e| e.as_str()).unwrap_or("no models"))))?;
    Ok(models
        .iter()
        .filter_map(|m| {
            let id = m.get("value")?.as_str()?.to_string();
            Some(Model {
                label: m.get("displayName").and_then(|x| x.as_str()).unwrap_or(&id).to_string(),
                // A model that says it takes no effort gets none, whatever levels it lists.
                efforts: if m.get("supportsEffort").and_then(|x| x.as_bool()) == Some(false) {
                    Vec::new()
                } else {
                    m.get("supportedEffortLevels").and_then(|l| l.as_array()).map(|l| l.iter().filter_map(|e| e.as_str().map(str::to_string)).collect()).unwrap_or_default()
                },
                default_effort: None,
                resolves_to: m.get("resolvedModel").and_then(|x| x.as_str()).filter(|r| *r != id).map(str::to_string),
                effort_in_id: false,
                id,
            })
        })
        .collect())
}

/// `agy models`: `<id>\t<label>` lines; `<base>-<effort>` ids labelled `<Base> (<Effort>)` fold
/// into one model.
pub fn parse_agy_models(stdout: &str) -> Vec<Model> {
    let mut out: Vec<Model> = Vec::new();
    for line in stdout.lines() {
        let Some((id, label)) = line.split_once('\t') else { continue };
        let (id, label) = (id.trim(), label.trim());
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        let split = id.rsplit_once('-').filter(|(_, e)| EFFORTS.contains(e)).and_then(|(base, e)| {
            let base_label = label.strip_suffix(')')?.rsplit_once(" (")?.0;
            Some((base, e, base_label))
        });
        match split {
            Some((base, e, base_label)) => match out.iter_mut().find(|m| m.id == base && m.effort_in_id) {
                Some(m) => {
                    if !m.efforts.iter().any(|x| x == e) {
                        m.efforts.push(e.to_string());
                    }
                }
                None => out.push(Model { id: base.into(), label: base_label.into(), efforts: vec![e.into()], default_effort: None, resolves_to: None, effort_in_id: true }),
            },
            None => out.push(Model { id: id.into(), label: label.into(), efforts: vec![], default_effort: None, resolves_to: None, effort_in_id: false }),
        }
    }
    for m in &mut out {
        m.efforts.sort_by_key(|e| EFFORTS.iter().position(|x| *x == e.as_str()));
        if m.effort_in_id {
            m.default_effort = ["high", "medium"].iter().find(|e| m.efforts.iter().any(|x| x.as_str() == **e)).map(|e| e.to_string());
        }
    }
    out
}

// ---- fetching ----

fn home() -> Result<PathBuf, String> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).ok_or_else(|| "no home dir".into())
}

/// At most 200 characters of a CLI's error text, on one line: enough to act on, without
/// echoing whole account blocks.
fn clip(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 200 { format!("{}…", one.chars().take(200).collect::<String>()) } else { one }
}

/// Run `argv` (argv[0] through `resolve_bin`) with `stdin`. Both pipes are read on their own
/// threads and the whole probe, output included, is bounded by PROBE_TIMEOUT: a helper that
/// keeps stdout open, or a full stderr pipe, cannot hold Trio past it. A non-zero exit is an error.
fn probe(argv: &[&str], stdin: &str) -> Result<String, String> {
    use std::sync::mpsc::RecvTimeoutError;
    let bin = crate::agent::resolve_bin(argv[0])?;
    let mut cmd = std::process::Command::new(&bin);
    cmd.args(&argv[1..]).current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A probe from inside a Claude Code session must not be taken for a nested session.
    for k in ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_ENTRYPOINT"] {
        cmd.env_remove(k);
    }
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(stdin.as_bytes());
    } // dropped: EOF after the one request
    let (tx, rx) = std::sync::mpsc::channel::<(bool, Vec<u8>)>();
    let pipes: [(bool, Option<Box<dyn Read + Send>>); 2] = [
        (true, child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
        (false, child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
    ];
    for (is_out, pipe) in pipes {
        let tx = tx.clone();
        let mut pipe = pipe.ok_or("no pipe")?;
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = pipe.read_to_end(&mut b);
            let _ = tx.send((is_out, b));
        });
    }
    drop(tx);
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let timed_out = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
        format!("{} gave no model list within {}s", argv[0], PROBE_TIMEOUT.as_secs())
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((true, b)) => out = b,
            Ok((false, b)) => err = b,
            Err(RecvTimeoutError::Timeout) => return Err(timed_out(&mut child)),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() >= deadline => return Err(timed_out(&mut child)),
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    if !status.success() {
        let err = String::from_utf8_lossy(&err);
        return Err(format!("{} exited {:?}: {}", argv[0], status.code(), clip(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(""))));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn fetch(harness: &str) -> Result<Catalog, String> {
    let (source, models) = match harness {
        "codex" => {
            let p = home()?.join(".codex").join("models_cache.json");
            let text = std::fs::read_to_string(&p).map_err(|e| format!("~/.codex/models_cache.json: {e} (run Codex once to create it)"))?;
            ("~/.codex/models_cache.json".into(), parse_codex_cache(&text)?)
        }
        "claude" => {
            let init = "{\"type\":\"control_request\",\"request_id\":\"trio-models\",\"request\":{\"subtype\":\"initialize\"}}\n";
            let out = probe(&["@claude", "--bare", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"], init)?;
            ("claude initialize".into(), parse_claude_init(&out)?)
        }
        "antigravity" => ("agy models".into(), parse_agy_models(&probe(&["@agy", "models"], "")?)),
        other => return Err(format!("{other}: no model catalog (one of: {})", HARNESSES.join(", "))),
    };
    if models.is_empty() {
        return Err(format!("{harness}: the model list came back empty"));
    }
    Ok(Catalog { harness: harness.into(), fetched_at: chrono::Utc::now().to_rfc3339(), source, models })
}

fn cache_path() -> Result<PathBuf, String> {
    Ok(home()?.join(".trio").join("models.json"))
}

fn read_cache() -> BTreeMap<String, Catalog> {
    cache_path().ok().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn fresh(c: &Catalog) -> bool {
    chrono::DateTime::parse_from_rfc3339(&c.fetched_at).is_ok_and(|t| chrono::Utc::now().signed_duration_since(t).num_hours() < MAX_AGE_HOURS)
}

/// Add one catalog to the cache. The file is re-read just before writing, so another harness's
/// refresh that finished meanwhile is kept, and each writer has its own temp file. Two refreshes
/// finishing in the same instant can still drop one entry; it is fetched again next time.
fn save(c: &Catalog) {
    let Ok(p) = cache_path() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut all = read_cache();
    all.insert(c.harness.clone(), c.clone());
    let tmp = p.with_extension(format!("json.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, serde_json::to_string_pretty(&all).unwrap_or_default()).is_ok() && std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The cached catalog, however old, without asking the CLI: for the room server, which must
/// never wait on a probe.
pub fn cached(harness: &str) -> Option<Catalog> {
    read_cache().remove(harness)
}

/// The harness's catalog: cached when under a day old (unless `refresh`), else fetched and
/// cached. A failed fetch falls back to an older cached copy, with a warning.
pub fn load(harness: &str, refresh: bool) -> Result<Catalog, String> {
    let mut all = read_cache();
    if !refresh && let Some(c) = all.get(harness).filter(|c| fresh(c)) {
        return Ok(c.clone());
    }
    match fetch(harness) {
        Ok(c) => {
            save(&c);
            Ok(c)
        }
        Err(e) => match all.remove(harness) {
            Some(old) => {
                eprintln!("trio: {harness} models: {e}; using the list from {}", old.fetched_at);
                Ok(old)
            }
            None => Err(e),
        },
    }
}

/// `trio models [harness ..] [--refresh] [--json]`
pub fn cmd(args: &[String]) -> Result<(), String> {
    let refresh = args.iter().any(|a| a == "--refresh");
    let json = args.iter().any(|a| a == "--json");
    if let Some(bad) = args.iter().find(|a| a.starts_with("--") && *a != "--refresh" && *a != "--json") {
        return Err(format!("{bad}: usage: trio models [claude|codex|antigravity ..] [--refresh] [--json]"));
    }
    let named: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.starts_with("--")).collect();
    if let Some(bad) = named.iter().find(|h| !HARNESSES.contains(h)) {
        return Err(format!("{bad}: no model catalog (one of: {})", HARNESSES.join(", ")));
    }
    let which: Vec<&str> = if named.is_empty() { HARNESSES.to_vec() } else { named };
    let mut cats = Vec::new();
    for h in which {
        match load(h, refresh) {
            Ok(c) => cats.push(c),
            Err(e) => eprintln!("trio: {h}: {e}"),
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&cats).map_err(|e| e.to_string())?);
        return Ok(());
    }
    for c in &cats {
        println!("{} ({} models, from {}, {})", c.harness, c.models.len(), c.source, &c.fetched_at[..c.fetched_at.len().min(16)]);
        for m in &c.models {
            let efforts: Vec<String> = m.efforts.iter().map(|e| if Some(e) == m.default_effort.as_ref() { format!("{e}*") } else { e.clone() }).collect();
            let alias = m.resolves_to.as_ref().map(|r| format!(" = {r}")).unwrap_or_default();
            println!("  {:<30} {:<28} {}", format!("{}{alias}", m.id), m.label, efforts.join(" "));
        }
    }
    if cats.is_empty() {
        return Err("no catalog could be read".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(harness: &str, models: Vec<Model>) -> Catalog {
        Catalog { harness: harness.into(), fetched_at: String::new(), source: String::new(), models }
    }

    fn agy() -> Catalog {
        let out = "Fetching available models...\ngemini-4-hydrogen-high\tGemini 4 Hydrogen (High)\ngemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\n\
                   gemini-4-hydrogen-xhigh\tGemini 4 Hydrogen (XHigh)\ngemini-pro-orchestrator\tOrchestrator (Carbon)\n\
                   claude-opus-5-5-medium\tClaude Opus 5.5 (Medium)\n";
        cat("antigravity", parse_agy_models(out))
    }

    fn wake(p: Result<Picked, String>) -> String {
        p.unwrap().wake
    }

    #[test]
    fn agy_ids_fold_their_effort_suffix() {
        let c = agy();
        let ids: Vec<&str> = c.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gemini-4-hydrogen", "gemini-pro-orchestrator", "claude-opus-5-5"]);
        assert_eq!(c.models[0].efforts, ["low", "high", "xhigh"]);
        assert_eq!(c.models[0].label, "Gemini 4 Hydrogen");
        assert_eq!(c.models[0].default_effort.as_deref(), Some("high"));
        // "(Carbon)" is not an effort: the orchestrator stays one model, and takes no effort.
        assert!(!c.models[1].effort_in_id);
        assert_eq!(wake(pick(&c, "gemini-pro-orchestrator", None, false)), "gemini-pro-orchestrator");
        assert!(pick(&c, "gemini-pro-orchestrator", Some("high"), true).unwrap_err().contains("takes no effort"));
    }

    #[test]
    fn agy_records_the_base_id_and_puts_the_effort_in_the_wake() {
        let c = agy();
        let p = pick(&c, "gemini-4-hydrogen", Some("xhigh"), false).unwrap();
        assert_eq!(p, Picked { wake: "gemini-4-hydrogen-xhigh".into(), model: "gemini-4-hydrogen".into(), effort: Some("xhigh".into()) });
        assert_eq!(pick(&c, "gemini-4-hydrogen", None, false).unwrap().effort.as_deref(), Some("high"));
        assert_eq!(wake(pick(&c, "gemini-4-hydrogen-low", None, false)), "gemini-4-hydrogen-low");
        // Both given on purpose and disagreeing: an error. A suffix that only came with the stored
        // or default model gives way to an effort asked for on purpose.
        assert!(pick(&c, "gemini-4-hydrogen-low", Some("high"), false).unwrap_err().contains("already says"));
        assert_eq!(wake(pick(&c, "gemini-4-hydrogen-high", Some("low"), true)), "gemini-4-hydrogen-low");
        assert!(pick(&c, "gemini-4-hydrogen", Some("max"), true).unwrap_err().contains("not offered"));
        assert!(pick(&c, "gemini-9", None, false).unwrap_err().contains("one of: gemini-4-hydrogen"));
    }

    #[test]
    fn codex_cache_keeps_listed_models_in_priority_order() {
        let text = r#"{"fetched_at":"x","identity":{"secret":1},"models":[
            {"slug":"b","display_name":"B","priority":2,"visibility":"list","default_reasoning_level":"medium","supported_reasoning_levels":[{"effort":"low"},{"effort":"medium"}]},
            {"slug":"hidden","priority":0,"visibility":"hide"},
            {"slug":"a","display_name":"A","priority":1,"visibility":"list","supported_reasoning_levels":[]}]}"#;
        let m = parse_codex_cache(text).unwrap();
        assert_eq!(m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(m[1].default_effort.as_deref(), Some("medium"));
        let c = cat("codex", m);
        assert_eq!(pick(&c, "b", Some("low"), false).unwrap(), Picked { wake: "b".into(), model: "b".into(), effort: Some("low".into()) });
        assert!(pick(&c, "hidden", None, false).is_err());
    }

    #[test]
    fn claude_init_keeps_models_and_drops_the_rest() {
        let out = concat!(
            r#"{"type":"system","subtype":"hook_started"}"#, "\n",
            r#"{"type":"control_response","response":{"subtype":"success","request_id":"trio-models","response":{"account":{"email":"x@y"},"models":[{"value":"default","resolvedModel":"claude-opus-5-5","displayName":"Default"},{"value":"opus","resolvedModel":"claude-opus-5-5","displayName":"Opus 5.5","supportedEffortLevels":["low","high"]},{"value":"claude-haiku-5-5","resolvedModel":"claude-haiku-5-5","displayName":"Haiku 5.5","supportsEffort":false,"supportedEffortLevels":["low"]}]}}}"#, "\n"
        );
        let m = parse_claude_init(out).unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(m[1].resolves_to.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(m[2].resolves_to, None, "an id that resolves to itself is no alias");
        assert!(m[2].efforts.is_empty(), "supportsEffort false means no effort, whatever it lists");
        let c = cat("claude", m);
        // A pinned full name is checked through its alias but kept as given, never the moving
        // `default` and never swapped for `opus`.
        assert_eq!(pick(&c, "claude-opus-5-5", None, false).unwrap(), Picked { wake: "claude-opus-5-5".into(), model: "claude-opus-5-5".into(), effort: None });
        assert!(pick(&c, "claude-haiku-5-5", Some("low"), false).unwrap_err().contains("takes no effort"));
        assert!(serde_json::to_string(&c).unwrap().find("x@y").is_none(), "account data is never kept");
        assert!(parse_claude_init(r#"{"type":"control_response","response":{"subtype":"error","error":"boom"}}"#).unwrap_err().contains("boom"));
    }

    #[test]
    fn errors_are_clipped_to_one_short_line() {
        let long = format!("line one\n{}", "x".repeat(500));
        let c = clip(&long);
        assert!(!c.contains('\n') && c.chars().count() <= 201);
    }
}
