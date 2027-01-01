//! Who says something to whom: the person to the team, and one teammate giving another one work.

use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::{self, LEAD};
use std::sync::Arc;

/// What the person sends. `to` is a handle; without one a leading `@handle` counts.
pub(crate) struct Message<'a> {
    /// As the chat shows it.
    pub(crate) text: &'a str,
    /// As the agent gets it.
    pub(crate) sent: &'a str,
    pub(crate) to: Option<&'a str>,
    /// The message of an agent that goes along.
    pub(crate) about: Option<&'a str>,
}

impl Room {
    /// Whether `from` can give `to` work, and who that is.
    fn may_give(&self, from: &str, to: &str) -> Result<String, String> {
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
}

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
        let to = if goal.is_some() { Some(LEAD) } else { to };
        self.send(chat, &Message { text, sent: &sent, to, about: None }, goal.unwrap_or(text))
    }

    /// `goal` is what the chat is about from now on.
    pub(crate) fn send(self: &Arc<Self>, chat: &str, m: &Message, goal: &str) -> Result<String, String> {
        let (id, wake) = self
            .with(chat, |r| {
                let named = m.text.strip_prefix('@').and_then(|t| t.split(|c: char| !c.is_alphanumeric()).next()).map(str::to_lowercase);
                let everyone = m.to.is_none() && named.as_deref() == Some("all");
                let to = m.to.map(str::to_string).or(named).filter(|h| r.chat.seat(h).is_some()).unwrap_or_else(|| r.listener());
                if to == LEAD || r.chat.mine {
                    r.request(goal);
                }
                r.afresh();
                let id = r.say(None, if everyone { None } else { Some(&to) }, m.text);
                if let Some(s) = r.chat.says.last_mut() {
                    s.about = m.about.map(str::to_string);
                }
                if !everyone {
                    r.chat.last = Some(to.clone());
                }
                let wake: Vec<String> = if everyone { r.chat.seats.iter().map(|s| s.handle.clone()).collect() } else { vec![to] };
                for h in &wake {
                    r.queue(h, None, m.sent, false);
                    if let Some(d) = r.desks.get_mut(h) {
                        if let Some(n) = d.queue.back_mut() {
                            n.say = Some(id.clone());
                        }
                        // You wrote to it: try it again even if it was out of usage.
                        d.out = None;
                    }
                }
                let held: Vec<String> = wake.iter().filter(|h| r.held(h)).map(|h| r.chat.name(h)).collect();
                if !held.is_empty() {
                    let are = if held.len() > 1 { "are" } else { "is" };
                    r.say(
                        Some("trio"),
                        None,
                        &format!("{} {are} on hold. Your message waits until you say `/resume`.", held.join(" and ")),
                    );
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
