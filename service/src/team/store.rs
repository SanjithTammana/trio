//! What a chat is, and how it is kept: `~/.trio/team/chats/<id>/chat.json` for the chat, and
//! `lines.jsonl` beside it for what each agent did (append only, a later record of a line wins).

pub use crate::team::chat::*;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

pub const LEAD: &str = "lead";
/// Longest text kept for one line of an agent's work.
const LONGEST: usize = 24_000;

pub fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// The first `max` characters of `text`, on one line.
pub fn short(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        line
    } else {
        line.chars().take(max.saturating_sub(1)).collect::<String>().trim_end().to_string() + "…"
    }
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
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let file = dir.join("chat.json");
    crate::base::sys::write_atomic(&file, serde_json::to_string_pretty(chat).map_err(|e| e.to_string())?.as_bytes())
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// Every saved chat, without its lines. One that cannot be read is left alone and reported.
pub fn load() -> Vec<Chat> {
    let Ok(all) = home().and_then(|h| std::fs::read_dir(h.join("chats")).map_err(|e| e.to_string())) else { return Vec::new() };
    let mut out = Vec::new();
    for d in all.flatten().map(|d| d.path()) {
        let chat = std::fs::read_to_string(d.join("chat.json"))
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Chat>(&t).map_err(|e| e.to_string()));
        match chat {
            Ok(c) if d.file_name().is_some_and(|f| f.to_string_lossy() == c.id) => out.push(c),
            Ok(_) => {}
            Err(e) => eprintln!("trio team: {} was skipped: {e}", d.display()),
        }
    }
    out
}

/// What each agent did in a chat. A line cut off by a crash is dropped; the ones around it stay.
pub fn lines(id: &str) -> Result<Vec<Line>, String> {
    let mut lines: BTreeMap<(String, u64), Line> = BTreeMap::new();
    let file = dir(id)?.join("lines.jsonl");
    let read = || match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        r => r,
    };
    // Another program can have it open for a moment.
    let again = |_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        read()
    };
    let bytes = read().or_else(again).or_else(again).map_err(|e| format!("{}: {e}", file.display()))?;
    for l in bytes.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Line>(l).ok()) {
        lines.insert((l.seat.clone(), l.n), l);
    }
    Ok(lines.into_values().collect())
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
