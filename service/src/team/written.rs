//! Chats are written to the disk shortly after each change. What cannot be written is tried again, and the person hears of it.

use crate::team::hub::Hub;
use crate::team::seat::Agent;
use crate::team::store::{self, Chat, End, Line, now};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// An agent nobody needs is stopped after this. Each takes some 300 MB, and one that goes on in its session loses nothing.
const IDLE: Duration = Duration::from_secs(3 * 60);
/// One that cannot has forgotten all of it afterwards.
const IDLE_FORGETS: Duration = Duration::from_secs(15 * 60);

impl Hub {
    pub fn save(&self) {
        self.save_all();
    }

    /// The same. The answer is what could not be written: those are tried again on the next round.
    pub(crate) fn save_all(&self) -> Vec<(String, String)> {
        // First, so that an older state never lands on top of a newer one.
        let _writing = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let mut idle: Vec<Arc<dyn Agent>> = Vec::new();
        let work: Vec<(Chat, Vec<Line>)> = {
            let mut i = self.lock();
            idle.extend(
                i.rooms
                    .values_mut()
                    .flat_map(|r| r.desks.values_mut())
                    .filter(|d| {
                        !d.working
                            && d.queue.is_empty()
                            && d.agent.as_ref().is_some_and(|a| {
                                let most = if a.resumes() { IDLE } else { IDLE_FORGETS };
                                !a.watched() && d.used.is_some_and(|u| u.elapsed() > most)
                            })
                    })
                    .filter_map(|d| d.agent.take()),
            );
            i.rooms.rest();
            i.rooms
                .values_mut()
                .filter_map(|r| std::mem::take(&mut r.dirty).then_some(r))
                .map(|r| {
                    let lines = std::mem::take(&mut r.unsaved)
                        .into_iter()
                        .filter_map(|(s, n)| r.desks.get(&s)?.lines.iter().rev().find(|l| l.n == n).cloned())
                        .collect();
                    (r.chat.clone(), lines)
                })
                .collect()
        };
        // Ending one can take seconds, and nobody has to wait for that.
        std::thread::spawn(move || idle.iter().for_each(|a| a.stop()));
        let mut not = Vec::new();
        for (chat, lines) in work {
            if !self.lock().rooms.contains_key(&chat.id) {
                continue;
            }
            if let Err(e) = store::save(&chat, &lines) {
                eprintln!("trio team: {e}");
                // Try again on the next round instead of losing it.
                let mut i = self.lock();
                if let Some(r) = i.rooms.get_mut(&chat.id) {
                    r.dirty = true;
                    r.unsaved.extend(lines.into_iter().map(|l| (l.seat, l.n)));
                }
                not.push((chat.id, e));
            }
        }
        // The person hears of it, and when it is over.
        let now: HashMap<String, String> = not.iter().cloned().collect();
        let was = std::mem::replace(&mut *self.unsaved.lock().unwrap_or_else(|e| e.into_inner()), now);
        was.keys()
            .filter(|c| !not.iter().any(|n| n.0 == **c))
            .chain(not.iter().map(|n| &n.0).filter(|c| !was.contains_key(*c)))
            .for_each(|c| self.tell(c));
        not
    }
}

impl Chat {
    /// The service ended in the middle of something: nothing of it is under way any more.
    pub(crate) fn cut_short(&mut self) {
        let at = now();
        for t in self.tasks.iter_mut().filter(|t| t.ended.is_none()) {
            (t.ended, t.ok, t.how) = (Some(at), Some(false), Some(End::Stopped));
        }
        self.asks.iter_mut().filter(|a| a.answered.is_none()).for_each(|a| (a.answered, a.allowed) = (Some(at), Some(false)));
        self.cut_plans();
        self.cut_checks();
    }
}
