//! When an agent runs out of usage, the next one the person listed takes its seat and goes on: same
//! folder, same task, briefed from the record. Nobody who is not on that list ever gets the work.

use crate::team::choose;
use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::{Switch, Trouble, now};
use crate::team::teams;
use std::sync::Arc;

const MOST: usize = 8;
/// A stand-in that cannot start (say, it is not signed in) is not tried again before this.
pub(crate) const BROKEN: i64 = 3600;

/// When it goes on, and the day if that is not today.
fn clock(until: i64, now: &jiff::ZonedDateTime) -> String {
    let Ok(t) = jiff::Timestamp::from_second(until).map(|t| t.to_zoned_datetime(now.time_zone().clone())) else { return String::new() };
    t.strftime(if t.date() == now.date() { "%H:%M" } else { "%H:%M on %b %-d" }).to_string()
}

impl Room {
    /// Put another agent in a seat. The seat keeps its place and record. The one before is still to be stopped.
    pub(crate) fn reseat(
        &mut self,
        seat: &str,
        agent: &str,
        name: &str,
        model: Option<&str>,
    ) -> Result<Option<Arc<dyn crate::team::seat::Agent>>, String> {
        let old = self.desks.get_mut(seat).and_then(|d| d.agent.take());
        let s = self.chat.seat_mut(seat).ok_or("It was removed")?;
        if s.agent != agent && s.session.is_some() {
            s.switches.push(Switch { at: now(), from: s.provider.clone(), to: name.into(), agent: s.agent.clone() });
        }
        (s.agent, s.provider, s.session, s.model, s.on, s.own) = (agent.into(), name.into(), None, model.map(str::to_string), None, None);
        (s.full, s.bill, s.look) = (None, 0.0, false);
        if let Some(d) = self.desks.get_mut(seat) {
            (d.out, d.stands) = (None, false);
        }
        self.rev += 1;
        self.touch();
        Ok(old)
    }

    /// Who may take this seat now, in the person's order. A reviewer is never somebody who wrote what it reviews.
    fn may_stand(&self, seat: &str) -> Vec<String> {
        let Some(s) = self.chat.seat(seat) else { return Vec::new() };
        let reviews = s.role.to_lowercase().contains("review");
        let wrote =
            |agent: &str| self.chat.changes.iter().filter(|c| c.at >= self.chat.owed_since()).any(|c| self.wrote_by(c) == Some(agent));
        self.chat.stand_ins.iter().filter(|a| **a != s.agent && !(reviews && wrote(a))).cloned().collect()
    }
}

impl Hub {
    /// Who steps in when an agent of this chat runs out, in this order. New chats start with the same.
    pub fn line_up(&self, chat: &str, agents: &[String]) -> Result<(), String> {
        let mut next: Vec<String> = Vec::new();
        for a in agents.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
            if !next.iter().any(|n| n == a) {
                next.push(a.to_string());
            }
        }
        next.truncate(MOST);
        self.with(chat, |r| {
            r.chat.stand_ins = next.clone();
            r.rev += 1;
            r.touch();
        })
        .ok_or("That chat is gone")?;
        teams::keep_usual(&next)
    }

    /// The seat's agent is out until `until`, and what it had to do waits in its queue. Give the seat to
    /// the next agent, or say when it goes on.
    pub(crate) fn stand_in(self: &Arc<Self>, chat: &str, seat: &str, until: i64, why: &str, limit: bool) {
        let listed = choose::agents();
        let ready = |k: &str| listed.iter().find(|c| c.key == k).is_none_or(|c| c.ready);
        let named = |k: &str| listed.iter().find(|c| c.key == k).map_or_else(|| k.to_string(), |c| c.name.clone());
        let at = now() / 1000;
        let mut i = self.lock();
        let Some(me) = i.rooms.get(chat).and_then(|r| r.chat.seat(seat)).cloned() else { return };
        let broken = i.rooms.get(chat).and_then(|r| r.desks.get(seat)).is_some_and(|d| d.stands) && !limit;
        i.out.insert(me.agent.clone(), (until, broken));
        i.out.retain(|_, u| u.0 > at);
        let out = i.out.clone();
        let Some(r) = i.rooms.get_mut(chat) else { return };
        let may: Vec<String> = r.may_stand(seat).into_iter().filter(|a| ready(a)).collect();
        // You may have stopped it or changed the seat meanwhile.
        if r.desks.get(seat).is_none_or(|d| d.queue.is_empty() || d.out.is_none()) {
            return;
        }
        let name = me.name.clone();
        let why = crate::team::store::short(why.strip_prefix(&format!("{}: ", me.provider)).unwrap_or(why), 120);
        let mut old = None;
        if let Some(a) = may.iter().find(|a| !out.contains_key(*a)) {
            let to = named(a);
            if let Ok(was) = r.reseat(seat, a, &to, None) {
                old = was;
                if let Some(d) = r.desks.get_mut(seat) {
                    d.stands = true;
                }
                r.say(Some("trio"), None, &format!("{to} goes on as {name} with the same files. {} stopped: {why}", me.provider));
            }
        } else {
            // Everybody is out: the one who is back first goes on.
            let home: Vec<String> = me
                .switches
                .iter()
                .filter_map(|s| {
                    Some(s.agent.clone())
                        .filter(|a| !a.is_empty())
                        .or_else(|| listed.iter().find(|c| c.name == s.from).map(|c| c.key.clone()))
                })
                .collect();
            let first = may
                .iter()
                .chain(&home)
                .filter_map(|a| out.get(a).filter(|u| !u.1).map(|u| (u.0, a)))
                .min()
                .filter(|f| broken || f.0 < until);
            let (until, who) = match first {
                Some((u, a)) => (u, named(a)),
                None => (until, me.provider.clone()),
            };
            if let Some((_, a)) = first {
                old = r.reseat(seat, a, &who, None).ok().flatten();
            }
            if let Some(d) = r.desks.get_mut(seat) {
                d.out = Some(until);
            }
            let tip = if r.chat.stand_ins.is_empty() {
                format!(" To go on now, give {name} another agent, or choose who steps in under \"When One Runs Out\".")
            } else {
                " Everybody you listed is out or cannot take this seat.".to_string()
            };
            r.alarm(
                &format!(
                    "{name} is {} ({}: {why}). Your message is kept and runs at about {} with {who}.{tip}",
                    if broken { "stuck" } else { "out of usage" },
                    me.provider,
                    clock(until, &jiff::ZonedDateTime::now())
                ),
                Trouble::out(seat),
            );
        }
        drop(i);
        // Ending one can take seconds, and nobody else has to wait for that.
        if let Some(a) = old {
            a.stop();
        }
        self.tell(chat);
    }

    /// An agent answered: it is not out, whatever was noted before.
    pub(crate) fn is_back(&self, agent: &str) {
        self.lock().out.remove(agent);
    }
}

/// `next` of a request, as a list of agents.
pub(crate) fn listed(m: &serde_json::Value) -> Result<Vec<String>, String> {
    m["agents"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .ok_or_else(|| "agents is missing".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_on_another_day_comes_with_its_day() {
        let at = |d, h| jiff::civil::date(2026, 12, d).at(h, 46, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap();
        assert_eq!(super::clock(at(26, 14).timestamp().as_second(), &at(26, 2)), "14:46");
        assert_eq!(super::clock(at(30, 14).timestamp().as_second(), &at(26, 2)), "14:46 on Dec 30");
    }
}
