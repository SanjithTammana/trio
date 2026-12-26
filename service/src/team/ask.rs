//! Questions to the person, and their answers.

use crate::team::hub::Hub;
use crate::team::store::{Ask, Wants, now};
use serde_json::{Value, json};

impl Hub {
    pub fn answer(&self, chat: &str, ask: &str, allow: bool) -> bool {
        self.with(chat, |r| r.answer(ask, Some(allow))).unwrap_or(false)
    }

    /// Put a question of Trio's own to the person, as `seat`, and wait for the answer.
    pub fn ask_person(&self, chat: &str, seat: &str, what: &str) -> Result<bool, String> {
        let id = self.put_question(chat, seat, what)?;
        self.answered(chat, &id)
    }

    pub(crate) fn put_question(&self, chat: &str, seat: &str, what: &str) -> Result<String, String> {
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
                always: false,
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
    pub(crate) fn answered(&self, chat: &str, id: &str) -> Result<bool, String> {
        let mut i = self.lock();
        loop {
            match i.rooms.get(chat).and_then(|r| r.chat.asks.iter().find(|a| a.id == id)) {
                None => return Err("That chat is gone".into()),
                Some(a) if a.answered.is_some() => return Ok(a.allowed == Some(true)),
                Some(_) => i = self.turned.wait(i).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }
}
