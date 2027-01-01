//! What an agent reports during a turn (its words, its steps, its questions), turned into the chat's record.

use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::seat::Ears;
use crate::team::store::{Ask, Far, Trouble, Wants, now};
use crate::team::turn::free::files_of;
use crate::team::turn::steps::{askable, both_ends, elsewhere, ours, raw_command, seen, text_of, unwrap_shell};
use serde_json::{Value, json};
use std::sync::Arc;

/// The same step failing the same way, or rounds of edits with failing tests, before the person is told.
const AGAIN: u32 = 3;
/// A message that is longer gets no more added.
const WORDS: usize = 24_000;
/// What is longer is no file on any computer.
const PATH: usize = 32_768;

pub(crate) struct SeatEars {
    pub(crate) hub: Arc<Hub>,
    pub(crate) chat: String,
    pub(crate) seat: String,
}

impl Ears for SeatEars {
    fn update(&self, u: &Value) {
        self.hub.with(&self.chat, |r| r.heard(&self.seat, u));
    }
    fn permission(&self, id: Value, p: &Value) {
        self.hub.with(&self.chat, |r| r.asked(&self.seat, id, p));
    }
    fn settled(&self, id: &Value, ok: bool) {
        self.hub.with(&self.chat, |r| {
            let same = |r: &Room, k: &str| r.chat.asks.iter().any(|a| a.id == k && a.seat == self.seat);
            if let Some(q) = r.open.iter().find(|(k, o)| o.1 == *id && same(r, k)).map(|(k, _)| k.clone()) {
                r.answer(&q, Some(ok));
            }
        });
    }
    fn typed(&self, text: &str, fresh: bool) -> bool {
        // Claude Code goes on by itself when a step in the background has ended.
        let own = text.trim_start().starts_with('<');
        let shown = if own { "A step in the background has ended" } else { text.trim() };
        let notes = self
            .hub
            .with_all(&self.chat, |r, others, _| {
                // What the person types into the terminal is theirs, so it is not held back: only told.
                if fresh && !r.apart(&self.seat) && r.chat.seat(&self.seat).is_some_and(|s| s.mode != crate::team::modes::READ) {
                    let other = r.writer(&self.seat).and_then(|h| r.chat.seat(h)).map(|s| s.name.clone());
                    let other = other.or_else(|| {
                        others.iter().find(|o| crate::base::disk::overlap(&o.1, r.chat.place())).map(|o| format!("the chat \"{}\"", o.0))
                    });
                    if let Some(o) = other {
                        r.say(
                            Some("trio"),
                            None,
                            &format!("Careful: {o} changes files in the same folder now, and this was typed straight into the terminal."),
                        );
                    }
                }
                if !own {
                    r.say(None, Some(&self.seat), shown);
                    if self.seat == crate::team::store::LEAD {
                        r.request(shown);
                    }
                }
                if !fresh || r.desks.get(&self.seat).is_none_or(|d| d.working) {
                    return None;
                }
                if !own {
                    r.afresh();
                }
                r.queue(&self.seat, None, shown, false);
                let note = r.desks.get_mut(&self.seat)?.queue.pop_back()?;
                let notes = vec![note];
                r.begin(&self.seat, &notes);
                Some(notes)
            })
            .flatten();
        let begins = notes.is_some();
        if let Some(notes) = notes {
            self.hub.run(&self.chat, &self.seat, notes);
        }
        begins
    }
    fn note(&self, text: &str) {
        self.hub.with(&self.chat, |r| {
            if let Some(s) = r.chat.seat_mut(&self.seat) {
                s.look = true;
            }
            r.say(Some("trio"), None, text)
        });
    }
}

impl Room {
    pub(crate) fn heard(&mut self, seat: &str, u: &Value) {
        if u["sessionUpdate"] == "usage_update" {
            return self.usage(seat, u);
        }
        // A session that is being continued can repeat itself before its turn starts.
        if !self.desks.get(seat).is_some_and(|d| d.working) {
            return;
        }
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => self.heard_words(seat, u),
            "plan" => self.heard_far(seat, u),
            "tool_call" | "tool_call_update" => {
                if let Some(id) = u["toolCallId"].as_str() {
                    self.heard_step(seat, id, u);
                    self.heard_end(seat, id, u);
                }
            }
            _ => {}
        }
    }

    /// The agent's own list of what it has to do.
    fn heard_far(&mut self, seat: &str, u: &Value) {
        let all = u["entries"].as_array().map(Vec::as_slice).unwrap_or_default();
        let is = |state: &'static str| all.iter().filter(move |e| e["status"] == state);
        let at = is("in_progress").next().and_then(|e| e["content"].as_str()).unwrap_or("");
        let far = (!all.is_empty()).then(|| Far { done: is("completed").count(), of: all.len(), at: crate::team::store::short(at, 90) });
        let mut new = false;
        for t in self.chat.tasks.iter_mut().filter(|t| t.seat == seat && t.started.is_some() && t.ended.is_none() && t.far != far) {
            t.far = far.clone();
            new = true;
        }
        if new {
            self.rev += 1;
            self.touch();
        }
    }

    fn heard_words(&mut self, seat: &str, u: &Value) {
        let text = u["content"]["text"].as_str().unwrap_or("");
        let id = u["messageId"].as_str().map(str::to_string);
        if text.is_empty() {
            return;
        }
        let last = self.desks[seat].lines.last().filter(|l| l.kind == "text" && l.id == id).map(|l| l.text.len());
        match last {
            Some(len) if len < WORDS => {
                let at = self.desks[seat].lines.len() - 1;
                self.change(seat, at, |l| l.text.extend(text.chars().take(WORDS)));
            }
            Some(_) => {}
            None => self.line(seat, "text", |l| {
                l.id = id;
                l.text = text.trim_start().into();
            }),
        }
    }

    /// A step begins, or more is known about it.
    fn heard_step(&mut self, seat: &str, id: &str, u: &Value) {
        let at = self.desks[seat].lines.iter().rposition(|l| l.kind == "tool" && l.id.as_deref() == Some(id));
        // An update leaves out what stayed the same.
        let (old_kind, old_path) = at
            .map(|i| {
                let l = &self.desks[seat].lines[i];
                (l.tool.clone(), l.path.clone())
            })
            .unwrap_or_default();
        let path = u["locations"][0]["path"]
            .as_str()
            .or_else(|| ["filePath", "file_path", "path", "AbsolutePath"].iter().find_map(|k| u["rawInput"][k].as_str()))
            .filter(|p| p.len() <= PATH)
            .map(|p| self.at_home(seat, p))
            .or(old_path);
        let title = self.step_title(u, u["kind"].as_str().or(old_kind.as_deref()), path.as_deref());
        let runs = u["kind"].as_str().or(old_kind.as_deref()).is_none_or(|k| k == "execute");
        let away = elsewhere(u, self.spot(seat));
        if let Some(d) = self.desks.get_mut(seat) {
            if away {
                d.away.insert(id.into());
            }
            let files = files_of(u);
            if !files.is_empty() {
                d.files.entry(id.into()).or_default().extend(files);
            }
            if let Some(c) = raw_command(u).filter(|_| runs) {
                d.full.insert(id.into(), (true, c));
            } else if let Some(t) = u["title"].as_str()
                && !d.full.get(id).is_some_and(|f| f.0)
            {
                if title.as_ref().is_some_and(|t| t.ends_with('…')) {
                    d.full.insert(id.into(), (false, unwrap_shell(t)))
                } else {
                    d.full.remove(id)
                };
            }
        }
        let kind = if ours(u).is_some() { Some("other".to_string()) } else { u["kind"].as_str().map(str::to_string) };
        match at {
            None => {
                let (tool, what) = (kind.clone().unwrap_or_else(|| "other".into()), title.clone().unwrap_or_default());
                let mut step =
                    crate::agents::trouble::Step::new(&tool, &what, tool == "execute" && crate::team::turn::finish::runs_tests(&what), "");
                step.edits = path.clone().filter(|_| tool == "edit");
                if let Some(d) = self.desks.get_mut(seat) {
                    d.trouble.begin(id, step);
                }
                self.line(seat, "tool", |l| {
                    l.id = Some(id.into());
                    l.tool = kind.or(Some("other".into()));
                    l.text = title.unwrap_or_else(|| "Uses a tool".into());
                    l.path = path;
                });
            }
            Some(at) => {
                let old = &self.desks[seat].lines[at];
                if title.as_ref().is_some_and(|t| *t != old.text) || kind.as_ref().is_some_and(|k| Some(k) != old.tool.as_ref()) {
                    self.change(seat, at, |l| {
                        l.text = title.unwrap_or(std::mem::take(&mut l.text));
                        l.tool = kind.or(l.tool.take());
                        l.path = path.or(l.path.take());
                    });
                }
            }
        }
    }

    fn heard_end(&mut self, seat: &str, id: &str, u: &Value) {
        let done = u["status"].as_str().filter(|s| matches!(*s, "completed" | "failed"));
        if let Some(done) = done
            && !self.desks[seat].lines.iter().rev().any(|l| l.kind == "tool_end" && l.id.as_deref() == Some(id))
        {
            let mut text = text_of(&u["content"]);
            if text.is_empty() {
                text = u["rawOutput"].as_str().or_else(|| u["rawOutput"]["output"].as_str()).unwrap_or("").to_string();
            }
            let step = self.desks[seat].lines.iter().rev().find(|l| l.kind == "tool" && l.id.as_deref() == Some(id));
            let ok = step.map_or(done == "completed", |l| crate::team::turn::finish::worked(l, done == "completed", &text));
            if let Some(d) = self.desks.get_mut(seat) {
                d.trouble.result(id, !ok, &text);
            }
            self.watch(seat);
            self.line(seat, "tool_end", |l| {
                l.id = Some(id.into());
                l.ok = Some(ok);
                l.text = both_ends(&text);
            });
        }
    }

    /// Tell the person once per turn when an agent gets nowhere.
    fn watch(&mut self, seat: &str) {
        let Some(d) = self.desks.get_mut(seat) else { return };
        let (repeats, rounds) = (d.trouble.repeats(), d.trouble.rounds);
        if d.told || (repeats < AGAIN && rounds < AGAIN) {
            return;
        }
        d.told = true;
        let what = if repeats >= AGAIN {
            format!("the same step failed the same way {repeats} times")
        } else {
            format!("{rounds} rounds of edits and the tests still fail")
        };
        let note = format!("{}: {what}. It goes on; stop it or write to it if that is wrong.", self.chat.name(seat));
        self.alarm(&note, Trouble::looping(seat));
    }

    pub(crate) fn asked(&mut self, seat: &str, request: Value, p: &Value) {
        let Some(agent) = self.desks.get(seat).and_then(|d| d.agent.clone()) else { return };
        let find = |kinds: [&str; 2]| {
            kinds
                .iter()
                .find_map(|k| p["options"].as_array()?.iter().find(|o| o["kind"] == *k).map(|o| o["optionId"].clone()))
                .unwrap_or(Value::Null)
        };
        let (yes, no) = (find(["allow_once", "allow_always"]), find(["reject_once", "reject_always"]));
        // Working with the team is what the chat is for. `add_teammate` asks the person itself.
        if ours(&p["toolCall"]).is_some() && !yes.is_null() {
            agent.reply(&request, json!({ "outcome": "selected", "optionId": yes }));
            return;
        }
        // Looking is all it may do, whatever its own settings let it ask for.
        let refused = self.chat.seat(seat).is_some_and(|s| s.mode == crate::team::modes::READ);
        let id = self.chat.id_for("q");
        // Some agents only say what they want in the tool call they announced before.
        let call = &p["toolCall"];
        let d = &self.desks[seat];
        let told = call["toolCallId"].as_str().and_then(|id| d.full.get(id));
        let line =
            || d.lines.iter().rev().find(|l| l.kind == "tool" && l.id.as_deref() == call["toolCallId"].as_str()).map(|l| l.text.clone());
        let kind = call["kind"].as_str().map(str::to_string).or_else(|| {
            let id = call["toolCallId"].as_str()?;
            d.lines.iter().rev().find(|l| l.kind == "tool" && l.id.as_deref() == Some(id))?.tool.clone()
        });
        let runs = raw_command(call).is_some() || told.is_some_and(|t| t.0) || kind.as_deref().is_none_or(|k| k == "execute");
        // The command itself comes before any name for it.
        let mut command = raw_command(call)
            .or_else(|| told.filter(|t| t.0).map(|t| t.1.clone()))
            .or_else(|| call["title"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string))
            .or_else(|| told.map(|t| t.1.clone()))
            .or_else(line)
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "use a tool".into());
        // Files read better from the project on. A shell command stays exactly as it would run.
        if call["kind"].as_str().is_some_and(|k| k != "execute") {
            let here = self.spot(seat).replace('/', "\\");
            for from in [format!("{here}\\"), format!("{}/", here.replace('\\', "/"))] {
                command = command.replace(&from, "");
            }
            // Some agents name only the file.
            if call["kind"] == "edit" && !command.trim().contains(char::is_whitespace) {
                command = format!("Edit {command}");
            }
        }
        // Never by a name for it, or when it runs somewhere else than usual.
        let away = elsewhere(call, self.spot(seat)) || call["toolCallId"].as_str().is_some_and(|id| d.away.contains(id));
        let real = !away && (raw_command(call).is_some() || told.is_some_and(|t| t.0)) && seen(&command) == command;
        let lasting = !p["options"].as_array().is_some_and(|o| o.iter().any(|o| o["kind"] == "allow_once"));
        if lasting {
            command += "\n(From then on without asking: this agent offers no single yes)";
        }
        let (command, whole) = askable(&seen(&command));
        let always = real && whole && !lasting && !refused;
        let known = always && self.always(&command) && !self.desks[seat].stopping;
        if known || !lasting && !yes.is_null() && self.free_to_edit(seat, call, kind.as_deref()) {
            agent.reply(&request, json!({ "outcome": "selected", "optionId": yes }));
            return;
        }
        self.open.insert(id.clone(), (Some(agent), request, yes, no));
        self.chat.asks.push(Ask {
            id: id.clone(),
            seat: seat.into(),
            command: command.clone(),
            at: now(),
            answered: None,
            allowed: None,
            wants: if runs { Wants::Command } else { Wants::Step },
            lasting,
            always,
        });
        self.line(seat, "ask", |l| {
            l.id = Some(id.clone());
            l.text = command;
        });
        if self.desks[seat].stopping {
            self.answer(&id, None);
        } else if refused {
            self.answer(&id, Some(false));
        }
    }
}
