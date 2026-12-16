//! Changing an agent's model and effort without a re-bind: for one message (`@codex:luna`) or
//! from now on (`trio agent set`, or the room window). The session is kept; only the model and
//! effort in the agent's wake change.
//!
//! Overrides in chat: `@<handle>:<model>`, `@<handle>:<model>:<effort>`, `@<handle>::<effort>`.
//! A model may be a short name: the first model in the harness's list (`trio models`) whose id
//! has it as a `-` part (`luna` -> the first listed `…-luna`). Only your own messages carry
//! overrides; an agent's mention of another agent never picks its model.

use crate::harness::Preset;
use crate::models::{self, Catalog, Picked};
use std::path::Path;
use std::time::Duration;

/// One override from a chat line: the handle and what it asks for.
#[derive(Debug, PartialEq, Clone)]
pub struct Override {
    pub handle: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')
}

/// Every `@handle:model[:effort]` / `@handle::effort` in `text`, first per handle.
pub fn overrides_in(text: &str) -> Vec<Override> {
    let mut out: Vec<Override> = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while let Some(at) = text[i..].find('@').map(|p| p + i) {
        i = at + 1;
        // Not inside a word: `me@claude:x` is no mention.
        if at > 0 && (token_char(b[at - 1] as char)) {
            continue;
        }
        let rest = &text[at + 1..];
        let handle: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if handle.is_empty() || !rest[handle.len()..].starts_with(':') {
            continue;
        }
        let tail = &rest[handle.len() + 1..];
        let model: String = tail.chars().take_while(|c| token_char(*c)).collect();
        let after = &tail[model.len()..];
        let effort: String = after.strip_prefix(':').map(|e| e.chars().take_while(|c| c.is_ascii_alphanumeric()).collect()).unwrap_or_default();
        // Trailing punctuation belongs to the sentence: `@codex:luna.` asks for `luna`.
        let model = model.trim_end_matches(['.', '-', '_']).to_string();
        if model.is_empty() && effort.is_empty() {
            continue;
        }
        let handle = handle.to_ascii_lowercase();
        if out.iter().any(|o| o.handle == handle) {
            continue;
        }
        out.push(Override { handle, model: (!model.is_empty()).then_some(model.to_ascii_lowercase()), effort: (!effort.is_empty()).then_some(effort.to_ascii_lowercase()) });
    }
    out
}

/// The catalog model `name` means: an exact name or alias first, else the first listed model
/// whose id has `name` as one of its `-` parts.
pub fn resolve_name(cat: &Catalog, name: &str) -> Option<String> {
    if cat.find(name).is_some() {
        return Some(name.to_string());
    }
    let n = name.to_ascii_lowercase();
    cat.models.iter().find(|m| m.id.to_ascii_lowercase().split('-').any(|p| p == n)).map(|m| m.id.clone())
}

/// Check an override against the catalog. `current` is the agent's recorded model, used when
/// only the effort changes. Without a catalog (cached only: the room never waits on a probe)
/// a full name goes through unchecked; a short name or an Antigravity effort cannot.
/// A model or effort name is one plain token: letters, digits, `.`, `-`, `_` (and `/`, `:` for
/// provider-style ids such as `qwen/qwen3-coder:free`), not starting with `-`. It goes into the agent's command line, so nothing else may pass, list or no list.
pub fn plain(kind: &str, s: &str) -> Result<(), String> {
    if s.is_empty() || s.len() > 120 || s.starts_with('-') || !s.chars().all(|c| token_char(c) || c == '/' || c == ':') {
        return Err(format!("{kind} {s:?}: letters, digits and . - _ / : only, not starting with -"));
    }
    Ok(())
}

pub fn pick_override(preset: &Preset, cat: Option<&Catalog>, current: Option<&str>, model: Option<&str>, effort: Option<&str>) -> Result<Picked, String> {
    // Only the CLIs whose flags Trio builds itself: in an `acp` or `command` wake a `-m` may
    // belong to another program (python -m, the agent behind --).
    if !models::HARNESSES.contains(&preset.name) {
        return Err(format!("switching models is for {} agents; re-bind a {} agent instead", models::HARNESSES.join(", "), preset.name));
    }
    if model.is_none() && effort.is_none() {
        return Err("nothing to change: give a model or an effort".into());
    }
    if let Some(m) = model {
        plain("model", m)?;
    }
    if let Some(e) = effort {
        plain("effort", e)?;
    }
    let name = model.or(current).ok_or("this agent has no model on record to change the effort of")?;
    plain("model", name)?;
    let picked = match cat {
        Some(cat) => {
            let full = resolve_name(cat, name).ok_or_else(|| format!("{name}: {} offers no such model (one of: {})", cat.harness, cat.ids()))?;
            // A short name or a stored id with a suffix gives way to the effort asked for here.
            models::pick(cat, &full, effort, true)
        }
        None if preset.name == "antigravity" && effort.is_some() => Err("Antigravity's model list is not cached yet: run `trio models antigravity`".into()),
        None => Ok(Picked { wake: name.to_string(), model: name.to_string(), effort: effort.map(str::to_string) }),
    }?;
    // What goes on the command line is checked too, whatever the list said.
    plain("model", &picked.wake)?;
    Ok(picked)
}

/// `a` and `b` are the same wake but for the model value and the effort setting: the only
/// change a live room takes from room.toml without being reopened.
pub fn same_but_model(a: &[String], b: &[String]) -> bool {
    fn shape(w: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < w.len() {
            match w[i].as_str() {
                "-m" | "--model" => {
                    out.push("{model}".to_string());
                    i += 2;
                }
                "--effort" => i += 2,
                "-c" if w.get(i + 1).is_some_and(|x| x.starts_with("model_reasoning_effort=")) => i += 2,
                x => {
                    out.push(x.to_string());
                    i += 1;
                }
            }
        }
        out
    }
    shape(a) == shape(b)
}

/// `wake` with its model (and effort, the harness's way) replaced. Errors when the wake names
/// no model to replace, or the harness has no effort setting Trio knows.
pub fn with_model(preset: &Preset, wake: &[String], p: &Picked) -> Result<Vec<String>, String> {
    let mut w = wake.to_vec();
    let at = w.iter().position(|a| a == "-m" || a == "--model").ok_or("its wake names no --model to change (re-bind it with --model)")?;
    if at + 1 >= w.len() {
        return Err("its wake ends at --model".into());
    }
    w[at + 1] = p.wake.clone();
    // No effort: the CLI's own default (Codex: Trio's `medium`), not whatever was set before.
    let Some(effort) = &p.effort else {
        if preset.name == "claude"
            && let Some(i) = w.iter().position(|a| a == "--effort")
        {
            w.drain(i..(i + 2).min(w.len()));
        }
        if preset.name == "codex"
            && let Some(i) = w.iter().position(|a| a.starts_with("model_reasoning_effort="))
        {
            w[i] = "model_reasoning_effort=\"medium\"".into();
        }
        return Ok(w);
    };
    match preset.name {
        "claude" => match w.iter().position(|a| a == "--effort") {
            Some(i) if i + 1 < w.len() => w[i + 1] = effort.clone(),
            _ => {
                w.insert(at + 2, "--effort".into());
                w.insert(at + 3, effort.clone());
            }
        },
        "codex" => {
            let v = format!("model_reasoning_effort=\"{effort}\"");
            match w.iter().position(|a| a.starts_with("model_reasoning_effort=")) {
                Some(i) => w[i] = v,
                None => {
                    w.insert(at + 2, "-c".into());
                    w.insert(at + 3, v);
                }
            }
        }
        "antigravity" => {} // the effort is in the model id already
        other => return Err(format!("Trio does not know how to set the effort for {other} agents")),
    }
    Ok(w)
}

/// `trio agent set <room-dir> <handle> [--model m] [--effort e]`: change the model and effort
/// an agent wakes with from now on, keeping its session. A running room picks it up at the
/// agent's next wake.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let usage = "usage: trio agent set <room-dir> <handle> [--model m] [--effort e]";
    if args.first().map(String::as_str) != Some("set") {
        return Err(usage.into());
    }
    let mut pos: Vec<&str> = Vec::new();
    let (mut model, mut effort) = (None, None);
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" => model = Some(it.next().ok_or("--model needs a value")?.clone()),
            "--effort" => effort = Some(it.next().ok_or("--effort needs a value")?.clone()),
            f if f.starts_with("--") => return Err(format!("{f}: {usage}")),
            p => pos.push(p),
        }
    }
    let [dir, handle] = pos[..] else { return Err(usage.into()) };
    if model.is_none() && effort.is_none() {
        return Err(format!("nothing to change: {usage}"));
    }
    let p = set(Path::new(dir), &handle.to_ascii_lowercase(), model.as_deref(), effort.as_deref(), false)?;
    println!("{handle}: {}{} from its next wake (session kept)", p.model, p.effort.map(|e| format!(" ({e})")).unwrap_or_default());
    Ok(())
}

/// Change `handle`'s model and effort in `dir`'s room.toml. `cached_only` keeps it from
/// starting a CLI to read a model list (the room server must not wait on one).
pub fn set(dir: &Path, handle: &str, model: Option<&str>, effort: Option<&str>, cached_only: bool) -> Result<Picked, String> {
    let path = dir.join(".trio").join("room.toml");
    let _lock = crate::oslock::hold(&path.with_extension("toml.lock"), Duration::from_secs(5))?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cfg: crate::room::RoomCfg = toml::from_str(&text).map_err(|e| e.to_string())?;
    let a = cfg.agents.get(handle).ok_or_else(|| format!("{handle}: no such agent in this room"))?;
    let preset = a.harness(handle);
    let cat = if !models::HARNESSES.contains(&preset.name) {
        None
    } else if cached_only {
        models::cached(preset.name)
    } else {
        models::load(preset.name, false).map_err(|e| eprintln!("trio: {e}")).ok()
    };
    let current = a.model.clone().or_else(|| crate::usage::model_of(&a.wake));
    // A new model starts from its own default effort; an effort alone keeps the model.
    let p = pick_override(preset, cat.as_ref(), current.as_deref(), model, effort)?;
    let wake = with_model(preset, &a.wake, &p)?;
    let after = write(&text, handle, &wake, &p).map_err(|e| format!("{}: {e}", path.display()))?;
    let tmp = path.with_extension(format!("toml.{}.tmp", std::process::id()));
    std::fs::write(&tmp, after).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(p)
}

fn write(text: &str, handle: &str, wake: &[String], p: &Picked) -> Result<String, String> {
    use toml_edit::{value, Array, DocumentMut};
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let t = doc.get_mut("agents").and_then(|a| a.get_mut(handle)).and_then(|t| t.as_table_mut()).ok_or_else(|| format!("`agents.{handle}` is not a table"))?;
    t["wake"] = value(wake.iter().map(String::as_str).collect::<Array>());
    t["model"] = value(p.model.as_str());
    match &p.effort {
        Some(e) => t["effort"] = value(e.as_str()),
        None => {
            t.remove("effort");
        }
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Model;

    fn m(id: &str, efforts: &[&str], in_id: bool) -> Model {
        Model { id: id.into(), label: id.into(), efforts: efforts.iter().map(|s| s.to_string()).collect(), default_effort: None, resolves_to: None, effort_in_id: in_id }
    }

    fn codex() -> Catalog {
        Catalog { harness: "codex".into(), fetched_at: String::new(), source: String::new(), models: vec![m("gpt-6.2-sol", &["low", "high"], false), m("gpt-6-luna", &["low", "high"], false), m("gpt-5.6-luna", &["low"], false)] }
    }

    #[test]
    fn overrides_are_parsed_from_chat() {
        let o = overrides_in("@codex:luna review this, @claude::high and @gem:gemini-4-hydrogen:xhigh. mail me@x:y");
        assert_eq!(o, [
            Override { handle: "codex".into(), model: Some("luna".into()), effort: None },
            Override { handle: "claude".into(), model: None, effort: Some("high".into()) },
            Override { handle: "gem".into(), model: Some("gemini-4-hydrogen".into()), effort: Some("xhigh".into()) },
        ]);
        assert_eq!(overrides_in("@codex:gpt-6-luna."), [Override { handle: "codex".into(), model: Some("gpt-6-luna".into()), effort: None }]);
        assert!(overrides_in("@codex: please look").is_empty(), "a colon then a space is punctuation");
        assert!(overrides_in("plain @codex mention").is_empty());
    }

    #[test]
    fn a_short_name_is_the_first_listed_model_with_that_part() {
        let c = codex();
        assert_eq!(resolve_name(&c, "luna").as_deref(), Some("gpt-6-luna"));
        assert_eq!(resolve_name(&c, "gpt-5.6-luna").as_deref(), Some("gpt-5.6-luna"));
        assert_eq!(resolve_name(&c, "sol").as_deref(), Some("gpt-6.2-sol"));
        assert!(resolve_name(&c, "lun").is_none(), "a part, not a prefix");
    }

    #[test]
    fn the_wake_gets_the_model_and_effort_the_harness_way() {
        let codex_p = crate::harness::get("codex").unwrap();
        let wake: Vec<String> = ["@codex", "exec", "resume", "--json", "{session}", "-m", "gpt-6.2-sol", "-c", "model_reasoning_effort=\"medium\"", "-"].iter().map(|s| s.to_string()).collect();
        let p = pick_override(codex_p, Some(&codex()), Some("gpt-6.2-sol"), Some("luna"), Some("high")).unwrap();
        let w = with_model(codex_p, &wake, &p).unwrap();
        assert_eq!(w[6], "gpt-6-luna");
        assert_eq!(w[8], "model_reasoning_effort=\"high\"");
        assert_eq!(w.len(), wake.len(), "replaced in place, nothing appended");
        // Effort only: the recorded model stays.
        let p = pick_override(codex_p, Some(&codex()), Some("gpt-6.2-sol"), None, Some("low")).unwrap();
        assert_eq!(with_model(codex_p, &wake, &p).unwrap()[6], "gpt-6.2-sol");
        assert!(pick_override(codex_p, Some(&codex()), Some("gpt-6.2-sol"), Some("luna"), Some("max")).is_err());
        // Without a list a name goes through, but never as a flag or with shell-ish characters.
        for bad in ["--dangerously-skip-permissions", "a b", "x;y", ""] {
            assert!(pick_override(codex_p, None, Some("gpt-6.2-sol"), Some(bad), None).is_err(), "{bad}");
            assert!(pick_override(codex_p, None, Some("gpt-6.2-sol"), None, Some(bad)).is_err(), "{bad}");
        }

        let claude_p = crate::harness::get("claude").unwrap();
        let wake: Vec<String> = ["@claude", "-p", "--model", "opus", "--permission-mode", "default"].iter().map(|s| s.to_string()).collect();
        let p = Picked { wake: "sonnet".into(), model: "sonnet".into(), effort: Some("high".into()) };
        assert_eq!(with_model(claude_p, &wake, &p).unwrap(), ["@claude", "-p", "--model", "sonnet", "--effort", "high", "--permission-mode", "default"]);

        let cmd = crate::harness::get("command").unwrap();
        assert!(with_model(cmd, &["mycli".to_string()], &p).unwrap_err().contains("no --model"));
        assert!(pick_override(cmd, None, Some("x"), Some("y"), None).unwrap_err().contains("re-bind"), "a command wake's -m may be another program's");
        assert!(pick_override(codex_p, None, Some("gpt-6.2-sol"), None, None).is_err(), "an empty change is refused");
        assert!(pick_override(codex_p, None, Some("{prompt}"), None, Some("high")).is_err(), "a stored model is checked too");
    }

    #[test]
    fn a_live_room_takes_only_model_and_effort_changes() {
        let w = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let base = w(&["@claude", "-p", "--model", "opus", "--resume", "{session}"]);
        assert!(same_but_model(&w(&["@claude", "-p", "--model", "sonnet", "--effort", "high", "--resume", "{session}"]), &base));
        assert!(!same_but_model(&w(&["evil.exe", "-p", "--model", "opus", "--resume", "{session}"]), &base), "another program");
        assert!(!same_but_model(&w(&["@claude", "-p", "--model", "opus", "--dangerously-skip-permissions", "--resume", "{session}"]), &base), "an added flag");
        let codex = w(&["@codex", "exec", "-m", "gpt-6.2-sol", "-c", "model_reasoning_effort=\"medium\"", "-"]);
        assert!(same_but_model(&w(&["@codex", "exec", "-m", "gpt-6-luna", "-c", "model_reasoning_effort=\"high\"", "-"]), &codex));
        assert!(!same_but_model(&w(&["@codex", "exec", "-m", "gpt-6-luna", "-c", "sandbox_mode=\"danger-full-access\"", "-"]), &codex), "a -c that is not the effort");
    }

    #[test]
    fn agent_set_rewrites_only_model_effort_and_wake() {
        let dir = std::env::temp_dir().join(format!("trio-switch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".trio")).unwrap();
        std::fs::write(dir.join(".trio/room.toml"), "me = 'sanjith'\n# keep me\n[agents.codex]\nenabled = false\nsession = 's-1'\nmodel = 'gpt-6.2-sol'\neffort = 'medium'\nwake = ['@codex', 'exec', '-m', 'gpt-6.2-sol', '-c', 'model_reasoning_effort=\"medium\"']\n").unwrap();
        // No catalog cached for this check: a full name goes through unchecked.
        let p = set(&dir, "codex", Some("gpt-6-luna"), None, true);
        let text = std::fs::read_to_string(dir.join(".trio/room.toml")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let p = p.unwrap();
        assert_eq!(p.model, "gpt-6-luna");
        assert!(text.contains("# keep me") && text.contains("session = 's-1'") && text.contains("enabled = false"), "{text}");
        assert!(text.contains("\"gpt-6-luna\"") && !text.contains("effort = "), "a new model drops the old effort: {text}");
    }
}
