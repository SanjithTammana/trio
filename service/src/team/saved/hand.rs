//! How the work of a seat goes from its own copy (`side`) into the team's folder, and what others did into the copy.
//!
//!   the folder ──▶ its copy, brought up to date ──▶ turn ──▶ the folder
//!                        ▲                            │ the same lines were changed there meanwhile
//!                        └── the folder's lines, and what it wanted there ◀──┘   (it puts that in again)
//!
//! `Copy::base` is the state of the copy up to which its work is in the folder: what the copy has beyond that is not in
//! yet. `Copy::owed` is work the folder's lines took the place of. `Copy::half` is a step that has begun. All three are on
//! the disk before a file changes, so work is neither lost nor counted twice when the service ends in between.

use crate::team::hub::Hub;
use crate::team::saved::changes::{ONE, all};
use crate::team::saved::copy;
use crate::team::saved::snap::Snap;
use crate::team::store::{Chat, Copy, Half, Owed};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How often an agent puts its work in again after others changed the same lines. Then the person is asked.
pub(crate) const AGAIN: usize = 2;
/// The longest change shown to it again.
const SHOWN: usize = 24_000;
/// Where a seat's own version of files lies that cannot be shown to it, beside its copy.
pub(crate) const MINE: &str = "mine";

/// How work goes from a copy into the folder.
pub(super) enum Put {
    /// All of it is in.
    In,
    /// Others changed the same lines of these files.
    Stuck(Vec<String>),
}

impl Hub {
    /// The seat's copy, made when it has none. None: it works in the team's folder.
    pub(crate) fn own_copy(&self, chat: &str, seat: &str) -> Result<Option<Copy>, String> {
        let c = loop {
            let c = self.with(chat, |r| if r.tidying.contains(seat) { Err(()) } else { Ok(r.apart(seat).then(|| r.chat.clone())) });
            if self.with(chat, |r| r.desks.get(seat).is_none_or(|d| d.stopping)) == Some(true) {
                return Err("Stopped".into());
            }
            match c.ok_or("That chat is gone")? {
                Ok(None) => return Ok(None),
                Ok(Some(c)) => break c,
                Err(()) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        if let Some(own) = c.copies.get(seat).filter(|o| Path::new(&o.work).is_dir()) {
            return Ok(Some(own.clone()));
        }
        let (own, _) = copy::cut(&c.cwd, chat, Some(seat))?;
        // One that somebody deleted by hand may still owe something.
        let kept =
            self.on_copy(chat, seat, |have| *have = Some(Copy { owed: have.take().map(|h| h.owed).unwrap_or_default(), ..own.clone() }));
        if let Err(e) = kept {
            // The chat went meanwhile.
            let _ = copy::discard_soon(&own);
            return Err(e);
        }
        Ok(Some(own))
    }

    /// Before a turn: what is left of the one before goes in, and the copy becomes what the folder is now. The answer is
    /// what the agent has to know about its earlier work.
    pub(crate) fn up_to_date(self: &Arc<Self>, chat: &str, seat: &str) -> Result<Option<String>, String> {
        if self.own_copy(chat, seat)?.is_none() {
            return Ok(None);
        }
        if let Put::Stuck(files) = self.put_in(chat, seat)? {
            self.over_again(chat, seat, &files)?;
            return self.owes(chat, seat);
        }
        let (c, own) = self.with_copy(chat, seat)?;
        let now = Snap::of(&c.cwd, c.place())?.save()?;
        if now != own.base {
            self.begin_half(chat, seat, Half::Up(now))?;
            self.mend(chat, seat)?;
        }
        self.owes(chat, seat)
    }

    /// After a turn: its work goes in. The answer is what the agent has to do again, if others were at the same lines.
    pub(crate) fn hand_in(self: &Arc<Self>, chat: &str, seat: &str) -> Result<Option<String>, String> {
        match self.put_in(chat, seat)? {
            // Also what it was not shown yet, because the person wrote in its own window.
            Put::In => self.owes(chat, seat),
            Put::Stuck(files) => {
                self.over_again(chat, seat, &files)?;
                self.owes(chat, seat)
            }
        }
    }

    /// It was shown what it owes. When that turn went through, what the copy has now is its answer.
    pub(crate) fn has_put_in_again(&self, chat: &str, seat: &str, why: &Result<String, String>) {
        let stopped = self.with(chat, |r| r.desks.get(seat).is_none_or(|d| d.stopping)) != Some(false);
        if !stopped && why.as_ref().is_ok_and(|w| w == "end_turn") {
            let _ = self.on_copy(chat, seat, |c| c.iter_mut().for_each(|c| c.owed.clear()));
        }
    }

    /// The end of a turn: what is not in yet goes in. If it cannot, the turn did not work out, and its work is kept.
    pub(crate) fn last_hand_in<T>(self: &Arc<Self>, chat: &str, seat: &str, result: Result<T, String>) -> Result<T, String> {
        let owed = |hub: &Self| hub.with_copy(chat, seat).map(|(_, c)| c.owed.into_iter().flat_map(|o| o.files).collect::<Vec<_>>());
        let why = match self.put_in(chat, seat) {
            Ok(Put::In) => match owed(self) {
                Ok(files) if !files.is_empty() => {
                    format!("Others changed the same lines in {}, and its part is not in again yet", files.join(", "))
                }
                _ => return result,
            },
            Ok(Put::Stuck(files)) => {
                format!("Others changed the same lines in {} again, so its work is not in the project yet", files.join(", "))
            }
            Err(e) => format!("Its work did not get into the project yet: {e}"),
        };
        self.with(chat, |r| {
            if r.desks.get(seat).is_some_and(|d| d.stopping) {
                r.not_in(seat);
            }
        });
        result.and(Err(format!("{why}. It is kept, and the first thing in its next turn.")))
    }

    pub(super) fn with_copy(&self, chat: &str, seat: &str) -> Result<(Chat, Copy), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let own = c.copies.get(seat).cloned().ok_or("Its copy is gone")?;
        Ok((c, own))
    }

    /// Change what is known of a seat's copy, on the disk too before this returns.
    pub(super) fn on_copy(&self, chat: &str, seat: &str, f: impl FnOnce(&mut Option<Copy>)) -> Result<(), String> {
        self.with(chat, |r| {
            let mut c = r.chat.copies.remove(seat);
            f(&mut c);
            c.into_iter().for_each(|c| drop(r.chat.copies.insert(seat.into(), c)));
            r.touch();
        })
        .ok_or("That chat is gone")?;
        self.save();
        Ok(())
    }

    fn begin_half(&self, chat: &str, seat: &str, half: Half) -> Result<(), String> {
        self.on_copy(chat, seat, |c| c.iter_mut().for_each(|c| c.half = Some(half.clone())))
    }

    /// Finish what was begun with the copy, or take it back. Work that was on its way into the folder is `put_in`'s.
    fn mend(&self, chat: &str, seat: &str) -> Result<(), String> {
        let (c, own) = self.with_copy(chat, seat)?;
        let (to, up) = match &own.half {
            Some(Half::Up(to)) => (to, true),
            Some(Half::Again(to)) => (to, false),
            _ => return Ok(()),
        };
        let mine = Snap::of(&c.cwd, &own.work)?;
        let state = replace(&mine, &mine.save()?, to, None)?;
        self.on_copy(chat, seat, |c| {
            c.iter_mut().for_each(|c| {
                c.half = None;
                if up {
                    c.base.clone_from(&state);
                }
            })
        })
    }

    pub(super) fn put_in(self: &Arc<Self>, chat: &str, seat: &str) -> Result<Put, String> {
        self.mend(chat, seat)?;
        let (c, own) = self.with_copy(chat, seat)?;
        let mine = Snap::of(&c.cwd, &own.work)?;
        let done = mine.save()?;
        let changed = mine.changed(&own.base, &done)?;
        let files = all(&changed);
        if files.is_empty() {
            if done != own.base || own.half.is_some() {
                self.on_copy(chat, seat, |c| c.iter_mut().for_each(|c| (c.base, c.half) = (done.clone(), None)))?;
            }
            return Ok(Put::In);
        }
        let folder = Snap::of(&c.cwd, c.place())?;
        // Trio ended while it went in: what was there before that is what an undo goes back to.
        let mut was = if let Some(Half::In(b)) = &own.half { Some(b.clone()) } else { None };
        let (mut waited, mut missed) = (0u32, 0);
        loop {
            {
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                if let Ok(_held) = self.hold(c.place()) {
                    // Who deletes the chat now has to wait. Who did it before leaves nothing to put in.
                    self.with_copy(chat, seat)?;
                    let now = folder.save()?;
                    let before = was.get_or_insert_with(|| now.clone()).clone();
                    self.begin_half(chat, seat, Half::In(before.clone()))?;
                    match folder.carry(&own.base, &done, &files) {
                        Ok(stuck) if stuck.is_empty() => {
                            // Nobody else changed anything: then the folder is now what the copy is, and Git need not look again.
                            let (after, mut new) = if before == own.base && now == before {
                                (done.clone(), changed)
                            } else {
                                let after = folder.save()?;
                                let new = folder.changed(&before, &after)?;
                                (after, new)
                            };
                            new.retain(|f| files.contains(&f.path));
                            // Both at once, so that no work counts twice.
                            self.with(chat, |r| {
                                r.chat.copies.get_mut(seat).into_iter().for_each(|c| (c.base, c.half) = (done.clone(), None));
                                r.touch();
                                if !new.is_empty() {
                                    r.unasked(seat);
                                    let project = r.chat.copy.is_none();
                                    r.changed(seat, before, after, new, project);
                                }
                            });
                            self.save();
                            return Ok(Put::In);
                        }
                        // It changed nothing.
                        Ok(stuck) => {
                            self.on_copy(chat, seat, |c| c.iter_mut().for_each(|c| c.half = None))?;
                            return Ok(Put::Stuck(stuck));
                        }
                        // You may be saving the very file. Some of it can be in: `half` still says so.
                        Err(e) if missed >= 5 => return Err(e),
                        Err(_) => missed += 1,
                    }
                }
            }
            if !self.lock().rooms.contains_key(chat) {
                return Err("That chat is gone".into());
            }
            if waited == 5 {
                self.with(chat, |r| {
                    r.line(seat, "text", |l| {
                        l.id = Some("trio".into());
                        l.text = "Done. It waits until nobody else changes files in the project, then its work goes in.".into();
                    })
                });
            }
            waited += 1;
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Others changed the same lines of `files`: the copy takes the folder's version of those and keeps the rest of its own
    /// work. What it wanted there it owes from now on, until it has put that in again.
    fn over_again(&self, chat: &str, seat: &str, files: &[String]) -> Result<(), String> {
        let (c, own) = self.with_copy(chat, seat)?;
        let mine = Snap::of(&c.cwd, &own.work)?;
        let done = mine.save()?;
        let now = Snap::of(&c.cwd, c.place())?.save()?;
        self.begin_half(chat, seat, Half::Again(done.clone()))?;
        let taken = theirs(&mine, &own.base, &done, &now, files);
        let stuck = match taken {
            Ok(s) => s,
            // As it was: all of its work is there, and can be tried again.
            Err(e) => return self.mend(chat, seat).and(Err(e)),
        };
        // From here on its work is what it has beyond the folder as it is now.
        let owed = Owed { from: own.base.clone(), to: done, files: stuck.clone() };
        self.on_copy(chat, seat, |c| {
            c.iter_mut().for_each(|c| {
                (c.base, c.half) = (now.clone(), None);
                c.owed.push(owed.clone());
            })
        })?;
        self.with(chat, |r| {
            let text = format!(
                "Meanwhile {} changed the same lines in {}. It puts its part in again.",
                r.others_at(seat, &stuck),
                stuck.join(", ")
            );
            r.line(seat, "text", |l| {
                l.id = Some("trio".into());
                l.text = text;
            })
        });
        Ok(())
    }

    /// What the agent is told about work of its own that others were in the way of.
    fn owes(&self, chat: &str, seat: &str) -> Result<Option<String>, String> {
        let (c, own) = self.with_copy(chat, seat)?;
        let mine = Snap::of(&c.cwd, &own.work)?;
        let mut files: Vec<String> = own.owed.iter().flat_map(|o| o.files.clone()).collect();
        files.sort();
        files.dedup();
        if files.is_empty() {
            return Ok(None);
        }
        let mut wanted = String::new();
        for o in &own.owed {
            wanted += &mine.text_of(&o.from, &o.to, &o.files)?;
        }
        // Too long to show, or not text: then its own version lies beside the copy.
        let mut whole = String::new();
        if wanted.len() > SHOWN || wanted.contains("\nBinary files ") {
            let at = Path::new(&own.path).parent().ok_or("no folder")?.join(MINE);
            for (p, text) in own.owed.iter().map(|o| mine.files(&o.to, &o.files)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten() {
                let to = at.join(p);
                to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&to, text)).map_err(|e| e.to_string())?;
            }
            whole = format!("Your whole version of what is not shown here is in {}.\n", at.display());
        }
        let who = self.with(chat, |r| r.others_at(seat, &files)).ok_or("That chat is gone")?;
        Ok(Some(format!(
            "While you worked, {who} changed the same lines in {}. Your copy has their version of {} now; the rest of your work is still there. \
             This is what you had changed there and what is missing now:\n```diff\n{}\n```\n{whole}Put it in again so that both changes work together, \
             and take nothing of theirs away. Then end with the result of your whole task, as you would have before.",
            files.join(", "),
            if files.len() == 1 { "that file" } else { "those files" },
            crate::base::text::prune_detail(&wanted, SHOWN)
        )))
    }
}

/// Make the copy what `to` says, in these files or in all. Nobody works in it.
fn replace(mine: &Snap, from: &str, to: &str, files: Option<&[String]>) -> Result<String, String> {
    let files = files.map_or_else(|| mine.changed(from, to).map(|f| all(&f)), |f| Ok(f.to_vec()))?;
    if files.is_empty() {
        return Ok(from.into());
    }
    let stuck = mine.carry(from, to, &files)?;
    if !stuck.is_empty() {
        return Err(format!("Its copy could not be brought up to date: {}", stuck.join(", ")));
    }
    mine.save()
}

/// Bring what others did into the copy: around its own work where that fits, and instead of it in `stuck` and wherever else
/// it does not. The answer is where.
fn theirs(mine: &Snap, base: &str, done: &str, now: &str, stuck: &[String]) -> Result<Vec<String>, String> {
    let new = all(&mine.changed(base, now)?);
    let mut stuck = stuck.to_vec();
    loop {
        let rest: Vec<String> = new.iter().filter(|p| !stuck.contains(p)).cloned().collect();
        let more = mine.carry(base, now, &rest)?;
        if more.is_empty() {
            break;
        }
        stuck.extend(more);
    }
    replace(mine, done, now, Some(&stuck))?;
    Ok(stuck)
}
