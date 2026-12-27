//! Who says something to whom: the person to the team, and one teammate giving another one work.

use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::{self, LEAD};
use std::sync::Arc;

impl Hub {
    /// Say something as the person. `to` is a handle; without one a leading `@handle` counts, else the lead.
    pub fn say(self: &Arc<Self>, chat: &str, text: &str, to: Option<&str>) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Nothing to send".into());
        }
        if let Some(done) = self.order(chat, text) {
            return done;
        }
        // The lead is asked for a plan in Trio's words, and the chat shows yours.
        let goal = text.strip_prefix("/plan").filter(|t| t.starts_with(char::is_whitespace)).map(str::trim);
        let sent = goal.map_or(text.to_string(), |g| {
            format!("{g}\n\nOnly plan this now, and change nothing: read what you need, then call `propose_plan` and end your turn.")
        });
        let (to, text) = (if goal.is_some() { Some(LEAD) } else { to }, text);
        let (id, wake) = self
            .with(chat, |r| {
                let named = text.strip_prefix('@').and_then(|t| t.split(|c: char| !c.is_alphanumeric()).next()).map(str::to_lowercase);
                let everyone = to.is_none() && named.as_deref() == Some("all");
                let to = to.map(str::to_string).or(named).filter(|h| r.chat.seat(h).is_some()).unwrap_or_else(|| LEAD.into());
                if to == LEAD {
                    r.request(goal.unwrap_or(text));
                }
                r.afresh();
                let id = r.say(None, if everyone { None } else { Some(&to) }, text);
                let wake: Vec<String> = if everyone { r.chat.seats.iter().map(|s| s.handle.clone()).collect() } else { vec![to] };
                for h in &wake {
                    r.queue(h, None, &sent, false);
                    if let Some(n) = r.desks.get_mut(h).and_then(|d| d.queue.back_mut()) {
                        n.say = Some(id.clone());
                    }
                    // You wrote to it: try it again even if it was out of usage.
                    if let Some(d) = r.desks.get_mut(h) {
                        d.out = None;
                    }
                }
                (id, wake)
            })
            .ok_or("That chat is gone")?;
        wake.iter().for_each(|h| self.pump(chat, h));
        self.go_on(chat);
        Ok(id)
    }

    /// A teammate gives another one work.
    pub fn give(self: &Arc<Self>, chat: &str, from: &str, to: &str, text: &str) -> Result<String, String> {
        // Who may only read cannot have somebody else write for it, unless the person says so.
        let around = |r: &Room| {
            let reads = |h: &str| r.chat.seat(h).is_some_and(|s| s.mode == crate::team::modes::READ);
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
}
