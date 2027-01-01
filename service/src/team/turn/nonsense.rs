//! Whatever an agent sends, Trio goes on. Real messages are bent in every way that came to mind, many thousand times, and
//! handed to the code that hears them: no crash, no endless text, no yes that nobody gave.
//!
//! `TRIO_ROUNDS=2000000 cargo test --release nonsense` looks longer; `TRIO_SEED` starts somewhere else.

use crate::team::room::Room;
use crate::team::seat::{Agent, Session};
use crate::team::turn::steps::seen;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// No line of a chat is longer: the window has to draw it.
const LONG: usize = 60_000;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, of: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % of.max(1)
    }
    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}

fn words(d: &mut Dice) -> String {
    let odd = [
        "",
        " ",
        "\0",
        "\n",
        "\r\n",
        "…",
        "é",
        "👩‍👩‍👧‍👦",
        "\u{202e}",
        "\u{e0041}",
        "\u{ad}",
        "\u{1b}[31m",
        "..",
        "/",
        "\\",
        "C:\\",
        "\\\\?\\C:\\x",
        "//x/y",
        "\"",
        "\"\"",
        " -Command ",
        "powershell.exe -Command \"",
        "\"é",
        "@lead",
        "trio",
        "team",
        "{}",
        "%s",
        "NUL",
        "a:b",
        "İ",
        "ß",
        "ﬃ",
    ];
    let n = 1 + d.roll(4);
    let text: String = (0..n).map(|_| *d.one(&odd)).collect();
    if d.roll(60) == 0 { text.repeat(20_000) } else { text }
}

fn odd(d: &mut Dice) -> Value {
    match d.roll(9) {
        0 => Value::Null,
        1 => json!(d.roll(2) == 0),
        2 => json!(*d.one(&[-1i64, 0, 1, i64::MAX, i64::MIN])),
        3 => json!(*d.one(&[1e308, -0.0, 1.5])),
        4 => json!([]),
        5 => json!({}),
        6 => json!([words(d), null, 1]),
        7 => json!({ "type": "text", "text": words(d) }),
        _ => json!(words(d)),
    }
}

/// Changes one place of `v`, as deep as chance has it.
fn bend(v: &mut Value, d: &mut Dice) {
    if d.roll(4) > 0 {
        match v {
            Value::Object(o) if !o.is_empty() => {
                let key = o.keys().nth(d.roll(o.len())).cloned().unwrap_or_default();
                return match d.roll(12) {
                    0 => drop(o.remove(&key)),
                    1 => drop(o.insert(words(d), odd(d))),
                    _ => bend(&mut o[&key], d),
                };
            }
            Value::Array(a) if !a.is_empty() => {
                let i = d.roll(a.len());
                return match d.roll(12) {
                    0 => drop(a.remove(i)),
                    1 => a.push(a[i].clone()),
                    _ => bend(&mut a[i], d),
                };
            }
            Value::String(s) if d.roll(3) > 0 => {
                let at = s.char_indices().map(|c| c.0).nth(d.roll(s.chars().count().max(1))).unwrap_or(0);
                return if d.roll(3) == 0 { s.truncate(at) } else { s.insert_str(at, &words(d)) };
            }
            _ => {}
        }
    }
    *v = odd(d);
}

/// What real agents sent, cut down to what Trio looks at.
fn updates() -> Vec<Value> {
    vec![
        json!({ "sessionUpdate": "agent_message_chunk", "messageId": "m1", "content": { "type": "text", "text": "I changed `a.py`." } }),
        json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "More." } }),
        json!({ "sessionUpdate": "plan", "entries": [{ "content": "Read", "status": "completed" }, { "content": "Write", "status": "in_progress" }] }),
        json!({ "sessionUpdate": "usage_update", "used": 5000, "size": 200000, "cost": { "amount": 0.4, "currency": "USD" } }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Edit a.py", "kind": "edit", "status": "pending",
            "locations": [{ "path": "/none/src/a.py", "line": 3 }], "rawInput": { "file_path": "/none/src/a.py" } }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed",
            "content": [{ "type": "diff", "path": "a.py", "oldText": "a\nb", "newText": "a" }] }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "t2", "title": "\"C:\\Windows\\powershell.exe\" -Command \"npm test\"", "kind": "execute",
            "rawInput": { "command": ["npm", "test"], "cwd": "/none" } }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t2", "status": "failed", "rawOutput": { "output": "1 failed" },
            "content": [{ "type": "content", "content": { "type": "text", "text": "1 failed, 3 passed" } }] }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "t3", "title": "trio", "kind": "other",
            "rawInput": { "server": "trio", "tool": "give_task", "arguments": { "to": "@Builder", "task": "x" } } }),
    ]
}

fn asks() -> Vec<Value> {
    let options = json!([{ "optionId": "y", "kind": "allow_once" }, { "optionId": "a", "kind": "allow_always" }, { "optionId": "n", "kind": "reject_once" }]);
    let call = |c: Value| json!({ "sessionId": "s", "toolCall": c, "options": options });
    vec![
        call(json!({ "toolCallId": "t2", "title": "npm test", "kind": "execute", "rawInput": { "command": "npm test", "cwd": "/none" } })),
        call(
            json!({ "toolCallId": "t1", "title": "Edit", "kind": "edit", "locations": [{ "path": "/none/src/a.py" }], "rawInput": { "file_path": "/none/src/a.py" } }),
        ),
        call(json!({ "toolCallId": "t3", "rawInput": { "server": "trio", "tool": "team", "arguments": {} } })),
        call(json!({ "toolCallId": "t9", "title": "rm -rf /" })),
    ]
}

/// Keeps what Trio answered.
#[derive(Default)]
struct Heard(Mutex<Vec<Value>>);

impl Agent for Heard {
    fn session(self: Arc<Self>, _: Option<&str>, _: Value, _: Option<&str>) -> Result<Session, String> {
        Err("none".into())
    }
    fn prompt(&self, _: &str, _: &str, _: &dyn Fn() -> bool) -> Result<String, String> {
        Err("none".into())
    }
    fn cancel(&self, _: &str) {}
    fn reply(&self, _: &Value, outcome: Value) {
        self.0.lock().unwrap().push(outcome);
    }
    fn alive(&self) -> bool {
        true
    }
    fn stop(&self) {}
}

fn room(mode: &str, agent: &Arc<Heard>) -> Room {
    let seat = |h: &str, n: &str| json!({ "handle": h, "name": n, "agent": "x", "provider": "X", "role": "", "mode": mode });
    let chat = json!({ "id": "c", "cwd": "/none", "title": "t", "request": "", "since": 0, "started": 0, "tasks": [], "says": [], "asks": [],
        "next": 0, "created": 0, "updated": 0, "seats": [seat("lead", "Lead"), seat("builder", "Builder")] });
    let mut r = Room::new(serde_json::from_value(chat).unwrap(), false);
    let d = r.desks.entry("lead".into()).or_default();
    d.working = true;
    d.agent = Some(agent.clone());
    r
}

/// What has to hold after every message.
fn holds(r: &Room, mode: &str, last: &Value, agent: &Heard) {
    for l in r.desks["lead"].lines.iter().rev().take(3) {
        assert!(l.text.chars().count() <= LONG, "a {} line of {} letters", l.kind, l.text.chars().count());
    }
    if let Some(a) = r.chat.asks.last() {
        assert_eq!(seen(&a.command), a.command, "a question hides something");
        assert!(!a.command.trim().is_empty(), "a question about nothing");
        assert!(a.command.chars().count() <= LONG, "a question of {} letters", a.command.chars().count());
    }
    let yes = agent.0.lock().unwrap().drain(..).any(|o| ["y", "a"].iter().any(|k| o["optionId"] == *k));
    if yes && mode != "edit" {
        let raw = &last["toolCall"]["rawInput"];
        assert!(raw["server"] == "trio" || raw["ServerName"] == "trio", "nobody allowed this: {last}");
        assert!(raw["command"].is_null(), "nobody allowed this command: {last}");
    }
    let kept = serde_json::to_string(&r.chat).unwrap();
    assert!(serde_json::from_str::<crate::team::store::Chat>(&kept).is_ok(), "the chat can no longer be read");
}

/// Found by the test below after two million messages.
#[test]
fn a_chat_with_an_endless_bill_can_still_be_read() {
    let agent = Arc::new(Heard::default());
    let mut r = room("ask", &agent);
    for cost in [1e308, 0.0, 1e308] {
        let m = json!({ "sessionUpdate": "usage_update", "cost": { "amount": cost, "currency": "USD" } });
        r.heard("lead", &m);
        holds(&r, "ask", &m, &agent);
    }
}

/// A fault of the JSON package once (RUSTSEC-2026-0650): text in text in text, until the program was gone with all its chats.
#[test]
fn a_message_as_deep_as_it_likes_ends_nothing() {
    let mut deep = "1".to_string();
    for _ in 0..400 {
        let text = format!("{}{deep}{}", "[".repeat(120), "]".repeat(120)).replace('\\', "\\u005c").replace('"', "\\u0022");
        deep = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
        if deep.len() > 20_000_000 {
            break;
        }
    }
    let _ = serde_json::from_str::<Value>(&deep);
    let _ = serde_json::from_str::<Value>(&"[".repeat(1_000_000));
}

#[test]
fn nonsense_from_an_agent_is_survived() {
    let number = |k: &str| std::env::var(k).ok().and_then(|n| n.parse::<u64>().ok());
    let (rounds, seed) = (number("TRIO_ROUNDS").unwrap_or(40_000), number("TRIO_SEED").unwrap_or(1));
    let (updates, asks, parts) = (updates(), asks(), 4);
    std::thread::scope(|s| {
        for part in 0..parts {
            let (updates, asks) = (&updates, &asks);
            s.spawn(move || {
                let mut d = Dice((seed * parts + part + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                let agent = Arc::new(Heard::default());
                let (mut mode, mut r) = ("ask", room("ask", &agent));
                for i in 0..rounds / parts {
                    if i % 60 == 0 {
                        mode = d.one(&["ask", "read", "edit"]);
                        r = room(mode, &agent);
                    }
                    let asks_now = d.roll(4) == 0;
                    let mut m = d.one(if asks_now { asks } else { updates }).clone();
                    (0..d.roll(4)).for_each(|_| bend(&mut m, &mut d));
                    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if asks_now {
                            r.asked("lead", json!(i), &m)
                        } else {
                            r.heard("lead", &m)
                        }
                        holds(&r, mode, &m, &agent);
                    }));
                    if done.is_err() {
                        let said: String = m.to_string().chars().take(900).collect();
                        panic!("seed {seed}, round {i}, mode {mode}: {said}");
                    }
                }
            });
        }
    });
}
