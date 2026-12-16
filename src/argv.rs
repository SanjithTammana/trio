//! A wake's argv and the edits Trio makes to it. Every harness-specific change (model, effort,
//! write access) is a list of `Edit`s on `Setting`s, declared as data in the harness's preset,
//! so adding a CLI or a mode is a table entry and the editing code is written once.

/// One setting on a CLI's command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// `--flag value`. Several spellings may name the same flag (`-m`, `--model`).
    Flag(&'static [&'static str]),
    /// Codex's `-c key=value`, the value as TOML.
    Config(&'static str),
    /// A bare `--flag`.
    Switch(&'static str),
}

/// Set `setting` to `to`. With `from`, the wake must hold exactly that value now: an edit that
/// cannot find what it expects fails, and the caller keeps the wake it had (fail closed).
/// Without `from`, an existing value is replaced and a missing one is added.
#[derive(Debug, Clone, Copy)]
pub struct Edit {
    pub setting: Setting,
    pub from: Option<&'static str>,
    pub to: &'static str,
}

/// The model's flag on every CLI Trio drives itself.
pub const MODEL: Setting = Setting::Flag(&["-m", "--model"]);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Argv(pub Vec<String>);

impl Argv {
    pub fn new(wake: &[String]) -> Self {
        Self(wake.to_vec())
    }

    /// The options: everything before `--`, after which nothing is one.
    fn options(&self) -> &[String] {
        let end = self.0.iter().position(|a| a == "--").unwrap_or(self.0.len());
        &self.0[..end]
    }

    /// Index of the argument holding `s`'s value (for a switch, the switch itself).
    fn find(&self, s: Setting) -> Option<usize> {
        let w = self.options();
        match s {
            Setting::Flag(names) => w.iter().position(|a| names.contains(&a.as_str())).map(|i| i + 1).filter(|&i| i < w.len()),
            Setting::Config(key) => (1..w.len()).find(|&i| matches!(w[i - 1].as_str(), "-c" | "--config") && w[i].split_once('=').is_some_and(|(k, _)| k == key)),
            Setting::Switch(name) => w.iter().position(|a| a == name),
        }
    }

    /// The value `s` has now.
    pub fn get(&self, s: Setting) -> Option<&str> {
        let i = self.find(s)?;
        let a = self.0[i].as_str();
        Some(match s {
            Setting::Config(_) => a.split_once('=').map_or("", |(_, v)| v),
            _ => a,
        })
    }

    /// Where a new setting goes: after the model's value, else before `--` (after which nothing
    /// is an option) or a trailing `-` (stdin), else at the end.
    fn slot(&self) -> usize {
        match self.find(MODEL) {
            Some(i) => i + 1,
            None => self.0.iter().position(|a| a == "--").unwrap_or(if self.0.last().is_some_and(|a| a == "-") { self.0.len() - 1 } else { self.0.len() }),
        }
    }

    /// Set `s` to `value`, adding it where missing.
    pub fn set(&mut self, s: Setting, value: &str) {
        let arg = match s {
            Setting::Config(key) => format!("{key}={value}"),
            Setting::Switch(name) => name.to_string(),
            Setting::Flag(_) => value.to_string(),
        };
        if let Some(i) = self.find(s) {
            self.0[i] = arg;
            return;
        }
        let at = self.slot();
        let new: Vec<String> = match s {
            Setting::Flag(names) => vec![names[names.len() - 1].to_string(), arg],
            Setting::Config(_) => vec!["-c".into(), arg],
            Setting::Switch(_) => vec![arg],
        };
        self.0.splice(at..at, new);
    }

    /// Take `s` out, flag and value.
    pub fn remove(&mut self, s: Setting) {
        if let Some(i) = self.find(s) {
            let start = if matches!(s, Setting::Switch(_)) { i } else { i - 1 };
            self.0.drain(start..=i);
        }
    }

    /// Apply `edits` in order, each `to` with `{v}` filled by `v`. On the first edit that
    /// finds something other than what it expects, nothing is changed and the error says which.
    pub fn apply(&mut self, edits: &[Edit], v: &str) -> Result<(), String> {
        let mut next = self.clone();
        for e in edits {
            // `--add-dir a b` or `--add-dir a --add-dir b`: an edit replaces one value, and the
            // others would stay writable.
            if let Setting::Flag(names) = e.setting {
                let opts = next.options();
                let given = opts.iter().filter(|a| names.iter().any(|n| *a == n || a.strip_prefix(n).is_some_and(|v| v.starts_with('=')))).count();
                let extra = next.find(e.setting).is_some_and(|i| opts.get(i + 1).is_some_and(|a| !a.starts_with('-')));
                if given > 1 || extra {
                    return Err(format!("its wake gives {} more than one value", names[names.len() - 1]));
                }
            }
            if let Some(want) = e.from
                && next.get(e.setting) != Some(want)
            {
                return Err(format!("its wake has {} where Trio expects {want}", next.get(e.setting).unwrap_or("nothing")));
            }
            next.set(e.setting, &e.to.replace("{v}", v));
        }
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &[&str]) -> Argv {
        Argv(s.iter().map(|x| x.to_string()).collect())
    }

    #[test]
    fn settings_are_read_set_added_and_removed() {
        let mut a = w(&["codex", "exec", "-m", "x", "-c", "sandbox_mode=\"read-only\"", "-"]);
        assert_eq!(a.get(MODEL), Some("x"));
        assert_eq!(a.get(Setting::Config("sandbox_mode")), Some("\"read-only\""));
        a.set(Setting::Config("model_reasoning_effort"), "\"high\"");
        assert_eq!(a.0[4..6], ["-c".to_string(), "model_reasoning_effort=\"high\"".to_string()], "added after the model");
        a.remove(Setting::Config("model_reasoning_effort"));
        let mut b = w(&["claude", "-p", "--resume", "s"]);
        b.set(Setting::Switch("--sandbox"), "");
        assert_eq!(b.0.last().map(String::as_str), Some("--sandbox"));
        b.remove(Setting::Switch("--sandbox"));
        assert_eq!(b, w(&["claude", "-p", "--resume", "s"]));
        assert_eq!(a, w(&["codex", "exec", "-m", "x", "-c", "sandbox_mode=\"read-only\"", "-"]));
    }

    #[test]
    fn an_edit_that_finds_something_else_changes_nothing() {
        const E: &[Edit] = &[
            Edit { setting: Setting::Flag(&["--mode"]), from: Some("plan"), to: "accept-edits" },
            Edit { setting: Setting::Flag(&["--add-dir"]), from: None, to: "{v}" },
        ];
        let mut ok = w(&["agy", "--mode", "plan", "--add-dir", "/repo"]);
        ok.apply(E, "/wt").unwrap();
        assert_eq!(ok, w(&["agy", "--mode", "accept-edits", "--add-dir", "/wt"]));
        let mut odd = w(&["agy", "--mode", "auto", "--add-dir", "/repo"]);
        assert!(odd.apply(E, "/wt").is_err());
        assert_eq!(odd, w(&["agy", "--mode", "auto", "--add-dir", "/repo"]), "untouched");
        let mut two = w(&["claude", "--mode", "plan", "--add-dir", "/repo", "/shared", "--resume", "s"]);
        assert!(two.apply(E, "/wt").unwrap_err().contains("more than one value"), "/shared would stay writable");
        let mut twice = w(&["claude", "--mode", "plan", "--add-dir", "/repo", "--add-dir", "/shared"]);
        assert!(twice.apply(E, "/wt").is_err(), "the second --add-dir would stay");
        let mut eq = w(&["claude", "--mode", "plan", "--add-dir", "/repo", "--add-dir=/shared"]);
        assert!(eq.apply(E, "/wt").is_err(), "the = spelling counts too");
        let after = w(&["acp", "--", "--model", "x"]);
        assert_eq!(after.get(MODEL), None, "after -- it is the prompt, not an option");
        let mut dashdash = w(&["acp", "--mode", "plan", "--", "{prompt}"]);
        dashdash.set(Setting::Switch("--sandbox"), "");
        assert_eq!(dashdash.0[3], "--sandbox", "options stay before --");
    }

    #[test]
    fn a_config_key_is_matched_whole_and_only_after_dash_c() {
        let a = w(&["codex", "model_reasoning_effort=\"x\"", "-c", "model_reasoning_effort_extra=1"]);
        assert_eq!(a.get(Setting::Config("model_reasoning_effort")), None);
        let b = w(&["codex", "--config", "model_reasoning_effort=\"high\""]);
        assert_eq!(b.get(Setting::Config("model_reasoning_effort")), Some("\"high\""), "the long spelling too");
    }
}
