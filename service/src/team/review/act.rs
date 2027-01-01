//! What you do about a review: ask for one, have findings fixed, or say that something is not a problem.

use crate::team::choose;
use crate::team::desk::Note;
use crate::team::hub::Hub;
use crate::team::modes;
use crate::team::review::find::{Finding, State};
use crate::team::review::{reviews, rules};
use crate::team::room::Room;
use crate::team::store::{Change, LEAD, Trouble, short};
use crate::team::turn::finish::Review;
use std::collections::BTreeMap;
use std::sync::Arc;

const PLEASE: &str = "Review what changed.";

/// Whom a review goes to.
pub(crate) enum Who {
    Seat(String),
    /// Nobody here can: a new teammate, on one of these agents, the best first, and who wrote the work.
    New(Vec<String>, Vec<String>),
}

/// Whoever wrote it mends it, and the lead when that one is gone or may only read.
pub(crate) fn hands(r: &Room, wrote: Option<&str>) -> String {
    wrote.filter(|h| r.chat.seat(h).is_some_and(|s| s.mode != modes::READ)).unwrap_or(LEAD).into()
}

impl Room {
    fn reviewer(&self) -> Result<Who, String> {
        let work = self.unreviewed(false);
        if work.is_empty() {
            return Err(if self.chat.changes.is_empty() {
                "Nobody changed a file in this chat yet."
            } else {
                "Nothing changed since the last review."
            }
            .into());
        }
        Ok(self.reviewer_for(&work))
    }

    pub(crate) fn reviewer_for(&self, work: &[&Change]) -> Who {
        let wrote = |h: &str| work.iter().any(|c| c.seat == h);
        let by: Vec<&str> = work.iter().filter_map(|c| self.wrote_by(c)).collect();
        let here = || self.chat.seats.iter().filter(|s| reviews(&s.role) && !wrote(&s.handle));
        // Another maker's agent sees more than the one that wrote it.
        if let Some(s) = here().find(|s| !by.contains(&s.agent.as_str())).or_else(|| here().next()) {
            return Who::Seat(s.handle.clone());
        }
        let agents = self.chat.stand_ins.iter().chain(self.chat.seats.iter().map(|s| &s.agent));
        Who::New(agents.filter(|a| !by.contains(&a.as_str())).cloned().collect(), by.iter().map(|b| b.to_string()).collect())
    }

    /// The seat that should fix this: who wrote the file last, else the lead.
    fn author(&self, path: &str) -> String {
        let last = self.chat.changes.iter().rev().find(|c| c.seat != "you" && c.files.iter().any(|f| f.path == path)).map(|c| &c.seat);
        hands(self, last.map(String::as_str))
    }

    /// A reviewer's turn ended. What it saw needs no second look, and the card that waits says who it was.
    pub(crate) fn looked(&mut self, seat: &str, notes: &[Note], ok: bool, words: &str) {
        let Some(seen) = self.desks.get_mut(seat).and_then(|d| d.seen.take()).filter(|_| ok) else { return };
        // One that stopped without a word has reviewed nothing, whatever it says about its turn.
        if words.trim().is_empty() && self.found_now(seat).is_empty() {
            if notes.iter().any(|n| n.from.is_none()) {
                let text = format!("{} stopped without saying anything, so this is not reviewed.", self.chat.name(seat));
                self.alarm(&text, Trouble::failed(seat, PLEASE.into()));
            }
            return;
        }
        let by: Vec<String> = self.unreviewed(true).iter().filter_map(|c| self.wrote_by(c).map(str::to_string)).collect();
        for c in self.chat.changes.iter_mut().filter(|c| seen.had.contains(&c.id)) {
            c.reviewed = Some(seat.into());
        }
        if seen.about.is_some() {
            return;
        }
        let same = self.chat.seat(seat).is_some_and(|s| by.contains(&s.agent));
        let first = words.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        if self.loose_changes().is_empty()
            && let Some(f) = self.chat.finishes.last_mut().filter(|f| !f.accepted)
        {
            f.review = Some(Review { seat: seat.into(), words: short(first, 200), same });
        }
    }

    /// Told to fix something, this seat changed nothing. Then it is open again, with what the seat says about it.
    pub(crate) fn not_fixed(&mut self, seat: &str, notes: &[Note], words: &str) {
        let from = self.began(seat);
        if self.chat.changes.iter().rev().any(|c| c.seat == seat && c.at >= from) {
            return;
        }
        let who = self.chat.name(seat);
        let told = |f: &Finding| f.state == State::Sent && notes.iter().any(|n| n.text.contains(&format!("- {} (", f.id)));
        for f in self.chat.findings.iter_mut().filter(|f| told(f)) {
            (f.state, f.note) = (State::Open, short(&format!("{who} did not change it: {words}"), 300));
        }
    }

    /// When this seat's last turn began.
    pub(crate) fn began(&self, seat: &str) -> i64 {
        self.desks.get(seat).and_then(|d| d.lines.iter().rev().find(|l| l.kind == "start")).map_or(0, |l| l.at)
    }

    /// What this seat found in its last turn, for whoever asked it.
    pub(crate) fn found_now(&self, seat: &str) -> String {
        let from = self.began(seat);
        let all: Vec<String> =
            self.chat.open_findings().iter().filter(|f| f.seat == seat && f.at >= from).map(|f| f.line_for_agents()).collect();
        if all.is_empty() { String::new() } else { format!("\n\nFound:\n{}", all.join("\n")) }
    }
}

/// Another maker's agent that is ready on this computer.
pub(crate) fn another(first: &[String], by: &[String]) -> Option<String> {
    // The same program can be there twice, yours from Air and the registry's: that is no second opinion.
    let maker = |k: &str| choose::name(k).to_lowercase().split_whitespace().next().unwrap_or_default().to_string();
    let not: Vec<String> = by.iter().map(|b| maker(b)).collect();
    let all: Vec<String> = choose::agents().into_iter().filter(|a| a.ready && a.here).map(|a| a.key).collect();
    first.iter().filter(|k| all.contains(k)).chain(&all).find(|k| !not.contains(&maker(k))).cloned()
}

impl Hub {
    /// You want the work reviewed. Without a reviewer in the team one joins, on another maker's agent if there is one.
    pub fn have_reviewed(self: &Arc<Self>, chat: &str) -> Result<String, String> {
        let who = self.with(chat, |r| r.reviewer()).ok_or("That chat is gone")??;
        let seat = match who {
            Who::Seat(h) => h,
            Who::New(agents, by) => self.add(chat, "Reviewer", another(&agents, &by).as_deref(), None, None, Some(modes::READ))?,
        };
        if self.with(chat, |r| r.desks.get(&seat).is_some_and(|d| d.working || !d.queue.is_empty())) == Some(true) {
            return Err("A review is under way already.".into());
        }
        self.say(chat, PLEASE, Some(&seat))
    }

    /// Have these findings fixed, each by who wrote the file.
    pub fn fix(self: &Arc<Self>, chat: &str, ids: &[String]) -> Result<(), String> {
        let work = self
            .with(chat, |r| {
                let some: Vec<Finding> =
                    r.chat.open_findings().into_iter().filter(|f| ids.contains(&f.id) && f.state == State::Open).cloned().collect();
                let mut work: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for f in &some {
                    work.entry(r.author(&f.path)).or_default().push(f.line_for_agents());
                }
                // Now, so that a second click does not send them twice.
                r.chat.findings.iter_mut().filter(|f| some.iter().any(|s| s.id == f.id)).for_each(|f| f.state = State::Sent);
                r.rev += 1;
                r.touch();
                work
            })
            .ok_or("That chat is gone")?;
        if work.is_empty() {
            return Err("There is nothing left to fix here.".into());
        }
        for (seat, all) in work {
            let text = format!("Fix what the review found, and only that. If one of them is wrong, say why instead.\n{}", all.join("\n"));
            self.say(chat, &text, Some(&seat))?;
        }
        Ok(())
    }

    /// Not a problem, and not to be reported again in this project.
    pub fn forgive(&self, chat: &str, id: &str, why: &str) -> Result<(), String> {
        let (cwd, f) = self
            .with(chat, |r| {
                let f = r.chat.findings.iter_mut().find(|f| f.id == id && f.open()).ok_or("That is settled already")?;
                (f.state, f.note) = (State::Dropped, short(why, 300));
                let f = f.clone();
                r.rev += 1;
                r.touch();
                Ok::<_, String>((r.chat.cwd.clone(), f))
            })
            .ok_or("That chat is gone")??;
        rules::forgive(&cwd, &f.path, &f.title, why)
    }
}
