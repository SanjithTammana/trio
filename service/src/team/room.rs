//! One chat while it is open: who works, what waits, and what is written down about it.

use crate::team::seat::Agent;
use crate::team::store::{self, Chat, End, LEAD, Line, Say, Task, Trouble, clip, now, short};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

/// Something waiting for a seat: from the person (None) or a teammate, and the task it is listed as.
pub(crate) struct Note {
    pub(crate) from: Option<String>,
    pub(crate) text: String,
    /// True when the sender gave work and expects the result back.
    pub(crate) work: bool,
    pub(crate) task: String,
    /// The message of the person it came from.
    pub(crate) say: Option<String>,
}

#[derive(Default)]
pub(crate) struct Desk {
    pub(crate) agent: Option<Arc<dyn Agent>>,
    /// Its session has not been told yet who it is.
    pub(crate) unbriefed: bool,
    /// Its mode was changed while it worked: start it anew for the next turn.
    pub(crate) renew: bool,
    pub(crate) queue: VecDeque<Note>,
    pub(crate) working: bool,
    /// This turn began with leave to change files.
    pub(crate) writes: bool,
    /// It is in a copy of its own (`saved/side`).
    pub(crate) apart: bool,
    pub(crate) stopping: bool,
    /// Its turn was ended only so that it reads something else first.
    pub(crate) redirected: bool,
    pub(crate) lines: Vec<Line>,
    pub(crate) used: Option<Instant>,
    /// Out of usage until then (epoch seconds); what waits for it is kept.
    pub(crate) out: Option<i64>,
    /// How this turn goes: failures that repeat, and whether the person was told.
    pub(crate) trouble: crate::agents::trouble::Trouble,
    /// What steps of this turn really are, by id, where their line does not say it all: nobody says yes to
    /// half a command, or to a nicer name for one. True when it is the command itself.
    pub(crate) full: HashMap<String, (bool, String)>,
    /// Steps of this turn that run in another folder than the team's.
    pub(crate) away: BTreeSet<String>,
    /// The files steps of this turn name, by id.
    pub(crate) files: HashMap<String, BTreeSet<String>>,
    pub(crate) told: bool,
    /// Results in a row it gave without having done anything.
    pub(crate) talk: u32,
    /// Its agent just took over by itself and has not finished a turn yet.
    pub(crate) stands: bool,
    /// The files as they were when this turn began, while it may change them.
    pub(crate) mark: Option<String>,
    /// What it was shown to review in this turn.
    pub(crate) seen: Option<crate::team::review::scope::Seen>,
}

impl Desk {
    /// Its agent starts again before its next turn. The answer is one to end now.
    pub(crate) fn start_anew(&mut self) -> Option<Arc<dyn Agent>> {
        if self.working {
            self.renew = true;
            return None;
        }
        self.agent.take()
    }
}

type Open = (Option<Arc<dyn Agent>>, Value, Value, Value);

pub(crate) struct Room {
    pub(crate) chat: Chat,
    pub(crate) desks: HashMap<String, Desk>,
    pub(crate) rev: u64,
    /// Its lines are only on the disk (`rooms`), and when somebody last asked for it.
    pub(crate) asleep: bool,
    pub(crate) asked: Instant,
    pub(crate) alone: u32,
    /// Open questions: the agent and its request, and what allows and refuses it.
    pub(crate) open: HashMap<String, Open>,
    /// Turns that ended and are still being summed up.
    pub(crate) wrapping: u32,
    /// Seats whose copy is being put in order or taken away. Their next turn waits for that.
    pub(crate) tidying: BTreeSet<String>,
    pub(crate) checking: crate::team::check::Checking,
    pub(crate) dirty: bool,
    pub(crate) unsaved: BTreeSet<(String, u64)>,
}

impl Room {
    /// A new chat has no lines. Of one that was there before they are on the disk: it is asleep.
    pub(crate) fn new(chat: Chat, asleep: bool) -> Self {
        let desks = chat.seats.iter().map(|s| (s.handle.clone(), Desk::default())).collect();
        Self {
            chat,
            desks,
            rev: 0,
            asleep,
            asked: Instant::now(),
            alone: 0,
            open: HashMap::new(),
            wrapping: 0,
            tidying: BTreeSet::new(),
            checking: Default::default(),
            dirty: false,
            unsaved: BTreeSet::new(),
        }
    }

    /// Who else is changing files now, when `seat` may change some too: one writes at a time.
    pub(crate) fn writer(&self, seat: &str) -> Option<&str> {
        let writes = |s: &&store::Seat| s.mode != crate::team::modes::READ;
        self.chat.seat(seat).filter(writes)?;
        if self.apart(seat) {
            return None;
        }
        self.chat
            .seats
            .iter()
            .filter(writes)
            .map(|s| s.handle.as_str())
            .find(|h| *h != seat && self.desks.get(*h).is_some_and(|d| d.working && !d.apart))
            // It began before it was set to only read or taken off the team, and may still be at it.
            .or_else(|| self.desks.iter().find(|(h, d)| *h != seat && d.working && d.writes && !d.apart).map(|(h, _)| h.as_str()))
    }

    /// Whether `from` can give `to` work, and who that is.
    pub(crate) fn may_give(&self, from: &str, to: &str) -> Result<String, String> {
        if from == to {
            return Err("That is you. Do it yourself, or pick a teammate.".into());
        }
        if self.chat.seat(from).is_none() {
            return Err("You are not on this team any more.".into());
        }
        if self.chat.mine {
            return Err("The person leads and gives out the work. Say in your last message what should be done next, and by whom.".into());
        }
        let s = self.chat.seat(to).ok_or_else(|| format!("There is no {to}. The team is:\n{}", self.team()))?;
        if self.chat.below(to).iter().any(|h| h == from) || to == LEAD {
            return Err(format!("{} gives you work, not the other way round. End your turn with your result: it is sent back.", s.name));
        }
        Ok(s.name.clone())
    }

    /// Seats with something to do, the one that waits longest first.
    pub(crate) fn waiting(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in self.chat.tasks.iter().filter(|t| t.started.is_none() && t.ended.is_none()) {
            if !out.contains(&t.seat) {
                out.push(t.seat.clone());
            }
        }
        out
    }

    pub(crate) fn settled(&self) -> bool {
        // Work kept for an agent that is out of usage is nothing to wait for now.
        self.desks.iter().all(|(h, d)| !d.working && (d.queue.is_empty() || d.out.is_some() || self.held(h)))
            && self.open.is_empty()
            && self.wrapping == 0
    }

    /// The person said that it begins nothing now.
    pub(crate) fn held(&self, seat: &str) -> bool {
        self.chat.seat(seat).is_some_and(|s| s.held)
    }

    pub(crate) fn touch(&mut self) {
        self.chat.updated = now();
        self.dirty = true;
    }

    pub(crate) fn line(&mut self, seat: &str, kind: &str, set: impl FnOnce(&mut Line)) {
        self.rev += 1;
        let rev = self.rev;
        if let Some(s) = self.chat.seat_mut(seat) {
            s.look = false;
        }
        let Some(d) = self.desks.get_mut(seat) else { return };
        let n = d.lines.last().map_or(0, |l| l.n) + 1;
        let mut l = Line {
            seat: seat.into(),
            n,
            rev,
            at: now(),
            kind: kind.into(),
            id: None,
            tool: None,
            text: String::new(),
            path: None,
            ok: None,
        };
        set(&mut l);
        l.text = clip(&l.text);
        d.lines.push(l);
        self.unsaved.insert((seat.into(), n));
        self.touch();
    }

    pub(crate) fn change(&mut self, seat: &str, at: usize, set: impl FnOnce(&mut Line)) {
        self.rev += 1;
        let rev = self.rev;
        if let Some(l) = self.desks.get_mut(seat).and_then(|d| d.lines.get_mut(at)) {
            set(l);
            l.rev = rev;
            let n = l.n;
            self.unsaved.insert((seat.into(), n));
        }
        self.touch();
    }

    pub(crate) fn say(&mut self, from: Option<&str>, to: Option<&str>, text: &str) -> String {
        let id = self.chat.id_for("m");
        self.rev += 1;
        self.chat.says.push(Say {
            id: id.clone(),
            at: now(),
            from: from.map(str::to_string),
            to: to.map(str::to_string),
            text: clip(text),
            alarm: false,
            trouble: None,
            about: None,
            back: false,
        });
        self.touch();
        id
    }

    /// A note from Trio that the person should hear about even when they look elsewhere.
    pub(crate) fn alarm(&mut self, text: &str, about: Trouble) {
        self.clear_trouble(|t| about.open && t.seat == about.seat);
        self.say(Some("trio"), None, text);
        if let Some(s) = self.chat.says.last_mut() {
            (s.alarm, s.trouble) = (true, Some(about));
        }
    }

    /// These troubles need nothing from the person any more.
    pub(crate) fn clear_trouble(&mut self, which: impl Fn(&Trouble) -> bool) {
        for t in self.chat.says.iter_mut().filter_map(|s| s.trouble.as_mut()).filter(|t| t.open && which(t)) {
            t.open = false;
        }
        self.rev += 1;
        self.touch();
    }

    pub(crate) fn queue(&mut self, seat: &str, from: Option<&str>, text: &str, work: bool) {
        let task = self.chat.id_for("t");
        let goal = match (from, work) {
            (Some(f), false) => format!("reads {}'s result", self.chat.name(f)),
            _ => short(text, 90),
        };
        self.chat.tasks.push(Task {
            id: task.clone(),
            seat: seat.into(),
            goal,
            queued: now(),
            started: None,
            ended: None,
            ok: None,
            how: None,
            yours: from.is_none(),
            far: None,
        });
        if let Some(d) = self.desks.get_mut(seat) {
            d.queue.push_back(Note { from: from.map(str::to_string), text: text.into(), work, task, say: None });
        }
        self.touch();
    }

    /// The seat's next turn starts, with these messages.
    pub(crate) fn begin(&mut self, seat: &str, notes: &[Note]) {
        let writes = self.chat.seat(seat).is_some_and(|s| s.mode != crate::team::modes::READ);
        self.clear_trouble(|t| t.seat.as_deref().is_none_or(|s| s == seat));
        let apart = self.apart(seat);
        let Some(d) = self.desks.get_mut(seat) else { return };
        (d.writes, d.apart) = (writes, apart);
        d.seen = None;
        (d.working, d.stopping, d.redirected, d.out, d.told) = (true, false, false, None, false);
        (d.trouble, d.full, d.away, d.files) = Default::default();
        // What it reads in one turn has one beginning.
        let at = now();
        for t in self.chat.tasks.iter_mut().filter(|t| notes.iter().any(|n| n.task == t.id)) {
            t.started = Some(at);
        }
        let text = notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>().join("\n\n");
        self.line(seat, "start", |l| l.text = text);
    }

    /// The person's latest request to the lead.
    pub(crate) fn request(&mut self, text: &str) {
        let own = own(text);
        if self.chat.request.is_empty() && self.chat.title == "New chat" {
            self.chat.title = short(own, 48);
        }
        self.chat.request = short(own, 300);
        // Without this, work that ended a moment ago would never be summed up.
        let owed = !self.loose_changes().is_empty();
        self.chat.since = if owed { self.chat.owed_since() } else { now() };
        // You lead and somebody still works: what you see of it over time goes on.
        if !self.chat.mine || self.desks.values().all(|d| !d.working) {
            self.chat.started = now();
        }
    }

    /// The text of the last message the seat wrote since line `from`.
    pub(crate) fn last_words(&self, seat: &str, from: usize) -> String {
        self.desks
            .get(seat)
            .and_then(|d| d.lines.get(from..)?.iter().rev().find(|l| l.kind == "text" && l.id.as_deref() != Some("trio")))
            .map(|l| l.text.trim().to_string())
            .unwrap_or_default()
    }

    pub(crate) fn end_tasks(&mut self, ids: &[String], how: End) {
        for t in self.chat.tasks.iter_mut().filter(|t| ids.contains(&t.id) && t.ended.is_none()) {
            t.ended = Some(now());
            (t.ok, t.how) = (Some(how == End::Done), Some(how));
        }
        self.steps_ended(ids, how);
        self.rev += 1;
        self.touch();
    }

    pub(crate) fn answer(&mut self, ask: &str, allow: Option<bool>) -> bool {
        let Some((agent, request, yes, no)) = self.open.remove(ask) else { return false };
        let option = match allow {
            Some(true) => yes,
            Some(false) => no,
            None => Value::Null,
        };
        // Trio's own questions (`ask_person`) have no agent to reply to.
        if let Some(agent) = agent {
            agent.reply(
                &request,
                if option.is_null() { json!({ "outcome": "cancelled" }) } else { json!({ "outcome": "selected", "optionId": option }) },
            );
        }
        let ok = allow == Some(true);
        let mut seat = String::new();
        if let Some(a) = self.chat.asks.iter_mut().find(|a| a.id == ask) {
            a.answered = Some(now());
            a.allowed = Some(ok);
            seat = a.seat.clone();
        }
        self.line(&seat, "answer", |l| {
            l.id = Some(ask.into());
            l.ok = Some(ok);
        });
        true
    }

    /// End what a seat does right now, and its questions.
    pub(crate) fn end_turn(&mut self, seat: &str) {
        for a in self.chat.asks.iter().filter(|a| a.seat == seat && a.answered.is_none()).map(|a| a.id.clone()).collect::<Vec<_>>() {
            self.answer(&a, None);
        }
        let session = self.chat.seat(seat).and_then(|s| s.session.clone());
        let Some(d) = self.desks.get_mut(seat) else { return };
        d.redirected = false;
        if d.working {
            d.stopping = true;
            if let (Some(a), Some(s)) = (&d.agent, session) {
                a.cancel(&s);
            }
        }
    }

    /// Stop one seat: its turn, its questions, and what waits for it.
    pub(crate) fn halt(&mut self, seat: &str) {
        self.end_turn(seat);
        let Some(d) = self.desks.get_mut(seat) else { return };
        let waiting: Vec<String> = d.queue.drain(..).map(|n| n.task).collect();
        self.end_tasks(&waiting, End::Stopped);
        self.clear_trouble(|t| t.seat.as_deref() == Some(seat));
    }
}

/// Your own words in a message. What you attach or quote stands below them.
fn own(text: &str) -> &str {
    let first = text.trim().split("\n\n").next().unwrap_or("");
    first.split("\n```").next().unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_you_attach_is_no_title() {
        assert_eq!(own("Can it be empty?\n\na.py, line 1:\n```\nx\n```"), "Can it be empty?");
        assert_eq!(own("a.py, line 1:\n```\nx\n```"), "a.py, line 1:");
        assert_eq!(own("one\ntwo"), "one\ntwo");
        assert_eq!(own("  "), "");
    }
}
