//! One problem somebody found, and what became of it.

use crate::base::disk;
use crate::team::hub::Hub;
use crate::team::review::hunks::Shown;
use crate::team::review::{rules, scope};
use crate::team::room::Room;
use crate::team::store::{Chat, now, short};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// More than this from one seat at a time, and nobody reads them.
const MOST: usize = 25;
/// All that a chat keeps. The oldest that are settled go first.
const KEPT: usize = 400;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Wrong results, a crash, lost data, a way in.
    Must,
    Should,
    Small,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Open,
    /// Somebody was told to fix it, and changed something or is at it. Whether that fixed it, the next review says.
    Sent,
    Fixed,
    /// Not a problem, you said.
    Dropped,
    /// You accepted the work with it, or took the work back.
    Closed,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Finding {
    pub id: String,
    /// Who found it: a handle, or "trio".
    pub seat: String,
    pub at: i64,
    pub path: String,
    /// The first and last line it is about. 0: the file as a whole.
    pub line: u32,
    pub end: u32,
    pub level: Level,
    pub title: String,
    pub why: String,
    pub fix: String,
    pub state: State,
    /// Why it is not a problem, or what the last look at it said.
    #[serde(default)]
    pub note: String,
    /// The step of a plan whose review found it (`Plan::key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

impl Finding {
    pub fn open(&self) -> bool {
        matches!(self.state, State::Open | State::Sent)
    }

    pub(crate) fn place(&self) -> String {
        if self.line == 0 { self.path.clone() } else { format!("{}:{}", self.path, self.line) }
    }

    pub(crate) fn line_for_agents(&self) -> String {
        let level = ["must fix", "should fix", "small"][self.level as usize];
        let rest = [&self.why, &self.fix].into_iter().filter(|t| !t.is_empty()).map(|t| format!(" {t}")).collect::<String>();
        format!("- {} ({level}) `{}`: {}.{rest}", self.id, self.place(), self.title.trim_end_matches('.'))
    }
}

impl Chat {
    /// Found and not settled, the worst first.
    pub(crate) fn open_findings(&self) -> Vec<&Finding> {
        let mut out: Vec<&Finding> = self.findings.iter().filter(|f| f.open()).collect();
        out.sort_by_key(|f| f.level);
        out
    }

    pub(crate) fn close_findings(&mut self, which: impl Fn(&Finding) -> bool) {
        self.findings.iter_mut().filter(|f| f.open() && which(f)).for_each(|f| f.state = State::Closed);
    }
}

/// A name for the file as this project has it, however the agent wrote it.
fn known(files: &BTreeMap<String, Shown>, place: &str, path: &str) -> Option<String> {
    let p = disk::plain(path.trim().trim_matches('`'));
    let inside = disk::names(place).iter().find_map(|d| disk::below(&p, d).map(String::from));
    let p = inside.unwrap_or_else(|| p.trim_start_matches("./").to_string());
    files.get_key_value(&p).map(|(k, _)| k.clone())
}

/// What an agent reports, before Trio has looked at it.
pub(crate) struct Said<'a> {
    pub(crate) path: &'a str,
    pub(crate) line: u32,
    pub(crate) end: u32,
    pub(crate) level: Option<&'a str>,
    pub(crate) title: &'a str,
    pub(crate) why: &'a str,
    pub(crate) fix: &'a str,
}

impl Room {
    /// Take a finding, or say what is wrong with it.
    fn take(&mut self, seat: &str, s: &Said, forgiven: &[String]) -> Result<String, String> {
        let began = self.began(seat);
        let seen = self.desks.get(seat).and_then(|d| d.seen.as_ref()).ok_or("Look at the changes first, with `what_changed`.")?;
        let path = known(&seen.files, self.spot(seat), s.path).ok_or_else(|| {
            let some: Vec<&str> = seen.files.keys().take(20).map(String::as_str).collect();
            format!(
                "{} is not in this change. If the change breaks it, report the changed line that does. Changed: {}",
                s.path,
                some.join(", ")
            )
        })?;
        let parts = &seen.files[&path].parts;
        let end = s.end.max(s.line);
        if s.line > 0 && !parts.is_empty() && !parts.iter().any(|(a, b)| s.line <= *b && end >= *a) {
            let all = parts.iter().take(12).map(|(a, b)| format!("{a}-{b}")).collect::<Vec<_>>().join(", ");
            return Err(format!("Line {} of {path} is not in this change. The changed parts are lines {all}.", s.line));
        }
        let (title, level) = (short(s.title, 140), level(s.level)?);
        if title.is_empty() {
            return Err("What is the problem? `title` is empty.".into());
        }
        let like = |t: &str| t.trim_end_matches('.').eq_ignore_ascii_case(title.trim_end_matches('.'));
        if let Some(f) =
            self.chat.findings.iter().find(|f| f.path == path && like(&f.title) && f.state != State::Fixed && f.state != State::Closed)
        {
            return Err(match f.state {
                State::Dropped => "The person said this is not a problem.".into(),
                _ => format!("That is {} already. If it is still there, say so with `judge_finding`.", f.id),
            });
        }
        let line = format!("- `{path}`: {}.", title.trim_end_matches('.')).to_lowercase();
        if forgiven.iter().any(|l| l.to_lowercase().starts_with(&line)) {
            return Err("The person said this is not a problem.".into());
        }
        if self.chat.findings.iter().filter(|f| f.seat == seat && f.at >= began).count() >= MOST {
            return Err(format!("{MOST} are enough for one look. Sum up what is left in your last message."));
        }
        let about = seen.about.clone();
        let id = self.found(seat, &path, (s.line, if s.line == 0 { 0 } else { end }), level, [&title, s.why, s.fix]);
        self.chat.findings.iter_mut().filter(|f| f.id == id).for_each(|f| f.about = about.clone());
        Ok(format!("Noted as {id}."))
    }

    fn found(&mut self, seat: &str, path: &str, (line, end): (u32, u32), level: Level, [title, why, fix]: [&str; 3]) -> String {
        let id = self.chat.id_for("f");
        let text = |t: &str| t.trim().chars().take(1500).collect::<String>();
        self.chat.findings.push(Finding {
            id: id.clone(),
            seat: seat.into(),
            at: now(),
            path: path.into(),
            line,
            end,
            level,
            title: title.into(),
            why: text(why),
            fix: text(fix),
            state: State::Open,
            note: String::new(),
            about: None,
        });
        while self.chat.findings.len() > KEPT {
            let old = self.chat.findings.iter().position(|f| !f.open()).unwrap_or(0);
            self.chat.findings.remove(old);
        }
        self.rev += 1;
        self.touch();
        id
    }

    /// Files in which Trio itself found something that is still open.
    pub(crate) fn scanned_before(&self) -> Vec<String> {
        self.chat.findings.iter().filter(|f| f.seat == "trio" && f.open()).map(|f| f.path.clone()).collect()
    }

    /// What Trio finds by itself: `added` are the lines that came with this work, `whole` the files it found something in
    /// before, as they are now. Only a file without it says that it is fixed.
    pub(crate) fn scanned(&mut self, added: &BTreeMap<String, Shown>, whole: &BTreeMap<String, Vec<(u32, String)>>, forgiven: &[String]) {
        for (path, lines) in whole {
            let now = super::scan::scan(lines);
            for f in self.chat.findings.iter_mut().filter(|f| f.seat == "trio" && f.path == *path && f.open()) {
                match now.iter().find(|n| n.2 == f.title) {
                    Some(n) => (f.line, f.end, f.state) = (n.0, n.0, State::Open),
                    None => f.state = State::Fixed,
                }
            }
        }
        for (path, shown) in added {
            for (line, level, title, how) in super::scan::scan(&shown.added) {
                let known = |f: &Finding| f.path == *path && f.title == title && (f.open() || f.state == State::Dropped);
                if !self.chat.findings.iter().any(known) && !forgiven.iter().any(|l| l.starts_with(&format!("- `{path}`: {title}."))) {
                    self.found("trio", path, (line, line), level, [&title, "", &how]);
                }
            }
        }
    }
}

fn level(l: Option<&str>) -> Result<Level, String> {
    match l {
        Some("must") => Ok(Level::Must),
        Some("should") | None => Ok(Level::Should),
        Some("small") => Ok(Level::Small),
        Some(other) => Err(format!("{other:?} is not a level: must, should or small")),
    }
}

impl Hub {
    /// `what_changed`: what there is to review, for this seat.
    pub fn what_changed(&self, chat: &str, seat: &str, file: Option<&str>, all: bool) -> Result<String, String> {
        let s = scope::scope(self, chat, seat, all)?;
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let text = s.tell(&c, file)?;
        self.with(chat, |r| r.desks.get_mut(seat).map(|d| d.seen = Some(s.seen)));
        Ok(text)
    }

    /// `report_finding`.
    pub(crate) fn report(&self, chat: &str, seat: &str, said: &Said) -> Result<String, String> {
        let forgiven = rules::forgiven(&self.chat(chat).ok_or("That chat is gone")?.cwd);
        self.with(chat, |r| r.take(seat, said, &forgiven)).ok_or("That chat is gone")?
    }

    /// `judge_finding`: whether something found before is fixed now.
    pub fn judge(&self, chat: &str, seat: &str, id: &str, fixed: bool, note: &str) -> Result<String, String> {
        self.with(chat, |r| {
            if r.desks.get(seat).is_none_or(|d| d.seen.is_none()) {
                return Err("Look at the changes first, with `what_changed`.".to_string());
            }
            let who = r.chat.name(seat);
            let f = r.chat.findings.iter_mut().find(|f| f.id == id).ok_or_else(|| format!("There is no {id}"))?;
            if !f.open() {
                return Err(format!("{id} is settled already."));
            }
            f.state = if fixed { State::Fixed } else { State::Open };
            f.note = if note.trim().is_empty() { String::new() } else { short(&format!("{who}: {note}"), 300) };
            r.rev += 1;
            r.touch();
            Ok(format!("{id} is {}.", if fixed { "fixed" } else { "still open" }))
        })
        .ok_or("That chat is gone")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_however_it_is_written() {
        let files: BTreeMap<String, Shown> = [("src/a.rs".to_string(), Shown::default())].into();
        for p in ["src/a.rs", "./src/a.rs", "src\\a.rs", "C:\\work\\p\\src\\a.rs", "c:/work/p/src/a.rs", "`src/a.rs`"] {
            assert_eq!(known(&files, "C:\\work\\p", p).as_deref(), Some("src/a.rs"), "{p}");
        }
        for p in ["", "a.rs", "../src/a.rs", "é", "C:\\work\\p"] {
            assert_eq!(known(&files, "C:\\work\\p", p), None, "{p}");
        }
    }
}
