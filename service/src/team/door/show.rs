//! What an editor is told about a chat: all of it once, then what is new.

use super::Door;
use crate::team::store::{Chat, LEAD, Line};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// What this editor has been shown of one chat.
#[derive(Default)]
pub(super) struct Shown {
    pub(super) rev: u64,
    pub(super) says: usize,
    pub(super) finishes: usize,
    pub(super) title: String,
    /// Bytes of each text line sent, or that a step was announced.
    pub(super) sent: HashMap<(String, u64), usize>,
    /// Teammates announced, and whether as working.
    pub(super) kids: HashMap<String, bool>,
    pub(super) asked: HashSet<String>,
}

pub(super) fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub(super) fn text(kind: &str, id: String, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "messageId": id, "content": { "type": "text", "text": text } })
}

impl Door {
    /// Start from here: with `tell`, repeat the messages so far first.
    pub(super) fn replay(&mut self, c: &Chat, tell: bool) {
        if tell {
            for s in &c.says {
                self.said(c, s, true);
            }
        }
        let l = self.hub.look(&c.id, 0);
        let mut shown = Shown { title: c.title.clone(), says: c.says.len(), finishes: c.finishes.len(), ..Shown::default() };
        if let Some(l) = l {
            shown.rev = l.rev;
            shown.sent = l.lines.iter().map(|x| ((x.seat.clone(), x.n), if x.kind == "text" { x.text.len() } else { 1 })).collect();
        }
        self.open.insert(c.id.clone(), shown);
    }

    /// One message of the chat. `all`: also what is otherwise shown while it is written.
    pub(super) fn said(&self, c: &Chat, s: &crate::team::store::Say, all: bool) {
        let id = format!("{}-{}", c.id, s.id);
        match (s.from.as_deref(), s.to.as_deref()) {
            (None, to) => {
                let to =
                    to.filter(|t| *t != LEAD).map(|t| format!("@{t} ")).filter(|t| !s.text.starts_with(t.trim_end())).unwrap_or_default();
                self.update(&c.id, text("user_message_chunk", id, &format!("{to}{}", s.text)));
            }
            (Some(LEAD), None) if !all => {}
            (Some(LEAD), None) => self.update(&c.id, text("agent_message_chunk", id, &s.text)),
            (Some("trio"), None) => self.update(&c.id, text("agent_message_chunk", id, &format!("*Trio: {}*", s.text))),
            (Some(who), None) => self.update(&c.id, text("agent_message_chunk", id, &format!("**{}:** {}", c.name(who), s.text))),
            // Between teammates: in their own sessions.
            _ => {}
        }
    }

    /// Send everything that is new in `chat`, if the editor has it open.
    pub(super) fn show(&mut self, chat: &str) {
        let Some(mut shown) = self.open.remove(chat) else { return };
        let Some(l) = self.hub.look(chat, shown.rev) else {
            for t in self.turns.remove(chat).map(|t| t.0).unwrap_or_default() {
                self.result(&t, json!({ "stopReason": "end_turn" }));
            }
            return;
        };
        let c = &l.chat;
        shown.rev = l.rev;
        if c.title != shown.title {
            shown.title = c.title.clone();
            self.update(chat, json!({ "sessionUpdate": "session_info_update", "title": c.title, "updatedAt": iso(c.updated) }));
        }
        for s in c.says.get(shown.says..).unwrap_or_default().iter().filter(|s| s.from.is_none() && !self.mine.contains(&s.id)) {
            self.said(c, s, false);
        }
        if self.children {
            for s in c.seats.iter().filter(|s| s.handle != LEAD) {
                let works = l.working.contains(&s.handle);
                if shown.kids.get(&s.handle).copied() != Some(works) && (works || shown.kids.contains_key(&s.handle)) {
                    let goal = c.tasks.iter().rev().find(|t| t.seat == s.handle).map(|t| t.goal.clone()).unwrap_or_default();
                    let state = if works { json!({ "state": "running" }) } else { json!({ "state": "idle", "stopReason": "end_turn" }) };
                    let head = json!({ "sessionUpdate": "subagent_update", "sessionId": format!("{chat}/{}", s.handle), "title": format!("{} · {}", s.name, s.provider), "description": goal, "capabilities": {}, "state": state });
                    // Its last lines go out before it is shown as finished.
                    if works {
                        self.update(chat, head);
                    } else {
                        l.lines
                            .iter()
                            .filter(|x| x.seat == s.handle)
                            .for_each(|x| self.step(&format!("{chat}/{}", s.handle), x, &mut shown));
                        self.update(chat, head);
                    }
                    shown.kids.insert(s.handle.clone(), works);
                }
            }
        }
        for x in &l.lines {
            if x.seat == LEAD {
                self.step(chat, x, &mut shown);
            } else if shown.kids.contains_key(&x.seat) {
                self.step(&format!("{chat}/{}", x.seat), x, &mut shown);
            }
        }
        for s in c.says.get(shown.says..).unwrap_or_default().iter().filter(|s| s.from.is_some()) {
            self.said(c, s, false);
        }
        shown.says = c.says.len();
        // Not before Trio's own tests of it are through: this is said once.
        let through = |f: &&crate::team::turn::finish::Finish| f.check.as_ref().is_none_or(|k| k.state != crate::team::check::How::Running);
        for f in c.finishes.get(shown.finishes..).unwrap_or_default().iter().take_while(through) {
            shown.finishes += 1;
            self.update(chat, text("agent_message_chunk", format!("{chat}-{}", f.id), &crate::team::turn::ready::words(c, f)));
        }
        for a in &c.asks {
            if a.answered.is_none() && shown.asked.insert(a.id.clone()) {
                self.next += 1;
                self.questions.insert(self.next, (chat.into(), a.id.clone()));
                let call = json!({ "toolCallId": format!("ask-{}", a.id), "title": format!("{}: {}", c.name(&a.seat), a.command), "kind": "execute", "status": "pending", "rawInput": { "command": a.command } });
                let mut announce = call.clone();
                announce["sessionUpdate"] = json!("tool_call");
                self.update(chat, announce);
                self.out.send(&json!({ "jsonrpc": "2.0", "id": self.next, "method": "session/request_permission", "params": { "sessionId": chat, "toolCall": call,
                    "options": [{ "optionId": "yes", "name": "Allow once", "kind": "allow_once" }, { "optionId": "no", "name": "Reject", "kind": "reject_once" }] } }));
            } else if a.answered.is_some() && shown.asked.remove(&a.id) {
                self.update(chat, json!({ "sessionUpdate": "tool_call_update", "toolCallId": format!("ask-{}", a.id), "status": if a.allowed == Some(true) { "completed" } else { "failed" } }));
                // Answered in another window: take the question back.
                if let Some(q) = self.questions.iter().find(|(_, q)| q.1 == a.id && q.0 == chat).map(|(q, _)| *q) {
                    self.questions.remove(&q);
                    self.out.send(&json!({ "jsonrpc": "2.0", "method": "$/cancel_request", "params": { "requestId": q } }));
                }
            }
        }
        self.open.insert(chat.into(), shown);
        if l.settled
            && let Some((ids, cancelled)) = self.turns.remove(chat)
        {
            for t in ids {
                self.result(&t, json!({ "stopReason": if cancelled { "cancelled" } else { "end_turn" } }));
            }
        }
    }

    /// One line of an agent's work, or what was added to it.
    pub(super) fn step(&self, session: &str, l: &Line, shown: &mut Shown) {
        let id = format!("{session}-{}", l.n);
        let call = format!("{session}-{}", l.id.as_deref().unwrap_or("step"));
        let had = shown.sent.get(&(l.seat.clone(), l.n)).copied();
        let mut size = 1;
        match l.kind.as_str() {
            "text" => {
                size = l.text.len();
                if let Some(more) = l.text.get(had.unwrap_or(0)..).filter(|m| !m.is_empty()) {
                    self.update(session, text("agent_message_chunk", id, more));
                }
            }
            "start" if had.is_none() && l.seat != LEAD => self.update(session, text("user_message_chunk", id, &l.text)),
            "tool" => {
                let kind = l
                    .tool
                    .as_deref()
                    .filter(|k| ["read", "edit", "delete", "move", "search", "execute", "think", "fetch"].contains(k))
                    .unwrap_or("other");
                let places: Vec<Value> = l.path.iter().map(|p| json!({ "path": p })).collect();
                let mut u = json!({ "sessionUpdate": if had.is_some() { "tool_call_update" } else { "tool_call" }, "toolCallId": call, "title": l.text, "kind": kind, "locations": places });
                if had.is_none() {
                    u["status"] = json!("in_progress");
                }
                self.update(session, u);
            }
            "tool_end" if had.is_none() => {
                let mut u = json!({ "sessionUpdate": "tool_call_update", "toolCallId": call, "status": if l.ok == Some(false) { "failed" } else { "completed" } });
                if !l.text.is_empty() {
                    u["content"] = json!([{ "type": "content", "content": { "type": "text", "text": l.text } }]);
                }
                self.update(session, u);
            }
            _ => {}
        }
        shown.sent.insert((l.seat.clone(), l.n), size);
    }
}
