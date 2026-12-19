//! Pure-Rust home screen, first-run preferences, room preparation, and agent discovery logic.
//!
//! `~/.trio/app.json` (under `TRIO_HOME` when set) remembers that the setup guide was seen and
//! which room was open last; later launches open that room again inside the native WebView window.
//!
//! The setup flow never edits Claude Code or Codex configuration silently: like `trio setup`, it
//! shows commands and copies them, because both ask you to review hooks before they run.

use crate::net;
use crate::roomid::display;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- model catalog types

/// One model a harness offers, as `trio models` cached it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub resolves_to: Option<String>,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub effort_in_id: bool,
}

/// Harness id -> its models.
pub type Catalogs = BTreeMap<String, Vec<ModelInfo>>;

/// The cached lists as `trio models --json` sends them: each harness's `{ models: [...] }`.
pub fn catalogs_from(v: &serde_json::Value) -> Catalogs {
    v.as_object()
        .map(|o| {
            o.iter()
                .map(|(k, c)| {
                    (
                        k.clone(),
                        serde_json::from_value(c["models"].clone()).unwrap_or_default(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------- remembered state

/// What the window remembers between launches, in `<trio home>/app.json`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    /// The first-run guide was completed or skipped.
    #[serde(default)]
    pub onboarded: bool,
    /// The room the window last opened from the home screen or the guide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_room: Option<PathBuf>,
    /// Last logical window size `[width, height]`, restored clamped to safe bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
}

impl Prefs {
    /// Missing or unreadable means a first run.
    pub fn load(home: &Path) -> Self {
        std::fs::read(home.join("app.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(home)?;
        crate::sys::write_atomic(
            &home.join("app.json"),
            &serde_json::to_vec_pretty(self).unwrap_or_default(),
        )
    }
}

/// `~/.trio`, or `TRIO_HOME` when set (as the server and hooks resolve it).
pub fn trio_home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("TRIO_HOME") {
        return Some(PathBuf::from(h));
    }
    // Under test, never the user's own room list (see src/paths.rs default_trio_home).
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("trio-test-home-{}", std::process::id())));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".trio"))
}

pub fn is_room(dir: &Path) -> bool {
    dir.join(".trio").join("room.toml").is_file()
}

/// Rooms the server knows: `rooms.txt` plus the login list in `autostart.txt` (a trailing
/// ` @<port>` dropped), existing rooms only, each once.
pub fn known_rooms(home: &Path) -> Vec<PathBuf> {
    let key = |p: &Path| {
        let s = display(&p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for file in ["rooms.txt", "autostart.txt"] {
        let Ok(text) = std::fs::read_to_string(home.join(file)) else {
            continue;
        };
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let p = PathBuf::from(line.rsplit_once(" @").map(|(d, _)| d.trim()).unwrap_or(line));
            if is_room(&p) && !seen.contains(&key(&p)) {
                seen.push(key(&p));
                out.push(p);
            }
        }
    }
    out
}

/// How a launch begins.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    /// A room named on the command line, or the current folder when it is a room (as before).
    Room(PathBuf),
    /// The room open last time, opened inside the window (the home screen if that fails).
    Last(PathBuf),
    Home,
    Guide,
    /// The guide's agents step for a room that is already open (`--agents <room>`).
    AddAgents(PathBuf),
}

/// `trio-app [<room-dir> | --home | --welcome]`. With nothing given: the current folder if it is
/// a room, else the guide on a first run, else the last room, else the home screen.
pub fn decide(args: &[String], cwd: Option<&Path>, prefs: &Prefs) -> Launch {
    match args.first().map(String::as_str) {
        Some("--home") => return Launch::Home,
        Some("--welcome") => return Launch::Guide,
        Some("--agents") => {
            return args.get(1).map_or(Launch::Home, |d| Launch::AddAgents(PathBuf::from(d)));
        }
        Some(dir) => return Launch::Room(PathBuf::from(dir)),
        None => {}
    }
    if let Some(cwd) = cwd.filter(|c| is_room(c)) {
        return Launch::Room(cwd.to_path_buf());
    }
    if !prefs.onboarded {
        return Launch::Guide;
    }
    match &prefs.last_room {
        Some(r) if is_room(r) => Launch::Last(r.clone()),
        _ => Launch::Home,
    }
}

/// Codex's two hook groups for this installation's `trio`, ready to merge into hooks.json.
#[cfg(test)]
pub fn codex_hooks(trio: &Path) -> String {
    let p = display(trio);
    let hook = |event: &str| {
        let unix = if p.contains(' ') {
            format!("'{}' hook codex {event}", p.replace('\'', r"'\''"))
        } else {
            format!("{p} hook codex {event}")
        };
        serde_json::json!([{ "hooks": [{
            "type": "command",
            "command": unix,
            "commandWindows": format!("cmd.exe /d /c call \"{p}\" hook codex {event}"),
            "timeout": 15
        }]}])
    };
    let v = serde_json::json!({ "hooks": { "UserPromptSubmit": hook("prompt"), "Stop": hook("stop") } });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// An agent as the setup form describes it.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Agent {
    pub handle: String,
    pub harness: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    /// The `command` harness: the CLI line to run.
    #[serde(default)]
    pub wake: String,
    /// The `acp` harness: an ACP registry id or the agent's command.
    #[serde(default)]
    pub acp: String,
    /// `NAME=value` the ACP agent is started with (a local model's provider file).
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub roles: String,
}

/// The `trio bind` arguments for an agent, run by the form and shown beside it.
pub fn bind_args(room: &Path, a: &Agent) -> Vec<String> {
    let mut v = vec![
        "bind".to_string(),
        display(room),
        a.handle.trim().to_ascii_lowercase(),
        "--harness".into(),
        a.harness.clone(),
    ];
    let mut opt = |flag: &str, val: &str| {
        if !val.trim().is_empty() {
            v.push(flag.into());
            v.push(val.trim().into());
        }
    };
    opt("--model", &a.model);
    opt("--effort", &a.effort);
    opt("--wake", &a.wake);
    opt("--agent", &a.acp);
    for e in &a.env {
        opt("--env", e);
    }
    opt("--session", &a.session);
    let roles: Vec<String> = a
        .roles
        .split(',')
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| !r.is_empty())
        .collect();
    opt("--roles", &roles.join(","));
    v
}

#[cfg(test)]
fn shell_line(args: &[String]) -> String {
    let q = |s: &String| {
        if s.is_empty() || s.contains([' ', '"', '\'', '\\']) {
            let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{escaped}\"")
        } else {
            s.clone()
        }
    };
    std::iter::once("trio".to_string())
        .chain(args.iter().map(q))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Make `dir` a room the way `trio open` does: create the folder, then `trio init` if needed.
pub fn prepare(dir: PathBuf) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", display(&dir)))?;
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", display(&dir)))?;
    if !is_room(&dir) {
        run_trio(&["init".to_string(), display(&dir)])?;
    }
    Ok(dir)
}

pub fn run_trio(args: &[String]) -> Result<String, String> {
    let out = net::trio_command()
        .args(args)
        .output()
        .map_err(|e| format!("could not run trio: {e}"))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if out.status.success() {
        Ok(text(&out.stdout))
    } else {
        let err = text(&out.stderr);
        Err(err.strip_prefix("trio: ").map(str::to_string).unwrap_or(err))
    }
}

/// A folder typed or picked: `~` expanded, surrounding quotes dropped.
pub fn parse_dir(text: &str) -> Option<PathBuf> {
    let t = text.trim().trim_matches('"').trim();
    if t.is_empty() {
        return None;
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    match (t.strip_prefix("~/").or_else(|| t.strip_prefix("~\\")), home) {
        (Some(rest), Some(h)) => Some(h.join(rest)),
        _ if t == "~" => std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from),
        _ => Some(PathBuf::from(t)),
    }
}

pub fn pick_folder(start: &str) -> Option<String> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let mut d = rfd::FileDialog::new().set_title("Choose a project folder");
        if let Some(p) = parse_dir(start).filter(|p| p.is_dir()) {
            d = d.set_directory(p);
        }
        d.pick_folder().map(|p| display(&p))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = start;
        None
    }
}

/// A harness preset as `trio harnesses` lists it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Harness {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub attach: bool,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub wake: bool,
    #[serde(default)]
    pub agent: bool,
}

/// An agent CLI `trio doctor --json` found: a preset's own CLI, or an installed ACP agent.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct FoundAgent {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub agent: bool,
    pub state: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub fix: Option<String>,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub acp: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub usage: Option<String>,
}

/// Every agent CLI on this computer, ready ones first; none when `trio doctor` cannot run.
pub fn find_agents() -> Vec<FoundAgent> {
    run_trio(&["doctor".to_string(), "--json".to_string()])
        .ok()
        .map(|s| found_in(&s))
        .unwrap_or_default()
}

pub fn load_models() -> Catalogs {
    run_trio(&["models".to_string(), "--json".to_string()])
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .map(|v| catalogs_from(&v))
        .unwrap_or_default()
}

/// The agent rows of `trio doctor --json` worth showing, ready ones first.
fn found_in(json: &str) -> Vec<FoundAgent> {
    let mut found: Vec<FoundAgent> = serde_json::from_str(json).unwrap_or_default();
    found.retain(|f| f.agent && f.state != "missing");
    found.sort_by_key(|f| match f.state.as_str() {
        "ready" => 0,
        "found" => 1,
        _ => 2,
    });
    found
}

#[cfg(test)]
const TEST_ROWS: &str = r#"[
    {"name":"claude","label":"Claude Code","agent":true,"state":"ready","path":"C:/x/claude.exe","detail":"Logged in","fix":null},
    {"name":"git","label":"Git","agent":false,"state":"ready","path":"C:/x/git.exe","detail":"git version 2","fix":null},
    {"name":"codex","label":"Codex","agent":true,"state":"signed-out","path":"C:/x/codex.exe","detail":"","fix":"codex login"},
    {"name":"antigravity","label":"Antigravity","agent":true,"state":"missing","path":null,"detail":"not found","fix":"install it","usage_groups":[{"account":"antigravity:gemini","group":"Gemini Models","usage":{"state":"ok","windows":[],"spent_today":0.0}}]},
    {"name":"opencode","label":"OpenCode","agent":true,"state":"found","path":"C:/x/opencode.cmd","detail":"installed","fix":null,"harness":"acp","acp":"C:/x/opencode.cmd acp"},
    {"name":"ollama-qwen3-8b","label":"qwen3:8b (Ollama)","agent":true,"state":"found","path":null,"detail":"a local model on Ollama","fix":null,"harness":"acp","acp":"C:/x/opencode.cmd acp","model":"trio-ollama/qwen3:8b","env":["OPENCODE_CONFIG=C:/h/.trio/opencode/local.json"],"usage":"unmetered/local"}
]"#;

pub fn load_harnesses() -> Vec<Harness> {
    run_trio(&["harnesses".to_string()])
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Harness>>(&s).ok())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(fallback_harnesses)
}

/// For a `trio` too old to list its presets.
fn fallback_harnesses() -> Vec<Harness> {
    let h = |name: &str, label: &str, attach: bool, wake: bool| Harness {
        name: name.into(),
        label: label.into(),
        attach,
        model: None,
        wake,
        agent: false,
    };
    vec![
        h("claude", "Claude Code", true, false),
        h("codex", "Codex", true, false),
        h("antigravity", "Antigravity", false, false),
        h("command", "Command", false, true),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_rows_read_as_found_agents() {
        let found = found_in(TEST_ROWS);
        let got: Vec<(&str, &str, Option<&str>)> = found
            .iter()
            .map(|f| (f.name.as_str(), f.state.as_str(), f.acp.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("claude", "ready", None),
                ("opencode", "found", Some("C:/x/opencode.cmd acp")),
                ("ollama-qwen3-8b", "found", Some("C:/x/opencode.cmd acp")),
                ("codex", "signed-out", None)
            ]
        );
        assert_eq!(found[1].harness.as_deref(), Some("acp"));
        assert_eq!(
            (found[2].model.as_deref(), found[2].env.len(), found[2].usage.as_deref()),
            (Some("trio-ollama/qwen3:8b"), 1, Some("unmetered/local"))
        );
    }

    fn temp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("trio-home-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_room(dir: &Path) {
        std::fs::create_dir_all(dir.join(".trio")).unwrap();
        std::fs::write(dir.join(".trio").join("room.toml"), "").unwrap();
    }

    #[test]
    fn prefs_round_trip_and_a_missing_file_is_a_first_run() {
        let home = temp("prefs");
        assert_eq!(Prefs::load(&home), Prefs::default());
        std::fs::write(home.join("app.json"), b"not json").unwrap();
        assert!(!Prefs::load(&home).onboarded, "unreadable means first run");
        let p = Prefs {
            onboarded: true,
            last_room: Some(home.join("r")),
            window_size: Some([1440.0, 900.0]),
        };
        p.save(&home).unwrap();
        assert_eq!(Prefs::load(&home), p);
        assert!(!home.join("app.json.tmp").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn launch_order_room_arg_then_current_room_then_guide_then_last() {
        let base = temp("launch");
        let (room, plain) = (base.join("room"), base.join("plain"));
        make_room(&room);
        std::fs::create_dir_all(&plain).unwrap();
        let fresh = Prefs::default();
        let done = Prefs {
            onboarded: true,
            last_room: Some(room.clone()),
            window_size: None,
        };
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(decide(&s(&["x"]), Some(&plain), &fresh), Launch::Room(PathBuf::from("x")));
        assert_eq!(decide(&s(&["--home"]), Some(&room), &fresh), Launch::Home);
        assert_eq!(decide(&s(&["--welcome"]), None, &done), Launch::Guide);
        assert_eq!(
            decide(&s(&["--agents", "C:/code/app"]), None, &done),
            Launch::AddAgents(PathBuf::from("C:/code/app"))
        );
        assert_eq!(decide(&s(&["--agents"]), None, &done), Launch::Home);
        assert_eq!(decide(&[], Some(&room), &fresh), Launch::Room(room.clone()));
        assert_eq!(decide(&[], Some(&plain), &fresh), Launch::Guide);
        assert_eq!(decide(&[], Some(&plain), &done), Launch::Last(room.clone()));
        let gone = Prefs {
            onboarded: true,
            last_room: Some(base.join("gone")),
            window_size: None,
        };
        assert_eq!(decide(&[], None, &gone), Launch::Home);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn known_rooms_reads_both_lists_once_and_skips_non_rooms() {
        let home = temp("rooms");
        let (a, b, c) = (home.join("a"), home.join("b"), home.join("not-a-room"));
        make_room(&a);
        make_room(&b);
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(
            home.join("rooms.txt"),
            format!("# mine\n{}\n{}\n\n", display(&a), display(&c)),
        )
        .unwrap();
        std::fs::write(
            home.join("autostart.txt"),
            format!("{} @8964\n{}\n", display(&b), display(&a)),
        )
        .unwrap();
        assert_eq!(known_rooms(&home), vec![a, b]);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn codex_hooks_name_this_trio_for_both_events() {
        let json = codex_hooks(Path::new(r"C:\Program Files\Trio\trio.exe"));
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let win = v["hooks"]["Stop"][0]["hooks"][0]["commandWindows"].as_str().unwrap();
        assert_eq!(win, r#"cmd.exe /d /c call "C:\Program Files\Trio\trio.exe" hook codex stop"#);
        assert_eq!(v["hooks"]["UserPromptSubmit"][0]["hooks"][0]["timeout"], 15);
        assert_eq!(
            v["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"],
            r"'C:\Program Files\Trio\trio.exe' hook codex prompt"
        );
        let unix = codex_hooks(Path::new("/usr/local/bin/trio"));
        assert!(unix.contains(r#""command": "/usr/local/bin/trio hook codex stop""#), "{unix}");
    }

    #[test]
    fn bind_args_cover_presets_and_any_cli() {
        let agent = |handle: &str, harness: &str, model: &str, wake: &str, roles: &str| Agent {
            handle: handle.into(),
            harness: harness.into(),
            model: model.into(),
            effort: String::new(),
            wake: wake.into(),
            acp: if harness == "acp" { "qwen-code".into() } else { String::new() },
            env: Vec::new(),
            session: String::new(),
            roles: roles.into(),
        };
        let a = bind_args(Path::new("/r"), &agent(" Reviewer ", "codex", "", "", " Review, ,build "));
        assert_eq!(a, ["bind", "/r", "reviewer", "--harness", "codex", "--roles", "review,build"]);
        let a = bind_args(Path::new("/r"), &agent("oss", "antigravity", "gpt-oss-120b-medium", "", ""));
        assert_eq!(a, ["bind", "/r", "oss", "--harness", "antigravity", "--model", "gpt-oss-120b-medium"]);
        let mut with_effort = agent("claude", "claude", "opus", "", "build");
        with_effort.effort = "high".into();
        assert_eq!(
            bind_args(Path::new("/r"), &with_effort),
            ["bind", "/r", "claude", "--harness", "claude", "--model", "opus", "--effort", "high", "--roles", "build"]
        );
        let a = bind_args(Path::new("/r"), &agent("local", "command", "", "ollama run llama4 {prompt}", "chores"));
        assert_eq!(a, ["bind", "/r", "local", "--harness", "command", "--wake", "ollama run llama4 {prompt}", "--roles", "chores"]);
        let a = bind_args(Path::new("/r"), &agent("qwen", "acp", "qwen3-coder", "", "review"));
        assert_eq!(a, ["bind", "/r", "qwen", "--harness", "acp", "--model", "qwen3-coder", "--agent", "qwen-code", "--roles", "review"]);
        let mut local = agent("ollama-qwen3-8b", "acp", "trio-ollama/qwen3:8b", "", "");
        local.env = vec!["OPENCODE_CONFIG=/h/.trio/opencode/local.json".into()];
        assert_eq!(
            bind_args(Path::new("/r"), &local)[7..],
            ["--agent", "qwen-code", "--env", "OPENCODE_CONFIG=/h/.trio/opencode/local.json"]
        );
        let line = shell_line(&bind_args(Path::new("/my room"), &agent("x", "claude", "", "", "")));
        assert_eq!(line, r#"trio bind "/my room" x --harness claude"#);
        let quoted = shell_line(&["say".into(), "he said \"hi\"".into()]);
        assert_eq!(quoted, r#"trio say "he said \"hi\"""#);
    }

    #[test]
    fn typed_folders_drop_quotes_and_expand_home() {
        assert_eq!(parse_dir("  "), None);
        assert_eq!(parse_dir(r#""C:\code\app""#), Some(PathBuf::from(r"C:\code\app")));
        let home = PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap());
        assert_eq!(parse_dir("~/code"), Some(home.join("code")));
    }
}
