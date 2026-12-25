//! What turns change in the files, taking that back, and a chat's own copy of the project.
//!
//!   turn ──▶ change (before, after) ──▶ undo / redo, whole or by file
//!   copy ──▶ review ──▶ the person says yes ──▶ project      (never commits, merges or pushes)

use super::hub::Hub;
use super::modes;
use super::room::Room;
use super::snap::{File, Snap};
use super::store::{Change, Chat, Copy, LEAD, now};
use crate::git::gitwatch::git_result;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// One undo or apply at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Files listed for one change. Undo still takes all of them back.
const LISTED: usize = 400;

fn count(n: usize) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

fn all(files: &[File]) -> Vec<String> {
    files.iter().map(|f| f.path.clone()).collect()
}

fn same_lines(stuck: &[String], what: &str) -> String {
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
pub(super) struct Marks(Option<(Snap, String)>);

impl Marks {
    pub(super) fn before(hub: &Hub, chat: &str, seat: &str) -> Self {
        let Some(c) = hub.chat(chat).filter(|c| c.seat(seat).is_some_and(|s| s.mode != modes::READ)) else { return Self(None) };
        match Snap::of(&c.cwd, c.place()).and_then(|s| s.save().map(|t| (s, t))) {
            Ok(m) => Self(Some(m)),
            Err(why) => {
                off(hub, chat, &why);
                Self(None)
            }
        }
    }

    pub(super) fn after(self, hub: &Hub, chat: &str, seat: &str) {
        let Some((snap, before)) = self.0 else { return };
        let (after, files) = match snap.save().and_then(|t| snap.changed(&before, &t).map(|f| (t, f))) {
            Ok(x) => x,
            Err(why) => return off(hub, chat, &why),
        };
        if !files.is_empty() {
            hub.with(chat, |r| {
                r.unasked(seat);
                r.changed(seat, before, after, files, r.chat.copy.is_none());
            });
        }
    }
}

impl Room {
    fn changed(&mut self, seat: &str, before: String, after: String, mut files: Vec<File>, project: bool) {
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
        });
        self.rev += 1;
        self.touch();
    }

    /// Which agent made a change, also when another one sits there now.
    pub(super) fn wrote_by<'a>(&'a self, c: &'a Change) -> Option<&'a str> {
        Some(c.agent.as_str()).filter(|a| !a.is_empty()).or_else(|| self.chat.seat(&c.seat).map(|s| s.agent.as_str()))
    }

    /// Some agents call it asking and change files all the same. The person should know once.
    fn unasked(&mut self, seat: &str) {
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

    pub(super) fn still(&self) -> Result<(), String> {
        let busy =
            self.chat.seats.iter().find(|s| self.desks.get(&s.handle).is_some_and(|d| d.working && (d.writes || s.mode != modes::READ)));
        busy.map_or(Ok(()), |s| Err(format!("{} is still working. Wait for it or stop it first.", s.name)))
    }
}

/// Cut a copy of the project for a chat: a Git worktree on a branch of its own, from the last commit.
pub(super) fn cut(cwd: &str, chat: &str) -> Result<(Copy, String), String> {
    let at = Path::new(cwd);
    let repo = git_result(at, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "A copy needs a Git project. Work in the project itself, or run `git init` first.")?;
    git_result(at, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "A copy starts from your last commit, and there is none yet.")?;
    let inside = git_result(at, &["rev-parse", "--show-prefix"])?;
    let short: String = chat.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    let name = Path::new(&repo).file_name().map_or("project".into(), |n| n.to_string_lossy().into_owned());
    let path = super::store::home()?.join("copies").join(&short).join(name);
    let w = crate::git::write::Worktree::ensure(Path::new(&repo), path, "team", &short, "HEAD", chat)?;
    let work = w.path.join(inside.trim_end_matches('/'));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let work = work.display().to_string().trim_end_matches(['/', '\\']).to_string();
    let base = Snap::of(cwd, &work)?.save()?;
    let open = git_result(at, &["status", "--porcelain"]).map_or(0, |s| s.lines().count());
    let mut note = "This chat works in its own copy, from your last commit. Your project changes only when you say so.".to_string();
    if open > 0 {
        note += &format!(" {} you have not committed {} not in it.", count(open), if open == 1 { "is" } else { "are" });
    }
    Ok((Copy { repo, path: w.path.display().to_string(), work, branch: w.branch, base }, note))
}

/// Take links out of a folder that is about to go, so that nothing behind one goes with it.
fn unlink(dir: &Path) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let kind = std::fs::symlink_metadata(&p)?.file_type();
        if kind.is_symlink() {
            std::fs::remove_dir(&p).or_else(|_| std::fs::remove_file(&p))?;
        } else if kind.is_dir() {
            unlink(&p)?;
        }
    }
    Ok(())
}

pub(super) fn discard(c: &Copy) -> Result<(), String> {
    let path = Path::new(&c.path);
    // Only ever a folder Trio made, where it makes them.
    if !path.starts_with(super::store::home()?.join("copies")) {
        return Err(format!("{} is not one of Trio's copies", c.path));
    }
    if path.exists() {
        unlink(path).map_err(|e| format!("The copy stays at {}: {e}", c.path))?;
        git_result(Path::new(&c.repo), &["worktree", "remove", "--force", &c.path])?;
    }
    // Its branch goes only when nothing on it would be lost.
    let _ = git_result(Path::new(&c.repo), &["branch", "-d", &c.branch]);
    let _ = path.parent().map(std::fs::remove_dir);
    Ok(())
}

/// While this lives, nobody begins to change files in that folder.
pub(super) struct Held {
    hub: Arc<Hub>,
    place: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        {
            let mut i = self.hub.lock();
            if let Some(n) = i.held.iter().position(|h| *h == self.place) {
                i.held.swap_remove(n);
            }
        }
        self.hub.go_on_at(Some(&self.place));
    }
}

impl Hub {
    /// Keep a folder for an undo or for putting work into it. Not while somebody changes files there.
    fn hold(self: &Arc<Self>, place: &str) -> Result<Held, String> {
        let mut i = self.lock();
        if let Some(r) =
            i.rooms.values().find(|r| r.desks.values().any(|d| d.working && d.writes) && super::hub::overlap(r.chat.place(), place))
        {
            return Err(format!("The chat \"{}\" is changing files in the same folder. Wait for it or stop it first.", r.chat.title));
        }
        i.held.push(place.into());
        drop(i);
        Ok(Held { hub: self.clone(), place: place.into() })
    }

    pub(super) fn chat(&self, chat: &str) -> Option<Chat> {
        self.lock().rooms.get(chat).map(|r| r.chat.clone())
    }

    /// Take a turn's change back, or with `again` do it again. Without `paths`, all of it.
    pub fn undo(self: &Arc<Self>, chat: &str, id: &str, paths: Option<Vec<String>>, again: bool) -> Result<String, String> {
        // Requests run side by side: pressed twice, the second sees what the first did.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let c = self.with(chat, |r| r.still().map(|()| r.chat.clone())).ok_or("That chat is gone")??;
        let ch = c.changes.iter().find(|x| x.id == id).ok_or("That change is gone")?;
        let place = if ch.project { &c.cwd } else { c.place() };
        let _held = self.hold(place)?;
        let snap = Snap::of(&c.cwd, place)?;
        let paths: Vec<String> = match paths {
            Some(p) => p,
            None => all(&snap.changed(&ch.before, &ch.after)?).into_iter().filter(|p| ch.undone.contains(p) == again).collect(),
        };
        let (from, to) = if again { (&ch.before, &ch.after) } else { (&ch.after, &ch.before) };
        let stuck = snap.carry(from, to, &paths)?;
        if !stuck.is_empty() {
            return Err(same_lines(&stuck, "again since then"));
        }
        self.with(chat, |r| {
            let name = r.chat.name(&ch.seat);
            if let Some(x) = r.chat.changes.iter_mut().find(|x| x.id == id) {
                x.undone.retain(|p| !paths.contains(p));
                if !again {
                    x.undone.extend(paths.iter().cloned());
                }
            }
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

    /// What the chat's copy has that the project does not.
    pub fn review(&self, chat: &str) -> Result<(String, Vec<File>), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let copy = c.copy.as_ref().ok_or("This chat works in your project itself: there is nothing to put into it.")?;
        let snap = Snap::of(&c.cwd, &copy.work)?;
        let state = snap.save()?;
        let files = snap.changed(&copy.base, &state)?;
        Ok((state, files))
    }

    /// Files in the copy that no review shows, because Git ignores them or they are too big.
    pub(super) fn unseen(&self, chat: &str) -> Result<Vec<String>, String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let copy = c.copy.as_ref().ok_or("no copy")?;
        Snap::of(&c.cwd, &copy.work)?.left_out()
    }

    /// Put the copy's work into the project. `state` is what the person looked at; anything else is refused.
    pub fn apply(self: &Arc<Self>, chat: &str, state: &str) -> Result<String, String> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        self.with(chat, |r| r.still()).ok_or("That chat is gone")??;
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let (_project, _copy) = (self.hold(&c.cwd)?, self.hold(c.place())?);
        let (have, files) = self.review(chat)?;
        if have != state {
            return Err("The copy changed after you looked at it. Look again first.".into());
        }
        if files.is_empty() {
            return Err("There is nothing new to put into your project.".into());
        }
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let copy = c.copy.as_ref().ok_or("This chat has no copy")?;
        let snap = Snap::of(&c.cwd, &c.cwd)?;
        let before = snap.save()?;
        let stuck = snap.carry(&copy.base, state, &all(&files))?;
        if !stuck.is_empty() {
            return Err(same_lines(&stuck, "in your project too"));
        }
        let after = snap.save()?;
        let done = snap.changed(&before, &after)?;
        self.with(chat, |r| {
            if let Some(x) = r.chat.copy.as_mut() {
                x.base = state.into();
            }
            r.chat.finishes.iter_mut().for_each(|f| f.accepted = true);
            if !done.is_empty() {
                r.changed("you", before, after, done, true);
            }
            r.say(Some("trio"), None, &format!("{} went into your project. Nothing was committed.", count(files.len())));
        });
        Ok(count(files.len()))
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

    /// What the person can type instead of clicking, e.g. on a phone: `/changes`, `/undo` and `/apply`.
    /// `/apply` only asks; the project changes when they answer yes.
    pub(super) fn order(self: &Arc<Self>, chat: &str, text: &str) -> Option<Result<String, String>> {
        let what = match text {
            "/changes" | "/undo" | "/apply" => text,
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
