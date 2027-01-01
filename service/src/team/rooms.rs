//! The chats that are open. What agents did in one that has been quiet for a while (`Desk::lines`) is only on the disk, and
//! read again when somebody asks for that chat. So memory holds what is in use, and not all there ever was.
//!
//! `get` and `get_mut` wake a chat: whoever has one that way sees all of it. `values` do not, and are for what is asked of
//! every chat: who works, in which folder, what waits.

use crate::team::hub::Look;
use crate::team::room::Room;
use crate::team::store::{self, Line};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// So long after somebody last asked for it, a chat in which nothing happens sleeps.
const QUIET: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct Rooms(BTreeMap<String, Room>);

impl Rooms {
    pub(crate) fn get_mut(&mut self, chat: &str) -> Option<&mut Room> {
        let r = self.0.get_mut(chat)?;
        r.asked = Instant::now();
        if r.asleep {
            // One that cannot be read now is left as it is. Without its lines, new ones would take the places of the old.
            r.wake(store::lines(chat).inspect_err(|e| eprintln!("trio team: {e}")).ok()?);
        }
        Some(r)
    }

    pub(crate) fn get(&mut self, chat: &str) -> Option<&Room> {
        self.get_mut(chat).map(|r| &*r)
    }

    /// What is known of a chat without its lines. It stays asleep.
    pub(crate) fn peek(&self, chat: &str) -> Option<&Room> {
        self.0.get(chat)
    }

    pub(crate) fn contains_key(&self, chat: &str) -> bool {
        self.0.contains_key(chat)
    }

    pub(crate) fn insert(&mut self, r: Room) {
        self.0.insert(r.chat.id.clone(), r);
    }

    pub(crate) fn remove(&mut self, chat: &str) -> Option<Room> {
        self.0.remove(chat)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &Room> {
        self.0.values()
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut Room> {
        self.0.values_mut()
    }

    /// Those that have been quiet go to sleep.
    pub(crate) fn rest(&mut self) {
        self.values_mut().filter(|r| r.asked.elapsed() > QUIET).for_each(Room::sleep);
    }
}

impl Room {
    pub(crate) fn look(&self, after: u64) -> Look {
        let mine = |h: &String| self.desks.get(h);
        let new = self.chat.seats.iter().filter_map(|s| mine(&s.handle)).flat_map(|d| d.lines.iter().filter(|l| l.rev > after).cloned());
        let mut lines: Vec<Line> = new.collect();
        lines.sort_by_key(|l| l.rev);
        let working = self.chat.seats.iter().map(|s| &s.handle).filter(|h| mine(h).is_some_and(|d| d.working)).cloned().collect();
        Look { chat: self.chat.clone(), lines, rev: self.rev, settled: self.settled(), working }
    }

    /// Everything it knows is on the disk, and nobody is about to add to it.
    fn sleep(&mut self) {
        let still = self.settled() && self.tidying.is_empty() && !self.checking.on() && !self.dirty && self.unsaved.is_empty();
        if self.asleep || !still || self.desks.values().any(|d| d.agent.is_some() || !d.queue.is_empty()) {
            return;
        }
        self.desks.values_mut().for_each(|d| d.lines = Vec::new());
        self.asleep = true;
    }

    /// All lines get the number the chat is at. A window that has seen everything asks for later ones and gets none; one that has
    /// not gets all of them, and none is missing.
    fn wake(&mut self, lines: Vec<Line>) {
        self.asleep = false;
        self.rev = self.rev.max(1);
        for mut l in lines {
            l.rev = self.rev;
            self.desks.entry(l.seat.clone()).or_default().lines.push(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap as Map;

    /// A chat with nobody but its lead.
    fn pretend() -> Room {
        let seat = json!({ "handle": "lead", "name": "Lead", "agent": "x", "provider": "X", "role": "", "mode": "ask" });
        let chat = json!({ "id": "c", "cwd": "/none", "title": "t", "request": "", "since": 0, "started": 0, "tasks": [], "says": [], "asks": [], "next": 0, "created": 0, "updated": 0, "seats": [seat] });
        Room::new(serde_json::from_value(chat).unwrap(), false)
    }

    /// What a window has of a chat, and what it does when it looks: `Hub::look`.
    #[derive(Default)]
    struct Window(u64, Map<(String, u64), String>);

    impl Window {
        fn look(&mut self, r: &Room) {
            let l = r.look(self.0);
            l.lines.into_iter().for_each(|l| drop(self.1.insert((l.seat, l.n), l.text)));
            self.0 = l.rev;
        }
    }

    #[test]
    fn a_window_misses_nothing_when_a_chat_slept() {
        // Every order of eight things that can happen: a new line, a changed one, sleep, and each of two windows looking.
        for order in 0..5u32.pow(8) {
            let mut r = pretend();
            let (mut disk, mut windows) = (Map::<u64, Line>::new(), [Window::default(), Window::default()]);
            for i in 0..8 {
                let what = order / 5u32.pow(i) % 5;
                if r.asleep && what != 2 {
                    r.wake(disk.values().cloned().collect());
                }
                match what {
                    0 => r.line("lead", "text", |l| l.text = i.to_string()),
                    1 if !r.desks["lead"].lines.is_empty() => r.change("lead", 0, |l| l.text = i.to_string()),
                    2 => {
                        // As `Hub::save` does it.
                        r.unsaved.clear();
                        r.dirty = false;
                        disk.extend(r.desks["lead"].lines.iter().map(|l| (l.n, l.clone())));
                        r.sleep();
                        assert!(r.asleep);
                    }
                    3 | 4 => windows[what as usize - 3].look(&r),
                    _ => {}
                }
            }
            if r.asleep {
                r.wake(disk.into_values().collect());
            }
            for w in &mut windows {
                w.look(&r);
                assert_eq!(w.1.values().collect::<Vec<_>>(), r.desks["lead"].lines.iter().map(|l| &l.text).collect::<Vec<_>>(), "{order}");
            }
        }
    }
}
