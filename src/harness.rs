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
    #[allow(dead_code)]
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

/// The (account, reading) pairs a harness can read now.
pub type UsageFn = fn() -> Vec<(String, Reading)>;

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
    /// The current usage windows of the accounts this harness reads, as (account, reading).
    /// Must not wait on anything slow: the room calls it on its own loop (a CLI that takes
    /// seconds is read in the background, `bgcache.rs`).
    pub usage: Option<UsageFn>,
    /// How a wake takes a reasoning effort.
    pub effort: Effort,
    /// The edits that let a wake write in a worktree (`{v}`: its path). Empty: this harness only
    /// ever reads. Each edit names the read-only value it replaces, so a wake bound some other
    /// way is refused write access rather than guessed at.
    pub write: &'static [Edit],
    /// The edits every read-only wake gets at spawn, so the CLI's own settings (a user allow
    /// rule, an MCP server) cannot widen what a read run may do. A write run gets `write` instead.
    pub lock: &'static [Edit],
}

impl Preset {
    /// `wake` as this harness runs it: checked for options the lock cannot vouch for and, for a
    /// read run, locked. Only for a harness with a lock; any other wake passes as it is.
    pub fn locked(&self, wake: &[String], writing: bool) -> Result<Vec<String>, String> {
        if self.lock.is_empty() {
            return Ok(wake.to_vec());
        }
        // `@claude`, `claude`, `claude.exe` or a path to one. Any other program is the user's own
        // command (a wrapper Trio cannot see into), run as given, like a `command` agent.
        let bin = wake.first().map(|b| b.trim_start_matches('@')).unwrap_or("");
        let stem = Path::new(bin).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        if stem != self.name {
            return Ok(wake.to_vec());
        }
        let opts = wake.iter().take_while(|a| *a != "--");
        if let Some(o) = opts.clone().find(|o| CLAUDE_REFUSED.iter().any(|r| *o == r || o.starts_with(&format!("{r}="))) || o.starts_with("--disallowedTools=") || o.starts_with("--settings=") || o.starts_with("--tools=")) {
            return Err(format!("its wake sets {o}, which the lock cannot vouch for"));
        }
        let mut a = crate::argv::Argv::new(wake);
        if let Some(s) = a.get(Setting::Flag(&["--settings"]))
            && s != CLAUDE_NO_HOOKS
        {
            return Err("its wake names its own --settings, which the lock would replace".into());
        }
        if let Some(t) = a.get(TOOLS)
            && t != CLAUDE_READ_TOOLS
            && t != CLAUDE_WRITE_TOOLS
        {
            return Err(format!("its wake names its own --tools {t}, which the lock would replace"));
        }
        // Only a wake that already asks for structured output is switched to the stream.
        if a.get(Setting::Flag(&["--output-format"])).is_some_and(|f| f == "json" || f == "stream-json") {
            a.apply(CLAUDE_STREAM, "")?;
        }
        if writing {
            return Ok(a.0);
        }
        // The user's own denies stay: the lock only adds to them.
        let theirs: Vec<String> = a.get(DENY).map(|v| v.split(',').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()).unwrap_or_default();
        a.apply(self.lock, "")?;
        let mut all: Vec<String> = CLAUDE_READ_DENY.split(',').map(String::from).collect();
        all.extend(theirs.into_iter().filter(|t| !CLAUDE_READ_DENY.split(',').any(|m| m == t)));
        a.set(DENY, &all.join(","));
        Ok(a.0)
    }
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
/// Deny rules beat allow rules from any settings file, and `--strict-mcp-config` with no
/// `--mcp-config` drops the user's MCP servers: a read run can read, search and fetch, nothing else.
/// Agent, Task, Workflow and Skill are denied because each can start a subagent outside both lists.
/// The rest are tools the desktop build adds past `--tools`: background commands, scheduled and
/// remote jobs, worktrees, messages to other sessions, published artifacts.
const CLAUDE_READ_DENY: &str = "Edit,Write,NotebookEdit,Bash,PowerShell,Agent,Task,Workflow,Skill,Monitor,ScheduleWakeup,CronCreate,CronDelete,RemoteTrigger,EnterWorktree,ExitWorktree,SendMessage,PushNotification,TaskStop,Artifact,ArtifactComments,ArtifactData,DesignSync";
/// A write run edits through Edit/Write, which acceptEdits confines to its worktree; a shell
/// could reach anywhere, so it stays denied, and so do the subagent tools.
const CLAUDE_WRITE_DENY: &str = "NotebookEdit,Bash,PowerShell,Agent,Task,Workflow,Skill,Monitor,ScheduleWakeup,CronCreate,CronDelete,RemoteTrigger,EnterWorktree,ExitWorktree,SendMessage,PushNotification,TaskStop,Artifact,ArtifactComments,ArtifactData,DesignSync";
/// The tools a run has at all: an allowlist, because a CLI keeps adding tools (the desktop build
/// offers cron jobs, remote triggers, messages to other sessions) that no deny list names yet.
/// The deny lists above stay as a second layer.
const CLAUDE_READ_TOOLS: &str = "Read,Glob,Grep,WebFetch,WebSearch";
const CLAUDE_WRITE_TOOLS: &str = "Read,Glob,Grep,WebFetch,WebSearch,Edit,Write";
const TOOLS: Setting = Setting::Flag(&["--tools"]);
/// Command hooks (SessionStart, UserPromptSubmit, …) run shell commands with no tool call.
const CLAUDE_NO_HOOKS: &str = r#"{"disableAllHooks":true}"#;
const DENY: Setting = Setting::Flag(&["--disallowedTools"]);
/// Claude streams its turn as JSON lines (`live::Tap` reads them as they come); the last line
/// is the same result object `--output-format json` gives. `-p` needs `--verbose` for it.
const CLAUDE_STREAM: &[Edit] = &[
    Edit { setting: Setting::Flag(&["--output-format"]), from: None, to: "stream-json" },
    Edit { setting: Setting::Switch("--verbose"), from: None, to: "" },
];
const CLAUDE_LOCK: &[Edit] = &[
    Edit { setting: Setting::Flag(&["--permission-mode"]), from: None, to: "default" },
    Edit { setting: TOOLS, from: None, to: CLAUDE_READ_TOOLS },
    Edit { setting: DENY, from: None, to: CLAUDE_READ_DENY },
    Edit { setting: Setting::Switch("--strict-mcp-config"), from: None, to: "" },
    Edit { setting: Setting::Flag(&["--settings"]), from: None, to: CLAUDE_NO_HOOKS },
];
/// Options a locked wake may not carry: each could load tools, servers, hooks or permissions the
/// lock does not see (`--settings` and `--tools` are allowed only as the lock's own values).
const CLAUDE_REFUSED: &[&str] = &["--mcp-config", "--disallowed-tools", "--allowedTools", "--allowed-tools", "--dangerously-skip-permissions", "--allow-dangerously-skip-permissions", "--permission-prompt-tool", "--plugin-dir", "--agents"];
const CLAUDE_WRITE: &[Edit] = &[
    Edit { setting: TOOLS, from: None, to: CLAUDE_WRITE_TOOLS },
    Edit { setting: DENY, from: None, to: CLAUDE_WRITE_DENY },
    Edit { setting: Setting::Switch("--strict-mcp-config"), from: None, to: "" },
    Edit { setting: Setting::Flag(&["--settings"]), from: None, to: CLAUDE_NO_HOOKS },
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
    Preset { name: "claude", label: "Claude Code", attach: true, model: Some("opus"), bind: Some(bind_claude), usage: Some(usage_claude), effort: CLAUDE_EFFORT, write: CLAUDE_WRITE, lock: CLAUDE_LOCK },
    Preset { name: "codex", label: "Codex", attach: true, model: Some("gpt-6.2-sol"), bind: Some(bind_codex), usage: Some(usage_codex), effort: CODEX_EFFORT, write: CODEX_WRITE, lock: &[] },
    Preset { name: "antigravity", label: "Antigravity", attach: false, model: Some("gemini-4-hydrogen-high"), bind: Some(bind_antigravity), usage: Some(crate::agy::readings), effort: Effort::InModelId, write: AGY_WRITE, lock: &[] },
    // acp-run keeps its agent read-only, and a command is the user's own: neither is made writable.
    // The usage an ACP agent has is its runs' limit reports, and for a local model whether its
    // server answers (`local.rs`).
    Preset { name: "acp", label: "ACP agent", attach: false, model: None, bind: Some(bind_acp), usage: Some(crate::local::readings), effort: Effort::Unknown, write: &[], lock: &[] },
    Preset { name: "command", label: "Command", attach: false, model: None, bind: None, usage: None, effort: Effort::Unknown, write: &[], lock: &[] },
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

fn usage_claude() -> Vec<(String, Reading)> {
    crate::usage::claude_file().and_then(|p| crate::usage::claude_reading(&p)).map(|r| ("claude".to_string(), r)).into_iter().collect()
}

fn usage_codex() -> Vec<(String, Reading)> {
    let Some(sessions) = crate::paths::home().map(|h| h.join(".codex").join("sessions")) else { return Vec::new() };
    crate::usage::codex_latest_log(&sessions).and_then(|l| crate::usage::codex_reading(&l)).map(|r| ("codex".to_string(), r)).into_iter().collect()
}

fn bind_claude(b: &Bind) -> Result<(String, Vec<String>), String> {
    let id = crate::uuid_v4();
    let model = b.model.or(get("claude").and_then(|p| p.model)).unwrap_or("opus");
    // The intro turn is locked like every read wake after it.
    let mut base: Vec<&str> = vec!["@claude", "-p", "--model", model, "--permission-mode", "default", "--disallowedTools", CLAUDE_READ_DENY, "--tools", CLAUDE_READ_TOOLS, "--strict-mcp-config", "--settings", CLAUDE_NO_HOOKS, "--add-dir", b.context];
    if let Some(e) = b.effort {
        base.extend(["--effort", e]);
    }
    let mut first: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    first.extend(["--session-id".into(), id.clone()]);
    run(&first, b.cwd, Some(b.intro))?;
    let mut wake: Vec<String> = base.iter().map(|s| s.to_string()).collect();
    // JSON output carries the reply, total_cost_usd and is_error (usage.rs).
    wake.extend(["--output-format".into(), "stream-json".into(), "--verbose".into(), "--resume".into(), "{session}".into()]);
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
    // Unsloth's key is read at run time (`local::unsloth_key`); a bound --env would store it in
    // room.toml and put it on the wake's command line.
    if launch.env.iter().any(|(k, _)| k.eq_ignore_ascii_case(crate::local::UNSLOTH_KEY_ENV)) {
        return Err(format!("--env {}: not stored with an agent; set it in your environment or save it in ~/.trio/unsloth.key", crate::local::UNSLOTH_KEY_ENV));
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
    let mut child = crate::sys::command(&bin)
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
    fn claude_read_runs_are_locked_and_write_runs_keep_the_shell_denied() {
        use crate::argv::{Argv, Setting};
        let deny = Setting::Flag(&["--disallowedTools"]);
        let wake = |s: &[&str]| Argv::new(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        // A wake bound before the lock existed gets it; a current one is left as it was.
        let mut old = wake(&["@claude", "-p", "--permission-mode", "default", "--add-dir", "ctx", "--resume", "{session}"]);
        old.apply(CLAUDE_LOCK, "").unwrap();
        assert_eq!(old.get(deny), Some(CLAUDE_READ_DENY));
        assert!(old.0.iter().any(|a| a == "--strict-mcp-config"));
        let mut again = old.clone();
        again.apply(CLAUDE_LOCK, "").unwrap();
        assert_eq!(again, old, "locking twice changes nothing");
        // A write run trades the read deny list for one that still denies the shell.
        let mut w = old.clone();
        w.apply(CLAUDE_WRITE, "wt").unwrap();
        assert_eq!(w.get(deny), Some(CLAUDE_WRITE_DENY));
        assert_eq!(w.get(Setting::Flag(&["--permission-mode"])), Some("acceptEdits"));
        let tools: Vec<&str> = CLAUDE_WRITE_DENY.split(',').collect();
        assert!(tools.contains(&"Bash") && !tools.contains(&"Edit") && !tools.contains(&"Write"));
        // A hand-edited wake with its own split deny list is refused, not silently widened.
        let mut split = wake(&["@claude", "-p", "--disallowedTools", "Edit", "Write"]);
        assert!(split.apply(CLAUDE_LOCK, "").is_err());

        // `locked`: every spelling of the binary, the user's denies kept, unsafe options refused.
        let p = get("claude").unwrap();
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        for bin in ["@claude", "claude", "claude.exe", "C:/x/Claude.exe", "/usr/bin/claude"] {
            let out = p.locked(&v(&[bin, "-p", "--permission-mode", "bypassPermissions", "--disallowedTools", "WebFetch,Edit"]), false).unwrap();
            let a = Argv::new(&out);
            let got: Vec<&str> = a.get(deny).unwrap().split(',').collect();
            assert!(got.contains(&"WebFetch") && got.contains(&"Workflow") && got.contains(&"Skill"), "{bin}: {got:?}");
            assert_eq!(got.iter().filter(|t| **t == "Edit").count(), 1);
            assert_eq!(a.get(Setting::Flag(&["--permission-mode"])), Some("default"));
            assert_eq!(a.get(Setting::Flag(&["--settings"])), Some(CLAUDE_NO_HOOKS));
            assert_eq!(a.get(TOOLS), Some(CLAUDE_READ_TOOLS));
        }
        let mut w = Argv::new(&p.locked(&v(&["claude", "-p", "--permission-mode", "default"]), false).unwrap());
        w.apply(CLAUDE_WRITE, "wt").unwrap();
        assert_eq!(w.get(TOOLS), Some(CLAUDE_WRITE_TOOLS), "a write run gets Edit and Write, still no shell");
        assert!(p.locked(&w.0, true).is_ok());
        assert!(p.locked(&v(&["claude", "-p", "--tools", "default"]), false).is_err());
        assert_eq!(p.locked(&v(&["claude-wrapper", "-p"]), false).unwrap(), v(&["claude-wrapper", "-p"]), "another program is the user's own command");
        for bad in [&["claude", "-p", "--mcp-config", "m.json"][..], &["claude", "--disallowed-tools", "X"], &["claude", "--disallowedTools=X"], &["claude", "--settings", "mine.json"], &["claude", "--dangerously-skip-permissions"]] {
            assert!(p.locked(&v(bad), false).is_err(), "{bad:?}");
            assert!(p.locked(&v(bad), true).is_err(), "write {bad:?}");
        }
        // A prompt after `--` is not an option.
        assert!(p.locked(&v(&["claude", "-p", "--", "--mcp-config"]), false).is_ok());
        // Other harnesses pass untouched.
        assert_eq!(get("codex").unwrap().locked(&v(&["codex", "--anything"]), false).unwrap(), v(&["codex", "--anything"]));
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
