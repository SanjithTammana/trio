//! What Claude Code says while it works, through the hooks it is started with.

use crate::team::claude::words::{result, step, unwrapped};
use crate::team::claude::{Claude, NAME, State, bare};
use serde_json::{Value, json};
use std::sync::MutexGuard;
use std::time::Duration;

impl Claude {
    /// What Claude Code reports. The answer goes back to it; only a permission has one.
    pub fn hook(&self, e: &Value) -> Value {
        let text = |k: &str| e[k].as_str().unwrap_or("");
        let mut s = self.lock();
        if let Some(id) = e["session_id"].as_str() {
            s.session = Some(id.into());
        }
        match text("hook_event_name") {
            "SessionStart" => {
                s.up = true;
                s.model = e["model"].as_str().map(str::to_string).or(s.model.take());
            }
            "UserPromptSubmit" => {
                let prompt = &unwrapped(text("prompt"));
                s.draft = false;
                s.wrote = false;
                let ours = s.sent.as_ref().is_some_and(|t| bare(prompt).starts_with(&t.chars().take(60).collect::<String>()));
                if ours && std::mem::take(&mut s.refuse) {
                    s.sent = None;
                    drop(s);
                    self.end(Ok("cancelled".into()));
                    return json!({ "decision": "block", "reason": "Stopped" });
                }
                if ours {
                    s.sent = None;
                    s.busy = true;
                } else {
                    let fresh = !s.busy;
                    s.busy = true;
                    // The turn of what was typed before may not have looked at its end yet.
                    let first = fresh && !s.begun;
                    if first {
                        (s.begun, s.ended) = (true, None);
                    }
                    drop(s);
                    if !self.ears.typed(prompt, fresh) && first {
                        // No turn waits for this one, so the next message must not take it for its own.
                        self.lock().begun = false;
                    }
                }
            }
            // It works: the message was taken, whatever became of the report about it.
            "MessageDisplay" => {
                s.taken();
                let more = text("delta");
                s.wrote |= !more.trim().is_empty();
                drop(s);
                self.ears.update(&json!({ "sessionUpdate": "agent_message_chunk", "messageId": e["message_id"], "content": { "type": "text", "text": more } }));
            }
            "PreToolUse" => {
                s.taken();
                s.wrote = false;
                drop(s);
                let mut u = step(e);
                u["sessionUpdate"] = json!("tool_call");
                u["status"] = json!("in_progress");
                self.ears.update(&u);
            }
            k @ ("PostToolUse" | "PostToolUseFailure" | "PermissionDenied") => {
                let ok = k == "PostToolUse";
                self.settle(s, Some((text("tool_name"), &e["tool_input"])), ok);
                let mut u = step(e);
                u["sessionUpdate"] = json!("tool_call_update");
                u["status"] = json!(if ok { "completed" } else { "failed" });
                u["content"] = json!([{ "type": "content", "content": { "type": "text", "text": if ok { result(&e["tool_response"]) } else { e["error"].as_str().or(e["reason"].as_str()).unwrap_or("It was refused").to_string() } } }]);
                self.ears.update(&u);
            }
            "PermissionRequest" => return self.question(s, e),
            "Stop" => {
                let last = text("last_assistant_message").to_string();
                let missing = !s.wrote && !last.trim().is_empty();
                self.settle(s, None, false);
                if missing {
                    self.ears.update(&json!({ "sessionUpdate": "agent_message_chunk", "messageId": "last", "content": { "type": "text", "text": last } }));
                }
                self.end(Ok("end_turn".into()));
            }
            "StopFailure" => {
                self.settle(s, None, false);
                let why = [text("last_assistant_message"), text("error_details"), text("error")]
                    .into_iter()
                    .find(|t| !t.is_empty())
                    .unwrap_or("it stopped")
                    .to_string();
                // The words Trio knows a used-up plan by.
                let why = if text("error") == "rate_limit" && crate::agents::limits::limit_stop(&why, chrono::Local::now()).is_none() {
                    format!("You've hit your usage limit. {why}")
                } else {
                    why
                };
                self.end(Err(format!("{NAME}: {why}")));
            }
            "Interrupt" => {
                self.settle(s, None, false);
                self.end(Ok("cancelled".into()));
            }
            _ => {}
        }
        self.turned.notify_all();
        json!({})
    }

    fn end(&self, how: Result<String, String>) {
        let mut s = self.lock();
        s.busy = false;
        s.ended = Some(how);
        drop(s);
        self.turned.notify_all();
    }

    /// Claude asks to do something: ask in the chat, while the terminal shows the same question.
    /// Whichever is answered first counts.
    fn question(&self, mut s: MutexGuard<'_, State>, e: &Value) -> Value {
        s.next += 1;
        let id = s.next;
        s.asks.insert(id, (e["tool_name"].as_str().unwrap_or("").into(), e["tool_input"].clone(), None));
        drop(s);
        self.ears.permission(json!(id), &json!({ "toolCall": step(e), "options": [{ "optionId": "yes", "kind": "allow_once" }, { "optionId": "no", "kind": "reject_once" }] }));
        let mut s = self.lock();
        let answer = loop {
            match s.asks.get(&id) {
                Some((_, _, None)) if !s.gone => s = self.wait(s, Duration::from_secs(5)),
                Some((_, _, Some(a))) => break *a,
                _ => break None,
            }
        };
        s.asks.remove(&id);
        let decision = match answer {
            Some(true) => json!({ "behavior": "allow" }),
            Some(false) => json!({ "behavior": "deny", "message": "The person said no." }),
            None => return json!({}),
        };
        json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } })
    }

    /// Questions that were answered in the terminal: about this step, or all of them when the turn is over.
    fn settle(&self, mut s: MutexGuard<'_, State>, about: Option<(&str, &Value)>, ok: bool) {
        let done: Vec<u64> =
            s.asks.iter().filter(|(_, a)| a.2.is_none() && about.is_none_or(|(t, i)| a.0 == t && a.1 == *i)).map(|(id, _)| *id).collect();
        for id in &done {
            if let Some(a) = s.asks.get_mut(id) {
                a.2 = Some(None);
            }
        }
        drop(s);
        self.turned.notify_all();
        done.iter().for_each(|id| self.ears.settled(&json!(id), ok));
    }
}
