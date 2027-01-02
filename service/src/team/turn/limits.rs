//! What holds a team back. An agent that runs out of usage: its messages are kept and run when its
//! usage is back, or as soon as another agent takes the seat. And what the person allows the team to
//! do by itself: so many turns, so many dollars. That pauses it between turns, never within one.

use crate::team::desk::Note;
use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::{End, Kind, Trouble, now};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::Instant;

/// What the team may do on its own after your last message.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Limit {
    pub turns: u32,
    /// None: no limit. Counts only what agents report; some report no price.
    pub dollars: Option<f64>,
}

impl Default for Limit {
    fn default() -> Self {
        Self { turns: 60, dollars: None }
    }
}

/// Dollars, as the agents report them.
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Cost {
    pub spent: f64,
    /// Spent up to your last message.
    pub before: f64,
}

impl Limit {
    fn over(&self, turns: u32, cost: &Cost) -> Option<String> {
        if turns > self.turns {
            return Some(format!(
                "The team took {} on its own, so I paused it. Write to go on.",
                if self.turns == 1 { "1 turn".into() } else { format!("{} turns", self.turns) }
            ));
        }
        let (max, spent) = (self.dollars?, cost.spent - cost.before);
        (spent >= max).then(|| {
            format!("The team spent ${spent:.2} since your last message (your limit is ${max:.2}), so I paused it. Write to go on.")
        })
    }
}

impl Room {
    /// One more turn that nobody but the team asked for. False: it waits for the person.
    pub(crate) fn may_go_on(&mut self) -> bool {
        self.alone += 1;
        let Some(why) = self.chat.limit.over(self.alone, &self.chat.cost) else { return true };
        let waiting: Vec<String> = self.desks.values_mut().flat_map(|d| d.queue.drain(..)).map(|n| n.task).collect();
        self.end_tasks(&waiting, End::Paused);
        self.alarm(&why, Trouble::paused());
        false
    }

    /// The person wrote: the team may go on from here.
    pub(crate) fn afresh(&mut self) {
        self.alone = 0;
        self.plans_afresh();
        self.clear_trouble(|t| t.kind == Kind::Paused);
        self.chat.cost.before = self.chat.cost.spent;
        self.desks.values_mut().for_each(|d| d.talk = 0);
    }

    /// An agent reports how full its memory is and what its session cost so far.
    pub(crate) fn usage(&mut self, seat: &str, u: &Value) {
        let Some(s) = self.chat.seat_mut(seat) else { return };
        if let (Some(used), Some(size)) = (u["used"].as_f64(), u["size"].as_f64().filter(|s| *s > 0.0)) {
            s.full = Some((used / size * 100.0).clamp(0.0, 100.0) as u8);
        }
        if let Some(now) =
            u["cost"]["amount"].as_f64().filter(|a| (0.0..=MOST).contains(a) && u["cost"]["currency"].as_str().is_none_or(|c| c == "USD"))
        {
            // A new session counts from nothing.
            let more = if now >= s.bill { now - s.bill } else { now };
            s.bill = now;
            self.chat.cost.spent += more;
        }
        self.rev += 1;
        self.touch();
    }

    /// The agent ran out of usage: keep its messages, for the next agent or for when it is back (`stand_in`).
    pub(crate) fn keep_for_later(&mut self, seat: &str, notes: &[Note], stop: &crate::agents::limits::Stop) -> bool {
        let Some(d) = self.desks.get_mut(seat).filter(|d| !d.stopping) else { return false };
        for n in notes.iter().rev() {
            d.queue.push_front(Note { from: n.from.clone(), text: n.text.clone(), work: n.work, task: n.task.clone(), say: n.say.clone() });
        }
        d.renew = false;
        (d.working, d.out, d.used) = (false, Some(stop.until.max(now() / 1000 + 30)), Some(Instant::now()));
        for t in self.chat.tasks.iter_mut().filter(|t| notes.iter().any(|n| n.task == t.id)) {
            t.started = None;
        }
        self.line(seat, "end", |l| {
            l.ok = Some(false);
            l.text = stop.reason.clone();
        });
        true
    }
}

/// Dollars no agent costs. A sum without end could not be saved, and the chat not be opened again.
const MOST: f64 = 1e6;

impl Hub {
    pub fn limit(&self, chat: &str, turns: Option<u64>, dollars: Option<f64>) -> Result<(), String> {
        let turns = turns.map_or(Limit::default().turns, |t| t.clamp(1, 1000) as u32);
        if dollars.is_some_and(|d| !d.is_finite() || d <= 0.0) {
            return Err("A limit in dollars is more than 0".into());
        }
        self.with(chat, |r| {
            r.chat.limit = Limit { turns, dollars };
            r.rev += 1;
            r.touch();
        })
        .ok_or_else(|| "That chat is gone".into())
    }

    /// Agents whose usage is back get what was kept for them.
    pub(crate) fn back(self: &Arc<Self>) {
        let due: Vec<(String, String)> = {
            let mut i = self.lock();
            i.rooms
                .values_mut()
                .flat_map(|r| {
                    let c = &r.chat.id;
                    r.desks
                        .iter_mut()
                        .filter(|(_, d)| d.out.is_some_and(|u| u <= now() / 1000))
                        .map(|(h, d)| {
                            d.out = None;
                            (c.clone(), h.clone())
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        due.iter().for_each(|(c, h)| self.pump(c, h));
    }
}
