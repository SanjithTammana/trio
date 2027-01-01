//! Several agents write at once: a teammate that may change files works in a copy of its own (`copy`), and what it
//! did goes into the team's folder at the end of its turn (`hand`). Here: who does, and when a copy comes and goes.

use crate::team::hub::Hub;
use crate::team::modes;
use crate::team::room::Room;
use crate::team::saved::copy;
use crate::team::saved::hand::Put;
use crate::team::saved::snap::Snap;
use crate::team::seat::Agent;
use crate::team::store::{Chat, Copy, LEAD, Trouble};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

impl Copy {
    /// The saved states it needs.
    pub(crate) fn states(&self) -> Vec<String> {
        let step = self.step.iter().flat_map(|s| [&s.from, &s.to, &s.base]);
        let owed = self.owed.iter().chain(self.step.iter().filter_map(|s| s.owed.as_ref()));
        owed.flat_map(|o| [&o.from, &o.to]).chain(step).chain([&self.base]).cloned().collect()
    }
}

impl Chat {
    /// Whether this seat's next turn is in a copy of its own.
    fn apart(&self, seat: &str) -> bool {
        self.side && seat != LEAD && self.seat(seat).is_some_and(|s| s.mode != modes::READ)
    }
}

impl Room {
    /// Whether this seat works in a copy of its own. A turn stays where it began.
    pub(crate) fn apart(&self, seat: &str) -> bool {
        self.desks.get(seat).filter(|d| d.working).map_or_else(|| self.chat.apart(seat), |d| d.apart)
    }

    /// The folder this seat works in.
    pub(crate) fn spot(&self, seat: &str) -> &str {
        let own = self.chat.copies.get(seat).filter(|_| self.apart(seat));
        own.map_or(self.chat.place(), |c| &c.work)
    }

    /// What it said, with the files it names where they are in the team's folder: its copy goes away.
    pub(crate) fn words_at_home(&self, seat: &str, text: &str) -> String {
        let (own, team) = (self.spot(seat), self.chat.place());
        if own == team {
            return text.into();
        }
        let one = crate::base::disk::one_case(own);
        // As Windows writes it, as links do, and as code does.
        let ways: [fn(&str) -> String; 3] = [|s| s.replace('/', "\\"), |s| s.replace('\\', "/"), |s| s.replace(['/', '\\'], "\\\\")];
        let names = crate::base::disk::names(own);
        names
            .iter()
            .flat_map(|own| ways.iter().map(move |way| (way(own), way(team))))
            .fold(text.to_string(), |t, (own, team)| path_in(&t, &own, &team, one))
    }

    /// Whether somebody changes files in the team's folder itself now.
    pub(crate) fn writes_here(&self) -> bool {
        self.desks.values().any(|d| d.working && d.writes && !d.apart)
    }
}

impl Hub {
    /// Whether teammates who change files each do it in a copy of their own. Whoever works finishes where they are.
    pub fn side_by_side(self: &Arc<Self>, chat: &str, on: bool) -> Result<(), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        if c.side == on {
            return Ok(());
        }
        if on {
            copy::possible(&c.cwd)?;
        }
        let ended = self.with(chat, |r| {
            r.chat.side = on;
            let text = if on {
                "Teammates write side by side now: each has a copy of the project, and what it did goes in when its turn ends."
            } else {
                "One agent writes at a time again."
            };
            r.say(Some("trio"), None, text);
            r.move_out()
        });
        // Gone before their copies are looked at.
        for (seat, a) in ended.into_iter().flatten() {
            a.stop();
            self.with(chat, |r| r.ending.remove(&seat));
        }
        // First: what is in the copies goes in before anybody begins in the project itself.
        self.tidy(chat);
        self.go_on(chat);
        Ok(())
    }

    /// Copies nobody works in any more go, once what they have is in.
    pub(crate) fn tidy(self: &Arc<Self>, chat: &str) {
        let old = self.with(chat, |r| {
            let old: Vec<String> = r.chat.copies.keys().filter(|h| r.unused(h) && !r.tidying.contains(*h)).cloned().collect();
            // From here on the next turn of these seats waits.
            r.tidying.extend(old.iter().cloned());
            old
        });
        for seat in old.unwrap_or_default() {
            let (hub, chat) = (self.clone(), chat.to_string());
            std::thread::spawn(move || {
                hub.take_away(&chat, &seat);
                hub.with(&chat, |r| r.tidying.remove(&seat));
                hub.go_on(&chat);
            });
        }
    }

    fn take_away(self: &Arc<Self>, chat: &str, seat: &str) {
        let agent = self.with(chat, |r| r.desks.get_mut(seat).filter(|d| !d.working).and_then(|d| d.agent.take())).flatten();
        if let Some(a) = agent {
            a.stop();
        }
        let Ok((c, own)) = self.with_copy(chat, seat) else { return };
        let there = Path::new(&own.work).is_dir();
        if !own.owed.is_empty()
            || !matches!(if there { self.put_in(chat, seat) } else { self.mend(chat, seat).map(|()| Put::In) }, Ok(Put::In))
        {
            self.with(chat, |r| r.not_in(seat));
            return;
        }
        // Wanted again while its work went in.
        if self.with(chat, |r| r.unused(seat)) != Some(true) {
            return;
        }
        let gone = copy::discard_soon(&own).is_ok();
        let left = if gone { None } else { Snap::of(&c.cwd, &own.work).and_then(|s| s.save()).ok() };
        // One that did not go whole has no work of anybody in it, whatever is missing.
        let _ = self.on_copy(chat, seat, |c| *c = c.take().zip(left).map(|(c, base)| Copy { base, ..c }));
    }

    /// Work on its way out of a copy is in after a moment. What the person asked for waits for that, and is refused only if it takes long.
    pub(crate) fn when_tidy(&self, chat: &str) {
        for _ in 0..100 {
            if self.with(chat, |r| r.tidying.is_empty()) != Some(false) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Work in the seats' copies that is not in the folder: whose, and where.
    pub(crate) fn left_apart(&self, c: &Chat) -> Vec<(String, String)> {
        let has = |own: &Copy| {
            let s = Snap::of(&c.cwd, &own.work)?;
            Ok::<_, String>(own.step.is_some() || s.save()? != own.base)
        };
        // One that cannot be looked at counts, unless it is gone.
        let left = c.copies.iter().filter(|(_, o)| !o.owed.is_empty() || Path::new(&o.work).is_dir() && has(o).unwrap_or(true));
        left.map(|(h, o)| (c.name(h), o.work.clone())).collect()
    }

    /// After a start: what somebody had done when the service ended goes in, and what was half done is finished.
    pub(crate) fn after_a_start(self: &Arc<Self>, copies: Vec<(String, String)>) {
        for (chat, seat) in &copies {
            self.with(chat, |r| r.tidying.insert(seat.clone()));
        }
        let hub = self.clone();
        std::thread::spawn(move || {
            for (chat, seat) in copies {
                let there = hub.with_copy(&chat, &seat).is_ok_and(|(_, c)| Path::new(&c.work).is_dir());
                match if there { hub.put_in(&chat, &seat) } else { hub.mend(&chat, &seat).map(|()| Put::In) } {
                    Ok(Put::In) => {}
                    // It stays in the copy, and is the first thing in the seat's next turn.
                    Ok(Put::Stuck(_)) => drop(hub.with(&chat, |r| r.not_in(&seat))),
                    Err(e) => eprintln!("trio team: {seat}'s copy: {e}"),
                }
                hub.with(&chat, |r| r.tidying.remove(&seat));
                hub.tidy(&chat);
                hub.go_on(&chat);
            }
        });
    }
}

/// `text` with the folder `new` wherever it names `old` or something in it, and not a longer name that begins the same.
fn path_in(text: &str, old: &str, new: &str, one_case: bool) -> String {
    let same = |s: &str| if one_case { s.to_ascii_lowercase() } else { s.to_string() };
    let (low, old) = (same(text), same(old));
    let (mut out, mut from) = (String::new(), 0);
    while let Some(n) = low[from..].find(&old) {
        let (at, end) = (from + n, from + n + old.len());
        let whole = !text[end..].starts_with(|c: char| c.is_alphanumeric() || "-_".contains(c));
        out += &text[from..at];
        out += if whole { new } else { &text[at..end] };
        from = end;
    }
    out + &text[from..]
}

impl Room {
    fn unused(&self, seat: &str) -> bool {
        !self.desks.get(seat).is_some_and(|d| d.working) && !self.chat.apart(seat)
    }

    /// Who else changed these files lately.
    pub(super) fn others_at(&self, seat: &str, files: &[String]) -> String {
        let last = self.chat.changes.iter().rev().take(20).filter(|x| x.seat != seat && x.files.iter().any(|f| files.contains(&f.path)));
        let names: BTreeSet<String> = last.map(|x| if x.seat == "you" { "the person".into() } else { self.chat.name(&x.seat) }).collect();
        if names.is_empty() { "somebody else".into() } else { names.into_iter().collect::<Vec<_>>().join(" and ") }
    }

    pub(super) fn not_in(&mut self, seat: &str) {
        let at = self.chat.copies.get(seat).map(|c| c.work.clone()).unwrap_or_default();
        let note = format!(
            "{}'s last work touches lines others changed too, so not all of it is in the project. It is kept with its copy, {at}.",
            self.chat.name(seat)
        );
        if !self.chat.says.iter().any(|s| s.text == note) {
            self.alarm(&note, Trouble { open: false, ..Trouble::failed(seat, String::new()) });
        }
    }

    /// Agents that would go on in another folder than the seat works in from now on. The answer are those to end now.
    pub(crate) fn move_out(&mut self) -> Vec<(String, Arc<dyn Agent>)> {
        let wrong: Vec<String> = self
            .chat
            .seats
            .iter()
            .filter(|s| s.session.is_some() && s.home.is_some() != self.chat.apart(&s.handle))
            .map(|s| s.handle.clone())
            .collect();
        wrong.iter().filter_map(|h| self.start_anew(h)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::path_in;

    #[test]
    fn a_path_is_the_projects_and_longer_names_are_left_alone() {
        let f = |t: &str| path_in(t, "C:/c/m", "D:/p", true);
        assert_eq!(f("in C:/c/m/a.rs, C:/c/m and (C:/c/m)."), "in D:/p/a.rs, D:/p and (D:/p).");
        assert_eq!(f("C:/c/mine/a.rs C:/c/m-2 é C:/c/m/é"), "C:/c/mine/a.rs C:/c/m-2 é D:/p/é");
        assert_eq!(f("nothing"), "nothing");
        assert_eq!((f("c:/C/M/x"), path_in("c:/C/M/x", "C:/c/m", "D:/p", false)), ("D:/p/x".into(), "c:/C/M/x".into()));
    }
}
