//! What an agent may do without asking: one of four modes, put onto the agent's own settings.
//!
//!   read   looks only; Trio refuses whatever else it asks for
//!   ask    asks before it changes a file or runs a command (the default)
//!   edit   changes files in the project without asking, and asks before it runs commands
//!   auto   works on its own and asks only for what it finds risky itself
//!
//! Every agent names its own modes differently, and the agent is what enforces them. One without a mode for
//! `edit` is told to ask, and Trio says yes to edits (`turn/free`).

use crate::team::hub::Hub;
use std::sync::Arc;

pub const READ: &str = "read";
pub const ASK: &str = "ask";
pub const EDIT: &str = "edit";
pub const AUTO: &str = "auto";

/// The mode's name for people, and what it means.
pub const ALL: [(&str, &str, &str); 4] = [
    (READ, "Read only", "Looks and answers. Changes nothing."),
    (ASK, "Ask", "Asks you before it changes files or runs commands."),
    (EDIT, "Edit freely", "Changes files in the project without asking. Asks before it runs commands."),
    (AUTO, "Auto", "Works on its own. Asks only for risky steps."),
];

pub fn ask() -> String {
    ASK.into()
}

pub fn known(mode: &str) -> Result<&'static str, String> {
    ALL.iter().map(|m| m.0).find(|m| *m == mode).ok_or_else(|| format!("{mode:?} is not a mode: read, ask, edit or auto"))
}

/// The agent's own mode that fits best, from the ones it offers.
pub fn pick<'a>(mode: &str, offered: &'a [String]) -> Option<&'a str> {
    // Codex's `read-only` asks before edits, so it is its Ask too; for Read, Trio says no to what it asks.
    const ASKS: &[&str] = &["default", "manual", "read-only", "ask", "build"];
    // Codex's `workspace-write` also runs commands, which is not what this mode says.
    if mode == EDIT {
        let own = ["accept-edits", "acceptEdits", "auto_edit", "autoEdit"];
        return own.iter().chain(ASKS).find_map(|w| offered.iter().find(|o| o == w)).map(String::as_str);
    }
    let wanted: &[&str] = match mode {
        READ => &["read-only", "plan", "readonly", "read_only"],
        AUTO => &["auto", "agent", "workspace-write", "accept-edits", "acceptEdits", "auto_edit", "autoEdit", "build", "default"],
        _ => ASKS,
    };
    wanted.iter().find_map(|w| offered.iter().find(|o| o == w)).map(String::as_str)
}

/// OpenCode allows nearly everything unless told otherwise, and is told when it starts.
pub fn environment(program: &[&str], mode: &str) -> Option<(String, String)> {
    let named = |p: &&str| std::path::Path::new(p).file_name().is_some_and(|c| c.to_string_lossy().to_lowercase().starts_with("opencode"));
    // The program, or the script Node runs.
    if !program.iter().take(2).any(named) {
        return None;
    }
    let rules = match mode {
        READ => serde_json::json!({ "edit": "deny", "bash": "deny", "external_directory": "deny" }),
        EDIT => serde_json::json!({ "edit": "allow", "bash": "ask", "external_directory": "ask" }),
        AUTO => serde_json::json!({ "external_directory": "ask" }),
        _ => serde_json::json!({ "edit": "ask", "bash": "ask", "external_directory": "ask" }),
    };
    Some(("OPENCODE_CONFIG_CONTENT".into(), serde_json::json!({ "permission": rules }).to_string()))
}

impl Hub {
    /// Give one seat, or the whole team, another mode. It holds from the next turn on; what Trio
    /// itself refuses in `read` holds at once.
    pub fn mode(self: &Arc<Self>, chat: &str, seat: Option<&str>, mode: &str) -> Result<(), String> {
        let mode = known(mode)?;
        let mut ended = Vec::new();
        let wake = self
            .with(chat, |r| {
                if let Some(s) = seat
                    && r.chat.seat(s).is_none()
                {
                    return Err(format!("There is no {s}"));
                }
                let mut anew = Vec::new();
                for s in r.chat.seats.iter_mut().filter(|s| seat.is_none_or(|x| x == s.handle) && s.mode != mode) {
                    s.mode = mode.into();
                    s.own = None;
                    anew.push(s.handle.clone());
                }
                ended.extend(anew.iter().filter_map(|h| r.start_anew(h)));
                // What it asked for before is not given any more.
                if mode == READ {
                    let open: Vec<String> = r
                        .chat
                        .asks
                        .iter()
                        .filter(|a| a.answered.is_none() && seat.is_none_or(|s| s == a.seat))
                        .map(|a| a.id.clone())
                        .collect();
                    for a in &open {
                        r.answer(a, Some(false));
                    }
                }
                r.rev += 1;
                r.touch();
                // A seat that waited for its turn to write may go on now.
                Ok(r.waiting())
            })
            .ok_or("That chat is gone")??;
        self.end(chat, ended);
        // Who only reads needs no copy any more.
        self.tidy(chat);
        wake.iter().for_each(|h| self.pump(chat, h));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agents_own_mode_is_found() {
        let of = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let (codex, agy, open) =
            (of("read-only workspace-write agent agent-full-access"), of("default accept-edits auto plan"), of("build plan reviewer"));
        assert_eq!([READ, ASK, AUTO].map(|m| pick(m, &codex)), [Some("read-only"), Some("read-only"), Some("agent")]);
        assert_eq!([READ, ASK, AUTO].map(|m| pick(m, &agy)), [Some("plan"), Some("default"), Some("auto")]);
        assert_eq!([READ, ASK, AUTO].map(|m| pick(m, &open)), [Some("plan"), Some("build"), Some("build")]);
        assert_eq!([&codex, &agy, &open].map(|a| pick(EDIT, a)), [Some("read-only"), Some("accept-edits"), Some("build")]);
        assert_eq!(pick(EDIT, &of("workspace-write yolo")), None, "it would run commands without asking");
        assert_eq!(pick(ASK, &of("full-access yolo")), None, "never a freer mode than asked for");
        assert!(environment(&["C:/x/opencode-ai/bin/opencode.exe", "acp"], ASK).unwrap().1.contains(r#""edit":"ask""#));
        assert!(environment(&["node", "codex.js"], ASK).is_none());
        assert!(environment(&["/home/opencode/bin/other", "acp"], ASK).is_none(), "only the folder is called so");
    }
}
