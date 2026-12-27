//! When the person leads: who decides what happens next, an agent that waits until told, and one agent's words given to another.

use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::say::Message;
use crate::team::store::{LEAD, short};
use std::sync::Arc;

/// Said to an agent that thinks otherwise.
const YOU: &str = "The person leads this team themselves for now. Do what you are asked and nothing beyond it, and give nobody work: \
                   your last message goes to the person, who decides what comes next. Say there what you would do next and who should do it.";
const LEAD_AGAIN: &str = "The lead leads this team again, and work can be given with `give_task` as before.";

impl Room {
    /// Who a message goes to that names nobody.
    pub(crate) fn listener(&self) -> String {
        let last = self.chat.last.as_ref().filter(|h| self.chat.mine && self.chat.seat(h).is_some());
        last.cloned().unwrap_or_else(|| LEAD.into())
    }

    /// Who leads, when that is not what this agent was told last.
    pub(crate) fn who_leads(&mut self, seat: &str) -> Option<&'static str> {
        let mine = self.chat.mine;
        let s = self.chat.seat_mut(seat).filter(|s| s.mine != mine)?;
        s.mine = mine;
        Some(if mine { YOU } else { LEAD_AGAIN })
    }
}

impl Hub {
    /// The person leads this chat, or the lead does. Whoever works finishes that.
    pub fn who_leads(&self, chat: &str, mine: bool) -> Result<(), String> {
        self.with(chat, |r| {
            r.chat.mine = mine;
            r.rev += 1;
            r.touch();
        })
        .ok_or_else(|| "That chat is gone".into())
    }

    /// An agent on hold finishes its turn and begins no other. What comes for it waits, and nothing is lost.
    pub fn wait(self: &Arc<Self>, chat: &str, seat: Option<&str>, on: bool) -> Result<(), String> {
        self.with(chat, |r| {
            if let Some(s) = seat.filter(|s| r.chat.seat(s).is_none()) {
                return Err(format!("There is no {s}"));
            }
            r.chat.seats.iter_mut().filter(|s| seat.is_none_or(|h| h == s.handle)).for_each(|s| s.held = on);
            r.rev += 1;
            r.touch();
            Ok(())
        })
        .ok_or("That chat is gone")??;
        if on {
            self.settle(chat)
        } else {
            self.go_on(chat)
        }
        Ok(())
    }

    /// `/hold` and `/resume`, alone for everybody or with a name.
    pub(crate) fn wait_order(self: &Arc<Self>, chat: &str, who: &str, on: bool) -> String {
        let who = who.trim_start_matches('@').to_lowercase();
        let seat = Some(who.as_str()).filter(|w| !w.is_empty() && *w != "all");
        // Said first: who goes on may answer at once.
        let known = self.with(chat, |r| match seat {
            Some(s) if r.chat.seat(s).is_none() => false,
            _ => {
                let name = seat.map_or_else(|| "Everybody".to_string(), |s| r.chat.name(s));
                let text = if on { format!("{name} begins nothing new. `/resume` lets them go on.") } else { format!("{name} can go on.") };
                r.say(Some("trio"), None, &text);
                true
            }
        });
        if known == Some(false) {
            return format!("There is no {who}.");
        }
        self.wait(chat, seat, on).err().unwrap_or_default()
    }

    /// Give what one agent said to another, with words of the person.
    pub fn hand_over(self: &Arc<Self>, chat: &str, say: &str, to: &str, text: &str) -> Result<String, String> {
        let sent = self
            .with(chat, |r| {
                let s = r.chat.says.iter().find(|s| s.id == say).ok_or("That message is gone")?;
                let from = s.from.as_deref().filter(|f| *f != "trio").ok_or("Only what an agent said can be handed over.")?;
                if r.chat.seat(to).is_none() {
                    return Err(format!("There is no {to}"));
                }
                if from == to {
                    return Err(format!("{} said that itself.", r.chat.name(to)));
                }
                Ok(format!("What {} said:\n{}", r.chat.name(from), s.text))
            })
            .ok_or("That chat is gone")??;
        let text = Some(text.trim()).filter(|t| !t.is_empty()).unwrap_or("Go on from this.");
        self.send(chat, &Message { text, sent: &format!("{text}\n\n{sent}"), to: Some(to), about: Some(say) }, short(text, 300).as_str())
    }
}
