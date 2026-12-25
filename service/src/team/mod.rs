//! Group chats with a lead and a team, shared by every window that shows them.
//!
//! One service per person (`trio team serve`) owns the chats and the agents in them. The IDE panel,
//! an editor's ACP chat (`trio acp`) and the agents' own tools (`trio team tools`) are doors to it:
//! they connect over loopback with a per-run token and show or change the same chat.
//!
//!   panel ──┐                       ┌── lead ──── ACP agent
//!   trio acp ┼── service ── chat ───┼── tester ── ACP agent
//!   tools ──┘        └ saved files  └── …
//!
//! Files: `snap` saves states of a folder, `changes` is undo and the chat's own copy, `modes` is what
//! an agent may do without asking, `stand` who goes on when one runs out, `finish` the summing up. One agent of a chat writes at a time (`run`).
//!
//! Agents start on their first message, not when a chat is opened or listed, and stop when idle.

mod carry;
mod changes;
mod chat;
mod choose;
mod claude;
mod claude_hooks;
mod claude_terminal;
mod claude_words;
mod clean;
mod door;
mod door_options;
mod files;
mod finish;
mod hear;
mod hub;
mod limits;
mod mcp;
mod mcp_lists;
mod modes;
mod reach;
mod room;
mod roster;
mod run;
mod seat;
mod setup;
mod snap;
mod stand;
mod store;
mod teams;
mod tools;
mod window;
mod wire;
mod words;

const USAGE: &str = "usage: trio team ensure | serve | agents | tools --chat <id> --seat <handle> | hook --chat <id> --seat <handle>";

/// `trio team …`
pub fn cmd(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("serve") => wire::serve(),
        Some("ensure") => {
            println!("{}", reach::ensure()?.to_json());
            Ok(())
        }
        Some("agents") => {
            for a in choose::agents() {
                println!("{:<9} {:<28} {}", if a.ready { "ready" } else { "not ready" }, a.name, a.note);
            }
            Ok(())
        }
        Some("tools") => {
            let get = |f: &str| crate::base::text::flag(args, f).ok_or(USAGE.to_string());
            tools::run(&get("--chat")?, &get("--seat")?)
        }
        // Claude Code in a terminal reports to its chat. It must never be held up by Trio.
        Some("hook") => {
            let get = |f: &str| crate::base::text::flag(args, f).ok_or(USAGE.to_string());
            let _ = tools::hook(&get("--chat")?, &get("--seat")?, &get("--pass")?);
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

/// `trio acp`: an editor starts this and talks ACP to it on stdin and stdout.
pub fn cmd_acp(_: &[String]) -> Result<(), String> {
    reach::pipe_editor()
}
