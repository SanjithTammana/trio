//! The chats as ACP sessions, for Air and any other editor. A session is a group chat: you talk to
//! its lead, teammates are child sessions, and what happens elsewhere shows up here too.
//!
//! An editor asks for the list of sessions every minute, so listing reads memory and starts nothing.

mod options;
mod show;

use show::{Shown, iso};

use crate::team::choose;
use crate::team::door::options::{Draft, of_chat};
use crate::team::hub::Hub;
use crate::team::link::wire::Out;
use crate::team::modes;
use crate::team::store::{Chat, LEAD};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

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
        hub: hub.clone(),
        out,
        children: false,
        open: HashMap::new(),
        drafts: HashMap::new(),
        mine: HashSet::new(),
        turns: HashMap::new(),
        questions: HashMap::new(),
        next: 0,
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

impl Door {
    fn update(&self, session: &str, u: Value) {
        self.out.send(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": u } }));
    }
    fn result(&self, id: &Value, r: Value) {
        self.out.send(&json!({ "jsonrpc": "2.0", "id": id, "result": r }));
    }

    /// What can be typed instead of clicked in Trio's own window.
    fn commands(&self, chat: &str) {
        let all: Vec<Value> = [
            ("plan", "Write what you want after it: the lead proposes who does what"),
            ("go", "Start the plan, or go on with it"),
            ("test", "Run the project's tests on the finished work"),
            ("review", "Have the finished work reviewed"),
            ("hold", "Nobody begins anything new. With a name after it: only that one"),
            ("resume", "Those on hold go on"),
            ("issues", "What was seen on the way and nobody does yet"),
            ("issue", "Write down what should be done some time"),
            ("do", "Have an issue done: its number after it, or GH- and its number on GitHub"),
            ("github", "The project's open issues on GitHub"),
            ("pr", "This chat's work as a pull request (shows it first)"),
            ("changes", "Files changed"),
            ("undo", "Take the last turn's changes back"),
            ("apply", "Put this chat's copy into your project (asks first)"),
        ]
        .iter()
        .map(|(n, d)| json!({ "name": n, "description": d }))
        .collect();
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
                let all: Vec<Value> = self
                    .hub
                    .list(p["cwd"].as_str())
                    .iter()
                    .map(|c| json!({ "sessionId": c.id, "cwd": c.cwd, "title": c.title, "updatedAt": iso(c.updated) }))
                    .collect();
                json!({ "sessions": all })
            }
            "session/new" => {
                let cwd = p["cwd"].as_str().ok_or((-32602, "no cwd".to_string()))?;
                let chat = crate::base::ids::uuid_v4();
                let draft = Draft {
                    cwd: cwd.into(),
                    lead: choose::first().ok(),
                    mode: modes::ASK.into(),
                    copy: false,
                    mine: false,
                    side: false,
                    team: None,
                };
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
                                d.mine = d.kept().is_some_and(|t| t.mine);
                            }
                        }
                        "mode" => d.mode = modes::known(to).map_err(bad)?.into(),
                        "leads" => d.mine = to == "you",
                        "side" => {
                            if to == "all" {
                                crate::team::saved::copy::possible(&d.cwd).map_err(bad)?;
                            }
                            d.side = to == "all";
                        }
                        "place" => d.copy = to == "copy",
                        _ => return Err(odd()),
                    }
                    json!({ "configOptions": d.options() })
                } else {
                    match what {
                        "lead" => self.hub.switch(&chat, LEAD, to, None).map_err(bad)?,
                        "mode" => self.hub.mode(&chat, None, to).map_err(bad)?,
                        "leads" => self.hub.who_leads(&chat, to == "you").map_err(bad)?,
                        "side" => self.hub.side_by_side(&chat, to == "all").map_err(bad)?,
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
                        Some(t) => self.hub.new_with(
                            &d.cwd,
                            t,
                            Some(chat.clone()),
                            Some(d.mode.as_str()).filter(|m| d.kept().is_none_or(|t| t.seats[0].mode != *m)),
                            d.copy,
                        ),
                        None => self.hub.new_chat(&d.cwd, d.lead.as_deref(), Some(chat.clone()), Some(&d.mode), d.copy),
                    }
                    .and_then(|_| self.hub.who_leads(&chat, d.mine))
                    .and_then(|()| self.hub.side_by_side(&chat, d.side))
                    .map_err(bad)?;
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
}
