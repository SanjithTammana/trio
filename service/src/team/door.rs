//! The chats as ACP sessions, for Air and any other editor. A session is a group chat: you talk to
//! its lead, teammates are child sessions, and what happens elsewhere shows up here too.
//!
//! An editor asks for the list of sessions every minute, so listing reads memory and starts nothing.

use super::hub::Hub;
use super::store::{Chat, LEAD, Line};
use super::wire::Out;
use super::{choose, modes};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// What this editor has been shown of one chat.
#[derive(Default)]
struct Shown {
    rev: u64,
    says: usize,
    finishes: usize,
    title: String,
    /// Bytes of each text line sent, or that a step was announced.
    sent: HashMap<(String, u64), usize>,
    /// Teammates announced, and whether as working.
    kids: HashMap<String, bool>,
    asked: HashSet<String>,
}

#[derive(Clone)]
struct Draft {
    cwd: String,
    lead: Option<String>,
    mode: String,
    copy: bool,
    team: Option<String>,
}

struct Door {
    hub: Arc<Hub>,
    out: Out,
    children: bool,
    open: HashMap<String, Shown>,
    /// Chats the editor opened but nobody wrote in yet. They are not saved.
    drafts: HashMap<String, Draft>,
    /// Messages that came from this editor, which shows them already.
    mine: HashSet<String>,
    /// Prompts the editor waits on, and whether it cancelled them.
    turns: HashMap<String, (Vec<Value>, bool)>,
    /// Questions put to the editor: its request, the chat and the question.
    questions: HashMap<u64, (String, String)>,
    next: u64,
}

pub fn run(lines: impl Iterator<Item = String>, out: Out, hub: &Arc<Hub>) {
    let door = Arc::new(Mutex::new(Door {
        hub: hub.clone(), out, children: false, open: HashMap::new(), drafts: HashMap::new(), mine: HashSet::new(), turns: HashMap::new(), questions: HashMap::new(), next: 0,
    }));
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    hub.listen(tx);
    let weak = Arc::downgrade(&door);
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            std::thread::sleep(std::time::Duration::from_millis(60));
            let ids: HashSet<String> = std::iter::once(first).chain(rx.try_iter()).collect();
            let Some(d) = weak.upgrade() else { return };
            let mut d = d.lock().unwrap_or_else(|e| e.into_inner());
            ids.iter().for_each(|c| d.show(c));
        }
    });
    for l in lines {
        if let Ok(m) = serde_json::from_str::<Value>(&l) {
            door.lock().unwrap_or_else(|e| e.into_inner()).heard(&m);
        }
    }
}

fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn text(kind: &str, id: String, text: &str) -> Value {
    json!({ "sessionUpdate": kind, "messageId": id, "content": { "type": "text", "text": text } })
}

impl Door {
    fn update(&self, session: &str, u: Value) {
        self.out.send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": u } }));
    }
    fn result(&self, id: &Value, r: Value) {
        self.out.send(&json!({ "jsonrpc": "2.0", "id": id, "result": r }));
    }

    /// What can be typed instead of clicked in Trio's own window.
    fn commands(&self, chat: &str) {
        let all: Vec<Value> = [("changes", "Files changed"), ("undo", "Take the last turn's changes back"), ("apply", "Put this chat's copy into your project (asks first)")].iter().map(|(n, d)| json!({ "name": n, "description": d })).collect();
        self.update(chat, json!({ "sessionUpdate": "available_commands_update", "availableCommands": all }));
    }

    fn heard(&mut self, m: &Value) {
        let (id, p) = (m.get("id"), &m["params"]);
        match (m["method"].as_str(), id) {
            (None, Some(id)) => {
                if let Some((chat, ask)) = id.as_u64().and_then(|i| self.questions.remove(&i)) {
                    // No answer is a no, unless the person already answered somewhere else.
                    self.hub.answer(&chat, &ask, m["result"]["outcome"]["optionId"] == "yes");
                }
            }
            (Some("session/cancel"), _) => {
                if let Some(chat) = p["sessionId"].as_str().map(|s| s.split('/').next().unwrap_or(s)) {
                    if let Some(t) = self.turns.get_mut(chat) {
                        t.1 = true;
                    }
                    self.hub.stop(chat, None);
                }
            }
            (Some(method), Some(id)) => match self.request(method, id, p) {
                Ok(Some(r)) => {
                    self.result(id, r);
                    // Shown after the answer: an editor drops updates of a session it does not know yet.
                    if let Some(chat) = p["sessionId"].as_str().filter(|_| matches!(method, "session/load" | "session/resume")) {
                        self.commands(chat);
                        self.show(chat);
                    }
                }
                Ok(None) => {}
                Err((code, e)) => {
                    self.out.send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": e } }));
                }
            },
            _ => {}
        }
    }

    fn request(&mut self, method: &str, id: &Value, p: &Value) -> Result<Option<Value>, (i64, String)> {
        let bad = |e: String| (-32603, e);
        let session = || p["sessionId"].as_str().ok_or((-32602, "no sessionId".to_string()));
        Ok(Some(match method {
            "initialize" => {
                self.children = p["clientCapabilities"]["subagents"].is_object();
                json!({
                    "protocolVersion": 1,
                    "agentCapabilities": { "loadSession": true, "promptCapabilities": { "embeddedContext": true, "image": true }, "sessionCapabilities": { "list": {}, "resume": {} } },
                    "agentInfo": { "name": "trio", "title": "Trio", "version": env!("CARGO_PKG_VERSION") },
                    "authMethods": [],
                })
            }
            "authenticate" => json!({}),
            "session/list" => {
                let all: Vec<Value> = self.hub.list(p["cwd"].as_str()).iter().map(|c| json!({ "sessionId": c.id, "cwd": c.cwd, "title": c.title, "updatedAt": iso(c.updated) })).collect();
                json!({ "sessions": all })
            }
            "session/new" => {
                let cwd = p["cwd"].as_str().ok_or((-32602, "no cwd".to_string()))?;
                let chat = crate::base::ids::uuid_v4();
                let draft = Draft { cwd: cwd.into(), lead: choose::first().ok(), mode: modes::ASK.into(), copy: false, team: None };
                let options = draft.options();
                self.drafts.insert(chat.clone(), draft);
                self.hub.hand(&chat, &p["mcpServers"]);
                json!({ "sessionId": chat, "configOptions": options })
            }
            "session/load" | "session/resume" => {
                let chat = session()?.to_string();
                let c = self.look(&chat)?;
                self.hub.hand(&chat, &p["mcpServers"]);
                self.replay(&c, method == "session/load");
                json!({ "configOptions": of_chat(&c) })
            }
            "session/set_config_option" => {
                let chat = session()?.to_string();
                let (what, to) = (p["configId"].as_str().unwrap_or(""), p["value"].as_str().unwrap_or(""));
                let odd = || (-32602, "unknown option".to_string());
                if let Some(d) = self.drafts.get_mut(&chat) {
                    match what {
                        "lead" => (d.lead, d.team) = (Some(to.into()), None),
                        "team" => {
                            d.team = Some(to.to_string()).filter(|t| !t.is_empty());
                            if let Some(l) = d.kept().and_then(|t| t.seats.into_iter().next()) {
                                (d.lead, d.mode) = (Some(l.agent), l.mode);
                            }
                        }
                        "mode" => d.mode = modes::known(to).map_err(bad)?.into(),
                        "place" => d.copy = to == "copy",
                        _ => return Err(odd()),
                    }
                    json!({ "configOptions": d.options() })
                } else {
                    match what {
                        "lead" => self.hub.switch(&chat, LEAD, to, None).map_err(bad)?,
                        "mode" => self.hub.mode(&chat, None, to).map_err(bad)?,
                        _ => return Err(odd()),
                    }
                    json!({ "configOptions": of_chat(&self.look(&chat)?) })
                }
            }
            "session/prompt" => {
                let chat = session()?.to_string();
                if let Some(d) = self.drafts.get(&chat).cloned() {
                    match &d.team {
                        // Another mode than the team was kept with: you chose it.
                        Some(t) => self.hub.new_with(&d.cwd, t, Some(chat.clone()), Some(d.mode.as_str()).filter(|m| d.kept().is_none_or(|t| t.seats[0].mode != *m)), d.copy),
                        None => self.hub.new_chat(&d.cwd, d.lead.as_deref(), Some(chat.clone()), Some(&d.mode), d.copy),
                    }.map_err(bad)?;
                    self.drafts.remove(&chat);
                    self.open.insert(chat.clone(), Shown::default());
                }
                if !self.open.contains_key(&chat) {
                    let c = self.look(&chat)?;
                    self.replay(&c, false);
                }
                if !self.turns.contains_key(&chat) {
                    self.commands(&chat);
                }
                let said = self.hub.words(&chat, &p["prompt"]).and_then(|w| self.hub.say(&chat, &w, None)).map_err(bad)?;
                self.mine.insert(said);
                self.turns.entry(chat.clone()).or_default().0.push(id.clone());
                self.show(&chat);
                return Ok(None);
            }
            other => return Err((-32601, format!("Trio does not offer {other}"))),
        }))
    }

    fn look(&self, chat: &str) -> Result<Chat, (i64, String)> {
        self.hub.look(chat, u64::MAX).map(|l| l.chat).ok_or((-32002, "That chat is gone".into()))
    }

    /// Start from here: with `tell`, repeat the messages so far first.
    fn replay(&mut self, c: &Chat, tell: bool) {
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
    fn said(&self, c: &Chat, s: &super::store::Say, all: bool) {
        let id = format!("{}-{}", c.id, s.id);
        match (s.from.as_deref(), s.to.as_deref()) {
            (None, to) => {
                let to = to.filter(|t| *t != LEAD).map(|t| format!("@{t} ")).filter(|t| !s.text.starts_with(t.trim_end())).unwrap_or_default();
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
    fn show(&mut self, chat: &str) {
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
                        l.lines.iter().filter(|x| x.seat == s.handle).for_each(|x| self.step(&format!("{chat}/{}", s.handle), x, &mut shown));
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
        for f in c.finishes.get(shown.finishes..).unwrap_or_default() {
            self.update(chat, text("agent_message_chunk", format!("{chat}-{}", f.id), &super::finish::words(c, f)));
        }
        shown.finishes = c.finishes.len();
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
    fn step(&self, session: &str, l: &Line, shown: &mut Shown) {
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
                let kind = l.tool.as_deref().filter(|k| ["read", "edit", "delete", "move", "search", "execute", "think", "fetch"].contains(k)).unwrap_or("other");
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

impl Draft {
    fn kept(&self) -> Option<super::teams::Team> {
        super::teams::all().ok()?.into_iter().find(|t| Some(&t.name) == self.team.as_ref() && !t.seats.is_empty())
    }

    fn options(&self) -> Value {
        let mut all = options(self.lead.as_deref(), &self.mode);
        if let Some(a) = all.as_array_mut() {
            a.push(json!({ "id": "place", "name": "Works in", "description": "A copy changes nothing in your project until you say so", "type": "select", "currentValue": if self.copy { "copy" } else { "project" },
                "options": [{ "value": "project", "name": "My project" }, { "value": "copy", "name": "Its own copy" }] }));
            let teams = super::teams::all().unwrap_or_default();
            if !teams.is_empty() {
                let mut of = vec![json!({ "value": "", "name": "Only the lead" })];
                of.extend(teams.iter().map(|t| json!({ "value": t.name, "name": t.name, "description": t.seats.iter().map(|s| format!("{} ({})", s.role, s.provider)).collect::<Vec<_>>().join(", ") })));
                a.push(json!({ "id": "team", "name": "Team", "description": "Start with a team you kept", "type": "select", "currentValue": self.team.as_deref().unwrap_or(""), "options": of }));
            }
        }
        all
    }
}

fn of_chat(c: &Chat) -> Value {
    let lead = c.seat(LEAD);
    options(lead.map(|s| s.agent.as_str()), lead.map_or(modes::ASK, |s| &s.mode))
}

/// Which agent leads and what the team may do, as choices in the editor (and on the phone).
fn options(lead: Option<&str>, mode: &str) -> Value {
    let Some(lead) = lead else { return json!([]) };
    let mut all: Vec<Value> = choose::agents().into_iter().filter(|a| a.ready && a.here).map(|a| json!({ "value": a.key, "name": a.name })).collect();
    if !all.iter().any(|a| a["value"] == lead) {
        all.push(json!({ "value": lead, "name": choose::name(lead) }));
    }
    let modes: Vec<Value> = modes::ALL.iter().map(|(k, n, w)| json!({ "value": k, "name": n, "description": w })).collect();
    json!([
        { "id": "lead", "name": "Lead", "description": "The agent that leads this chat", "category": "model", "type": "select", "currentValue": lead, "options": all },
        { "id": "mode", "name": "Mode", "description": "What the whole team may do without asking", "category": "mode", "type": "select", "currentValue": mode, "options": modes },
    ])
}
