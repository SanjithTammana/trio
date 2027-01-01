//! The chats and who works in them: one record that every door reads and changes.
//!
//! A message goes to the lead unless it names somebody else. The lead (or anyone) can give work to
//! a teammate; when that teammate's turn ends, its last message goes back to whoever gave the work.
//! A chat has settled when nobody works and nothing is queued.

use crate::base::disk::{overlap, same_folder};
use crate::team::room::{Note, Room};
use crate::team::rooms::Rooms;
use crate::team::seat::Agent;
use crate::team::store::{self, Chat, End, Line, Trouble, now};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Results in a row from one teammate to the same giver with nothing done in between: they talk in circles.
pub(crate) const ONLY_TALK: u32 = 3;
/// The longest message a prompt carries whole. The middle of a longer one is left out: errors stand at the end.
pub(crate) const LONGEST: usize = 6000;
/// An agent nobody needs is stopped after this. Each takes some 300 MB, and one that goes on in its session loses nothing.
const IDLE: Duration = Duration::from_secs(3 * 60);
/// One that cannot has forgotten all of it afterwards.
const IDLE_FORGETS: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(crate) struct Inner {
    pub(crate) rooms: Rooms,
    ears: Vec<Sender<String>>,
    /// Agents out of usage, in any chat, and until when (epoch seconds). True: it could not start.
    pub(crate) out: HashMap<String, (i64, bool)>,
    /// Tool servers the editor handed to a chat (`mcp`).
    pub(crate) given: HashMap<String, Vec<serde_json::Value>>,
    /// Folders in which an undo, or work going into the project, changes files right now (`changes`).
    pub(crate) held: Vec<String>,
    /// Those of them in which the tests of a step run: nobody else can keep them meanwhile.
    pub(crate) tested: Vec<String>,
}

pub struct Hub {
    pub(crate) inner: Mutex<Inner>,
    pub(crate) turned: Condvar,
    /// Held while chats are written or taken away.
    pub(crate) saving: Mutex<()>,
}

/// What a door shows: the chat, the lines newer than it had, and the number to ask from next time.
pub struct Look {
    pub chat: Chat,
    pub lines: Vec<Line>,
    pub rev: u64,
    pub settled: bool,
    pub working: Vec<String>,
}

impl Hub {
    pub fn open() -> Arc<Self> {
        // What a crash left of the files Claude Code starts with (`claude`).
        let _ = store::home().map(|h| std::fs::remove_dir_all(h.join("claude")));
        let mut inner = Inner::default();
        let mut halves = Vec::new();
        for mut chat in store::load() {
            // The service ended in the middle of something: say so instead of showing it as working.
            let cut: Vec<String> = chat.tasks.iter().filter(|t| t.ended.is_none()).map(|t| t.seat.clone()).collect();
            let (at, id) = (now(), chat.id.clone());
            chat.tasks
                .iter_mut()
                .filter(|t| t.ended.is_none())
                .for_each(|t| (t.ended, t.ok, t.how) = (Some(at), Some(false), Some(End::Stopped)));
            chat.asks.iter_mut().filter(|a| a.answered.is_none()).for_each(|a| (a.answered, a.allowed) = (Some(at), Some(false)));
            chat.cut_plans();
            chat.cut_checks();
            halves.extend(chat.copies.keys().map(|h| (chat.id.clone(), h.clone())));
            inner.rooms.insert(Room::new(chat, true));
            if !cut.is_empty()
                && let Some(room) = inner.rooms.get_mut(&id)
            {
                let who: BTreeSet<String> = cut.iter().map(|h| room.chat.name(h)).collect();
                for h in cut.iter().collect::<HashSet<_>>() {
                    room.line(h, "end", |l| {
                        l.ok = Some(false);
                        l.text = "Interrupted: Trio stopped".into();
                    });
                }
                // What was kept for somebody went with the service.
                room.clear_trouble(|_| true);
                room.alarm(
                    &format!("Trio stopped while {} worked. Write to go on.", who.into_iter().collect::<Vec<_>>().join(", ")),
                    Trouble::paused(),
                );
            }
        }
        let hub = Arc::new(Self { inner: Mutex::new(inner), turned: Condvar::new(), saving: Mutex::new(()) });
        let h = hub.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(700));
                h.save();
                h.back();
            }
        });
        hub.after_a_start(halves);
        crate::team::stuck::watch(Arc::downgrade(&hub));
        let h = Arc::downgrade(&hub);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(300));
                let Some(h) = h.upgrade() else { return };
                if let Err(e) = h.clean(false) {
                    eprintln!("trio team: cleaning up: {e}");
                }
                // A copy that somebody still held when it should go.
                h.list(None).iter().filter(|c| !c.copies.is_empty()).for_each(|c| h.tidy(&c.id));
            }
        });
        hub
    }

    #[track_caller]
    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        let i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        crate::team::stuck::taken();
        i
    }

    /// Change one chat and tell every door about it.
    #[track_caller]
    pub(crate) fn with<T>(&self, chat: &str, f: impl FnOnce(&mut Room) -> T) -> Option<T> {
        let mut i = self.lock();
        let out = f(i.rooms.get_mut(chat)?);
        i.ears.retain(|e| e.send(chat.to_string()).is_ok());
        drop(i);
        self.turned.notify_all();
        Some(out)
    }

    /// The same, with the name and folder of every other chat in which somebody changes files now.
    #[track_caller]
    pub(crate) fn with_all<T>(&self, chat: &str, f: impl FnOnce(&mut Room, &[(String, String)], &[String]) -> T) -> Option<T> {
        let mut i = self.lock();
        let i = &mut *i;
        let others: Vec<(String, String)> = i
            .rooms
            .values()
            .filter(|r| r.chat.id != chat && r.writes_here())
            .map(|r| (r.chat.title.clone(), r.chat.place().to_string()))
            .collect();
        let out = f(i.rooms.get_mut(chat)?, &others, &i.held);
        i.ears.retain(|e| e.send(chat.to_string()).is_ok());
        self.turned.notify_all();
        Some(out)
    }

    pub(crate) fn tell(&self, chat: &str) {
        self.lock().ears.retain(|e| e.send(chat.to_string()).is_ok());
        self.turned.notify_all();
    }

    /// Hear the id of every chat that changes.
    pub fn listen(&self, to: Sender<String>) {
        self.lock().ears.push(to);
    }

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
        not
    }

    pub fn busy(&self) -> bool {
        let i = self.lock();
        !i.held.is_empty() || i.rooms.values().any(|r| !r.settled() || !r.tidying.is_empty())
    }

    /// The chats of a folder, or all of them, newest first.
    pub fn list(&self, cwd: Option<&str>) -> Vec<Chat> {
        let mut out: Vec<Chat> =
            self.lock().rooms.values().filter(|r| cwd.is_none_or(|c| same_folder(c, &r.chat.cwd))).map(|r| r.chat.clone()).collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.created));
        out
    }

    /// The chat with the lines newer than `after`.
    pub fn look(&self, chat: &str, after: u64) -> Option<Look> {
        self.lock().rooms.get(chat).map(|r| r.look(after))
    }

    /// The same, but a chat that sleeps goes on sleeping. Its lines are still to come then: `rev` stays what it was.
    pub fn glance(&self, chat: &str, after: u64) -> Option<Look> {
        self.lock().rooms.peek(chat).map(|r| if r.asleep { Look { rev: after, ..r.look(after) } } else { r.look(after) })
    }

    /// Start the seat's next turn if it is free and something waits for it.
    pub(crate) fn pump(self: &Arc<Self>, chat: &str, seat: &str) {
        let notes = self
            .with_all(chat, |r, others, held| {
                let d = r.desks.get(seat)?;
                if d.working
                    || d.queue.is_empty()
                    || d.out.is_some_and(|u| u > now() / 1000)
                    || r.writer(seat).is_some()
                    || r.held(seat)
                    || r.tidying.contains(seat)
                {
                    return None;
                }
                // In a copy of its own nobody is in its way.
                let writes = r.chat.seat(seat).is_some_and(|s| s.mode != crate::team::modes::READ) && !r.apart(seat);
                // The tests are to see the step as its author left it.
                if writes && !r.to_test().is_empty() {
                    return None;
                }
                // Tried again as soon as that is done.
                if writes && held.iter().any(|h| overlap(h, r.chat.place())) {
                    return None;
                }
                if writes && let Some(o) = others.iter().find(|o| overlap(&o.1, r.chat.place())) {
                    let note = format!("Waits for the chat \"{}\": it changes files in the same folder now.", o.0);
                    if r.chat.says.last().is_none_or(|s| s.text != note) {
                        r.say(Some("trio"), None, &note);
                    }
                    return None;
                }
                if r.desks.get(seat)?.queue.iter().any(|n| n.from.is_some()) && !r.may_go_on() {
                    return None;
                }
                let notes: Vec<Note> = r.desks.get_mut(seat)?.queue.drain(..).collect();
                r.begin(seat, &notes);
                Some(notes)
            })
            .flatten();
        if let Some(notes) = notes {
            self.run(chat, seat, notes);
        }
    }

    pub(crate) fn run(self: &Arc<Self>, chat: &str, seat: &str, notes: Vec<Note>) {
        let (hub, chat, seat) = (self.clone(), chat.to_string(), seat.to_string());
        std::thread::spawn(move || hub.turn(&chat, &seat, notes));
    }

    /// Somebody finished: whoever waits can go on.
    pub(crate) fn go_on(self: &Arc<Self>, chat: &str) {
        self.with(chat, |r| r.plans_on());
        self.prove(chat);
        // Again: a step whose tests were left out is through now.
        let next = self.with(chat, |r| {
            r.plans_on();
            r.waiting()
        });
        for h in next.unwrap_or_default() {
            self.pump(chat, &h);
        }
        // Another chat may have waited for this folder.
        let here = self.lock().rooms.peek(chat).map(|r| r.chat.place().to_string());
        self.go_on_at(here.as_deref());
    }

    /// Whoever waits for this folder can go on; without one, everybody.
    pub(crate) fn go_on_at(self: &Arc<Self>, here: Option<&str>) {
        let (test, next): (Vec<String>, Vec<(String, String)>) = {
            let i = self.lock();
            let all = || i.rooms.values().filter(|r| here.is_none_or(|h| overlap(h, r.chat.place())));
            (
                all().filter(|r| !r.to_test().is_empty() && !r.checking.on()).map(|r| r.chat.id.clone()).collect(),
                all().flat_map(|r| r.waiting().into_iter().map(|h| (r.chat.id.clone(), h))).collect(),
            )
        };
        // Before the others, who would change the files again.
        test.iter().for_each(|c| self.prove(c));
        next.iter().for_each(|(c, h)| self.pump(c, h));
    }

    /// Stop one seat, or the whole chat.
    pub fn stop(self: &Arc<Self>, chat: &str, seat: Option<&str>) {
        self.with(chat, |r| {
            for h in seat.map_or_else(|| r.desks.keys().cloned().collect(), |s| vec![s.to_string()]) {
                r.halt(&h);
            }
            if seat.is_none() {
                r.hold_plans();
                r.checking.stop();
            }
        });
        // What does not build on it goes on.
        if seat.is_some() {
            self.go_on(chat);
        }
        self.settle(chat);
        let _ = self.insist(chat);
    }

    /// An agent that does not end its turn when asked is ended.
    pub(crate) fn insist(self: &Arc<Self>, chat: &str) -> Result<(), String> {
        let stubborn = self
            .with(chat, |r| r.desks.values().filter(|d| d.stopping).filter_map(|d| d.agent.clone()).collect::<Vec<_>>())
            .unwrap_or_default();
        if stubborn.is_empty() {
            return Ok(());
        }
        let (hub, chat) = (self.clone(), chat.to_string());
        std::thread::spawn(move || {
            // Asked in the very moment its turn began, it may not have heard.
            std::thread::sleep(Duration::from_secs(1));
            hub.with(&chat, |r| {
                r.desks.iter().filter(|(_, d)| d.stopping).for_each(|(h, d)| {
                    r.chat.seat(h).and_then(|s| s.session.as_ref()).zip(d.agent.as_ref()).into_iter().for_each(|(s, a)| a.cancel_again(s))
                })
            });
            std::thread::sleep(Duration::from_secs(7));
            let still = hub.with(&chat, |r| {
                r.desks
                    .values()
                    .filter(|d| d.stopping)
                    .filter_map(|d| d.agent.clone())
                    .filter(|a| stubborn.iter().any(|s| Arc::ptr_eq(s, a)))
                    .collect::<Vec<_>>()
            });
            still.iter().flatten().for_each(|a| a.stop());
        });
        Ok(())
    }

    pub fn close(&self) {
        self.save();
        self.lock().rooms.values().for_each(|r| r.checking.stop());
        let all: Vec<_> = self.lock().rooms.values_mut().flat_map(|r| r.desks.values_mut()).filter_map(|d| d.agent.take()).collect();
        // At once: another service may be waiting for this one to end.
        std::thread::scope(|s| all.iter().for_each(|a| drop(s.spawn(|| a.stop()))));
    }
}
