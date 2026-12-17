//! `trio doctor`: which of the tools Trio drives this machine has, and whether each is signed in,
//! with the command that fixes what is missing. The tools are one table of data; a check never
//! starts a model turn (each CLI's own sign-in status, or for Antigravity its model list).
//!
//! It also finds, with nothing to configure, every other agent CLI installed here that speaks the
//! Agent Client Protocol: the public ACP registry matched against PATH (`acp::installed`). Those
//! are listed, never started: adding one (`trio bind`) is what runs and checks it.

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

pub fn cmd(args: &[String]) -> Result<(), String> {
    // The tools are checked while the registry is read.
    let (checks, others) = std::thread::scope(|s| {
        let o = s.spawn(others);
        (check_all(), o.join().expect("others"))
    });
    if args.iter().any(|a| a == "--json") {
        let mut rows: Vec<serde_json::Value> = checks
            .iter()
            .map(|c| serde_json::json!({ "name": c.tool.name, "label": c.tool.label, "agent": c.tool.agent, "state": c.state, "path": c.path, "detail": c.detail, "fix": c.fix() }))
            .collect();
        // The same row shape: `harness` and `acp` say how to add one.
        // Found, not checked: state "found" (adding it is the check).
        rows.extend(others.iter().flatten().map(|f| {
            serde_json::json!({ "name": f.id, "label": f.name, "agent": true, "state": "found", "path": f.path, "detail": "installed; adding it checks that it speaks ACP and can keep a session", "fix": serde_json::Value::Null, "harness": "acp", "acp": f.agent() })
        }));
        println!("{}", serde_json::Value::Array(rows));
    } else {
        print!("{}{}", report(&checks), report_others(&others));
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
    fn the_report_names_the_next_step() {
        let c = |name: &str, state| Check { tool: TOOLS.iter().find(|t| t.name == name).unwrap(), path: None, state, detail: String::new() };
        let none = report(&[c("claude", State::Missing), c("codex", State::SignedOut)]);
        assert!(none.contains("codex login") && none.contains("No agent CLI is ready"), "{none}");
        let one = report(&[c("codex", State::Ready), c("gh", State::Missing)]);
        assert!(one.contains("Ready agents: codex") && one.contains("(optional)"), "{one}");
    }
}
