//! `trio doctor`: which of the tools Trio drives this machine has, and whether each is signed in,
//! with the command that fixes what is missing. The tools are one table of data; a check never
//! starts a model turn (each CLI's own sign-in status, or for Antigravity its model list).
//!
//! It also finds, with nothing to configure, every other agent CLI installed here that speaks the
//! Agent Client Protocol: the public ACP registry matched against PATH (`acp::installed`). Those
//! are listed, never started: adding one (`trio bind`) is what runs and checks it.
//!
//! And the models served on this machine (Ollama, LM Studio, any OpenAI-compatible server on a
//! usual port: `local.rs`), each an agent that runs through OpenCode, with no quota. Looking is
//! one bounded request per port to 127.0.0.1, asking only for the model list.

use std::path::PathBuf;

/// A tool Trio uses, and how to tell it is ready.
pub struct Tool {
    pub name: &'static str,
    pub label: &'static str,
    /// As a wake names it (`@claude` resolves like a wake does) or a plain command on PATH.
    bin: &'static str,
    /// Exits 0 when signed in (or just present). Empty: listing its models is the test.
    status: &'static [&'static str],
    /// The official install command: Windows, then macOS and Linux.
    install: [&'static str; 2],
    sign_in: &'static str,
    /// An agent CLI `trio quickstart` binds, by this harness name.
    pub agent: bool,
    /// Trio works without it (pull requests need gh).
    optional: bool,
}

pub const TOOLS: &[Tool] = &[
    Tool {
        name: "claude",
        label: "Claude Code",
        bin: "@claude",
        status: &["auth", "status"],
        install: ["irm https://claude.ai/install.ps1 | iex", "curl -fsSL https://claude.ai/install.sh | bash"],
        sign_in: "claude auth login",
        agent: true,
        optional: true,
    },
    Tool {
        name: "codex",
        label: "Codex",
        bin: "@codex",
        status: &["login", "status"],
        install: ["npm install -g @openai/codex", "npm install -g @openai/codex"],
        sign_in: "codex login",
        agent: true,
        optional: true,
    },
    Tool {
        name: "antigravity",
        label: "Antigravity",
        bin: "@agy",
        status: &[],
        install: ["install Antigravity and its agy CLI", "install Antigravity and its agy CLI"],
        sign_in: "run agy once and sign in",
        agent: true,
        optional: true,
    },
    Tool { name: "git", label: "Git", bin: "git", status: &["--version"], install: ["winget install Git.Git", "install git with your package manager"], sign_in: "", agent: false, optional: false },
    Tool {
        name: "gh",
        label: "GitHub CLI",
        bin: "gh",
        status: &["auth", "status"],
        install: ["winget install GitHub.cli", "see https://cli.github.com"],
        sign_in: "gh auth login",
        agent: false,
        optional: true,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Ready,
    SignedOut,
    Missing,
}

pub struct Check {
    pub tool: &'static Tool,
    pub path: Option<PathBuf>,
    pub state: State,
    pub detail: String,
}

impl Check {
    /// The one command that moves this row to ready, if any.
    pub fn fix(&self) -> Option<&'static str> {
        match self.state {
            State::Ready => None,
            State::Missing => Some(self.tool.install[usize::from(!cfg!(windows))]),
            State::SignedOut => Some(self.tool.sign_in).filter(|s| !s.is_empty()),
        }
    }
}

fn found(t: &Tool) -> Option<PathBuf> {
    if t.bin.starts_with('@') {
        crate::agent::resolve_bin(t.bin).ok().filter(|p| p.is_file())
    } else {
        crate::agent::on_path(t.bin)
    }
}

pub fn check(t: &'static Tool) -> Check {
    let Some(path) = found(t) else {
        return Check { tool: t, path: None, state: State::Missing, detail: "not found".into() };
    };
    let res = if t.status.is_empty() {
        crate::models::load(t.name, true).map(|c| format!("{} models", c.models.len()))
    } else {
        let mut argv = vec![path.to_str().unwrap_or(t.bin)];
        argv.extend(t.status);
        crate::models::probe(&argv, "").map(|out| out.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string())
    };
    match res {
        Ok(detail) => Check { tool: t, path: Some(path), state: State::Ready, detail },
        Err(detail) => Check { tool: t, path: Some(path), state: State::SignedOut, detail },
    }
}

/// Every tool, checked in parallel (each check is a process start, some take seconds).
pub fn check_all() -> Vec<Check> {
    std::thread::scope(|s| TOOLS.iter().map(|t| s.spawn(move || check(t))).collect::<Vec<_>>().into_iter().map(|h| h.join().expect("doctor check")).collect())
}

/// Every other installed agent CLI the ACP registry knows. Err: the registry could not be read
/// (offline and never fetched).
pub fn others() -> Result<Vec<crate::acp::Found>, String> {
    crate::acp::installed()
}

/// The arguments of `trio bind` that add `f` to the room in `room`.
pub fn bind_args(room: &str, f: &crate::acp::Found) -> Vec<String> {
    vec!["bind".into(), room.into(), f.id.clone(), "--harness".into(), "acp".into(), "--agent".into(), f.agent()]
}

/// The agent CLIs that are installed and signed in, by harness name.
pub fn ready_agents(checks: &[Check]) -> Vec<&'static str> {
    checks.iter().filter(|c| c.tool.agent && c.state == State::Ready).map(|c| c.tool.name).collect()
}

/// Rows as a person reads them, then what to do next.
pub fn report(checks: &[Check]) -> String {
    let mut out = String::new();
    for c in checks {
        let state = match c.state {
            State::Ready => "ready",
            State::SignedOut => "signed out",
            State::Missing if c.tool.optional => "not installed (optional)",
            State::Missing => "not installed",
        };
        let detail = match c.state {
            State::Ready => c.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            _ => c.fix().map(|f| format!("fix: {f}")).unwrap_or_default(),
        };
        out.push_str(&format!("  {:<12} {:<26} {detail}\n", c.tool.label, state));
    }
    let ready = ready_agents(checks);
    out.push_str(&if ready.is_empty() {
        "\nNo agent CLI is ready yet: install and sign in to one above, then run `trio quickstart` in your project.\n".to_string()
    } else {
        format!("\nReady agents: {}. Next: `trio quickstart` in your project folder.\n", ready.join(", "))
    });
    out
}

/// The found ACP agents, as rows under the report: where each is, and how to add it.
pub fn report_others(others: &Result<Vec<crate::acp::Found>, String>) -> String {
    match others {
        Err(e) => format!("\nOther agent CLIs: not looked for ({e}).\n"),
        Ok(o) if o.is_empty() => "\nNo other agent CLI that speaks ACP is installed (agentclientprotocol.com lists them).\n".into(),
        Ok(o) => {
            let mut out = String::from("\nAlso installed (ACP agents; adding one checks it first):\n");
            for f in o {
                let quoted: Vec<String> = bind_args(".", f).iter().map(|a| if a.contains(char::is_whitespace) || a.contains('"') { format!("'{a}'") } else { a.clone() }).collect();
                out.push_str(&format!("  {:<12} {}\n               add: trio {}\n", f.name, f.path.display(), quoted.join(" ")));
            }
            out
        }
    }
}

/// A local model ready to add: how `trio bind` takes it, through OpenCode when it is installed.
pub struct LocalAgent {
    pub agent: crate::local::Agent,
    /// `"<opencode path>" acp`, as `--agent` takes it; None: OpenCode is not installed.
    pub acp: Option<String>,
    /// `OPENCODE_CONFIG=<Trio's file for this model>` and the rest of `local::env`; empty when
    /// that file could not be written.
    pub env: Vec<String>,
}

/// What `trio doctor` and `trio harnesses` find besides the presets: the local models (their
/// servers written to Trio's OpenCode config) and the installed ACP agents.
pub fn local_agents() -> Vec<LocalAgent> {
    local_scan().0
}

/// The local models found, and the labels of servers found that want an API key Trio lacks
/// (Unsloth answering 401).
pub fn local_scan() -> (Vec<LocalAgent>, Vec<String>) {
    let servers = crate::local::discover();
    let locked: Vec<String> = servers.iter().filter(|s| s.needs_key).map(|s| s.label.clone()).collect();
    let agents = crate::local::agents(&servers);
    let paths = crate::local::save(&servers, &agents);
    let opencode = crate::acp::which("opencode").map(|p| crate::acp::Found { id: "opencode".into(), name: "OpenCode".into(), argv: vec![p.display().to_string(), "acp".into()], path: p }.agent());
    (agents.into_iter().zip(paths).map(|(agent, path)| LocalAgent { agent, acp: opencode.clone(), env: path.as_deref().map(crate::local::env).unwrap_or_default() }).collect(), locked)
}

/// A server found that wants an API key, as a `trio doctor --json` row.
pub fn locked_row(label: &str) -> serde_json::Value {
    serde_json::json!({
        "name": "unsloth", "label": label, "agent": true, "state": "needs-key", "path": serde_json::Value::Null,
        "detail": format!("{label} found, needs an API key"), "fix": crate::local::UNSLOTH_KEY_FIX, "harness": "acp", "usage": "unmetered/local",
    })
}

/// The `trio bind` arguments that add a local model.
pub fn local_bind_args(room: &str, l: &LocalAgent) -> Option<Vec<String>> {
    if l.env.is_empty() {
        return None;
    }
    let mut v: Vec<String> = vec!["bind".into(), room.into(), l.agent.handle.clone(), "--harness".into(), "acp".into(), "--agent".into(), l.acp.clone()?, "--model".into(), l.agent.model.clone()];
    for e in &l.env {
        v.extend(["--env".into(), e.clone()]);
    }
    Some(v)
}

/// A local model as a `trio doctor --json` row (the shape the window's add-agent screen reads).
pub fn local_row(l: &LocalAgent) -> serde_json::Value {
    let ready = l.acp.is_some() && !l.env.is_empty();
    let fix = match (&l.acp, l.env.is_empty()) {
        (None, _) => serde_json::json!(OPENCODE_INSTALL),
        (Some(_), true) => serde_json::json!("Trio could not write its OpenCode config under ~/.trio/opencode: check that folder"),
        _ => serde_json::Value::Null,
    };
    serde_json::json!({
        "name": l.agent.handle, "label": l.agent.label, "agent": true,
        "state": if ready { "found" } else { "needs-opencode" },
        "path": serde_json::Value::Null,
        "detail": format!("a local model on {}; runs through OpenCode; no quota (unmetered/local)", l.agent.server),
        "fix": fix,
        "harness": "acp", "acp": l.acp, "model": l.agent.model, "env": l.env, "usage": "unmetered/local",
    })
}

const OPENCODE_INSTALL: &str = "npm install -g opencode-ai";

/// The local models found, as rows under the report.
pub fn report_local(local: &[LocalAgent], locked: &[String]) -> String {
    let mut out = String::new();
    for label in locked {
        out.push_str(&format!("\n{label} found, needs an API key: {}\n", crate::local::UNSLOTH_KEY_FIX));
    }
    if local.is_empty() {
        if !locked.is_empty() {
            return out;
        }
        let ports: Vec<String> = crate::local::KINDS.iter().map(|k| k.port.to_string()).collect();
        return format!("\nNo local model server is running (looked on 127.0.0.1 ports {}).\n", ports.join(", "));
    }
    out.push_str("\nLocal models (no quota; each runs through OpenCode):\n");
    for l in local {
        let how = match local_bind_args(".", l) {
            Some(a) if cfg!(windows) && a.iter().any(|x| x.contains('%')) => format!("add (Windows PowerShell 5.1): {}", powershell_line(&a)),
            Some(a) if cfg!(windows) => format!("add (PowerShell): {}", powershell_line(&a)),
            Some(a) => format!("add (bash, zsh): {}", posix_line(&a)),
            None if l.acp.is_none() => format!("needs OpenCode: {OPENCODE_INSTALL}"),
            None => "Trio could not write its OpenCode config under ~/.trio/opencode".to_string(),
        };
        out.push_str(&format!("  {:<32} {how}\n", l.agent.label));
    }
    out
}

/// `trio <args>` for PowerShell, 5.1 and 7 alike. PowerShell 5.1 passes an argument holding
/// `"` to a program without escaping it (and 7.3+ does escape it), so no one quoting of the
/// value works in both. After the stop-parsing token `--%` PowerShell hands the rest of the line
/// to the program as written, in both versions, so it is written the way the program reads its
/// command line (the Windows C runtime rules, which Rust's `std::env::args` follows). Only a
/// `%NAME%` naming a set environment variable would still be expanded; Trio's paths hold none.
pub fn powershell_line(args: &[String]) -> String {
    // After `--%` a `%NAME%` naming a set variable is still expanded: such a line is written
    // for Windows PowerShell 5.1 instead (single quotes, `''` for an apostrophe, `\"` for a quote,
    // which 5.1 passes on unescaped).
    if args.iter().any(|a| a.contains('%')) {
        // PowerShell reads the typographic single quotes as quotes too: each is doubled.
        let q = |a: &String| {
            let mut out = String::from("'");
            for c in a.chars() {
                match c {
                    '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}' => out.extend([c, c]),
                    '"' => out.push_str("\\\""),
                    c => out.push(c),
                }
            }
            out.push('\'');
            out
        };
        return format!("trio {}", args.iter().map(q).collect::<Vec<_>>().join(" "));
    }
    let quote = |a: &String| -> String {
        if !a.is_empty() && !a.contains(|c: char| c.is_whitespace() || c == '"') {
            return a.clone();
        }
        let mut out = String::from('"');
        let mut slashes = 0;
        for c in a.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.push_str(&"\\".repeat(slashes * 2 + 1));
                    out.push('"');
                    slashes = 0;
                }
                c => {
                    out.push_str(&"\\".repeat(slashes));
                    out.push(c);
                    slashes = 0;
                }
            }
        }
        out.push_str(&"\\".repeat(slashes * 2));
        out.push('"');
        out
    };
    format!("trio --% {}", args.iter().map(quote).collect::<Vec<_>>().join(" "))
}

/// `trio <args>` for bash and other POSIX shells: single quotes, an apostrophe as `'\''`.
pub fn posix_line(args: &[String]) -> String {
    let quote = |a: &String| -> String {
        if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+".contains(c)) {
            return a.clone();
        }
        format!("'{}'", a.replace('\'', "'\\''"))
    };
    format!("trio {}", args.iter().map(quote).collect::<Vec<_>>().join(" "))
}

/// Antigravity's usage per model group, one line each.
pub fn report_agy(groups: &[crate::agy::Group]) -> String {
    let mut out = String::new();
    for g in groups {
        let u = crate::usage::assess(Some(&g.reading), None, 0.0, None, crate::usage::epoch_now());
        let w: Vec<String> = g.reading.windows.iter().map(|w| format!("{} {:.0}% used", w.label, w.used)).collect();
        out.push_str(&format!("  Antigravity {}: {} ({})\n", g.name, u.why(), w.join(", ")));
    }
    if !out.is_empty() {
        out.insert_str(0, "\nUsage:\n");
    }
    out
}

pub fn cmd(args: &[String]) -> Result<(), String> {
    // The tools are checked while the registry is read and the local ports are looked at.
    let (checks, others, local, agy) = std::thread::scope(|s| {
        let o = s.spawn(others);
        let l = s.spawn(local_scan);
        let g = s.spawn(|| if crate::agent::resolve_bin("@agy").is_ok_and(|p| p.is_file()) { crate::agy::groups_now() } else { Vec::new() });
        (check_all(), o.join().expect("others"), l.join().unwrap_or_default(), g.join().unwrap_or_default())
    });
    if args.iter().any(|a| a == "--json") {
        let mut rows: Vec<serde_json::Value> = checks
            .iter()
            .map(|c| {
                let mut row = serde_json::json!({ "name": c.tool.name, "label": c.tool.label, "agent": c.tool.agent, "state": c.state, "path": c.path, "detail": c.detail, "fix": c.fix() });
                if c.tool.name == "antigravity" && !agy.is_empty() {
                    let now = crate::usage::epoch_now();
                    row["usage_groups"] = agy.iter().map(|g| serde_json::json!({ "account": crate::agy::account(&g.key), "group": g.name, "usage": crate::usage::assess(Some(&g.reading), None, 0.0, None, now) })).collect();
                }
                row
            })
            .collect();
        // The same row shape: `harness` and `acp` say how to add one.
        // Found, not checked: state "found" (adding it is the check).
        rows.extend(others.iter().flatten().map(|f| {
            serde_json::json!({ "name": f.id, "label": f.name, "agent": true, "state": "found", "path": f.path, "detail": "installed; adding it checks that it speaks ACP and can keep a session", "fix": serde_json::Value::Null, "harness": "acp", "acp": f.agent() })
        }));
        rows.extend(local.0.iter().map(local_row));
        rows.extend(local.1.iter().map(|l| locked_row(l)));
        println!("{}", serde_json::Value::Array(rows));
    } else {
        print!("{}{}{}{}", report(&checks), report_agy(&agy), report_others(&others), report_local(&local.0, &local.1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_is_a_harness_and_every_gap_has_a_fix() {
        for t in TOOLS {
            assert!(!t.agent || crate::harness::get(t.name).is_some(), "{} is not a harness", t.name);
            for state in [State::Missing, State::SignedOut] {
                let c = Check { tool: t, path: None, state, detail: String::new() };
                assert!(c.fix().is_some() || (state == State::SignedOut && t.sign_in.is_empty()), "{} {state:?}", t.name);
            }
        }
    }

    #[test]
    fn local_models_are_rows_the_window_can_add_in_one_click() {
        let agent = crate::local::Agent { handle: "ollama-qwen3-8b".into(), label: "qwen3:8b (Ollama)".into(), model: "trio-ollama/qwen3:8b".into(), server: "Ollama".into() };
        let ready = LocalAgent { agent: agent.clone(), acp: Some("C:/x/opencode.cmd acp".into()), env: vec!["OPENCODE_CONFIG=C:/h/.trio/opencode/local.json".into(), "OPENCODE_DISABLE_PROJECT_CONFIG=true".into()] };
        let row = local_row(&ready);
        assert_eq!((row["state"].as_str(), row["harness"].as_str(), row["model"].as_str(), row["usage"].as_str()), (Some("found"), Some("acp"), Some("trio-ollama/qwen3:8b"), Some("unmetered/local")));
        assert_eq!(row["env"][0].as_str(), Some("OPENCODE_CONFIG=C:/h/.trio/opencode/local.json"));
        let args = local_bind_args("/r", &ready).unwrap();
        assert_eq!(args[..5], ["bind", "/r", "ollama-qwen3-8b", "--harness", "acp"]);
        assert!(args.windows(2).any(|w| w[0] == "--env" && w[1].starts_with("OPENCODE_CONFIG=")));
        // Without OpenCode the model is shown with the one command that makes it addable.
        let missing = LocalAgent { agent, acp: None, env: ready.env.clone() };
        assert_eq!((local_row(&missing)["state"].as_str(), local_row(&missing)["fix"].as_str()), (Some("needs-opencode"), Some(OPENCODE_INSTALL)));
        assert!(report_local(&[missing], &[]).contains(OPENCODE_INSTALL));
        assert!(report_local(&[], &[]).contains("11434"));
        let locked = report_local(&[], &["Unsloth".into()]);
        assert!(locked.contains("Unsloth found, needs an API key") && locked.contains("UNSLOTH_API_KEY"), "{locked}");
        assert_eq!(locked_row("Unsloth")["state"].as_str(), Some("needs-key"));
    }

    /// The Windows C runtime's command-line split (what `trio.exe` sees after `--%`).
    fn crt_split(line: &str) -> Vec<String> {
        let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
        let cs: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < cs.len() {
            let c = cs[i];
            if c == '\\' {
                let n = cs[i..].iter().take_while(|&&x| x == '\\').count();
                if cs.get(i + n) == Some(&'"') {
                    cur.push_str(&"\\".repeat(n / 2));
                    if n % 2 == 1 {
                        cur.push('"');
                        i += n + 1;
                        continue;
                    }
                } else {
                    cur.push_str(&"\\".repeat(n));
                }
                i += n;
                continue;
            }
            match c {
                '"' => {
                    quoted = !quoted;
                    any = true;
                }
                c if c.is_whitespace() && !quoted => {
                    if any || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    any = false;
                }
                c => cur.push(c),
            }
            i += 1;
        }
        if any || !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    /// A POSIX shell's split of single-quoted and bare words.
    fn posix_split(line: &str) -> Vec<String> {
        let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
        let cs: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < cs.len() {
            match cs[i] {
                '\'' => {
                    quoted = !quoted;
                    any = true;
                }
                '\\' if !quoted => {
                    i += 1;
                    cur.push(cs[i]);
                }
                c if c.is_whitespace() && !quoted => {
                    if any || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    any = false;
                }
                c => cur.push(c),
            }
            i += 1;
        }
        if any || !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    #[test]
    fn the_printed_bind_line_reads_back_as_the_same_arguments() {
        let agent = crate::local::Agent { handle: "ollama-qwen3-8b".into(), label: "qwen3:8b (Ollama)".into(), model: "trio-ollama/qwen3:8b".into(), server: "Ollama".into() };
        let l = LocalAgent { agent, acp: Some(r#""C:\Program Files\O'Neil\opencode.cmd" acp"#.into()), env: vec![r"OPENCODE_CONFIG=C:\Users\O'Neil Smith\.trio\opencode\models\q.json".into(), "OPENCODE_DISABLE_PROJECT_CONFIG=true".into()] };
        let args = local_bind_args(".", &l).unwrap();
        let ps = powershell_line(&args);
        let rest = ps.strip_prefix("trio --% ").expect("stop-parsing: PowerShell passes the rest as written");
        assert_eq!(crt_split(rest), args, "{ps}");
        let sh = posix_line(&args);
        assert_eq!(posix_split(sh.strip_prefix("trio ").unwrap()), args, "{sh}");
        let percent = powershell_line(&["bind".into(), r"C:\%OS%\x".into()]);
        assert!(!percent.contains("--%"), "a %NAME% would be expanded after --%: {percent}");
        let curly = powershell_line(&["bind".into(), "C:\\%Lab% O\u{2019}Neil\\x".into()]);
        assert!(curly.contains("O\u{2019}\u{2019}Neil"), "{curly}");
        let report = report_local(&[l], &[]);
        assert!(report.contains(if cfg!(windows) { "add (PowerShell): trio --% bind" } else { "add (bash, zsh): trio bind" }), "{report}");
    }

    #[test]
    fn the_report_names_the_next_step() {
        let c = |name: &str, state| Check { tool: TOOLS.iter().find(|t| t.name == name).unwrap(), path: None, state, detail: String::new() };
        let none = report(&[c("claude", State::Missing), c("codex", State::SignedOut)]);
        assert!(none.contains("codex login") && none.contains("No agent CLI is ready"), "{none}");
        let one = report(&[c("codex", State::Ready), c("gh", State::Missing)]);
        assert!(one.contains("Ready agents: codex") && one.contains("(optional)"), "{one}");
    }
}
