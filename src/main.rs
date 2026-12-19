//! trio: a local group chat for you, Claude and Codex, plus a project graph.
//!
//!   trio open <room-dir> [--port 8964] [--no-browser] [--web]   native window (trio-app), or the browser with --web
//!   trio say  --room <room-dir> --as <who> "<summary, 140 chars max>" [--detail "<markdown>"]
//!   trio init <room-dir>
//!   trio bind <room-dir> <handle> [--harness claude|codex|antigravity|command] [--model m] [--roles build,review] [--account a]
//!             [--wake "<cli> <args>" [--session id]]   (--wake: the `command` harness, any other CLI)
//!                                          create the agent's Trio-owned session and enable it
//!   trio hook <claude|codex> <prompt|stop|session-start>   attached mode (called by the plugins)
//!   trio setup [--bin-dir <dir>] [--no-path]   install trio where the plugin hooks can run it
//!   trio harnesses                         the harness presets, as JSON
//!   trio doctor [--json]                   which agent CLIs, git and gh are installed and signed in
//!   trio quickstart [dir] [--agents a,b] [--no-open]   a room with every ready agent CLI, opened

mod acp;
mod agy;
mod bgcache;
mod cache;
mod local;
mod attach;
mod sys;
mod claude_status;
mod codemap;
mod config_edit;
mod context;
mod agent;
mod argv;
mod automate;
mod doctor;
mod exp;
mod extensions;
mod files;
mod gitwatch;
mod github;
mod projects;
mod graph;
mod groups;
mod harness;
mod live;
mod lsp;
mod hook;
mod hygiene;
mod optimize;
mod oslock;
mod otel;
mod paths;
mod pr;
mod proctree;
mod profile;
mod pty;
mod model;
mod review_packet;
mod room;
mod roomid;
mod route;
mod server;
mod setup;
mod source;
mod storage;
mod models;
mod mcp;
mod rewind;
mod screen;
mod seen;
mod skills;
mod spend;
mod switch;
mod toolchains;
mod tools;
mod update;
mod usage;
mod verify;
mod write;
mod work;

use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("--version" | "-V" | "version") => {
            println!("trio {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") => {
            println!(
                "trio {} — local multi-agent chat, project graph, and dev harness\n\n\
                 Core:\n  \
                   trio quickstart [dir] [--agents a,b] [--no-open]\n  \
                   trio open <room-dir> [--port 8964] [--no-browser] [--web]\n  \
                   trio init <room-dir>\n  \
                   trio bind <room-dir> <handle> [--harness h] [--model m] [--effort e] [--roles r,..]\n  \
                   trio link <room-dir> <repo-folder|owner/name|github-url> [--name <label>]\n  \
                   trio say --room <dir> --as <who> \"<summary>\" [--detail ..]\n  \
                   trio doctor [--json] | trio models [--refresh] [--json]\n\n\
                 Workflow & Quality:\n  \
                   trio verify [room-dir] [--stage <s>] [--fit-csv <path>] [--fault-check] [--json]\n  \
                   trio codemap [room-dir] [refresh|hubs|orphans|impact <file>] [--json]\n  \
                   trio exp [room-dir] new|run|compare|clean <name> [--keep] [--sealed] [--json]\n  \
                   trio hygiene [room-dir] [--json] | trio storage [room-dir] [--json]\n  \
                   trio spend [room-dir] [--json] | trio otel [room-dir] [--export] [--json]\n  \
                   trio profile [room-dir] [refresh|show] [--json] | trio handoff [room-dir] [--json]\n  \
                   trio context [room-dir] \"<query>\" [--budget N] [--json] | trio route [room-dir] \"<task>\" [--json]\n  \
                   trio pr [room-dir] status|sync-reviews|create [--json] | trio review-packet [room-dir] [--json]\n  \
                   trio mcp [room-dir] | trio tools [room-dir] [--json] | trio update [--check|--apply] [--json]",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        Some("open") => cmd_open(&args[1..]),
        Some("say") => cmd_say(&args[1..]),
        Some("init") => cmd_init(&args[1..]),
        Some("bind") => cmd_bind(&args[1..]),
        Some("link") => cmd_link(&args[1..]),
        Some("setup") => setup::cmd_setup(&args[1..]),
        Some("doctor") => doctor::cmd(&args[1..]),
        Some("quickstart") => cmd_quickstart(&args[1..]),
        Some("harnesses") => cmd_harnesses(),
        Some("models") => models::cmd(&args[1..]),
        Some("agent") => switch::cmd(&args[1..]),
        Some("rewind") => cmd_rewind(&args[1..]),
        Some("skills") => cmd_skills(&args[1..]),
        Some("skill") => cmd_skill(&args[1..]),
        Some("mcp") => mcp::cmd(&args[1..]),
        Some("spend") => spend::cmd(&args[1..]),
        Some("verify") => verify::cmd(&args[1..]),
        Some("cache") => cache::cmd(&args[1..]),
        Some("tools") => tools::cmd(&args[1..]),
        Some("automate") => automate::cmd(&args[1..]),
        Some("context") => context::cmd(&args[1..]),
        Some("screen") => screen::cmd(&args[1..]),
        Some("group") => groups::cmd(&args[1..]),
        Some("optimize") => optimize::cmd(&args[1..]),
        Some("pr") => pr::cmd(&args[1..]),
        Some("update") => update::cmd(&args[1..]),
        Some("review-packet") => review_packet::cmd(&args[1..]),
        Some("route") => route::cmd(&args[1..]),
        Some("storage") => storage::cmd(&args[1..]),
        Some("otel") => otel::cmd(&args[1..]),
        Some("codemap") => codemap::cmd(&args[1..]),
        Some("exp") => exp::cmd(&args[1..]),
        Some("profile") => profile::cmd_profile(&args[1..]),
        Some("handoff") => profile::cmd_handoff(&args[1..]),
        Some("hygiene") => hygiene::cmd(&args[1..]),
        Some("acp-run") => acp::cmd_run(&args[1..]),
        // Claude Code's status line: never fail it, whatever happens.
        Some("statusline") if matches!(args.get(1).map(String::as_str), Some("setup")) => claude_status::cmd_setup(),
        Some("statusline") => {
            cmd_statusline(&args[1..]);
            Ok(())
        }
        Some("hook") => match (args.get(1), args.get(2)) {
            (Some(s), Some(e)) => hook::run(s, e).or_else(|err| {
                // Never fail the user's turn over Trio: report and exit 0.
                eprintln!("trio: {err}");
                Ok(())
            }),
            _ => Err("usage: trio hook <claude|codex> <prompt|stop|session-start>".into()),
        },
        _ => Err("usage: trio quickstart [dir] [--agents a,b] [--no-open] | trio doctor [--json] | trio open <room-dir> | trio say --room <dir> --as <who> \"<summary>\" [--detail ..] | trio init <room-dir> | trio bind <room-dir> <handle> [--harness h] [--model m] [--effort e] [--roles r,..] [--account a] [--wake \"<cli> <args>\"] [--agent <acp id|\"<cmd> <args>\">] [--env NAME=value].. | trio link <room-dir> <repo-folder|owner/name|github-url> [--name <label>] | trio rewind <room-dir> <msg-id> [--yes] | trio models [claude|codex|antigravity] [--refresh] [--json] | trio agent set <room-dir> <handle> [--model m] [--effort e] | trio hook <claude|codex> <event> | trio setup | trio statusline [-- \"<your status line command>\"] | trio mcp [room-dir] | trio spend [room-dir] [--json] | trio verify [room-dir] [--stage <lint|test|security|prove|complexity>] [--fit-csv <path> [--max-time <O(n)>] [--max-space <O(n)>]] [--fault-check] [--json] | trio cache [room-dir] [--json] | trio tools [room-dir] [--json] | trio automate [room-dir] [--min-count N] [--json] | trio context [room-dir] \"<query>\" [--budget N] [--json] | trio screen <owner/repo> [--json] | trio group [room-dir] list|set|remove [--json] | trio optimize [room-dir] [--apply|--dry-run] [--json] | trio pr [room-dir] status|sync-reviews|create [--json] | trio update [--check|--apply] [--json] | trio review-packet [room-dir] [--base <ref>] [--out <path>] [--json] | trio route [room-dir] \"<task>\" [--json] | trio storage [room-dir] [--json] | trio otel [room-dir] [--export] [--json] | trio codemap [room-dir] [refresh|hubs|orphans|impact <file>] [--json] | trio exp [room-dir] new|run|compare|clean <name> [--keep] [--sealed] [--json] | trio profile [room-dir] [refresh|show] [--json] | trio handoff [room-dir] [--json] | trio hygiene [room-dir] [--json]".into()),
    };
    if let Err(e) = code {
        eprintln!("trio: {e}");
        std::process::exit(2);
    }
}

/// Claude Code's `statusLine` command: copy the documented `rate_limits` from the status-line
/// JSON to `~/.trio/usage/claude.json`, where rooms read Claude's windows. With
/// `-- "<command>"` the existing status line runs on the same input and its output is shown;
/// without one, a short window summary is.
fn cmd_statusline(args: &[String]) {
    use std::io::{Read, Write};
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let v: Option<serde_json::Value> = serde_json::from_str(&input).ok();
    let limits = v.as_ref().and_then(|v| v.get("rate_limits")).cloned();
    if let (Some(rate_limits), Some(path)) = (limits.clone(), usage::claude_file()) {
        let copy = usage::ClaudeCopy { at: usage::epoch_now(), rate_limits };
        if let (Some(dir), Ok(bytes)) = (path.parent(), serde_json::to_vec(&copy)) {
            let _ = std::fs::create_dir_all(dir).and_then(|_| crate::sys::write_atomic(&path, &bytes));
        }
    }
    // The status line to show after reading: given after `--`, or the one `install` kept.
    let chained = args.iter().position(|a| a == "--").and_then(|i| args.get(i + 1..)).filter(|c| !c.is_empty()).map(|c| c.join(" "));
    if let Some(line) = chained {
        if let Some(out) = claude_status::run_chained(&line, input.as_bytes()) {
            let _ = std::io::stdout().write_all(&out);
        }
        return;
    }
    let windows = limits.as_ref().map(usage::claude_windows).unwrap_or_default();
    let text: Vec<String> = windows.iter().map(|w| format!("{} {:.0}%", w.label, w.used)).collect();
    println!("{}", if text.is_empty() { "trio".to_string() } else { text.join(" \u{b7} ") });
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Every value of a flag given more than once (`--env A=1 --env B=2`).
fn flags(args: &[String], name: &str) -> Vec<String> {
    args.windows(2).filter(|w| w[0] == name).map(|w| w[1].clone()).collect()
}

fn positional(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += if ["--no-browser", "--web", "--no-open", "--json", "--yes"].contains(&args[i].as_str()) { 1 } else { 2 };
        } else {
            out.push(args[i].clone());
            i += 1;
        }
    }
    out
}

/// 128 bits from two independently keyed std hashers; no RNG crate needed.
fn token() -> String {
    let a = RandomState::new().hash_one(std::process::id());
    let b = RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{a:016x}{b:016x}")
}

fn cmd_say(args: &[String]) -> Result<(), String> {
    let dir = flag(args, "--room").ok_or("--room <dir> is required")?;
    let who = flag(args, "--as").ok_or("--as <claude|codex|your name> is required")?;
    let text = positional(args).into_iter().next().ok_or("missing summary text")?;
    let room = room::Room::open_to_post(&PathBuf::from(dir)).map_err(|e| e.to_string())?;
    room.say(&who.to_ascii_lowercase(), &text, flag(args, "--detail"))?;
    // Tell a running server, as the reply hook does: the line shows now instead of at its next
    // poll, and a mention is routed even while no window is open. No server is not an error.
    hook::poke(&room.root);
    Ok(())
}

fn cmd_skills(args: &[String]) -> Result<(), String> {
    let dir = positional(args).into_iter().next().ok_or("usage: trio skills <room-dir> [--json]")?;
    let root = PathBuf::from(&dir);
    let room = room::Room::open_read(&root).map_err(|e| e.to_string())?;
    let list = skills::discover(&room.root, &room.cfg.skills);
    if args.iter().any(|a| a == "--json") {
        println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
    } else if list.is_empty() {
        println!("no skills found");
    } else {
        for s in list {
            println!("{}: {} ({})", s.name, s.description, s.path.display());
        }
    }
    Ok(())
}

fn cmd_skill(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("add") => {
            let pos = positional(&args[1..]);
            let (room, src) = match pos.as_slice() {
                [r, s] => (PathBuf::from(r), PathBuf::from(s)),
                _ => return Err("usage: trio skill add <room-dir> <skill-dir>".into()),
            };
            let s = skills::import_skill(&room, &src)?;
            println!("imported {} -> {}", s.name, s.path.display());
            Ok(())
        }
        _ => Err("usage: trio skill add <room-dir> <skill-dir>".into()),
    }
}

fn cmd_rewind(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let (dir, msg) = match pos.as_slice() {
        [d, m] => (d.as_str(), m.as_str()),
        _ => return Err("usage: trio rewind <room-dir> <msg-id> [--yes]".into()),
    };
    let yes = args.iter().any(|a| a == "--yes");
    let mut room = room::Room::open_read(&PathBuf::from(dir)).map_err(|e| e.to_string())?;
    let Some(_lock) = oslock::try_hold(&server_lock_path(&room.root))? else {
        return Err("this room is open in a running Trio server; rewind from the Trio window or close it first".into());
    };
    room.tick();
    let report = room.rewind(msg, yes).map_err(|e| match e {
        room::RewindError::Dirty(why) => format!("{why}; re-run with --yes to overwrite"),
        room::RewindError::Other(why) => why,
    })?;
    println!("rewound to {}", report.target);
    for b in &report.restored {
        println!("restored worktree: {b}");
    }
    for r in &report.undo_refs {
        println!("undo snapshot: {r}");
    }
    Ok(())
}

/// `trio quickstart [dir] [--agents a,b] [--no-open]`: a room for the folder (the current one by
/// default) with every ready agent CLI bound, read-only, then opened. Each bind is one short
/// introductory turn on that CLI's account, said before it runs.
fn cmd_quickstart(args: &[String]) -> Result<(), String> {
    let dir = positional(args).into_iter().next().unwrap_or_else(|| ".".into());
    let path = PathBuf::from(&dir);
    let checks = doctor::check_all();
    let mut agents: Vec<String> = match flag(args, "--agents") {
        // `agy` is Antigravity's handle; the harness is named in full.
        Some(list) if !list.starts_with("--") => list.split(',').map(|a| a.trim().to_ascii_lowercase()).filter(|a| !a.is_empty()).map(|a| if a == "agy" { "antigravity".into() } else { a }).collect(),
        Some(_) => return Err("--agents needs a list, such as --agents claude,codex".into()),
        None if args.iter().any(|a| a == "--agents") => return Err("--agents needs a list, such as --agents claude,codex".into()),
        None => doctor::ready_agents(&checks).into_iter().map(str::to_string).collect(),
    };
    let mut seen = std::collections::HashSet::new();
    agents.retain(|a| seen.insert(a.clone()));
    if agents.is_empty() && flag(args, "--agents").is_some() {
        return Err("--agents needs a list, such as --agents claude,codex".into());
    }
    if let Some(bad) = agents.iter().find(|a| doctor::TOOLS.iter().all(|t| !t.agent || t.name != a.as_str())) {
        return Err(format!("{bad}: not an agent quickstart adds (claude, codex, antigravity or agy); `trio bind` adds any other"));
    }
    if !path.join(".trio").join("room.toml").exists() {
        init_room(&path)?;
    }
    if agents.is_empty() {
        print!("{}", doctor::report(&checks));
    }
    let cfg: room::RoomCfg = toml::from_str(&std::fs::read_to_string(path.join(".trio").join("room.toml")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut failed = Vec::new();
    for harness in &agents {
        let preset = harness::get(harness).ok_or_else(|| format!("unknown agent {harness} (one of: {})", harness::names()))?;
        // The handle you type: @claude, @codex, @agy.
        let handle = if harness == "antigravity" { "agy" } else { harness.as_str() };
        match cfg.agents.get(handle) {
            Some(a) if a.enabled => {
                println!("@{handle} is already in this room");
                continue;
            }
            // Turned off on purpose, or bound once and left: only `trio bind` turns it on.
            Some(a) if !a.session.is_empty() => {
                println!("@{handle} is in this room but turned off; `trio bind {dir} {handle}` turns it on");
                continue;
            }
            _ => {}
        }
        println!("adding @{handle} ({}): one short introductory turn, which counts toward your {} usage ...", preset.label, preset.label);
        if let Err(e) = cmd_bind(&[dir.clone(), handle.to_string(), "--harness".into(), harness.clone()]) {
            failed.push(format!("@{handle}: {e}"));
        }
    }
    if !failed.is_empty() {
        return Err(format!("not added (the room is otherwise ready; `trio doctor` checks the CLIs):\n  {}", failed.join("\n  ")));
    }
    if args.iter().any(|a| a == "--no-open") {
        return Ok(());
    }
    cmd_open(&[dir])
}

fn cmd_init(args: &[String]) -> Result<(), String> {
    let dir = PathBuf::from(positional(args).into_iter().next().ok_or("missing room dir")?);
    let cfg = dir.join(".trio").join("room.toml");
    if cfg.exists() {
        return Err(format!("{} already exists", cfg.display()));
    }
    init_room(&dir)
}

/// Write a room.toml for a folder, picking up what is already there: every `<who>-posts.md`
/// thread is imported read-only, and the git work tree the folder sits in is watched.
fn init_room(dir: &std::path::Path) -> Result<(), String> {
    let cfg = dir.join(".trio").join("room.toml");
    let me = room::human(&room::RoomCfg::default());
    let repo = room::git_root(dir);
    let mut body = room_toml(&me, &posts_files(dir), repo.as_deref());
    // Pull requests too, when the repo pushes to GitHub and `gh` is signed in.
    if let Some(gh) = repo.as_deref().and_then(github::repo_of_clone).filter(|_| gh_signed_in()) {
        body = with_links(&body, None, Some(&gh), "")?;
    }
    std::fs::create_dir_all(cfg.parent().expect("parent")).map_err(|e| e.to_string())?;
    std::fs::write(&cfg, body).map_err(|e| e.to_string())?;
    register(dir);
    println!("wrote {}", cfg.display());
    Ok(())
}

fn gh_signed_in() -> bool {
    let mut cmd = crate::sys::hidden("gh");
    cmd.args(["auth", "status"]).stdin(std::process::Stdio::null());
    cmd.output().is_ok_and(|o| o.status.success())
}

/// `claude-posts.md`, `codex-posts.md`, `sanjith-posts.md`, ...: (file, who), sorted by file.
fn posts_files(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let who = file.strip_suffix("-posts.md")?.to_ascii_lowercase();
            let ok = !who.is_empty() && who.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            (ok && e.path().is_file()).then_some((file, who))
        })
        .collect();
    out.sort();
    out
}

fn room_toml(me: &str, imports: &[(String, String)], repo: Option<&std::path::Path>) -> String {
    let imports: String = imports.iter().map(|(file, from)| format!("[[import]]\nfile = \"{file}\"\nfrom = \"{from}\"\n\n")).collect();
    // Detected here so the file says what the room watches; a room without the line detects it on open.
    let repo = match repo {
        Some(r) => format!("repo = {}\n", toml::Value::String(r.display().to_string().replace('\\', "/"))),
        None => "# repo = \"C:/path/to/repo\"\n".into(),
    };
    format!(
        "# Trio room. Agents stay off until you enable them and bind a session.\nme = \"{me}\"\nhop_budget = 3\npaused = false\n{repo}\n{imports}[agents.claude]\nenabled = false\nsession = \"\"\nwake = []\n\n[agents.codex]\nenabled = false\nsession = \"\"\nwake = []\n"
    )
}

/// Create the agent's Trio-owned session and write its binding into room.toml.
///
/// The session lives outside any workspace (~/.trio/sessions/<room>/<agent>): the desktop apps
/// never open it, so resuming it cannot fork a live transcript, and workspace-scoped session
/// hooks skip it. Runs are read-only with a pinned model; the agent's
/// final answer is the reply Trio posts.
fn cmd_bind(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let dir = PathBuf::from(pos.first().ok_or("missing room dir")?);
    let agent = pos.get(1).map(|s| s.to_ascii_lowercase()).ok_or("missing agent handle (claude, codex, or a name of your own with --harness)")?;
    if agent.is_empty() || !agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || ["both", "all", "trio", "github"].contains(&agent.as_str()) {
        return Err(format!("{agent}: a handle is letters, digits, - and _, and not both, all, trio or github"));
    }
    let cfg_path = dir.join(".trio").join("room.toml");
    let text = std::fs::read_to_string(&cfg_path).map_err(|e| format!("{}: {e} (run trio init first)", cfg_path.display()))?;
    let cfg: room::RoomCfg = toml::from_str(&text).map_err(|e| e.to_string())?;
    let human = room::human(&cfg);
    if agent == human {
        return Err(format!("{agent} is you in this room (me = {human}); pick another handle"));
    }
    let existing = cfg.agents.get(&agent);
    let harness_name = flag(args, "--harness").or_else(|| existing.and_then(|a| a.harness.clone()));
    let preset = harness::of(&agent, harness_name.as_deref());
    if let Some(h) = &harness_name
        && harness::get(h).is_none()
    {
        return Err(format!("unknown harness {h} (one of: {})", harness::names()));
    }
    // A preset builds its own wake; `command` (any other CLI) takes it from --wake.
    let own_wake = flag(args, "--wake");
    match (preset.bind, &own_wake) {
        (None, None) => {
            return Err(format!(
                "{agent} runs on `command`: give the CLI to run with --wake \"<cli> <args>\" ({{prompt}}, {{session}} and {{out}} are filled in; see docs/agents.md)"
            ));
        }
        (Some(_), Some(_)) => return Err(format!("--wake is for --harness command; {} builds its own", preset.name)),
        _ => {}
    }
    // Checked before anything is written.
    let own_wake = own_wake.map(|w| command_wake(&w, flag(args, "--session"))).transpose()?;
    let env = flags(args, "--env");
    if !env.is_empty() && preset.name != "acp" {
        return Err(format!("--env is for --harness acp; {} is not an ACP agent", preset.name));
    }
    let launch = match (preset.name, flag(args, "--agent")) {
        ("acp", Some(a)) => {
            let mut l = acp::launch(&a)?;
            for e in env {
                let (k, v) = e.split_once('=').filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).ok_or_else(|| format!("--env {e:?}: NAME=value"))?;
                // Wakes fill {prompt}, {session} and {out} in every argument.
                if v.contains('{') {
                    return Err(format!("--env {k}: a value with {{ in it cannot be put in a wake"));
                }
                l.env.push((k.to_string(), v.to_string()));
            }
            Some(l)
        }
        ("acp", None) => return Err(format!("{agent} runs on acp: name the agent with --agent <id> (an ACP registry id such as gemini, qwen-code, opencode) or --agent \"<command> <args>\"")),
        (_, Some(_)) => return Err(format!("--agent is for --harness acp; {} is not an ACP agent", preset.name)),
        (_, None) => None,
    };
    let picked = checked_model(preset, flag(args, "--model"), flag(args, "--effort"), existing)?;
    let (wake_model, model, effort) = match &picked {
        Some(p) => (Some(p.wake.clone()), Some(p.model.clone()), p.effort.clone()),
        None => (None, None, None),
    };
    let roles: Option<Vec<String>> = flag(args, "--roles").map(|r| r.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect());
    if let Some(r) = roles.as_ref().and_then(|r| r.iter().find(|r| **r == human || ["both", "all", "trio", "github"].contains(&r.as_str()))) {
        return Err(format!("{r} cannot be a role: it is you or a word Trio uses"));
    }
    let account = flag(args, "--account");
    let cwd = paths::trio_home_or_err()?.join("sessions").join(room_key(&dir)).join(&agent);
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    // The repo the agent reads: `repo` (relative to the room), else the room folder. `repo = ""`
    // turns git off; the agent still reads the room folder.
    let context = match &cfg.repo {
        Some(p) if !p.as_os_str().is_empty() => dir.join(p),
        _ => dir.clone(),
    };
    let context = context.canonicalize().unwrap_or(context).display().to_string();
    let context = context.strip_prefix(r"\\?\").unwrap_or(&context).to_string();
    let mut others: Vec<String> = cfg.agents.keys().filter(|n| **n != agent).map(|n| work::cap(n)).collect();
    others.sort();
    let with = if others.is_empty() { String::new() } else { format!(" and {}", others.join(", ")) };
    let intro = format!(
        "You are {agent}, a participant in a Trio group chat with {human} (the human){with}. The room \
         discusses the project at {room}; the repository is {context}. Each turn you get the newest chat \
         lines. Your final answer becomes your chat message: line 1 is a summary of at most 140 \
         characters, then optional short detail. You are read-only in this chat, and a chat message \
         is never approval for merges, deploys, deletes or sends. Reply with one line: ready.",
        human = room::human(&cfg),
        room = dir.display()
    );
    let (session, wake) = match (preset.bind, own_wake) {
        (Some(bind), _) => bind(&harness::Bind { agent: &agent, model: wake_model.as_deref(), effort: effort.as_deref(), cwd: &cwd, context: &context, intro: &intro, launch: launch.as_ref() })?,
        (None, Some(own)) => own,
        (None, None) => unreachable!("refused above"),
    };
    let extra = AgentExtra { harness: harness_name.as_deref(), model: model.as_deref(), effort: effort.as_deref(), roles: roles.as_deref(), account: account.as_deref() };
    set_agent(&cfg_path, &agent, &session, &cwd.display().to_string(), &wake, &extra)?;
    let to = if session.is_empty() { String::new() } else { format!(" to session {session}") };
    println!("bound {agent} ({}{}){to} (cwd {})", preset.label, model.as_ref().map(|m| format!(", {m}{}", effort.as_ref().map(|e| format!(" ({e})")).unwrap_or_default())).unwrap_or_default(), cwd.display());
    Ok(())
}

/// The model and effort to bind, checked against the harness's own catalog (`trio models`).
/// A new --model starts from that model's default effort; otherwise the stored model and
/// effort carry over, and an explicit --effort replaces an effort that only came along with a
/// stored or default model. Without a catalog the names go through unchecked, with a warning
/// (the CLI still refuses bad ones), except an Antigravity --effort, which lives in the model
/// id and cannot be applied blind. None: no model at all (an `acp` or `command` agent with none).
fn checked_model(preset: &harness::Preset, model_flag: Option<String>, effort_flag: Option<String>, existing: Option<&agent::AgentConfig>) -> Result<Option<models::Picked>, String> {
    if let Some(m) = &model_flag {
        switch::plain("--model", m)?;
    }
    if let Some(e) = &effort_flag {
        switch::plain("--effort", e)?;
    }
    let explicit_model = model_flag.is_some();
    let model = model_flag.or_else(|| existing.and_then(|a| a.model.clone())).or_else(|| preset.model.map(str::to_string));
    let effort = effort_flag.clone().or_else(|| if explicit_model { None } else { existing.and_then(|a| a.effort.clone()) });
    let Some(model) = model else {
        return if effort_flag.is_some() { Err("--effort needs a model (--model)".into()) } else { Ok(None) };
    };
    if !models::HARNESSES.contains(&preset.name) {
        return Ok(Some(models::Picked { wake: model.clone(), model, effort }));
    }
    match models::load(preset.name, false) {
        Ok(cat) => models::pick(&cat, &model, effort.as_deref(), effort_flag.is_some() && !explicit_model).map(Some),
        Err(err) if preset.name == "antigravity" && effort_flag.is_some() => {
            Err(format!("{err}; without Antigravity's model list --effort cannot be applied: give the full id, e.g. --model {model}-{}", effort_flag.unwrap_or_default()))
        }
        Err(err) => {
            eprintln!("trio: {err}; {model} is not checked against {}'s model list", preset.label);
            // Antigravity takes the effort in the id: put a stored effort back unless it is there.
            let wake = match &effort {
                Some(e) if preset.name == "antigravity" && !model.ends_with(&format!("-{e}")) => format!("{model}-{e}"),
                _ => model.clone(),
            };
            Ok(Some(models::Picked { wake, model, effort }))
        }
    }
}

/// A `command` agent's (session, wake argv) from `--wake "<cli> <args>"` and `--session`. The
/// line is split on whitespace with "double" or 'single' quotes grouping, never run by a shell.
fn command_wake(line: &str, session: Option<String>) -> Result<(String, Vec<String>), String> {
    let wake = split_argv(line)?;
    if wake.is_empty() {
        return Err("--wake is empty: give the CLI to run and its arguments".into());
    }
    let session = session.unwrap_or_default();
    if session.is_empty() && wake.iter().any(|a| a.contains("{session}")) {
        return Err("this wake uses {session}: give the session id with --session <id>".into());
    }
    Ok((session, wake))
}

fn split_argv(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None::<char>, false);
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                any = true;
            }
            None if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            None => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err(format!("--wake {line:?}: a quote is not closed"));
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// `trio harnesses`: the presets as JSON, for the window's agent form.
/// `usage`: whether Trio reads the harness's limits. The `acp` entry lists what it found on this
/// machine (`found`): installed ACP agents and local models, each with the `trio bind` arguments
/// that add it, the same rows `trio doctor --json` prints.
fn cmd_harnesses() -> Result<(), String> {
    let (others, local) = std::thread::scope(|s| {
        // Both at once: the local scan runs here while the other thread searches for ACP agents.
        let o = s.spawn(doctor::others);
        let local = doctor::local_agents();
        (o.join().unwrap_or_else(|_| Err("panicked".into())), local)
    });
    let mut found: Vec<serde_json::Value> = others.iter().flatten().map(|f| serde_json::json!({ "name": f.id, "label": f.name, "acp": f.agent(), "usage": "its own limit reports" })).collect();
    found.extend(local.iter().map(|l| serde_json::json!({ "name": l.agent.handle, "label": l.agent.label, "acp": l.acp, "model": l.agent.model, "env": l.env, "usage": "unmetered/local" })));
    let list: Vec<serde_json::Value> = harness::PRESETS
        .iter()
        .map(|p| {
            let mut v = serde_json::json!({ "name": p.name, "label": p.label, "attach": p.attach, "model": p.model, "wake": p.bind.is_none(), "agent": p.name == "acp", "usage": p.usage.is_some() });
            if p.name == "acp" {
                v["found"] = serde_json::json!(found);
            }
            v
        })
        .collect();
    println!("{}", serde_json::Value::Array(list));
    Ok(())
}

#[cfg(test)]
const NONE: AgentExtra<'static> = AgentExtra { harness: None, model: None, effort: None, roles: None, account: None };

/// Settings `trio bind` writes besides the session, when given.
struct AgentExtra<'a> {
    harness: Option<&'a str>,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    roles: Option<&'a [String]>,
    account: Option<&'a str>,
}

/// Session dir key for a room: its folder name plus a hash of its full canonical path, so two
/// rooms with the same folder name never share sessions or reply files.
use paths::room_key;

/// Set enabled/session/cwd/wake under `[agents.<agent>]` in room.toml, keeping every other key,
/// table and comment. Writers hold an OS lock on `room.toml.lock` for the whole read-edit-rename,
/// so two binds at once apply one after the other and neither edit is lost.
/// `trio link <room> <target> [--name <label>]`: add a repo the project spans. A folder is a
/// local clone (`[[repos]]`; its GitHub origin, if any, is linked too for pull requests); an
/// `owner/name` or GitHub URL links pull requests alone (`[[github]]`).
fn cmd_link(args: &[String]) -> Result<(), String> {
    let pos = positional(args);
    let dir = PathBuf::from(pos.first().ok_or("missing room dir")?);
    let target = pos.get(1).ok_or("missing what to link: a repo folder, owner/name, or a GitHub URL")?;
    let name = flag(args, "--name").unwrap_or_default();
    let cfg = dir.join(".trio").join("room.toml");
    if !cfg.exists() {
        init_room(&dir)?;
    }
    let folder = PathBuf::from(target);
    let (repo, github) = if folder.is_dir() {
        let top = room::git_root(&folder).ok_or_else(|| format!("{target} is not in a git repo"))?;
        let gh = github::repo_of_clone(&top);
        (Some(top), gh)
    } else {
        let gh = github::repo_of_url(target).or_else(|| github::repo_of_url(&format!("https://github.com/{target}"))).ok_or_else(|| format!("{target}: not a folder, owner/name, or GitHub URL"))?;
        (None, Some(gh))
    };
    let _lock = oslock::hold(&cfg.with_extension("toml.lock"), Duration::from_secs(5))?;
    let before = std::fs::read_to_string(&cfg).map_err(|e| format!("{}: {e}", cfg.display()))?;
    let after = with_links(&before, repo.as_deref(), github.as_deref(), &name)?;
    if after == before {
        println!("already linked");
        return Ok(());
    }
    crate::sys::write_atomic(&cfg, after.as_bytes()).map_err(|e| e.to_string())?;
    if let Some(r) = &repo {
        println!("linked {}", r.display());
    }
    if let Some(g) = &github {
        println!("linked pull requests of {g} (read with your gh login)");
    }
    println!("restart the room's server to pick it up");
    Ok(())
}

/// Add `[[repos]]` and `[[github]]` entries, skipping any already there.
fn with_links(text: &str, repo: Option<&std::path::Path>, github: Option<&str>, name: &str) -> Result<String, String> {
    use toml_edit::{value, ArrayOfTables, DocumentMut, Table};
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let same = |a: &str, b: &str| a.replace('\\', "/").eq_ignore_ascii_case(&b.replace('\\', "/"));
    if let Some(r) = repo {
        let r = r.display().to_string().replace('\\', "/");
        let current = doc.get("repo").and_then(|v| v.as_str()).map(str::to_string);
        let list = doc.entry("repos").or_insert(toml_edit::Item::ArrayOfTables(ArrayOfTables::new())).as_array_of_tables_mut().ok_or("`repos` is not a list of tables")?;
        if !current.is_some_and(|c| same(&c, &r)) && !list.iter().any(|t| t.get("path").and_then(|v| v.as_str()).is_some_and(|p| same(p, &r))) {
            let mut t = Table::new();
            t["path"] = value(r);
            if !name.is_empty() {
                t["name"] = value(name);
            }
            list.push(t);
        }
    }
    if let Some(g) = github {
        let list = doc.entry("github").or_insert(toml_edit::Item::ArrayOfTables(ArrayOfTables::new())).as_array_of_tables_mut().ok_or("`github` is not a list of tables")?;
        if !list.iter().any(|t| t.get("repo").and_then(|v| v.as_str()).is_some_and(|p| p.eq_ignore_ascii_case(g))) {
            let mut t = Table::new();
            t["repo"] = value(g);
            if !name.is_empty() && repo.is_none() {
                t["name"] = value(name);
            }
            list.push(t);
        }
    }
    Ok(doc.to_string())
}

fn set_agent(path: &std::path::Path, agent: &str, session: &str, cwd: &str, wake: &[String], extra: &AgentExtra) -> Result<(), String> {
    let _lock = oslock::hold(&path.with_extension("toml.lock"), Duration::from_secs(5))?;
    let before = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let after = with_agent(&before, agent, session, cwd, wake, extra).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::sys::write_atomic(path, after.as_bytes()).map_err(|e| e.to_string())
}

fn with_agent(text: &str, agent: &str, session: &str, cwd: &str, wake: &[String], extra: &AgentExtra) -> Result<String, String> {
    use toml_edit::{table, value, Array, DocumentMut};
    let mut doc: DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let agents = doc.entry("agents").or_insert(table()).as_table_mut().ok_or("`agents` is not a table")?;
    agents.set_implicit(true);
    let t = agents.entry(agent).or_insert(table()).as_table_mut().ok_or_else(|| format!("`agents.{agent}` is not a table"))?;
    t["enabled"] = value(true);
    t["session"] = value(session);
    t["cwd"] = value(cwd);
    t["wake"] = value(wake.iter().map(String::as_str).collect::<Array>());
    for (k, v) in [("harness", extra.harness), ("model", extra.model), ("effort", extra.effort), ("account", extra.account)] {
        if let Some(v) = v {
            t[k] = value(v);
        }
    }
    // A bind that sets the model also settles the effort: none means none, not the old one.
    if extra.model.is_some() && extra.effort.is_none() {
        t.remove("effort");
    }
    if let Some(r) = extra.roles {
        t["roles"] = value(r.iter().map(String::as_str).collect::<Array>());
    }
    Ok(doc.to_string())
}

/// Open the room in the native window (`trio-app` next to this exe). False when it is missing
/// or would not start, so the caller can fall back to the browser.
fn open_app(room: &std::path::Path) -> bool {
    let name = format!("trio-app{}", std::env::consts::EXE_SUFFIX);
    let Some(app) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(&name))).filter(|p| p.is_file()) else { return false };
    crate::sys::command(app)
        .arg(room)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

fn server_lock_path(root: &std::path::Path) -> PathBuf {
    root.join(".trio").join("server.lock")
}

/// The URL of the server that `server.json` names, if it answers as this room's own server
/// (a poke carrying this room's id gets 204; another room's server answers 403).
fn running_url(root: &std::path::Path) -> Option<String> {
    hook::poke(root).map(|port| format!("http://127.0.0.1:{port}/"))
}

/// Open `url` in the default browser. Best effort.
fn open_browser(url: &str) {
    let _ = crate::sys::open_url(url);
}

/// Remember the room so `trio <name>` finds it from any session. Best effort.
fn register(dir: &std::path::Path) {
    if let Ok(store) = hook::Store::from_env() {
        let _ = store.register_room(dir);
    }
}

fn uuid_v4() -> String {
    let s = token(); // 32 hex chars
    format!("{}-{}-4{}-a{}-{}", &s[0..8], &s[8..12], &s[13..16], &s[17..20], &s[20..32])
}

fn cmd_open(args: &[String]) -> Result<(), String> {
    let dir = positional(args).into_iter().next().ok_or("missing room dir")?;
    // Opening any folder makes it a room: `trio open .` in an existing project just works.
    if !PathBuf::from(&dir).join(".trio").join("room.toml").exists() {
        init_room(&PathBuf::from(&dir))?;
    }
    let port: u16 = flag(args, "--port").map(|p| p.parse().map_err(|_| "bad --port")).transpose()?.unwrap_or(8964);
    let explicit_port = flag(args, "--port").is_some();
    let no_browser = args.iter().any(|a| a == "--no-browser");
    let web = args.iter().any(|a| a == "--web");
    let mut room = room::Room::open(&PathBuf::from(&dir)).map_err(|e| format!("{dir}: {e}"))?;
    // One server per room, held for this process's lifetime and taken before the first tick:
    // two servers on one ledger would both route each message and wake agents twice.
    let Some(_serving) = oslock::try_hold(&server_lock_path(&room.root))? else {
        let url = running_url(&room.root).ok_or("another trio server is starting for this room; try again in a moment")?;
        println!("trio: {url} (already running)");
        if !no_browser && (web || !open_app(&room.root)) {
            open_browser(&url);
        }
        return Ok(());
    };
    // The first tick can start runs (a held wake whose limit reset while Trio was closed), and
    // runs live on the runtime: build it first and tick inside it.
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    {
        let _inside = rt.enter();
        room.tick();
    }
    let app_root = room.root.clone();
    register(&app_root);
    rt.block_on(async move {
        // The default port may belong to another room's server: then any free port will do.
        let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && !explicit_port => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await,
            r => r,
        }
        .map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        // Hooks read this to poke the server after they append (see hook::poke).
        let info = hook::ServerInfo { port, pid: std::process::id() };
        let root = app_root.clone();
        let _ = std::fs::write(hook::server_info_path(&root), serde_json::to_vec(&info).unwrap_or_default());
        let (tx, _) = tokio::sync::broadcast::channel(16);
        let app = Arc::new(server::App {
            room: Mutex::new(room),
            token: token(),
            hosts: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
            tx,
            wake: tokio::sync::Notify::new(),
            room_id: hook::room_id(&root),
            snapshot: Mutex::new(None),
            otel: Mutex::new(otel::OtelStore::new()),
        });
        let ticker = app.clone();
        // Idle unless used: poll only while a visible page is connected or an agent run is live;
        // otherwise sleep until a page connects or a message arrives (no stat, no git, no CPU).
        tokio::spawn(async move {
            loop {
                if ticker.active() {
                    // The poll catches writers that never poke; a poke (a post, a hook, a page
                    // action) ends the wait at once, so a new line shows without the poll's lag.
                    tokio::select! {
                        () = tokio::time::sleep(Duration::from_millis(700)) => {}
                        () = ticker.wake.notified() => {}
                    }
                } else {
                    ticker.wake.notified().await;
                }
                let changed = {
                    let mut r = ticker.room.lock().expect("room lock");
                    r.tick().then_some(r.rev)
                };
                if let Some(rev) = changed {
                    let _ = ticker.tx.send(rev);
                }
            }
        });
        let url = format!("http://127.0.0.1:{port}/");
        println!("trio: {url}");
        if !no_browser && (web || !open_app(&root)) {
            open_browser(&url);
        }
        axum::serve(listener, server::router(app)).await.map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_flag_gives_every_value_and_positionals_skip_them() {
        let a: Vec<String> = ["bind", "/r", "x", "--env", "A=1", "--harness", "acp", "--env", "B=2"].iter().map(|s| s.to_string()).collect();
        assert_eq!(flags(&a, "--env"), ["A=1", "B=2"]);
        assert_eq!(positional(&a), ["bind", "/r", "x"]);
    }

    #[test]
    fn a_command_wake_is_split_like_argv_and_needs_its_session() {
        let (s, w) = command_wake(r#"my-agent --resume {session} --note "two words" '' --out={out}"#, Some("s-9".into())).unwrap();
        assert_eq!(s, "s-9");
        assert_eq!(w, ["my-agent", "--resume", "{session}", "--note", "two words", "", "--out={out}"]);
        assert_eq!(command_wake("ollama run llama4 {prompt}", None).unwrap(), (String::new(), vec!["ollama".into(), "run".into(), "llama4".into(), "{prompt}".into()]));
        assert!(command_wake("x --resume {session}", None).unwrap_err().contains("--session"));
        assert!(command_wake("   ", None).is_err());
        assert!(command_wake("x \"open", None).unwrap_err().contains("quote"));
    }

    #[test]
    fn a_new_room_imports_every_posts_file_and_watches_its_repo() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("trio-init-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["codex-posts.md", "claude-posts.md", "Ana-posts.md", "-posts.md", "notes.md"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let files = posts_files(&dir);
        assert_eq!(files, vec![("Ana-posts.md".into(), "ana".into()), ("claude-posts.md".into(), "claude".into()), ("codex-posts.md".into(), "codex".into())]);
        let text = room_toml("sanjith", &files, Some(std::path::Path::new("C:\\work\\app")));
        let cfg: room::RoomCfg = toml::from_str(&text).unwrap();
        assert_eq!(cfg.repo.as_deref(), Some(std::path::Path::new("C:/work/app")));
        assert_eq!(cfg.import.len(), 3);
        assert!(!cfg.agents["claude"].enabled && !cfg.agents["codex"].enabled, "agents stay off until bound");
        let none: room::RoomCfg = toml::from_str(&room_toml("sanjith", &[], None)).unwrap();
        assert!(none.repo.is_none() && none.import.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn link_adds_repos_and_pull_requests_once() {
        let base = room_toml("sanjith", &[], Some(std::path::Path::new("C:/work/web")));
        let one = with_links(&base, Some(std::path::Path::new("C:\\work\\api")), Some("o/api"), "api").unwrap();
        let cfg: room::RoomCfg = toml::from_str(&one).unwrap();
        assert_eq!((cfg.repos.len(), cfg.repos[0].name.as_str(), cfg.github.len(), cfg.github[0].repo.as_str()), (1, "api", 1, "o/api"));
        assert_eq!(cfg.repos[0].path, std::path::Path::new("C:/work/api"));
        assert_eq!(with_links(&one, Some(std::path::Path::new("c:/work/api")), Some("O/API"), "").unwrap(), one, "linking again changes nothing");
        assert_eq!(with_links(&one, Some(std::path::Path::new("C:/work/web")), None, "").unwrap(), one, "the room's own repo is already linked");
        assert!(one.contains("[agents.claude]"), "the rest of the file stays");
    }

    #[test]
    fn rooms_with_one_folder_name_get_separate_session_keys() {
        let a = room_key(std::path::Path::new("Z:/one/refactor"));
        let b = room_key(std::path::Path::new("Z:/two/refactor"));
        assert!(a.starts_with("refactor-") && b.starts_with("refactor-"));
        assert_ne!(a, b);
        assert_eq!(a, room_key(std::path::Path::new("Z:/one/refactor")));
    }

    #[test]
    fn bind_edit_keeps_other_settings_and_comments() {
        let before = "# my room\nhop_budget = 5\nrepo = \"C:/r\"\n\n[agents.claude]\nenabled = false\nsession = \"\"\ntranscript = \"C:/t.jsonl\" # keep me\nwake = []\n\n[agents.codex]\nenabled = true\nsession = \"x\"\nwake = [\"codex\"]\n";
        let after = with_agent(before, "claude", "s-1", "C:/w", &["claude".into(), "--resume".into(), "{session}".into()], &NONE).unwrap();
        assert!(after.starts_with("# my room\nhop_budget = 5\nrepo = \"C:/r\""), "{after}");
        assert!(after.contains("transcript = \"C:/t.jsonl\" # keep me"));
        assert!(after.contains("session = \"x\"\nwake = [\"codex\"]"), "codex untouched: {after}");
        let cfg: room::RoomCfg = toml::from_str(&after).unwrap();
        let c = &cfg.agents["claude"];
        assert!(c.enabled && c.session == "s-1" && c.wake == ["claude", "--resume", "{session}"]);
        assert_eq!(c.transcript.as_deref(), Some(std::path::Path::new("C:/t.jsonl")));
        // A room with no agents table yet.
        let fresh = with_agent("hop_budget = 3\n", "codex", "t", "C:/w", &[], &NONE).unwrap();
        assert!(toml::from_str::<room::RoomCfg>(&fresh).unwrap().agents["codex"].enabled);
    }

    #[test]
    fn a_new_model_without_effort_drops_the_old_effort() {
        let with = |model, effort| AgentExtra { harness: Some("antigravity"), model, effort, roles: None, account: None };
        let one = with_agent("", "gem", "s", "C:/w", &[], &with(Some("gemini-4-hydrogen"), Some("high"))).unwrap();
        assert!(one.contains("effort = \"high\""));
        let two = with_agent(&one, "gem", "s", "C:/w", &[], &with(Some("gemini-pro-orchestrator"), None)).unwrap();
        assert!(!two.contains("effort"), "a stale effort would be inherited by the next re-bind: {two}");
        // A write that does not set the model (a hook join) leaves the effort alone.
        let three = with_agent(&one, "gem", "s2", "C:/w", &[], &NONE).unwrap();
        assert!(three.contains("effort = \"high\""));
    }

    #[test]
    fn concurrent_binds_both_land() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("trio-bind-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("room.toml");
        std::fs::write(&path, "hop_budget = 3\n").unwrap();
        for round in 0..20 {
            let handles: Vec<_> = ["claude", "codex"]
                .into_iter()
                .map(|agent| {
                    let path = path.clone();
                    std::thread::spawn(move || set_agent(&path, agent, &format!("{agent}-{round}"), "C:/w", &[], &NONE).unwrap())
                })
                .collect();
            for h in handles {
                h.join().unwrap();
            }
            let cfg: room::RoomCfg = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(cfg.agents["claude"].session, format!("claude-{round}"), "round {round}");
            assert_eq!(cfg.agents["codex"].session, format!("codex-{round}"), "round {round}");
        }
        assert!(oslock::hold(&path.with_extension("toml.lock"), Duration::ZERO).is_ok(), "the lock outlived its writers");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_second_server_for_a_room_defers_to_the_first() {
        let dir = std::env::temp_dir().join(format!("trio-serve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).unwrap();
        let held = oslock::try_hold(&server_lock_path(&dir)).unwrap().expect("free lock");
        // A stand-in for the running server answers the identity poke with `status`: 204 is this
        // room's server, 403 another room's (server.json is stale and its port was reused).
        let second_open = |reply: &'static str| {
            use std::io::{Read, Write};
            let first = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let info = hook::ServerInfo { port: first.local_addr().unwrap().port(), pid: 1 };
            std::fs::write(hook::server_info_path(&dir), serde_json::to_vec(&info).unwrap()).unwrap();
            std::thread::spawn(move || {
                if let Some(Ok(mut s)) = first.incoming().next() {
                    let mut buf = [0u8; 512];
                    let _ = s.read(&mut buf);
                    let _ = s.write_all(reply.as_bytes());
                }
            });
            let (tx, rx) = std::sync::mpsc::channel();
            let args = vec![dir.display().to_string(), "--no-browser".into(), "--port".into(), "0".into()];
            std::thread::spawn(move || tx.send(cmd_open(&args)));
            // Only a hang fails here; a loaded CI runner took over 5 s once (2026-12-18).
            rx.recv_timeout(Duration::from_secs(20)).expect("a second server started instead of deferring to the first")
        };
        let ours = second_open("HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n");
        assert!(ours.is_ok(), "{ours:?}");
        let theirs = second_open("HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n");
        assert!(theirs.is_err(), "pointed at another room's server");
        let cut = second_open("HTTP/1.1 204 No Content\r\n");
        assert!(cut.is_err(), "accepted an incomplete 204");
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
