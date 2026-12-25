//! What a chat is, and how it is kept: `~/.trio/team/chats/<id>/chat.json` for the chat, and
//! `lines.jsonl` beside it for what each agent did (append only, a later record of a line wins).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

pub const LEAD: &str = "lead";
/// Longest text kept for one line of an agent's work.
const LONGEST: usize = 24_000;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub created: i64,
    pub updated: i64,
    /// The person's latest request to the lead, and when it came.
    pub request: String,
    pub started: i64,
    pub seats: Vec<Seat>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub asks: Vec<Ask>,
    #[serde(default)]
    pub says: Vec<Say>,
    /// The next number for a task, question or message.
    #[serde(default)]
    pub next: u64,
    /// The chat's own copy of the project. None: the team works in the project itself.
    #[serde(default)]
    pub copy: Option<Copy>,
    /// What turns changed in the files, oldest first.
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub limit: super::limits::Limit,
    #[serde(default)]
    pub cost: super::limits::Cost,
    /// Agents that may take over a seat whose agent runs out of usage, in this order.
    #[serde(default)]
    pub stand_ins: Vec<String>,
    /// What the team handed over each time it was done.
    #[serde(default)]
    pub finishes: Vec<super::finish::Finish>,
}

/// A Git worktree of the project that belongs to one chat.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Copy {
    pub repo: String,
    /// The worktree, and the folder in it the team works in.
    pub path: String,
    pub work: String,
    pub branch: String,
    /// The saved state (`snap`) up to which its changes are in the project.
    pub base: String,
}

/// Files that changed during one turn, or when the person put the copy's work into the project.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Change {
    pub id: String,
    pub seat: String,
    pub at: i64,
    /// Whether it happened in the project itself, not in the copy.
    pub project: bool,
    pub before: String,
    pub after: String,
    pub files: Vec<super::snap::File>,
    /// Paths that were taken back.
    #[serde(default)]
    pub undone: Vec<String>,
    /// How many files it was; `files` lists only the first ones.
    #[serde(default)]
    pub total: usize,
    /// The agent that sat there then.
    #[serde(default)]
    pub agent: String,
}

impl Change {
    /// Whether anything of it is still to be taken back.
    pub fn stands(&self) -> bool {
        self.undone.len() < self.total.max(self.files.len())
    }

    pub fn cut(&self) -> bool {
        self.total > self.files.len()
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Seat {
    pub handle: String,
    pub name: String,
    pub role: String,
    /// Which agent sits here (`choose`), and its name for people.
    pub agent: String,
    pub provider: String,
    /// The seat it belongs to; None belongs to the chat itself.
    pub under: Option<String>,
    /// The agent's own session, to continue after a restart.
    pub session: Option<String>,
    /// A model the person picked. None: the agent's default, unless that is a metered one.
    pub model: Option<String>,
    /// The model it last ran on, as it reported.
    #[serde(default)]
    pub on: Option<String>,
    /// How many messages of the chat its session has seen.
    #[serde(default)]
    pub seen: usize,
    #[serde(default)]
    pub switches: Vec<Switch>,
    /// What it may do without asking (`modes`).
    #[serde(default = "super::modes::ask")]
    pub mode: String,
    /// The agent's own name for that mode, once it runs. None then: it has no such setting.
    #[serde(default)]
    pub own: Option<String>,
    /// It waits for the person in its own terminal.
    #[serde(default)]
    pub look: bool,
    /// How full its memory is, in percent, and what its session cost so far, as it reports them.
    #[serde(default)]
    pub full: Option<u8>,
    #[serde(default)]
    pub bill: f64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Switch {
    pub at: i64,
    pub from: String,
    pub to: String,
    /// The key of the one before.
    #[serde(default)]
    pub agent: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Task {
    pub id: String,
    pub seat: String,
    pub goal: String,
    pub queued: i64,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub ok: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Ask {
    pub id: String,
    pub seat: String,
    pub command: String,
    pub at: i64,
    pub answered: Option<i64>,
    pub allowed: Option<bool>,
}

/// `from` None is the person, "trio" is a note from Trio. `to` None is the whole chat.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Say {
    pub id: String,
    pub at: i64,
    pub from: Option<String>,
    pub to: Option<String>,
    pub text: String,
    /// The team is stuck or paused: worth an alert.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alarm: bool,
}

/// One line of an agent's work. Kinds: start, text, tool, tool_end, ask, answer, end.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Line {
    pub seat: String,
    pub n: u64,
    /// Grows with every change in the chat, so a reader can ask for what is new.
    #[serde(default)]
    pub rev: u64,
    pub at: i64,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ok: Option<bool>,
}

impl Chat {
    pub fn seat(&self, handle: &str) -> Option<&Seat> {
        self.seats.iter().find(|s| s.handle == handle)
    }
    pub fn seat_mut(&mut self, handle: &str) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|s| s.handle == handle)
    }
    pub fn name(&self, handle: &str) -> String {
        self.seat(handle).map_or_else(|| handle.to_string(), |s| s.name.clone())
    }
    /// The folder the team works in.
    pub fn place(&self) -> &str {
        self.copy.as_ref().map_or(&self.cwd, |c| &c.work)
    }
    pub fn id_for(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}{}", self.next)
    }
    /// `handle` and every seat below it.
    pub fn below(&self, handle: &str) -> Vec<String> {
        let mut out = vec![handle.to_string()];
        let mut i = 0;
        while let Some(h) = out.get(i).cloned() {
            for s in &self.seats {
                if s.under.as_deref() == Some(h.as_str()) && !out.contains(&s.handle) {
                    out.push(s.handle.clone());
                }
            }
            i += 1;
        }
        out
    }
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The first `max` characters of `text`, on one line.
pub fn short(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max { line } else { line.chars().take(max.saturating_sub(1)).collect::<String>().trim_end().to_string() + "…" }
}

pub fn clip(text: &str) -> String {
    if text.len() <= LONGEST { text.to_string() } else { text.chars().take(LONGEST).collect::<String>() + "\n… (cut here)" }
}

pub fn home() -> Result<PathBuf, String> {
    Ok(crate::base::paths::trio_home_or_err()?.join("team"))
}

fn dir(id: &str) -> Result<PathBuf, String> {
    Ok(home()?.join("chats").join(id))
}

/// Whether the last line was cut off, by a crash or a full disk. The next one must not join it.
fn torn(file: &std::path::Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut b = [0];
    std::fs::File::open(file).and_then(|mut f| f.seek(SeekFrom::End(-1)).and_then(|_| f.read_exact(&mut b))).is_ok() && b != *b"\n"
}

pub fn save(chat: &Chat, lines: &[Line]) -> Result<(), String> {
    let dir = dir(&chat.id)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !lines.is_empty() {
        let mut text = String::new();
        for l in lines {
            text += &serde_json::to_string(l).map_err(|e| e.to_string())?;
            text.push('\n');
        }
        let file = dir.join("lines.jsonl");
        if torn(&file) {
            text.insert(0, '\n');
        }
        std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let file = dir.join("chat.json");
    crate::base::sys::write_atomic(&file, serde_json::to_string_pretty(chat).map_err(|e| e.to_string())?.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
}

/// Every saved chat with its lines. One that cannot be read is left alone and reported.
pub fn load() -> Vec<(Chat, Vec<Line>)> {
    let Ok(all) = home().and_then(|h| std::fs::read_dir(h.join("chats")).map_err(|e| e.to_string())) else { return Vec::new() };
    let mut out = Vec::new();
    for d in all.flatten().map(|d| d.path()) {
        let chat = std::fs::read_to_string(d.join("chat.json")).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Chat>(&t).map_err(|e| e.to_string()));
        let chat = match chat {
            Ok(c) if d.file_name().is_some_and(|f| f.to_string_lossy() == c.id) => c,
            Ok(_) => continue,
            Err(e) => {
                eprintln!("trio team: {} was skipped: {e}", d.display());
                continue;
            }
        };
        let mut lines: BTreeMap<(String, u64), Line> = BTreeMap::new();
        // A line cut off by a crash is dropped; the ones around it stay.
        for l in std::fs::read_to_string(d.join("lines.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Line>(l).ok()) {
            lines.insert((l.seat.clone(), l.n), l);
        }
        out.push((chat, lines.into_values().collect()));
    }
    out
}

/// Take a chat off the list. Its files are kept in `removed`, so nothing is lost for good.
pub fn remove(id: &str) -> Result<(), String> {
    let from = dir(id)?;
    if !from.exists() {
        return Ok(());
    }
    let to = home()?.join("removed");
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    crate::base::sys::move_aside(&from, &to.join(id)).map_err(|e| format!("{}: {e}", from.display()))?;
    // `clean` counts from here.
    std::fs::write(to.join(id).join("removed"), "").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_after_a_torn_one_is_kept() {
        let f = std::env::temp_dir().join(format!("trio-torn-{}", std::process::id()));
        for (text, cut) in [("", false), ("{}\n", false), ("{}\n{\"n\":", true)] {
            std::fs::write(&f, text).unwrap();
            assert_eq!(torn(&f), cut, "{text:?}");
        }
        std::fs::remove_file(&f).unwrap();
        assert!(!torn(&f));
    }

    #[test]
    fn short_keeps_one_line() {
        assert_eq!(short("a\n  b", 9), "a b");
        assert_eq!(short("abcdef", 4), "abc…");
    }
}
