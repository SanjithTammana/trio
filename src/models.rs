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

/// The model and effort to put in a wake: checked against the catalog when there is one.
/// Returns (model as the CLI takes it, effort as a separate flag or None).
pub fn pick(cat: &Catalog, model: &str, effort: Option<&str>) -> Result<(String, Option<String>), String> {
    let (m, from_id) = cat.find(model).ok_or_else(|| format!("{model}: {} offers no such model (one of: {})", cat.harness, cat.ids()))?;
    if let (Some(a), Some(b)) = (effort, from_id.as_deref())
        && a != b
    {
        return Err(format!("{model} already says effort {b}; drop --effort {a} or the suffix"));
    }
    let effort = effort.map(str::to_string).or(from_id);
    if let Some(e) = &effort
        && !m.efforts.is_empty()
        && !m.efforts.iter().any(|x| x == e)
    {
        return Err(format!("{}: effort {e} is not offered (one of: {})", m.id, m.efforts.join(", ")));
    }
    if m.effort_in_id {
        let e = effort.or_else(|| m.default_effort.clone()).or_else(|| m.efforts.first().cloned());
        return Ok((e.map(|e| format!("{}-{e}", m.id)).unwrap_or_else(|| m.id.clone()), None));
    }
    Ok((m.id.clone(), effort))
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
        .ok_or_else(|| format!("claude initialize failed: {}", resp.pointer("/response/error").and_then(|e| e.as_str()).unwrap_or("no models")))?;
    Ok(models
        .iter()
        .filter_map(|m| {
            let id = m.get("value")?.as_str()?.to_string();
            Some(Model {
                label: m.get("displayName").and_then(|x| x.as_str()).unwrap_or(&id).to_string(),
                efforts: m.get("supportedEffortLevels").and_then(|l| l.as_array()).map(|l| l.iter().filter_map(|e| e.as_str().map(str::to_string)).collect()).unwrap_or_default(),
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

/// Run `argv` (argv[0] through `resolve_bin`) with `stdin`, killed after PROBE_TIMEOUT.
fn probe(argv: &[&str], stdin: &str) -> Result<String, String> {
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
    }
    let mut so = child.stdout.take().ok_or("no stdout")?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None if start.elapsed() > PROBE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{} gave no model list within {}s", argv[0], PROBE_TIMEOUT.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    reader.join().map_err(|_| "reader panicked".to_string())
}

fn fetch(harness: &str) -> Result<Catalog, String> {
    let (source, models) = match harness {
        "codex" => {
            let p = home()?.join(".codex").join("models_cache.json");
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e} (run Codex once to create it)", p.display()))?;
            (p.display().to_string(), parse_codex_cache(&text)?)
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

/// The harness's catalog: cached when under a day old (unless `refresh`), else fetched and
/// cached. A failed fetch falls back to an older cached copy, with a warning.
pub fn load(harness: &str, refresh: bool) -> Result<Catalog, String> {
    let mut all = read_cache();
    if !refresh && let Some(c) = all.get(harness).filter(|c| fresh(c)) {
        return Ok(c.clone());
    }
    match fetch(harness) {
        Ok(c) => {
            all.insert(harness.into(), c.clone());
            if let Ok(p) = cache_path() {
                let tmp = p.with_extension("json.tmp");
                if std::fs::write(&tmp, serde_json::to_string_pretty(&all).unwrap_or_default()).is_ok() {
                    let _ = std::fs::rename(&tmp, &p);
                }
            }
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

    fn agy() -> Catalog {
        let out = "Fetching available models...\ngemini-4-hydrogen-high\tGemini 4 Hydrogen (High)\ngemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\n\
                   gemini-4-hydrogen-xhigh\tGemini 4 Hydrogen (XHigh)\ngemini-pro-orchestrator\tOrchestrator (Carbon)\n\
                   claude-opus-5-5-medium\tClaude Opus 5.5 (Medium)\n";
        Catalog { harness: "antigravity".into(), fetched_at: String::new(), source: String::new(), models: parse_agy_models(out) }
    }

    #[test]
    fn agy_ids_fold_their_effort_suffix() {
        let c = agy();
        let ids: Vec<&str> = c.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gemini-4-hydrogen", "gemini-pro-orchestrator", "claude-opus-5-5"]);
        assert_eq!(c.models[0].efforts, ["low", "high", "xhigh"]);
        assert_eq!(c.models[0].label, "Gemini 4 Hydrogen");
        assert_eq!(c.models[0].default_effort.as_deref(), Some("high"));
        // "(Carbon)" is not an effort: the orchestrator stays one model, no suffix added.
        assert!(!c.models[1].effort_in_id);
        assert_eq!(pick(&c, "gemini-pro-orchestrator", None).unwrap(), ("gemini-pro-orchestrator".into(), None));
    }

    #[test]
    fn agy_pick_puts_the_effort_back_in_the_id() {
        let c = agy();
        assert_eq!(pick(&c, "gemini-4-hydrogen", Some("xhigh")).unwrap(), ("gemini-4-hydrogen-xhigh".into(), None));
        assert_eq!(pick(&c, "gemini-4-hydrogen", None).unwrap().0, "gemini-4-hydrogen-high");
        assert_eq!(pick(&c, "gemini-4-hydrogen-low", None).unwrap().0, "gemini-4-hydrogen-low");
        assert!(pick(&c, "gemini-4-hydrogen-low", Some("high")).unwrap_err().contains("already says"));
        assert!(pick(&c, "gemini-4-hydrogen", Some("max")).unwrap_err().contains("not offered"));
        assert!(pick(&c, "gemini-9", None).unwrap_err().contains("one of: gemini-4-hydrogen"));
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
        let c = Catalog { harness: "codex".into(), fetched_at: String::new(), source: String::new(), models: m };
        assert_eq!(pick(&c, "b", Some("low")).unwrap(), ("b".into(), Some("low".into())));
        assert!(pick(&c, "hidden", None).is_err());
    }

    #[test]
    fn claude_init_keeps_models_and_drops_the_rest() {
        let out = concat!(
            r#"{"type":"system","subtype":"hook_started"}"#, "\n",
            r#"{"type":"control_response","response":{"subtype":"success","request_id":"trio-models","response":{"account":{"email":"x@y"},"models":[{"value":"opus","resolvedModel":"claude-opus-5-5","displayName":"Opus 5.5","supportedEffortLevels":["low","high"]},{"value":"claude-haiku-5-5","resolvedModel":"claude-haiku-5-5","displayName":"Haiku 5.5"}]}}}"#, "\n"
        );
        let m = parse_claude_init(out).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].resolves_to.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(m[1].resolves_to, None, "an id that resolves to itself is no alias");
        let c = Catalog { harness: "claude".into(), fetched_at: String::new(), source: String::new(), models: m };
        assert_eq!(pick(&c, "claude-opus-5-5", None).unwrap().0, "opus");
        assert!(serde_json::to_string(&c).unwrap().find("x@y").is_none(), "account data is never kept");
        assert!(parse_claude_init(r#"{"type":"control_response","response":{"subtype":"error","error":"boom"}}"#).unwrap_err().contains("boom"));
    }
}
