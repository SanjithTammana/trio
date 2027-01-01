//! What turns change in the files, taking that back, and a chat's own copy of the project.
//!
//!   turn ──▶ change (before, after) ──▶ undo / redo, whole or by file
//!   copy ──▶ review ──▶ the person says yes ──▶ project      (never commits, merges or pushes)

use crate::team::hub::Hub;
use crate::team::modes;
use crate::team::room::Room;
use crate::team::saved::carry::Carried;
use crate::team::saved::snap::{File, Snap};
use crate::team::store::{Change, Chat, LEAD, now};
use crate::team::turn::guard::Guard;
use serde_json::{Value, json};
use std::sync::Arc;

/// One undo or apply at a time.
pub(crate) static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Files listed for one change. Undo still takes all of them back.
pub(crate) const LISTED: usize = 400;

pub(crate) fn count(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

pub(crate) fn all(files: &[File]) -> Vec<String> {
    files.iter().map(|f| f.path.clone()).collect()
}

pub(crate) fn same_lines(stuck: &[String], what: &str) -> String {
    let more = if stuck.len() > 5 { format!(" and {} more", stuck.len() - 5) } else { String::new() };
    format!(
        "Nothing was changed: the same lines were edited {what} in {}{more}.",
        stuck.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
    )
}

fn off(hub: &Hub, chat: &str, why: &str) {
    hub.with(chat, |r| {
        let note = format!("Undo is off in this chat: {why}.");
        if !r.chat.says.iter().any(|s| s.text == note) {
            r.say(Some("trio"), None, &note);
        }
    });
}

/// The folder as it was when a turn began.
pub(crate) enum Marks {
    Writes(Snap, String),
    Reads(Guard),
    None,
}

impl Marks {
    pub(crate) fn before(hub: &Hub, chat: &str, seat: &str) -> Self {
        let Some(c) = hub.chat(chat) else { return Self::None };
        // What is done in a copy of its own counts when it goes in (`side`).
        if hub.with(chat, |r| r.apart(seat)) == Some(true) {
            return Self::None;
        }
        if c.seat(seat).is_none_or(|s| s.mode == modes::READ) {
            return Guard::before(&c.cwd, c.place()).map_or(Self::None, Self::Reads);
        }
        match Snap::of(&c.cwd, c.place()).and_then(|s| s.save().map(|t| (s, t))) {
            Ok(m) => {
                hub.with(chat, |r| r.desks.get_mut(seat).map(|d| d.mark = Some(m.1.clone())));
                Self::Writes(m.0, m.1)
            }
            Err(why) => {
                off(hub, chat, &why);
                Self::None
            }
        }
    }

    pub(crate) fn after(self, hub: &Hub, chat: &str, seat: &str) {
        let (snap, before) = match self {
            Self::Writes(s, b) => (s, b),
            Self::Reads(g) => return g.after(hub, chat, seat),
            Self::None => return,
        };
        let found = snap.save().and_then(|t| snap.changed(&before, &t).map(|f| (t, f)));
        // The mark goes as the change comes: a review in between misses neither.
        hub.with(chat, |r| {
            if let Some(d) = r.desks.get_mut(seat) {
                d.mark = None;
            }
            if let Ok((after, files)) = &found
                && !files.is_empty()
            {
                r.unasked(seat);
                r.changed(seat, before, after.clone(), files.clone(), r.chat.copy.is_none());
            }
        });
        if let Err(why) = found {
            off(hub, chat, &why);
        }
    }
}

impl Room {
    pub(crate) fn changed(&mut self, seat: &str, before: String, after: String, mut files: Vec<File>, project: bool) {
        let total = files.len();
        files.truncate(LISTED);
        let agent = self.chat.seat(seat).map(|s| s.agent.clone()).unwrap_or_default();
        let id = self.chat.id_for("c");
        self.chat.changes.push(Change {
            id,
            seat: seat.into(),
            at: now(),
            project,
            before,
            after,
            files,
            undone: Vec::new(),
            total,
            agent,
            reviewed: None,
        });
        self.rev += 1;
        self.touch();
    }

    /// These files were taken back, and with them what was found there, unless another change still stands.
    fn gone(&mut self, paths: &[String]) {
        let still =
            |p: &String| self.chat.changes.iter().any(|c| c.seat != "you" && !c.undone.contains(p) && c.files.iter().any(|f| f.path == *p));
        let gone: Vec<String> = paths.iter().filter(|p| !still(p)).cloned().collect();
        self.chat.close_findings(|f| gone.contains(&f.path));
    }

    /// Which agent made a change, also when another one sits there now.
    pub(crate) fn wrote_by<'a>(&'a self, c: &'a Change) -> Option<&'a str> {
        Some(c.agent.as_str()).filter(|a| !a.is_empty()).or_else(|| self.chat.seat(&c.seat).map(|s| s.agent.as_str()))
    }

    /// Some agents call it asking and change files all the same. The person should know once.
    pub(crate) fn unasked(&mut self, seat: &str) {
        let Some(s) = self.chat.seat(seat).filter(|s| s.mode == modes::ASK) else { return };
        let since = self.chat.tasks.iter().filter(|t| t.seat == seat).filter_map(|t| t.started).max().unwrap_or(0);
        if self.chat.asks.iter().any(|a| a.seat == seat && a.at >= since) {
            return;
        }
        let note = format!(
            "{} changes files without asking first, though it is set to Ask. You can undo each turn, or let a chat work in its own copy.",
            s.provider
        );
        if !self.chat.says.iter().any(|s| s.text == note) {
            self.say(Some("trio"), None, &note);
        }
    }

    pub(crate) fn still(&self) -> Result<(), String> {
        let busy =
            self.chat.seats.iter().find(|s| self.desks.get(&s.handle).is_some_and(|d| d.working && (d.writes || s.mode != modes::READ)));
        if let Some(s) = busy {
            return Err(format!("{} is still working. Wait for it or stop it first.", s.name));
        }
        let copy = self.tidying.first();
        copy.map_or(Ok(()), |s| {
            Err(format!("The work from {}'s copy is still going into the project. Try again in a moment.", self.chat.name(s)))
        })
    }
}

/// While this lives, nobody begins to change files in that folder.
pub(crate) struct Held {
    hub: Arc<Hub>,
    place: String,
    /// Tests run in it: no undo and no work from a copy either.
    tests: bool,
}

impl Drop for Held {
    fn drop(&mut self) {
        {
            let mut i = self.hub.lock();
            let i = &mut *i;
            let leave = |all: &mut Vec<String>| all.iter().position(|h| *h == self.place).map(|n| all.swap_remove(n));
            leave(&mut i.held);
            if self.tests {
                leave(&mut i.tested);
            }
        }
        self.hub.go_on_at(Some(&self.place));
    }
}

impl Hub {
    /// Keep a folder for an undo or for putting work into it. Not while somebody changes files there.
    pub(crate) fn hold(self: &Arc<Self>, place: &str) -> Result<Held, String> {
        self.keep_for(place, false)
    }

    /// Keep it as it is while tests run there. Not while anybody else keeps it.
    pub(crate) fn hold_for_tests(self: &Arc<Self>, place: &str) -> Result<Held, String> {
        self.keep_for(place, true)
    }

    fn keep_for(self: &Arc<Self>, place: &str, tests: bool) -> Result<Held, String> {
        let mut i = self.lock();
        if i.tested.iter().chain(i.held.iter().filter(|_| tests)).any(|h| crate::base::disk::overlap(h, place)) {
            return Err("The tests of a step are running in this folder. Wait for them or stop them first.".into());
        }
        if let Some(r) = i.rooms.values().find(|r| r.writes_here() && crate::base::disk::overlap(r.chat.place(), place)) {
            return Err(format!("The chat \"{}\" is changing files in the same folder. Wait for it or stop it first.", r.chat.title));
        }
        i.held.push(place.into());
        if tests {
            i.tested.push(place.into());
        }
        drop(i);
        Ok(Held { hub: self.clone(), place: place.into(), tests })
    }

    pub(crate) fn chat(&self, chat: &str) -> Option<Chat> {
        self.lock().rooms.peek(chat).map(|r| r.chat.clone())
    }

    /// Take a turn's change back, or with `again` do it again. Without `paths`, all of it.
    pub fn undo(self: &Arc<Self>, chat: &str, id: &str, paths: Option<Vec<String>>, again: bool) -> Result<String, String> {
        self.when_tidy(chat);
        // Requests run side by side: pressed twice, the second sees what the first did.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let c = self.with(chat, |r| r.still().map(|()| r.chat.clone())).ok_or("That chat is gone")??;
        let ch = c.changes.iter().find(|x| x.id == id).ok_or("That change is gone")?;
        let place = if ch.project { &c.cwd } else { c.place() };
        let _held = self.hold(place)?;
        let snap = Snap::of(&c.cwd, place)?;
        let paths: Vec<String> = match paths {
            Some(p) => p,
            // What the change lists, and nothing else that lies between the two states. Only a list that was cut is looked up again.
            None => (if ch.cut() { all(&snap.changed(&ch.before, &ch.after)?) } else { all(&ch.files) })
                .into_iter()
                .filter(|p| ch.undone.contains(p) == again)
                .collect(),
        };
        let (from, to) = if again { (&ch.before, &ch.after) } else { (&ch.after, &ch.before) };
        if let Carried::Stuck(files) = snap.carry(from, to, &paths)? {
            return Err(same_lines(&files, "again since then"));
        }
        self.with(chat, |r| {
            let name = r.chat.name(&ch.seat);
            if let Some(x) = r.chat.changes.iter_mut().find(|x| x.id == id) {
                x.undone.retain(|p| !paths.contains(p));
                if !again {
                    x.undone.extend(paths.iter().cloned());
                }
            }
            if !again {
                r.gone(&paths);
            }
            r.issues_follow(id);
            // Said, so that the agents know too.
            let what = if again { "put back" } else { "took back" };
            let of = if ch.seat == "you" { "that went into the project".into() } else { format!("{name} changed") };
            r.say(
                Some("trio"),
                None,
                &format!(
                    "You {what} {} {of}: {}.",
                    count(paths.len()),
                    paths.iter().take(4).cloned().collect::<Vec<_>>().join(", ") + if paths.len() > 4 { ", …" } else { "" }
                ),
            );
        });
        Ok(count(paths.len()))
    }

    /// One file before and after a change, or in the project's last state and the copy (`id` "copy").
    pub fn sides(&self, chat: &str, id: &str, path: &str) -> Result<Value, String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let (snap, from, to) = match (id, &c.copy) {
            ("copy", Some(copy)) => {
                let s = Snap::of(&c.cwd, &copy.work)?;
                let now = s.save()?;
                (s, copy.base.clone(), now)
            }
            _ => {
                let (a, b) = c
                    .changes
                    .iter()
                    .find(|x| x.id == id)
                    .map(|x| (&x.before, &x.after))
                    .or_else(|| c.finishes.iter().find(|x| x.id == id).map(|x| (&x.before, &x.after)))
                    .ok_or("That change is gone")?;
                (Snap::of(&c.cwd, &c.cwd)?, a.clone(), b.clone())
            }
        };
        let text = |b: Option<Vec<u8>>| match b {
            None => Ok(Value::Null),
            Some(b) if b.contains(&0) => Err(format!("{path} is not text")),
            Some(b) => Ok(json!(String::from_utf8_lossy(&b))),
        };
        Ok(json!({ "before": text(snap.file(&from, path)?)?, "after": text(snap.file(&to, path)?)? }))
    }

    /// What the person can type instead of clicking, e.g. on a phone: `/changes`, `/undo`, `/review`, `/test`, `/go`, `/hold`, `/resume`,
    /// `/issues`, `/github`, `/pr` and `/apply`.
    /// `/apply` only asks; the project changes when they answer yes.
    pub(crate) fn order(self: &Arc<Self>, chat: &str, text: &str) -> Option<Result<String, String>> {
        let what = match text {
            "/changes" | "/undo" | "/apply" | "/review" | "/go" | "/plan" | "/test" => text,
            "/hold" | "/resume" => text,
            t if ["/issue", "/issues", "/do", "/close", "/github", "/pr"].contains(&t.split_whitespace().next().unwrap_or("")) => text,
            t if ["/test ", "/hold ", "/resume "].iter().any(|o| t.starts_with(o)) => text,
            _ => return None,
        };
        let said = self.with(chat, |r| r.say(None, None, what))?;
        let list = |files: &[File]| {
            files
                .iter()
                .take(20)
                .map(|f| {
                    format!(
                        "- {} {}",
                        match f.how.as_str() {
                            "A" => "new",
                            "D" => "gone",
                            _ => "changed",
                        },
                        f.path
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let answer = match what {
            // It says itself whom it asked.
            "/review" => self.have_reviewed(chat).err().unwrap_or_default(),
            "/go" => self.go(chat, None).err().unwrap_or_default(),
            t if t.starts_with("/test") => self.test_order(chat, t[5..].trim()).err().unwrap_or_default(),
            t if t.starts_with("/hold") => self.wait_order(chat, t[5..].trim(), true),
            t if t.starts_with("/resume") => self.wait_order(chat, t[7..].trim(), false),
            t if ["/issue", "/do", "/close"].iter().any(|o| t.starts_with(o)) => self.issue_order(chat, t).unwrap_or_else(|e| e),
            t if ["/github", "/pr"].iter().any(|o| t.starts_with(o)) => self.github_order(chat, t).unwrap_or_else(|e| e),
            "/plan" => "Write what should be planned after `/plan`.".into(),
            "/undo" => {
                let last = self.chat(chat)?.changes.iter().rev().find(|c| c.stands()).map(|c| c.id.clone());
                match last {
                    None => "There is nothing to take back.".into(),
                    // It says itself what it did.
                    Some(id) => self.undo(chat, &id, None, false).err().unwrap_or_default(),
                }
            }
            "/changes" => match (self.review(chat), self.chat(chat)?.changes.last()) {
                (Ok((_, f)), _) if f.is_empty() => "The copy has nothing your project does not have.".into(),
                (Ok((_, f)), _) => format!("{} in the copy, not in your project yet:\n{}", count(f.len()), list(&f)),
                (Err(_), Some(c)) => format!("The last change, by {}:\n{}", self.chat(chat)?.name(&c.seat), list(&c.files)),
                (Err(_), None) => "No files were changed in this chat.".into(),
            },
            _ => match self.review(chat) {
                Err(e) => e,
                Ok((_, f)) if f.is_empty() => "There is nothing new to put into your project.".into(),
                Ok((state, f)) => {
                    let (hub, chat, ask) =
                        (self.clone(), chat.to_string(), format!("Put {} into your project?\n{}", count(f.len()), list(&f)));
                    // Asked before this returns, so that nobody takes the chat for finished.
                    let id = match self.put_question(&chat, LEAD, &ask) {
                        Ok(id) => id,
                        Err(e) => return Some(Err(e)),
                    };
                    std::thread::spawn(move || {
                        let done = hub.answered(&chat, &id).and_then(|yes| if yes { hub.apply(&chat, &state).map(|_| ()) } else { Ok(()) });
                        if let Err(e) = done {
                            hub.with(&chat, |r| r.say(Some("trio"), None, &e));
                        }
                    });
                    String::new()
                }
            },
        };
        if !answer.is_empty() {
            self.with(chat, |r| r.say(Some("trio"), None, &answer));
        }
        Some(Ok(said))
    }
}
