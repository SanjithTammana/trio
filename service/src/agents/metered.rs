//! Metered models: ones that spend credits, or drain a plan far faster than the rest. Trio never
//! moves an agent to one by itself. The check reads the command line, and for Claude Code also the
//! person's settings and the variables that can point a name at another model.

use serde_json::Value;
use std::path::Path;

/// A model is metered when one of these is a word of its name: `fable`, `claude-fable-5-2`,
/// `fable[1m]`, `gpt-6.2-astra`, `anthropic/claude-fable-5-2`.
const FAMILIES: &[&str] = &["fable", "astra"];

/// The metered family `text` names, if any.
pub fn family(text: &str) -> Option<&'static str> {
    text.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).find_map(|w| FAMILIES.iter().copied().find(|f| *f == w))
}

/// Flags whose value names one or more models.
const MODEL_FLAGS: &[&str] = &["-m", "--model", "--fallback-model", "--advisor"];

/// Flags whose value is a setting, which may be a model's.
const SETTING_FLAGS: &[&str] = &["-c", "--config", "--settings", "--env"];

/// The value `args[i]` gives one of `flags`: the next argument, or the rest of this one
/// (`--model=x`, `-mx`).
fn value<'a>(args: &'a [String], i: usize, flags: &[&str]) -> Option<&'a str> {
    let a = args[i].as_str();
    if flags.contains(&a) {
        return args.get(i + 1).map(String::as_str);
    }
    flags.iter().find_map(|f| {
        let rest = a.strip_prefix(f)?;
        if f.starts_with("--") { rest.strip_prefix('=') } else { Some(rest.strip_prefix('=').unwrap_or(rest)) }
    })
}

/// The CLI a wake starts when it is one Trio knows the defaults of.
fn cli(wake: &[String]) -> Option<&'static str> {
    let bin = wake.first()?.trim_start_matches('@').rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    ["claude", "codex"].into_iter().find(|c| bin.split('.').next() == Some(*c))
}

/// What can point Claude Code at a model the command line does not name.
#[derive(Default)]
struct Claude {
    /// Each settings file it reads. Which one wins is not worked out: any of them can.
    settings: Vec<Value>,
    /// The variables set for this process.
    env: Vec<(String, String)>,
}

impl Claude {
    fn read(dir: Option<&Path>) -> Self {
        let settings = crate::agents::limits::claude_settings(dir);
        Self { settings, env: std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).collect() }
    }

    fn var(&self, name: &str) -> Vec<String> {
        let set = self.env.iter().filter(|(k, _)| k == name).map(|(_, v)| v.clone());
        set.chain(self.settings.iter().filter_map(|s| s["env"][name].as_str().map(str::to_string))).collect()
    }

    /// The models `name` may run on besides the one it says, an alias of an alias included.
    fn behind(&self, name: &str) -> Vec<String> {
        let mut all = self.next(name);
        let mut i = 0;
        while let Some(m) = all.get(i) {
            let more: Vec<String> = self.next(m).into_iter().filter(|x| !all.contains(x)).collect();
            all.extend(more);
            i += 1;
        }
        all
    }

    fn next(&self, name: &str) -> Vec<String> {
        let name = name.trim().to_ascii_lowercase();
        let base = name.split('[').next().unwrap_or("");
        let vars: &[&str] = match base {
            "opus" | "best" => &["ANTHROPIC_DEFAULT_OPUS_MODEL"],
            "opusplan" => &["ANTHROPIC_DEFAULT_OPUS_MODEL", "ANTHROPIC_DEFAULT_SONNET_MODEL"],
            "sonnet" => &["ANTHROPIC_DEFAULT_SONNET_MODEL"],
            "haiku" => &["ANTHROPIC_DEFAULT_HAIKU_MODEL"],
            "default" => &["ANTHROPIC_DEFAULT_MODEL"],
            _ => &[],
        };
        vars.iter().flat_map(|v| self.var(v)).collect()
    }

    /// The models your settings add to a run with `args`: the fallbacks and the advisor, each
    /// unless its flag is given, which wins.
    fn added(&self, args: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for (key, flag) in [("fallbackModel", "--fallback-model"), ("advisorModel", "--advisor")] {
            if (0..args.len()).all(|i| value(args, i, &[flag]).is_none()) {
                self.settings.iter().for_each(|s| texts(key, &s[key], &mut out));
            }
        }
        out.into_iter().map(|(_, m)| m).collect()
    }
}

/// Every text in a setting's value, with the full key it sits under (`profiles.x.model`).
fn texts(key: &str, v: &Value, out: &mut Vec<(String, String)>) {
    match v {
        Value::String(s) => out.push((key.to_string(), s.clone())),
        Value::Array(a) => a.iter().for_each(|x| texts(key, x, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| texts(&if key.is_empty() { k.clone() } else { format!("{key}.{k}") }, x, out)),
        _ => {}
    }
}

/// What the setting `v` sets: Codex's `key=<TOML>` (plain text when it is no TOML, as Codex
/// reads it), Claude's JSON, or a variable's `NAME=value`.
fn sets(v: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(json) = serde_json::from_str::<Value>(v) {
        texts("", &json, &mut out);
    } else if let Ok(toml) = toml::from_str::<Value>(v) {
        texts("", &toml, &mut out);
    } else if let Some((k, v)) = v.split_once('=') {
        out.push((k.trim().to_string(), v.to_string()));
    }
    out
}

fn say(family: &str, what: &str) -> String {
    format!("{what} ({family})")
}

/// The metered family of `model` when `allow` lists neither it nor the model.
fn refused(model: &str, allow: &[String]) -> Option<&'static str> {
    let f = family(model)?;
    (!allow.iter().any(|a| a.trim().eq_ignore_ascii_case(f) || a.trim().eq_ignore_ascii_case(model.trim()))).then_some(f)
}

/// Whether `model`, as an agent itself reports it, may run where `allow` is allowed.
pub fn model(model: &str, allow: &[String]) -> Result<(), String> {
    refused(model, allow).map_or(Ok(()), |f| Err(say(f, &format!("{model} is a metered model"))))
}

/// `check` for a run in `dir`, whose own settings files can add a model.
pub fn check_at(wake: &[String], allow: &[String], dir: Option<&Path>) -> Result<(), String> {
    let claude = if cli(wake) == Some("claude") { Claude::read(dir) } else { Claude::default() };
    check_in(wake, allow, &claude)
}

fn check_in(wake: &[String], allow: &[String], claude: &Claude) -> Result<(), String> {
    let one = |m: &str| {
        model(m, allow)?;
        claude.behind(m).iter().find_map(|real| Some((real, refused(real, allow)?))).map_or(Ok(()), |(real, f)| Err(say(f, &format!("{m} runs {real} here, a metered model"))))
    };
    let mut args = wake.get(1..).unwrap_or_default();
    // What follows `--` is the prompt for these CLIs; for `acp-run` it is the agent's own command.
    if cli(wake).is_some() {
        args = args.split(|a| a == "--").next().unwrap_or_default();
    }
    let mut named = false;
    for i in 0..args.len() {
        for m in value(args, i, MODEL_FLAGS).into_iter().flat_map(|v| v.split(',')) {
            named |= value(args, i, &["-m", "--model"]).is_some();
            one(m)?;
        }
        // Claude's own `-c` continues a conversation: what follows it is no setting.
        let flags = if cli(wake) == Some("claude") { &["--settings"] } else { SETTING_FLAGS };
        for (k, v) in value(args, i, flags).map(sets).unwrap_or_default() {
            named |= k == "model";
            if k.rsplit('.').next().is_some_and(|k| k.to_ascii_lowercase().contains("model")) {
                one(&v).map_err(|e| format!("its wake sets {k}: {e}"))?;
            }
        }
    }
    for m in claude.added(args) {
        one(&m).map_err(|e| format!("Claude Code settings it reads (yours or the repo's) add a model: {e}"))?;
    }
    // With no model named the CLI picks: your own default, or the one the session last used.
    let own = match cli(wake) {
        Some("claude") => "fable",
        Some(_) => "astra",
        None => return Ok(()),
    };
    if !named && refused(own, allow).is_some() {
        return Err(format!("its wake names no model, so it could run on a metered one ({own}): re-bind it with --model"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }
    fn on(wake: &[&str], allow: &[&str]) -> Result<(), String> {
        check_in(&v(wake), &v(allow), &Claude::default())
    }

    #[test]
    fn a_family_is_a_whole_word_of_the_name() {
        for (m, f) in [("fable", "fable"), ("Fable[1m]", "fable"), ("claude-fable-5-2", "fable"), ("us.anthropic.claude-fable-5-v1:0", "fable"), ("gpt-6.3-astra", "astra"), ("openrouter/openai/gpt-6-astra", "astra")] {
            assert_eq!(family(m), Some(f), "{m}");
        }
        for m in ["opus", "gpt-6.2-sol", "fabled-7b", "astral", ""] {
            assert_eq!(family(m), None, "{m}");
        }
    }

    #[test]
    fn a_metered_model_needs_its_family_or_its_name_allowed() {
        for wake in [
            &["@claude", "-p", "--model", "fable"][..],
            &["@claude", "-p", "--model=claude-fable-5-2"],
            &["@claude", "-p", "--model", "opus", "--fallback-model", "sonnet,fable"],
            &["@claude", "-p", "--model", "opus", "--advisor", "fable"],
            &["@claude", "-p", "--model", "opus", "--settings", r#"{"advisorModel":"fable"}"#],
        ] {
            let err = on(wake, &[]).unwrap_err();
            assert!(err.contains("(fable)"), "{err}");
            assert!(on(wake, &["astra"]).is_err(), "another family: {wake:?}");
            assert_eq!(on(wake, &[" Fable "]), Ok(()), "{wake:?}");
        }
        for wake in [
            &["@codex", "exec", "-m", "gpt-6.2-astra"][..],
            &["@codex", "exec", "-mgpt-6.2-astra"],
            &["@codex", "exec", "-m", "gpt-6.2-sol", "-c", "review_model=\"gpt-6.2-astra\""],
            &["@codex", "exec", "-c", "model=\"gpt-6.2-astra\""],
            &["@codex", "exec", "-m", "gpt-6.2-sol", "--config=profiles.x={model=\"gpt-6.2-astra\"}"],
            &["@codex", "exec", "-c", "model=\"gpt-6.2-\\u0061stra\""],
            &["@codex", "exec", "-m", "gpt-6.2-sol", "-c", "review_model=gpt-6.2-astra"],
            &["@trio", "acp-run", "--model", "openai/gpt-6.2-astra", "--", "opencode", "acp"],
            &["@trio", "acp-run", "--env", "OPENAI_MODEL=gpt-6.2-astra", "--", "x"],
            &["@trio", "acp-run", "--", "x", "--model", "gpt-6.2-astra"],
        ] {
            assert!(on(wake, &[]).unwrap_err().contains("astra"), "{wake:?}");
            assert_eq!(on(wake, &["astra"]), Ok(()), "{wake:?}");
        }
        // One name allows that model, not its family.
        assert_eq!(on(&["@codex", "exec", "-m", "gpt-6.2-astra"], &["gpt-6.2-astra"]), Ok(()));
        assert!(on(&["@codex", "exec", "-m", "gpt-6.3-astra"], &["gpt-6.2-astra"]).is_err());
    }

    #[test]
    fn other_models_paths_and_programs_are_left_alone() {
        for wake in [
            &["@claude", "-p", "--model", "opus", "--add-dir", "C:/work/fable"][..],
            &["@codex", "exec", "-m", "gpt-6.2-sol", "-c", "sandbox_workspace_write.writable_roots=['C:/models/astra']"],
            &["@codex", "exec", "-m", "gpt-6.2-sol", "--", "--model=astra"],
            &["cmd", "/C", "echo", "fable"],
            &["my-agent"],
            &[],
        ] {
            assert_eq!(on(wake, &[]), Ok(()), "{wake:?}");
        }
    }

    #[test]
    fn a_cli_left_to_its_default_is_refused() {
        for bin in ["@codex", "codex", "C:/x/Codex.exe"] {
            assert!(on(&[bin, "exec", "resume", "{session}"], &[]).unwrap_err().contains("names no model"), "{bin}");
            assert_eq!(on(&[bin, "exec"], &["astra"]), Ok(()));
            assert!(on(&[bin, "exec", "-c", "shell_environment_policy.set.model=\"x\""], &[]).is_err(), "not the model's own key");
        }
        assert!(on(&["claude", "-p", "--resume", "{session}"], &["astra"]).is_err());
        assert!(on(&["claude", "-p", "-c", "model=sonnet"], &[]).is_err(), "its -c is --continue");
        assert!(on(&["claude", "-p", "--fallback-model", "haiku"], &[]).is_err(), "a fallback is not the model");
    }

    #[test]
    fn a_repo_cannot_add_a_metered_model_to_a_run_in_it() {
        let repo = std::env::temp_dir().join(format!("trio-metered-repo-{}", std::process::id()));
        let wake = v(&["@claude", "-p", "--model", "haiku", "--fallback-model", "haiku", "--advisor", "haiku"]);
        let open = v(&["@claude", "-p", "--model", "haiku"]);
        std::fs::create_dir_all(repo.join(".claude")).unwrap();
        for file in ["settings.json", "settings.local.json"] {
            let f = repo.join(".claude").join(file);
            std::fs::write(&f, r#"{"fallbackModel":["fable"]}"#).unwrap();
            assert!(check_at(&open, &[], Some(&repo)).unwrap_err().contains("the repo's"), "{file}");
            assert_eq!(check_at(&wake, &[], Some(&repo)), Ok(()), "a flag wins over the setting");
            std::fs::remove_file(&f).unwrap();
        }
        std::fs::remove_dir_all(&repo).unwrap();
    }

}
