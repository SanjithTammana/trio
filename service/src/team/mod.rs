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
//! | Folder | |
//! |---|---|
//! | here | the chats themselves (`hub`, `room`, `desk`, `written`, `say`, `mine`, `store`), who sits in them (`roster`, `teams`, `choose`), what each may do (`modes`) and what nobody does yet (`issues`) |
//! | `turn` | one turn of one agent, up to who goes on when it runs out. One agent writes in a folder at a time |
//! | `saved` | states of the files, undo, a chat's own copy, and copies for teammates who write at the same time (`side`) |
//! | `review` | what a reviewer looks at, what it finds, and what becomes of that |
//! | `check` | the project's own tests, run by Trio |
//! | `claude` | Claude Code in its terminal |
//! | `plan` | tasks in order that the person started, and what each has to pass (`gate`) before the next begins |
//! | `door`, `link` | editors, windows and the agents' tools |
//! | `mcp` | tool servers of other people |
//!
//! Agents start on their first message, not when a chat is opened or listed, and stop when idle.

mod acp;
mod ask;
mod chat;
mod check;
mod choose;
mod claude;
mod desk;
mod door;
mod files;
mod github;
mod hub;
mod issues;
mod link;
mod mcp;
mod mine;
mod models;
mod modes;
mod plan;
mod review;
mod room;
mod rooms;
mod roster;
mod saved;
mod say;
mod seat;
mod setup;
mod store;
mod stuck;
mod teams;
mod turn;
mod written;

const USAGE: &str = "usage: trio team ensure | serve | agents | tools --chat <id> --seat <handle> | hook --chat <id> --seat <handle>";

/// `trio team …`
pub fn cmd(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("serve") => link::wire::serve(),
        Some("ensure") => {
            println!("{}", link::reach::ensure()?.to_json());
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
            link::tools::run(&get("--chat")?, &get("--seat")?)
        }
        // Claude Code in a terminal reports to its chat. It must never be held up by Trio.
        Some("hook") => {
            let get = |f: &str| crate::base::text::flag(args, f).ok_or(USAGE.to_string());
            let _ = link::tools::hook(&get("--chat")?, &get("--seat")?, &get("--pass")?);
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

/// The release this program belongs to.
pub fn version() -> &'static str {
    link::wire::version()
}

/// `trio acp`: an editor starts this and talks ACP to it on stdin and stdout.
pub fn cmd_acp(_: &[String]) -> Result<(), String> {
    link::reach::pipe_editor()
}
