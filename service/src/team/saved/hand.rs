//! How the work of a seat goes from its own copy (`side`) into the team's folder, and what others did into the copy.
//!
//!   the folder ──▶ its copy, brought up to date ──▶ turn ──▶ the folder
//!                        ▲                            │ the same lines were changed there meanwhile
//!                        └── the folder's lines, and what it wanted there ◀──┘   (it puts that in again)
//!
//! `Copy::base` is the state of the copy up to which its work is in the folder: what the copy has beyond that is not in
//! yet. `Copy::owed` is work the folder's lines took the place of. Whatever changes files is a `Step`: what the folder or the
//! copy becomes, and what is true then. It is on the disk before the first file changes and goes when the last one has, with
//! what is true then, in one write. So work is neither lost nor counted twice, wherever the service ends (`proofs.md`).

use crate::team::hub::Hub;
use crate::team::saved::carry::Laid;
use crate::team::saved::changes::ONE;
use crate::team::saved::copy;
use crate::team::saved::snap::Snap;
use crate::team::store::{Chat, Copy, Owed, Step};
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
    /// Others changed the same lines. This is what the copy becomes then: the folder as it is, with the work that fits.
    Stuck(Step),
}

impl Hub {
    /// The seat's copy, made when it has none. None: it works in the team's folder.
    pub(crate) fn own_copy(self: &Arc<Self>, chat: &str, seat: &str) -> Result<Option<Copy>, String> {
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
        // Somebody deleted it by hand. What was on its way into the folder is not in it any more, and still gets there.
        if c.copies.contains_key(seat) {
            self.mend(chat, seat)?;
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
        if let Put::Stuck(step) = self.put_in(chat, seat)? {
            self.over_again(chat, seat, step)?;
            return self.owes(chat, seat);
        }
        let (c, own) = self.with_copy(chat, seat)?;
        let now = Snap::of(&c.cwd, c.place())?.save()?;
        if now != own.base {
            self.go_through(chat, seat, &Step { folder: false, from: own.base, to: now.clone(), base: now, owed: None })??;
        }
        self.owes(chat, seat)
    }

    /// After a turn: its work goes in. The answer is what the agent has to do again, if others were at the same lines.
    pub(crate) fn hand_in(self: &Arc<Self>, chat: &str, seat: &str) -> Result<Option<String>, String> {
        match self.put_in(chat, seat)? {
            // Also what it was not shown yet, because the person wrote in its own window.
            Put::In => self.owes(chat, seat),
            Put::Stuck(step) => {
                self.over_again(chat, seat, step)?;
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
            Ok(Put::Stuck(step)) => {
                let files = step.owed.map(|o| o.files).unwrap_or_default();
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
        // Another thread may have written it just now. If that failed, it is tried once more here, and this is the answer.
        self.save_all().into_iter().find(|n| n.0 == chat).map_or(Ok(()), |n| Err(n.1))
    }

    /// Do a step that was written down, for the first time or `again`. Who changes the team's folder has to hold it. Err inside: it
    /// did not go, and all is as before.
    fn lay(&self, chat: &str, seat: &str, step: &Step, again: bool) -> Result<Result<(), String>, String> {
        let (c, own) = self.with_copy(chat, seat)?;
        let snap = Snap::of(&c.cwd, if step.folder { c.place() } else { &own.work })?;
        let others = match snap.lay(&step.from, &step.to, again)? {
            Laid::Done(others) => others,
            Laid::Back(e) => {
                self.on_copy(chat, seat, |c| c.iter_mut().for_each(|c| c.step = None))?;
                return Ok(Err(e));
            }
            Laid::Broken(e) => return Err(e),
        };
        let mut new = if step.folder { snap.changed(&step.from, &step.to)? } else { Vec::new() };
        // Whether its part is in there nobody can tell any more. The agent looks.
        new.retain(|f| !others.contains(&f.path));
        let unsure = (step.folder && !others.is_empty()).then(|| Owed { from: step.from.clone(), to: step.to.clone(), files: others });
        // All at once, so that no work counts twice.
        self.with(chat, |r| {
            if let Some(c) = r.chat.copies.get_mut(seat) {
                (c.base, c.step) = (step.base.clone(), None);
                c.owed.extend(step.owed.iter().chain(&unsure).cloned());
            }
            r.touch();
            if !new.is_empty() {
                r.unasked(seat);
                let project = r.chat.copy.is_none();
                r.changed(seat, step.from.clone(), step.to.clone(), new, project);
            }
        });
        self.save();
        Ok(Ok(()))
    }

    fn go_through(&self, chat: &str, seat: &str, step: &Step) -> Result<Result<(), String>, String> {
        self.on_copy(chat, seat, |c| c.iter_mut().for_each(|c| c.step = Some(step.clone())))?;
        self.lay(chat, seat, step, false)
    }

    /// Do `f` while nobody else changes files in the team's folder, as often as it takes until it has an answer.
    fn in_folder<T>(self: &Arc<Self>, chat: &str, seat: &str, mut f: impl FnMut() -> Result<Option<T>, String>) -> Result<T, String> {
        for waited in 0u32.. {
            {
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                // Who deletes the chat now has to wait. Who did it before leaves nothing to put in.
                let (c, _) = self.with_copy(chat, seat)?;
                if let Ok(_held) = self.hold(c.place())
                    && let Some(t) = f()?
                {
                    return Ok(t);
                }
            }
            if waited == 5 {
                self.with(chat, |r| {
                    r.line(seat, "text", |l| {
                        l.id = Some("trio".into());
                        l.text = "Done. It waits until nobody else changes files in the project, then its work goes in.".into();
                    })
                });
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        unreachable!("it goes on until there is an answer")
    }

    /// Finish what was cut off.
    pub(super) fn mend(self: &Arc<Self>, chat: &str, seat: &str) -> Result<(), String> {
        let own = self.with_copy(chat, seat)?.1;
        match own.step.clone() {
            None => Ok(()),
            Some(s) if s.folder => self.in_folder(chat, seat, || self.lay(chat, seat, &s, true)?.map(Some)),
            // Somebody deleted the copy. There is nothing to finish in it.
            Some(s) if !Path::new(&own.work).is_dir() => self.on_copy(chat, seat, |c| {
                c.iter_mut().for_each(|c| (c.step, c.owed) = (None, c.owed.iter().chain(&s.owed).cloned().collect()))
            }),
            Some(s) => self.lay(chat, seat, &s, true)?,
        }
    }

    pub(super) fn put_in(self: &Arc<Self>, chat: &str, seat: &str) -> Result<Put, String> {
        self.mend(chat, seat)?;
        let (c, own) = self.with_copy(chat, seat)?;
        let mine = Snap::of(&c.cwd, &own.work)?;
        let done = mine.save()?;
        let files = mine.names(&own.base, &done)?;
        if files.is_empty() {
            return Ok(Put::In);
        }
        let folder = Snap::of(&c.cwd, c.place())?;
        let mut missed = 0;
        self.in_folder(chat, seat, || {
            let now = folder.save()?;
            let (to, stuck) = folder.merged(&now, &own.base, &done, &files)?;
            if !stuck.is_empty() {
                let owed = Some(Owed { from: own.base.clone(), to: done.clone(), files: stuck });
                return Ok(Some(Put::Stuck(Step { folder: false, from: done.clone(), to, base: now, owed })));
            }
            match self.go_through(chat, seat, &Step { folder: true, from: now, to, base: done.clone(), owed: None })? {
                Ok(()) => Ok(Some(Put::In)),
                // You may be saving the very file.
                Err(e) if missed >= 5 => Err(e),
                Err(_) => {
                    missed += 1;
                    Ok(None)
                }
            }
        })
    }

    /// Others changed the same lines: the copy takes the folder's version of those files and keeps the rest of its own work. What
    /// it wanted there it owes from now on, until it has put that in again.
    fn over_again(&self, chat: &str, seat: &str, step: Step) -> Result<(), String> {
        self.go_through(chat, seat, &step)??;
        let stuck = step.owed.map(|o| o.files).unwrap_or_default();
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
            wanted += &mine.diff(&o.from, &o.to, &o.files)?;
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
