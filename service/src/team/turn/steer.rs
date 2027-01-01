//! What you do while an agent works: have it read what waits at once, take a message back, or say why not.

use crate::team::desk::Note;
use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::{End, short};
use std::sync::Arc;

impl Room {
    /// End this seat's turn, but not its work: what waits for it starts the next one. False when it does not work.
    fn redirect(&mut self, seat: &str) -> bool {
        if self.desks.get(seat).is_none_or(|d| !d.working || d.queue.is_empty()) {
            return false;
        }
        self.end_turn(seat);
        if let Some(d) = self.desks.get_mut(seat) {
            d.redirected = true;
        }
        true
    }

    /// What teammates gave this seat is still to be done after it was redirected, and they still wait for the result.
    pub(crate) fn still_owed(&mut self, seat: &str, notes: &[Note]) {
        const BEFORE: &str = "You were interrupted in this. Go on with it as far as it still holds:\n";
        for n in notes.iter().rev().filter(|n| n.work) {
            let text = format!("{BEFORE}{}", n.text.trim_start_matches(BEFORE));
            self.queue(seat, n.from.as_deref(), &text, true);
            let new = self.chat.tasks.last().map(|t| t.id.clone());
            self.step_goes_on(&n.task, new);
            if let Some(d) = self.desks.get_mut(seat) {
                d.queue.rotate_right(1);
            }
        }
    }

    /// Whether this command was allowed for good in this chat. Word for word: nothing that only looks like it.
    pub(crate) fn always(&self, command: &str) -> bool {
        self.chat.always.iter().any(|c| c == command)
    }
}

impl Hub {
    /// Have a seat read what waits for it now, and not when its turn is over.
    pub fn now(self: &Arc<Self>, chat: &str, seat: &str) -> Result<(), String> {
        let (went, held) = self
            .with(chat, |r| {
                let waits = r.desks.get(seat).is_some_and(|d| !d.queue.is_empty());
                // Now is now, also for one on hold.
                let held = waits && r.chat.seat_mut(seat).is_some_and(|s| std::mem::take(&mut s.held));
                (r.redirect(seat), held)
            })
            .ok_or("That chat is gone")?;
        if went {
            return self.insist(chat);
        }
        if held {
            self.go_on(chat);
            return Ok(());
        }
        Err("It has this already.".into())
    }

    /// Yes to this question, and to the very same command from now on in this chat.
    pub fn answer_always(&self, chat: &str, ask: &str) -> Result<bool, String> {
        self.with(chat, |r| {
            let a = r.chat.asks.iter().find(|a| a.id == ask).ok_or("That question is gone")?;
            if !a.always {
                return Err("This can only be allowed once.".to_string());
            }
            let command = a.command.clone();
            let ok = r.answer(ask, Some(true));
            if ok && !r.always(&command) {
                r.chat.always.push(command);
            }
            Ok(ok)
        })
        .ok_or("That chat is gone")?
    }

    /// Ask again about everything that was allowed for good.
    pub fn ask_again(&self, chat: &str) -> Result<(), String> {
        self.with(chat, |r| {
            r.chat.always.clear();
            r.rev += 1;
            r.touch();
        })
        .ok_or_else(|| "That chat is gone".into())
    }

    /// No, and why. The agent goes on with that instead of with what it had in mind.
    pub fn reject(self: &Arc<Self>, chat: &str, ask: &str, why: &str) -> Result<(), String> {
        let (seat, what) = self
            .with(chat, |r| {
                let a = r.chat.asks.iter().find(|a| a.id == ask && a.answered.is_none())?;
                let found = (a.seat.clone(), short(&a.command, 300));
                r.answer(ask, Some(false));
                Some(found)
            })
            .ok_or("That chat is gone")?
            .ok_or("That was answered already.")?;
        if why.trim().is_empty() {
            return Ok(());
        }
        self.say(chat, &format!("Not this: {what}\n{}", why.trim()), Some(&seat))?;
        // Its turn may have ended with the no. Then it reads this next anyway.
        let _ = self.now(chat, &seat);
        Ok(())
    }

    /// Take back a message of yours that nobody has read yet. The answer is what it said.
    pub fn take_back(self: &Arc<Self>, chat: &str, task: &str) -> Result<String, String> {
        let text = self
            .with(chat, |r| {
                let d = r.desks.values_mut().find(|d| d.queue.iter().any(|n| n.task == task && n.from.is_none()))?;
                let at = d.queue.iter().position(|n| n.task == task)?;
                let n = d.queue.remove(at)?;
                // One to everybody can still be waiting for somebody else.
                let others = r.desks.values().flat_map(|d| &d.queue).any(|o| o.say.is_some() && o.say == n.say);
                if let Some(s) = r.chat.says.iter_mut().find(|s| !others && n.say.as_ref() == Some(&s.id)) {
                    s.back = true;
                }
                r.end_tasks(&[task.to_string()], End::Stopped);
                Some(n.text)
            })
            .ok_or("That chat is gone")?
            .ok_or("It was read already.")?;
        self.settle(chat);
        Ok(text)
    }
}
