//! The chats and who works in them: one record that every door reads and changes.
//!
//! A message goes to the lead unless it names somebody else. The lead (or anyone) can give work to
//! a teammate; when that teammate's turn ends, its last message goes back to whoever gave the work.
//! A chat has settled when nobody works and nothing is queued.

use super::room::{Note, Room};
use super::seat::Agent;
use super::store::{self, Ask, Chat, End, LEAD, Line, Trouble, Wants, now};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Results in a row from one teammate to the same giver with nothing done in between: they talk in circles.
pub(super) const ONLY_TALK: u32 = 3;
/// The longest message a prompt carries whole. The middle of a longer one is left out: errors stand at the end.
pub(super) const LONGEST: usize = 6000;
/// An agent nobody needs is stopped after this, and continued on its next message.
const IDLE: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(super) struct Inner {
    pub(super) rooms: BTreeMap<String, Room>,
    ears: Vec<Sender<String>>,
    /// Agents out of usage, in any chat, and until when (epoch seconds). True: it could not start.
    pub(super) out: HashMap<String, (i64, bool)>,
    /// Tool servers the editor handed to a chat (`mcp`).
    pub(super) given: HashMap<String, Vec<serde_json::Value>>,
    /// Folders in which an undo, or work going into the project, changes files right now (`changes`).
    pub(super) held: Vec<String>,
}

pub struct Hub {
    inner: Mutex<Inner>,
    turned: Condvar,
    /// Held while chats are written or taken away.
    pub(super) saving: Mutex<()>,
}

/// What a door shows: the chat, the lines newer than it had, and the number to ask from next time.
pub struct Look {
    pub chat: Chat,
    pub lines: Vec<Line>,
    pub rev: u64,
    pub settled: bool,
    pub working: Vec<String>,
}

pub fn same_folder(a: &str, b: &str) -> bool {
    let f = |s: &str| {
        let s = s.trim_start_matches(r"\\?\").replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    f(a) == f(b)
}

/// Whether work in one folder can touch the other: the same one, also through a link, or one inside the other.
pub(super) fn overlap(a: &str, b: &str) -> bool {
    let real = |s: &str| std::fs::canonicalize(s).ok();
    match (real(a), real(b)) {
        (Some(a), Some(b)) => a.starts_with(&b) || b.starts_with(&a),
        _ => same_folder(a, b),
    }
}

impl Hub {
    pub fn open() -> Arc<Self> {
        // What a crash left of the files Claude Code starts with (`claude`).
        let _ = store::home().map(|h| std::fs::remove_dir_all(h.join("claude")));
        let mut inner = Inner::default();
        for (mut chat, lines) in store::load() {
            // The service ended in the middle of something: say so instead of showing it as working.
            let cut: Vec<String> = chat.tasks.iter().filter(|t| t.ended.is_none()).map(|t| t.seat.clone()).collect();
            let at = now();
            chat.tasks
                .iter_mut()
                .filter(|t| t.ended.is_none())
                .for_each(|t| (t.ended, t.ok, t.how) = (Some(at), Some(false), Some(End::Stopped)));
            chat.asks.iter_mut().filter(|a| a.answered.is_none()).for_each(|a| (a.answered, a.allowed) = (Some(at), Some(false)));
            let mut room = Room::new(chat, lines);
            if !cut.is_empty() {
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
            inner.rooms.insert(room.chat.id.clone(), room);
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
        let h = Arc::downgrade(&hub);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(300));
                let Some(h) = h.upgrade() else { return };
                if let Err(e) = h.clean(false) {
                    eprintln!("trio team: cleaning up: {e}");
                }
            }
        });
        hub
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Change one chat and tell every door about it.
    pub(super) fn with<T>(&self, chat: &str, f: impl FnOnce(&mut Room) -> T) -> Option<T> {
        let mut i = self.lock();
        let out = f(i.rooms.get_mut(chat)?);
        i.ears.retain(|e| e.send(chat.to_string()).is_ok());
        drop(i);
        self.turned.notify_all();
        Some(out)
    }

    /// The same, with the name and folder of every other chat in which somebody changes files now.
    pub(super) fn with_all<T>(&self, chat: &str, f: impl FnOnce(&mut Room, &[(String, String)], &[String]) -> T) -> Option<T> {
        let mut i = self.lock();
        let i = &mut *i;
        let others: Vec<(String, String)> = i
            .rooms
            .values()
            .filter(|r| r.chat.id != chat && r.desks.values().any(|d| d.working && d.writes))
            .map(|r| (r.chat.title.clone(), r.chat.place().to_string()))
            .collect();
        let out = f(i.rooms.get_mut(chat)?, &others, &i.held);
        i.ears.retain(|e| e.send(chat.to_string()).is_ok());
        self.turned.notify_all();
        Some(out)
    }

    pub(super) fn tell(&self, chat: &str) {
        self.lock().ears.retain(|e| e.send(chat.to_string()).is_ok());
        self.turned.notify_all();
    }

    /// Hear the id of every chat that changes.
    pub fn listen(&self, to: Sender<String>) {
        self.lock().ears.push(to);
    }

    pub fn save(&self) {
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
                            && d.used.is_some_and(|u| u.elapsed() > IDLE)
                            && d.agent.as_ref().is_some_and(|a| !a.watched())
                    })
                    .filter_map(|d| d.agent.take()),
            );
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
            }
        }
    }

    pub fn busy(&self) -> bool {
        let i = self.lock();
        !i.held.is_empty() || i.rooms.values().any(|r| !r.settled())
    }

    /// The chats of a folder, or all of them, newest first.
    pub fn list(&self, cwd: Option<&str>) -> Vec<Chat> {
        let mut out: Vec<Chat> =
            self.lock().rooms.values().filter(|r| cwd.is_none_or(|c| same_folder(c, &r.chat.cwd))).map(|r| r.chat.clone()).collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.created));
        out
    }

    pub fn look(&self, chat: &str, after: u64) -> Option<Look> {
        let i = self.lock();
        let r = i.rooms.get(chat)?;
        let mut lines: Vec<Line> = r
            .chat
            .seats
            .iter()
            .filter_map(|s| r.desks.get(&s.handle))
            .flat_map(|d| d.lines.iter().filter(|l| l.rev > after).cloned())
            .collect();
        lines.sort_by_key(|l| l.rev);
        let working = r.chat.seats.iter().filter(|s| r.desks.get(&s.handle).is_some_and(|d| d.working)).map(|s| s.handle.clone()).collect();
        Some(Look { chat: r.chat.clone(), lines, rev: r.rev, settled: r.settled(), working })
    }

    /// Say something as the person. `to` is a handle; without one a leading `@handle` counts, else the lead.
    pub fn say(self: &Arc<Self>, chat: &str, text: &str, to: Option<&str>) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Nothing to send".into());
        }
        if let Some(done) = self.order(chat, text) {
            return done;
        }
        let (id, wake) = self
            .with(chat, |r| {
                let named = text.strip_prefix('@').and_then(|t| t.split(|c: char| !c.is_alphanumeric()).next()).map(str::to_lowercase);
                let everyone = to.is_none() && named.as_deref() == Some("all");
                let to = to.map(str::to_string).or(named).filter(|h| r.chat.seat(h).is_some()).unwrap_or_else(|| LEAD.into());
                if to == LEAD {
                    r.request(text);
                }
                r.afresh();
                let id = r.say(None, if everyone { None } else { Some(&to) }, text);
                let wake: Vec<String> = if everyone { r.chat.seats.iter().map(|s| s.handle.clone()).collect() } else { vec![to] };
                for h in &wake {
                    r.queue(h, None, text, false);
                    // You wrote to it: try it again even if it was out of usage.
                    if let Some(d) = r.desks.get_mut(h) {
                        d.out = None;
                    }
                }
                (id, wake)
            })
            .ok_or("That chat is gone")?;
        wake.iter().for_each(|h| self.pump(chat, h));
        Ok(id)
    }

    /// A teammate gives another one work.
    pub fn give(self: &Arc<Self>, chat: &str, from: &str, to: &str, text: &str) -> Result<String, String> {
        // Who may only read cannot have somebody else write for it, unless the person says so.
        let around = |r: &Room| {
            let reads = |h: &str| r.chat.seat(h).is_some_and(|s| s.mode == super::modes::READ);
            reads(from) && !reads(to)
        };
        let asks = self.with(chat, |r| r.may_give(from, to).map(|_| around(r))).ok_or("That chat is gone")??;
        if asks && !self.ask_person(chat, from, &format!("Give {to} work that can change files: {}", store::short(text, 300)))? {
            return Err("The person said no.".into());
        }
        let r = self
            .with(chat, |r| {
                // Again: the team may have changed while the person thought about it.
                let name = r.may_give(from, to)?;
                if !asks && around(r) {
                    return Err("You may only read now. Ask again.".to_string());
                }
                r.say(Some(from), Some(to), text);
                r.queue(to, Some(from), text, true);
                Ok(format!("{name} has it. End your turn when you have nothing else to do; the result comes to you as a new message."))
            })
            .ok_or("That chat is gone")??;
        self.pump(chat, to);
        Ok(r)
    }

    /// Start the seat's next turn if it is free and something waits for it.
    pub(super) fn pump(self: &Arc<Self>, chat: &str, seat: &str) {
        let notes = self
            .with_all(chat, |r, others, held| {
                let d = r.desks.get(seat)?;
                if d.working || d.queue.is_empty() || d.out.is_some_and(|u| u > now() / 1000) || r.writer(seat).is_some() {
                    return None;
                }
                let writes = r.chat.seat(seat).is_some_and(|s| s.mode != super::modes::READ);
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

    pub(super) fn run(self: &Arc<Self>, chat: &str, seat: &str, notes: Vec<Note>) {
        let (hub, chat, seat) = (self.clone(), chat.to_string(), seat.to_string());
        std::thread::spawn(move || hub.turn(&chat, &seat, notes));
    }

    /// Somebody finished: whoever waits can go on.
    pub(super) fn go_on(self: &Arc<Self>, chat: &str) {
        for h in self.with(chat, |r| r.waiting()).unwrap_or_default() {
            self.pump(chat, &h);
        }
        // Another chat may have waited for this folder.
        let here = self.lock().rooms.get(chat).map(|r| r.chat.place().to_string());
        self.go_on_at(here.as_deref());
    }

    /// Whoever waits for this folder can go on; without one, everybody.
    pub(super) fn go_on_at(self: &Arc<Self>, here: Option<&str>) {
        let next: Vec<(String, String)> = self
            .lock()
            .rooms
            .values()
            .filter(|r| here.is_none_or(|h| overlap(h, r.chat.place())))
            .flat_map(|r| r.waiting().into_iter().map(|h| (r.chat.id.clone(), h)))
            .collect();
        next.iter().for_each(|(c, h)| self.pump(c, h));
    }

    pub fn answer(&self, chat: &str, ask: &str, allow: bool) -> bool {
        self.with(chat, |r| r.answer(ask, Some(allow))).unwrap_or(false)
    }

    /// Put a question of Trio's own to the person, as `seat`, and wait for the answer.
    pub fn ask_person(&self, chat: &str, seat: &str, what: &str) -> Result<bool, String> {
        let id = self.put_question(chat, seat, what)?;
        self.answered(chat, &id)
    }

    pub(super) fn put_question(&self, chat: &str, seat: &str, what: &str) -> Result<String, String> {
        self.with(chat, |r| {
            r.chat.seat(seat)?;
            let id = r.chat.id_for("q");
            r.open.insert(id.clone(), (None, Value::Null, json!("yes"), json!("no")));
            r.chat.asks.push(Ask {
                id: id.clone(),
                seat: seat.into(),
                command: what.into(),
                at: now(),
                answered: None,
                allowed: None,
                wants: Wants::Team,
                lasting: false,
            });
            r.line(seat, "ask", |l| {
                l.id = Some(id.clone());
                l.text = what.into();
            });
            Some(id)
        })
        .flatten()
        .ok_or_else(|| "not in this chat".into())
    }

    /// Wait for the answer to a question.
    pub(super) fn answered(&self, chat: &str, id: &str) -> Result<bool, String> {
        let mut i = self.lock();
        loop {
            match i.rooms.get(chat).and_then(|r| r.chat.asks.iter().find(|a| a.id == id)) {
                None => return Err("That chat is gone".into()),
                Some(a) if a.answered.is_some() => return Ok(a.allowed == Some(true)),
                Some(_) => i = self.turned.wait(i).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }

    /// Stop one seat, or the whole chat.
    pub fn stop(self: &Arc<Self>, chat: &str, seat: Option<&str>) {
        let stubborn = self
            .with(chat, |r| {
                for h in seat.map_or_else(|| r.desks.keys().cloned().collect(), |s| vec![s.to_string()]) {
                    r.halt(&h);
                }
                r.desks.values().filter(|d| d.stopping).filter_map(|d| d.agent.clone()).collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if stubborn.is_empty() {
            return;
        }
        // An agent that does not end its turn when asked is ended.
        let (hub, chat) = (self.clone(), chat.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(8));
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
    }

    pub fn close(&self) {
        self.save();
        let all: Vec<_> = self.lock().rooms.values_mut().flat_map(|r| r.desks.values_mut()).filter_map(|d| d.agent.take()).collect();
        // At once: another service may be waiting for this one to end.
        std::thread::scope(|s| all.iter().for_each(|a| drop(s.spawn(|| a.stop()))));
    }
}
