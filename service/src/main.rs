//! The program inside the Trio plugin. It owns the group chats and starts the agents, so a chat
//! goes on when the IDE closes.
//!
//!   trio team serve      the service: one per person, on this computer only
//!   trio acp             the lead of a chat, for any editor that speaks the Agent Client Protocol
//!   trio --version

mod agents;
mod base;
mod git;
mod team;


fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("--version" | "-V" | "version") => {
            println!("trio {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("team") => team::cmd(&args[1..]),
        Some("acp") => team::cmd_acp(&args[1..]),
        _ => Err("usage: trio team serve | trio acp | trio --version".into()),
    };
    if let Err(e) = done {
        eprintln!("trio: {e}");
        std::process::exit(2);
    }
}
