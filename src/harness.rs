//! Harness presets: how trio drives one kind of agent CLI.
//!
//! A room lists its agents under `[agents.<handle>]`, each with a `harness`. The preset supplies
//! what differs between CLIs: how `trio bind` creates the agent's session and its wake command,
//! where the account's usage limits can be read, and whether attached-mode hooks exist. An agent
//! whose harness has no preset runs as `command`: its own `wake` argv, its stdout (or its `{out}`
//! file) posted as the reply. Supporting another CLI is one more entry in `PRESETS`.

use crate::argv::{Edit, Setting};
use crate::usage::Reading;
use std::path::Path;

/// What `trio bind` knows when it creates a session.
pub struct Bind<'a> {
    pub agent: &'a str,
    pub model: Option<&'a str>,
    /// The reasoning effort, already checked against the harness's catalog when it had one.
    pub effort: Option<&'a str>,
    /// The agent's own working folder (session files, reply files).
    pub cwd: &'a Path,
    /// The repository or room folder the agent reads.
    pub context: &'a str,
    /// The first message: who the agent is and the reply contract.
    pub intro: &'a str,
    /// `acp`: the agent to launch (from `--agent`, see `acp::launch`).
    pub launch: Option<&'a crate::acp::Launch>,
}

/// Creates an agent's session: (session id, wake argv).
pub type BindFn = fn(&Bind) -> Result<(String, Vec<String>), String>;

pub struct Preset {
    pub name: &'static str,
    /// How the product calls itself, for "attached in …" and the agent list.
    pub label: &'static str,
    /// Plugin hooks exist for an attached session (`trio hook <name> …`).
    pub attach: bool,
    /// The model `bind` uses when the agent names none.
    pub model: Option<&'static str>,
    /// Create the agent's session: (session id, wake argv).
    pub bind: Option<BindFn>,
    /// The account's current usage windows, when the CLI exposes them.
    pub usage: Option<fn() -> Option<Reading>>,
    /// How a wake takes a reasoning effort.
    pub effort: Effort,
    /// The edits that let a wake write in a worktree (`{v}`: its path). Empty: this harness only
    /// ever reads. Each edit names the read-only value it replaces, so a wake bound some other
    /// way is refused write access rather than guessed at.
    pub write: &'static [Edit],
}

/// How a harness's wake carries a reasoning effort.
#[derive(Debug, Clone, Copy)]
pub enum Effort {
    /// A setting, its value as `to` with `{v}` filled; `default` replaces a cleared effort
    /// (none: the setting is removed and the CLI's own default applies).
    Set { setting: Setting, to: &'static str, default: Option<&'static str> },
    /// Part of the model id (Antigravity's `-high`), so changing the model changes it.
    InModelId,
    /// Trio does not know how to set one.
    Unknown,
}

const CLAUDE_EFFORT: Effort = Effort::Set { setting: Setting::Flag(&["--effort"]), to: "{v}", default: None };
const CODEX_EFFORT: Effort = Effort::Set { setting: Setting::Config("model_reasoning_effort"), to: "\"{v}\"", default: Some("medium") };
const CLAUDE_WRITE: &[Edit] = &[
    Edit { setting: Setting::Flag(&["--permission-mode"]), from: Some("default"), to: "acceptEdits" },
    // The worktree replaces the repo it read: acceptEdits applies to every --add-dir.
    Edit { setting: Setting::Flag(&["--add-dir"]), from: None, to: "{v}" },
];
const CODEX_WRITE: &[Edit] = &[
    Edit { setting: Setting::Config("sandbox_mode"), from: Some("\"read-only\""), to: "\"workspace-write\"" },
    Edit { setting: Setting::Config("sandbox_workspace_write.writable_roots"), from: None, to: "['{v}']" },
];
const AGY_WRITE: &[Edit] = &[
    Edit { setting: Setting::Flag(&["--mode"]), from: Some("plan"), to: "accept-edits" },
    Edit { setting: Setting::Flag(&["--add-dir"]), from: None, to: "{v}" },
    Edit { setting: Setting::Switch("--sandbox"), from: None, to: "" },
];

pub const PRESETS: &[Preset] = &[
    Preset { name: "claude", label: "Claude Code", attach: true, model: Some("opus"), bind: Some(bind_claude), usage: Some(usage_claude), effort: CLAUDE_EFFORT, write: CLAUDE_WRITE },
    Preset { name: "codex", label: "Codex", attach: true, model: Some("gpt-6.2-sol"), bind: Some(bind_codex), usage: Some(usage_codex), effort: CODEX_EFFORT, write: CODEX_WRITE },
    Preset { name: "antigravity", label: "Antigravity", attach: false, model: Some("gemini-4-hydrogen-high"), bind: Some(bind_antigravity), usage: None, effort: Effort::InModelId, write: AGY_WRITE },
    // acp-run keeps its agent read-only, and a command is the user's own: neither is made writable.
    Preset { name: "acp", label: "ACP agent", attach: false, model: None, bind: Some(bind_acp), usage: None, effort: Effort::Unknown, write: &[] },
    Preset { name: "command", label: "Command", attach: false, model: None, bind: None, usage: None, effort: Effort::Unknown, write: &[] },
];

pub fn get(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}

/// The harness an agent runs on: its `harness`, else its handle when that names a preset (an
/// agent called `claude` is Claude Code), else `command`.
pub fn of(handle: &str, harness: Option<&str>) -> &'static Preset {
    // `acp` names a protocol, not one product: an agent called acp is not implicitly one.
    harness.and_then(get).or_else(|| get(handle).filter(|p| p.name != "acp")).unwrap_or(&PRESETS[PRESETS.len() - 1])
}

/// Every harness name, for messages.
pub fn names() -> String {
    PRESETS.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")
}

fn usage_claude() -> Option<Reading> {
    crate::usage::claude_file().and_then(|p| crate::usage::claude_reading(&p))
}

fn usage_codex() -> Option<Reading> {
    let sessions = crate::paths::home()?.join(".codex").join("sessions");
    crate::usage::codex_latest_log(&sessions).and_then(|l| crate::usage::codex_reading(&l))
}

fn bind_claude(b: &Bind) -> Result<(String, Vec<String>), String> {
    let id = crate::uuid_v4();
    let model = b.model.or(get("claude").and_then(|p| p.model)).unwrap_or("opus");
    let mut base: Vec<&str> = vec!["@claude", "-p", "--model", model, "--permission-mode", "default", "--add-dir", b.context];
    if let Some(e) = b.effort {
        base.extend(["--effort", e]);
    }
    let mut first: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    first.extend(["--session-id".into(), id.clone()]);
    run(&first, b.cwd, Some(b.intro))?;
    let mut wake: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    // JSON output carries the reply, total_cost_usd and is_error (usage.rs).
    wake.extend(["--output-format".into(), "json".into(), "--resume".into(), "{session}".into()]);
    Ok((id, wake))
}

fn bind_codex(b: &Bind) -> Result<(String, Vec<String>), String> {
    let model = b.model.or(get("codex").and_then(|p| p.model)).unwrap_or("gpt-6.2-sol");
    let effort = format!("model_reasoning_effort=\"{}\"", b.effort.unwrap_or("medium"));
    let model = ["-m", model, "-c", effort.as_str()];
    let mut first: Vec<String> = vec!["@codex".into(), "exec".into(), "--json".into()];
    first.extend(model.iter().map(|s| s.to_string()));
    first.extend(["-s", "read-only", "--skip-git-repo-check", "-"].iter().map(|s| s.to_string()));
    let out = run(&first, b.cwd, Some(b.intro))?;
    let id = out
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find_map(|v| v.get("thread_id").and_then(|t| t.as_str()).map(str::to_string))
        .ok_or("codex printed no thread_id")?;
    // --json: turn.completed carries token usage, priced in usage.rs.
    let mut wake: Vec<String> = vec!["@codex".into(), "exec".into(), "resume".into(), "--json".into(), "{session}".into()];
    wake.extend(model.iter().map(|s| s.to_string()));
    wake.extend(["-c", "sandbox_mode=\"read-only\"", "--skip-git-repo-check", "-o", "{out}", "-"].iter().map(|s| s.to_string()));
    Ok((id, wake))
}

/// Antigravity's CLI takes the prompt only as the value of `-p`, and resumes a conversation with
/// `-r <conversation_id>`. Plan mode keeps it read-only; headless runs refuse shell commands
/// unless the room's settings allow them.
fn bind_antigravity(b: &Bind) -> Result<(String, Vec<String>), String> {
    let model = b.model.or(get("antigravity").and_then(|p| p.model)).unwrap_or("gemini-4-hydrogen-high");
    let argv = |prompt: &str| -> Vec<String> {
        ["@agy", &format!("-p={prompt}"), "--output-format", "json", "--mode", "plan", "--model", model, "--add-dir", b.context].iter().map(|s| s.to_string()).collect()
    };
    let out = run(&argv(b.intro), b.cwd, None)?;
    let id = serde_json::from_str::<serde_json::Value>(out.trim())
        .ok()
        .and_then(|v| v.get("conversation_id").and_then(|t| t.as_str()).map(str::to_string))
        .ok_or("agy printed no conversation_id")?;
    let mut wake = argv("{prompt}");
    wake.extend(["-r".into(), "{session}".into()]);
    Ok((id, wake))
}

/// Any Agent Client Protocol agent (Gemini CLI, Qwen Code, OpenCode, Goose, Cursor, Copilot, …):
/// Trio's own `acp-run` bridge drives it, read-only, and resumes the session it creates here.
fn bind_acp(b: &Bind) -> Result<(String, Vec<String>), String> {
    let launch = b.launch.ok_or("--harness acp needs --agent <ACP registry id or \"<command> <args>\">")?;
    // Wakes fill {prompt}, {session} and {out} in every argument.
    if let Some(m) = b.model.filter(|m| m.contains('{')) {
        return Err(format!("--model {m}: no {{ }} in a model name"));
    }
    if b.context.contains('{') {
        return Err(format!("{}: a repository path with {{ in it cannot be put in a wake (it would be filled in)", b.context));
    }
    let argv = |session: Option<&str>| -> Vec<String> {
        let mut v: Vec<String> = vec!["@trio".into(), "acp-run".into()];
        if let Some(s) = session {
            v.extend(["--session".into(), s.into()]);
        }
        v.extend(["--cwd".into(), b.context.into()]);
        if let Some(m) = b.model {
            v.extend(["--model".into(), m.into()]);
        }
        for (k, val) in &launch.env {
            v.extend(["--env".into(), format!("{k}={val}")]);
        }
        v.push("--".into());
        v.extend(launch.argv.iter().cloned());
        v
    };
    let out = run(&argv(None), b.cwd, Some(b.intro))?;
    let v: serde_json::Value = serde_json::from_str(out.trim()).map_err(|_| format!("acp-run printed no result: {}", out.trim()))?;
    if v.get("is_error").and_then(serde_json::Value::as_bool).unwrap_or(true) {
        return Err(v.get("result").and_then(|r| r.as_str()).unwrap_or("the agent failed").to_string());
    }
    let id = v.get("session_id").and_then(|s| s.as_str()).filter(|s| !s.is_empty()).ok_or("the agent returned no session id")?;
    if id.contains('{') {
        return Err(format!("the agent's session id {id:?} contains {{, which a wake would fill in"));
    }
    // On stdout, so the window's guide shows it beside "bound".
    if v.get("read_only_mode").and_then(serde_json::Value::as_bool) != Some(true) {
        println!("warning: this agent did not stay in a plan or read-only mode. Trio rejects its requests to edit or run commands, but an agent that edits without asking can still change the repository.");
    }
    Ok((id.to_string(), argv(Some("{session}"))))
}

/// Run argv in `cwd`, with `stdin` as input when given; Ok(stdout) on exit 0.
pub fn run(argv: &[String], cwd: &Path, stdin: Option<&str>) -> Result<String, String> {
    use std::io::Write;
    let bin = crate::agent::resolve_bin(&argv[0])?;
    let mut child = std::process::Command::new(&bin)
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    if let (Some(text), Some(mut si)) = (stdin, child.stdin.take()) {
        si.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        // Some CLIs (Claude Code with --output-format json) report the reason on stdout.
        let err = String::from_utf8_lossy(&out.stderr);
        let err = if err.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { err };
        let tail: Vec<&str> = err.lines().rev().filter(|l| !l.trim().is_empty()).take(3).collect();
        let tail: String = tail.join(" | ").chars().take(300).collect();
        return Err(format!("{} exited {:?}: {tail}", argv[0], out.status.code()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Shapes for agents beyond Claude (circle) and Codex (triangle), in the order agents are listed.
/// The clients draw each by name; you are the square.
pub const GLYPHS: &[&str] = &["diamond", "down", "plus", "ring", "bar", "pent", "hex"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_that_names_a_preset_is_that_harness() {
        assert_eq!(of("claude", None).name, "claude");
        assert_eq!(of("gemini", Some("antigravity")).name, "antigravity");
        assert_eq!(of("helper", None).name, "command");
        assert_eq!(of("x", Some("nope")).name, "command");
        assert_eq!(of("acp", None).name, "command");
        assert_eq!(of("qwen", Some("acp")).name, "acp");
    }

    #[test]
    fn antigravity_output_is_a_reply_or_an_error() {
        let ok = crate::usage::parse_output(r#"{"conversation_id":"c","status":"SUCCESS","response":"done\n","usage":{"input_tokens":5}}"#, None);
        assert_eq!((ok.structured, ok.reply.as_deref(), ok.error), (true, Some("done\n"), false));
        let bad = crate::usage::parse_output(r#"{"conversation_id":"c","status":"ERROR","response":"","error":"RESOURCE_EXHAUSTED: quota"}"#, None);
        assert!(bad.error && bad.reply.is_none());
        assert!(crate::usage::limit_stop(&bad.error_text, chrono::Local::now()).is_some());
    }
}
