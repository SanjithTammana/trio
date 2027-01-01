//! Which chats there are and who sits in them: new, added below another, moved to another agent, removed.

use crate::team::chat::End;
use crate::team::choose;
use crate::team::desk::Desk;
use crate::team::hub::Hub;
use crate::team::modes;
use crate::team::room::Room;
use crate::team::store::{self, Chat, LEAD, Seat, now, short};
use std::sync::Arc;

const MOST_SEATS: usize = 24;

impl Hub {
    pub fn new_chat(&self, cwd: &str, agent: Option<&str>, id: Option<String>, mode: Option<&str>, copy: bool) -> Result<String, String> {
        if !std::path::Path::new(cwd).is_dir() {
            return Err(format!("{cwd} is not a folder"));
        }
        let agent = agent.map_or_else(choose::first, |a| Ok(a.to_string()))?;
        let id = id.unwrap_or_else(crate::base::ids::uuid_v4);
        let mode = modes::known(mode.unwrap_or(modes::ASK))?.to_string();
        let (copy, note) =
            if copy { crate::team::saved::copy::cut(cwd, &id, None).map(|(c, n)| (Some(c), Some(n)))? } else { (None, None) };
        let lead = Seat {
            handle: LEAD.into(),
            name: "Lead".into(),
            role: "Lead".into(),
            provider: choose::name(&agent),
            agent,
            under: None,
            session: None,
            home: None,
            model: None,
            on: None,
            seen: 0,
            switches: Vec::new(),
            mode,
            own: None,
            look: false,
            full: None,
            bill: 0.0,
            held: false,
            mine: false,
        };
        let at = now();
        let chat = Chat {
            pull: None,
            id: id.clone(),
            title: "New chat".into(),
            cwd: cwd.into(),
            created: at,
            updated: at,
            request: String::new(),
            started: at,
            since: at,
            seats: vec![lead],
            tasks: Vec::new(),
            asks: Vec::new(),
            says: Vec::new(),
            next: 0,
            copy,
            side: false,
            copies: Default::default(),
            changes: Vec::new(),
            limit: Default::default(),
            cost: Default::default(),
            stand_ins: crate::team::teams::usual(),
            always: Vec::new(),
            finishes: Vec::new(),
            plans: Vec::new(),
            mine: false,
            last: None,
            findings: Vec::new(),
            issues: Vec::new(),
        };
        let mut room = Room::new(chat, false);
        room.dirty = true;
        if let Some(n) = note {
            room.say(Some("trio"), None, &n);
        }
        self.lock().rooms.insert(room);
        self.tell(&id);
        Ok(id)
    }

    /// Whether one more can join, and its role as it is written. Nobody is asked about one that cannot.
    pub(crate) fn room_for(&self, chat: &str, role: &str) -> Result<String, String> {
        let role = short(role, 24);
        if role.is_empty() {
            return Err("What should it do?".into());
        }
        match self.with(chat, |r| r.chat.seats.len()).ok_or("That chat is gone")? {
            n if n >= MOST_SEATS => Err(format!("A chat holds {MOST_SEATS} agents at most")),
            _ => Ok(role),
        }
    }

    pub fn add(
        &self,
        chat: &str,
        role: &str,
        agent: Option<&str>,
        under: Option<&str>,
        model: Option<&str>,
        mode: Option<&str>,
    ) -> Result<String, String> {
        let role = self.room_for(chat, role)?;
        let provider = agent.map(choose::name);
        let mode = mode.map(modes::known).transpose()?;
        self.with(chat, |r| {
            let parent = match under {
                Some(u) => Some(r.chat.seat(u).cloned().ok_or_else(|| format!("There is no {u}"))?),
                None => None,
            };
            let like = parent.clone().or_else(|| r.chat.seat(LEAD).cloned()).ok_or("This chat has no lead")?;
            let base: String = role.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
            let base = if base.is_empty() { "agent".to_string() } else { base };
            // Lines of a removed seat stay with its handle, so a handle is never used twice.
            let k = (1..)
                .find(|k| {
                    let h = if *k == 1 { base.clone() } else { format!("{base}{k}") };
                    !r.desks.contains_key(&h) && !["trio", "you", "all"].contains(&h.as_str())
                })
                .unwrap_or(1);
            let (handle, name) = if k == 1 { (base, role.clone()) } else { (format!("{base}{k}"), format!("{role} {k}")) };
            r.chat.seats.push(Seat {
                handle: handle.clone(),
                name,
                role,
                under: parent.map(|p| p.handle),
                agent: agent.map_or(like.agent, str::to_string),
                provider: provider.unwrap_or(like.provider),
                session: None,
                home: None,
                model: model.map(str::to_string),
                on: None,
                seen: 0,
                switches: Vec::new(),
                mode: mode.map_or(like.mode, str::to_string),
                own: None,
                look: false,
                full: None,
                bill: 0.0,
                held: false,
                mine: false,
            });
            r.desks.insert(handle.clone(), Desk::default());
            r.rev += 1;
            r.touch();
            Ok(handle)
        })
        .ok_or("That chat is gone")?
    }

    /// Take a seat and everyone below it out of the chat. What they said stays in the chat.
    pub fn remove(self: &Arc<Self>, chat: &str, seat: &str) -> Result<(), String> {
        if seat == LEAD {
            return Err("A chat needs its lead. Delete the chat instead, or give the lead another agent.".into());
        }
        let ended = self
            .with(chat, |r| {
                r.chat.seat(seat).ok_or_else(|| format!("There is no {seat}"))?;
                let gone = r.chat.below(seat);
                let mut ended = Vec::new();
                for h in &gone {
                    r.halt(h);
                    let old = r.desks.get_mut(h).and_then(|d| d.agent.take());
                    ended.extend(r.leaves(h, old));
                }
                // Also the turn it is in: nobody is left who could end it.
                let theirs: Vec<_> = r.chat.tasks.iter().filter(|t| gone.contains(&t.seat)).map(|t| t.id.clone()).collect();
                r.end_tasks(&theirs, End::Stopped);
                r.chat.seats.retain(|s| !gone.contains(&s.handle));
                Ok::<_, String>(ended)
            })
            .ok_or("That chat is gone")??;
        self.end(chat, ended);
        self.go_on(chat);
        self.settle(chat);
        self.tidy(chat);
        Ok(())
    }

    /// `even_so`: also when the chat's copy has work that is not in the project.
    pub fn delete(&self, chat: &str, even_so: bool) -> Result<(), String> {
        self.when_tidy(chat);
        let copy = self.chat(chat).and_then(|c| c.copy);
        if copy.is_some() && !even_so {
            self.with(chat, |r| r.still()).unwrap_or(Ok(()))?;
            match self.review(chat) {
                Ok((_, f)) if f.is_empty() => match self.unseen(chat) {
                    Ok(u) if u.is_empty() => {}
                    Ok(u) => {
                        return Err(format!("Its copy has files that Git ignores or that are too big to review, for example {}.", u[0]));
                    }
                    Err(e) => return Err(format!("Its copy could not be checked: {e}")),
                },
                Ok((_, f)) => {
                    return Err(format!(
                        "Its copy has work that is not in your project yet: {}.",
                        if f.len() == 1 { "1 file".into() } else { format!("{} files", f.len()) }
                    ));
                }
                Err(e) => return Err(format!("Its copy could not be checked: {e}")),
            }
        }
        if !even_so && let Some(c) = self.chat(chat).filter(|c| !c.copies.is_empty()) {
            self.with(chat, |r| r.still()).unwrap_or(Ok(()))?;
            if let Some((who, at)) = self.left_apart(&c).first() {
                return Err(format!("Its copy for {who} has work that is not in your project yet, in {at}."));
            }
        }
        let Some(mut room) = ({
            let mut i = self.lock();
            if let Some(r) = i.rooms.peek(chat)
                && i.held.iter().any(|h| crate::base::disk::overlap(h, r.chat.place()))
            {
                return Err("Its files are being changed right now. Try again in a moment.".into());
            }
            i.given.remove(chat);
            i.rooms.remove(chat)
        }) else {
            return Ok(());
        };
        // Read together with taking the chat away: none can be made after that.
        let copies: Vec<_> = room.chat.copies.values().cloned().collect();
        let seats: Vec<String> = room.desks.keys().cloned().collect();
        for h in seats {
            room.halt(&h);
            if let Some(a) = room.desks.get_mut(&h).and_then(|d| d.agent.take()) {
                a.stop();
            }
        }
        self.tell(chat);
        {
            // A save that is under way must not bring it back.
            let _still = self.saving.lock().unwrap_or_else(|e| e.into_inner());
            store::remove(chat)?;
        }
        copies.iter().chain(&copy).try_for_each(crate::team::saved::copy::discard_soon)
    }

    pub fn rename(&self, chat: &str, title: &str) -> Result<(), String> {
        let title = short(title, 80);
        if title.is_empty() {
            return Err("A chat needs a name".into());
        }
        self.with(chat, |r| {
            r.chat.title = title;
            r.rev += 1;
            r.touch();
        })
        .ok_or_else(|| "That chat is gone".into())
    }

    /// Put another agent in a seat. The seat keeps its place and record; the new agent is briefed from the chat.
    pub fn switch(self: &Arc<Self>, chat: &str, seat: &str, agent: &str, model: Option<&str>) -> Result<(), String> {
        let name = choose::name(agent);
        let old = self
            .with(chat, |r| {
                if r.desks.get(seat).is_none_or(|d| d.working) {
                    return Err("It is working. Stop it first.".to_string());
                }
                let s = r.chat.seat(seat).ok_or("It was removed")?;
                if s.agent == agent && s.model.as_deref() == model {
                    return Ok(None);
                }
                let was = r.reseat(seat, agent, &name, model)?;
                Ok(r.leaves(seat, was))
            })
            .ok_or("That chat is gone")??;
        self.end(chat, old.into_iter().collect());
        // What waited for the agent before it goes to this one.
        self.pump(chat, seat);
        Ok(())
    }
}
