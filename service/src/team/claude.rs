//! Claude Code as a teammate, in a real terminal: the program the person installed, unchanged and
//! signed in by themself. Trio never sees or handles that sign-in.
//!
//!   chat ──▶ typed into the terminal ──▶ claude ──▶ hooks (`trio team hook`) ──▶ chat
//!
//! Trio keeps the terminal, so it goes on while no window shows it. The person can open it at any
//! time and type there; what they type and what comes of it is part of the chat too. What Claude
//! says, each step, its questions and the end of a turn arrive through Claude Code's own hooks,
//! which are given to this one session only (`--settings`): no settings file is changed.

use super::seat::{Agent, Ears, Session};
use super::claude_words::{quiet, result, step, unwrapped, visible};
use super::{modes, store};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const KEY: &str = "claude-terminal";
pub const NAME: &str = "Claude Code";
/// How much of the terminal is shown again when a window opens it.
const KEPT: usize = 256 * 1024;
/// Without a sign of life for this long, the person is asked to look.
const LOOK: Duration = Duration::from_secs(15);
const LOOK_TEXT: &str = "Claude Code waits for you in its terminal. Open it there: it may ask about this folder, its tools or your sign-in.";
/// The plain model used when the person's own default is a metered one.
const PLAIN: &str = "sonnet";

#[derive(Default)]
struct State {
    /// What is typed goes to a thread of its own, and how many pieces that has not written yet.
    write: Option<Sender<String>>,
    unwritten: Arc<AtomicUsize>,
    master: Option<Arc<Mutex<Box<dyn MasterPty + Send>>>>,
    kill: Option<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    size: (u16, u16),
    screen: VecDeque<u8>,
    windows: Vec<Sender<Vec<u8>>>,
    /// How often it wrote something to read, and when it last drew at all.
    drawn: (u64, Option<Instant>),
    up: bool,
    gone: bool,
    /// Ended by Trio: it does not come back.
    over: bool,
    /// Ended by Trio to start it again at once: its windows stay.
    again: bool,
    model: Option<String>,
    /// The session as Claude Code names it now; `/clear` starts another.
    session: Option<String>,
    /// Typed by Trio, not yet confirmed by Claude Code.
    sent: Option<String>,
    /// Stopped before Claude Code took what is being typed: it is turned away there.
    refuse: bool,
    /// The person started this turn in the terminal; the next `prompt` only waits for its end.
    begun: bool,
    busy: bool,
    ended: Option<Result<String, String>>,
    /// Something the person typed stands in the input line.
    draft: bool,
    /// Whether it wrote anything since its last step.
    wrote: bool,
    /// Its open questions: tool, input, answer.
    asks: HashMap<u64, (String, Value, Option<Option<bool>>)>,
    next: u64,
    /// Counts its programs: one that takes long to end must not touch what belongs to the next.
    run: u64,
}

impl State {
    fn taken(&mut self) {
        if self.sent.take().is_some() {
            self.busy = true;
        }
    }
}

pub struct Claude {
    cwd: String,
    mode: String,
    file: String,
    ears: Arc<dyn Ears>,
    state: Mutex<State>,
    turned: Condvar,
}

/// Letters only: Claude Code may show a pasted text with other white space.
fn bare(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).take(400).collect()
}

/// `claude` as the person installed it.
pub fn program() -> Option<PathBuf> {
    crate::agents::registry::which("claude")
}

impl Claude {
    pub fn new(cwd: &str, chat: &str, seat: &str, mode: &str, ears: Arc<dyn Ears>) -> Arc<Self> {
        let state = State { size: (120, 36), ..State::default() };
        Arc::new(Self { cwd: cwd.into(), mode: mode.into(), file: format!("{chat}-{seat}"), ears, state: Mutex::new(state), turned: Condvar::new() })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, s: MutexGuard<'a, State>, most: Duration) -> MutexGuard<'a, State> {
        self.turned.wait_timeout(s, most).unwrap_or_else(|e| e.into_inner()).0
    }

    /// The hooks, the team tools and what needs no question, for this session only.
    fn files(&self, tools: &Value) -> Result<[PathBuf; 3], String> {
        let dir = store::home()?.join("claude");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let t = &tools[0];
        let env: serde_json::Map<String, Value> = t["env"].as_array().into_iter().flatten().filter_map(|e| Some((e["name"].as_str()?.to_string(), e["value"].clone()))).collect();
        let mut args = t["args"].clone();
        let mut team = json!({ "mcpServers": { "trio": { "type": "stdio", "command": t["command"], "args": args, "env": env } } });
        if let (Some(all), Some(more)) = (team["mcpServers"].as_object_mut(), tools[1]["claude"].as_object()) {
            all.extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        // The same program and seat, as a hook.
        args[1] = json!("hook");
        let file = format!("{}-{}", self.file, crate::base::ids::uuid_v4());
        let word = |i: usize| t["args"][i].as_str().unwrap_or("");
        let (port, key) = super::wire::key("hook", word(3), word(5));
        let put = |name: String, text: &str| {
            let f = dir.join(name);
            // Only for this person to read.
            crate::base::sys::write_atomic(&f, text.as_bytes()).map(|()| f.clone()).map_err(|e| format!("{}: {e}", f.display()))
        };
        let pass = put(format!("{file}.pass"), &format!("{port} {key}"))?;
        args.as_array_mut().ok_or("no arguments")?.extend([json!("--pass"), json!(pass)]);
        let hook = |wait: u32| json!([{ "hooks": [{ "type": "command", "command": t["command"], "args": args, "timeout": wait }] }]);
        let mut hooks = serde_json::Map::new();
        for e in ["SessionStart", "UserPromptSubmit", "MessageDisplay", "PreToolUse", "PostToolUse", "PostToolUseFailure", "PermissionDenied", "Stop", "StopFailure", "Interrupt"] {
            hooks.insert(e.into(), hook(20));
        }
        hooks.insert("PermissionRequest".into(), hook(86_400));
        // It asks in the chat, in words, where the person sees it: not in a menu only the terminal has.
        let settings = json!({ "hooks": hooks, "permissions": { "allow": ["mcp__trio"], "deny": ["AskUserQuestion", "ExitPlanMode"] } });
        Ok([put(format!("{file}.json"), &settings.to_string())?, put(format!("{file}.tools.json"), &team.to_string())?, pass])
    }

    /// `files` go when it ends. With `again`, windows stay open when it ends: another try follows.
    fn open(self: &Arc<Self>, args: &[String], files: [PathBuf; 3], again: bool) -> Result<(), String> {
        let program = program().ok_or("Claude Code is not installed on this computer")?;
        let mut c = CommandBuilder::new(program);
        c.args(args);
        c.cwd(&self.cwd);
        for k in super::setup::left_out(super::setup::variables()) {
            c.env_remove(k);
        }
        c.env("TERM", "xterm-256color");
        c.env("COLORTERM", "truecolor");
        let mut s = self.lock();
        if s.over {
            return Err("Stopped".into());
        }
        let size = PtySize { cols: s.size.0, rows: s.size.1, pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size).map_err(|e| format!("no terminal: {e}"))?;
        let mut child = pair.slave.spawn_command(c).map_err(|e| format!("Claude Code could not start: {e}"))?;
        drop(pair.slave);
        let mut read = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut to = pair.master.take_writer().map_err(|e| e.to_string())?;
        // A terminal whose program does not read makes whoever writes to it wait, and resizing or closing
        // one waits for what it shows to be read. So nobody does any of that while holding the state.
        let (write, typed) = channel::<String>();
        let left = Arc::new(AtomicUsize::new(0));
        s.unwritten = left.clone();
        std::thread::spawn(move || {
            while let Ok(t) = typed.recv() {
                if to.write_all(t.as_bytes()).and_then(|()| to.flush()).is_err() {
                    return;
                }
                left.fetch_sub(1, Ordering::Relaxed);
            }
        });
        s.write = Some(write);
        s.master = Some(Arc::new(Mutex::new(pair.master)));
        s.kill = Some(child.clone_killer());
        (s.up, s.gone, s.busy, s.sent, s.ended, s.again) = (false, false, false, None, None, again);
        s.run += 1;
        let run = s.run;
        drop(s);
        let me = self.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 16 * 1024];
            while let Ok(n) = read.read(&mut b) {
                if n == 0 {
                    break;
                }
                me.shown(&b[..n]);
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            // What it still writes comes first.
            std::thread::sleep(Duration::from_millis(200));
            // They can hold keys, and nobody reads them any more.
            files.iter().for_each(|f| drop(std::fs::remove_file(f)));
            let mut s = me.lock();
            if s.run != run {
                return;
            }
            s.gone = true;
            // Dropping the terminal ends its reader too.
            let ended = (s.write.take(), s.master.take(), s.kill.take());
            s.asks.values_mut().for_each(|a| a.2 = Some(None));
            if !std::mem::take(&mut s.again) {
                s.windows.clear();
            }
            drop(s);
            me.turned.notify_all();
            drop(ended);
        });
        Ok(())
    }

    fn shown(&self, b: &[u8]) {
        let mut s = self.lock();
        s.screen.extend(b);
        let over = s.screen.len().saturating_sub(KEPT);
        s.screen.drain(..over);
        s.windows.retain(|w| w.send(b.to_vec()).is_ok());
        s.drawn = (s.drawn.0 + u64::from(visible(b)), Some(Instant::now()));
    }

    /// Paste the text and send it. Claude Code drops keys for a moment after it was interrupted, so this
    /// waits for a still screen, and presses Enter once, only after the paste is to be seen.
    fn send(&self, text: &str) {
        let nap = || std::thread::sleep(Duration::from_millis(50));
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) && self.lock().drawn.1.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            nap();
        }
        for _ in 0..5 {
            let before = self.lock().drawn.0;
            self.type_in(&format!("\u{1b}[200~{text}\u{1b}[201~"));
            let mut at = Instant::now();
            while at.elapsed() < Duration::from_millis(1500) {
                nap();
                let s = self.lock();
                if s.gone || s.over {
                    return;
                }
                // Not even there yet: pasting it again would only send it twice.
                if s.unwritten.load(Ordering::Relaxed) > 0 {
                    at = Instant::now();
                }
                if s.drawn.0 != before {
                    drop(s);
                    std::thread::sleep(Duration::from_millis(250));
                    self.type_in("\r");
                    return;
                }
            }
        }
    }

    fn type_in(&self, text: &str) {
        let s = self.lock();
        if let Some(w) = &s.write {
            s.unwritten.fetch_add(1, Ordering::Relaxed);
            let _ = w.send(text.into());
        }
    }

    /// The person types in a window that shows the terminal.
    pub fn keys(&self, text: &str) {
        self.lock().draft = !text.ends_with(['\r', '\u{3}']);
        self.type_in(text);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let mut s = self.lock();
        let to = (cols.clamp(20, 500), rows.clamp(5, 300));
        if s.size != to {
            s.size = to;
            let master = s.master.clone();
            drop(s);
            if let Some(m) = master {
                let m = m.lock().unwrap_or_else(|e| e.into_inner());
                // It may have changed again while another window did the same.
                let (cols, rows) = self.lock().size;
                let _ = m.resize(PtySize { cols, rows, pixel_width: 0, pixel_height: 0 });
            }
        }
    }

    /// Everything it shows from here on, after what it showed so far.
    pub fn watch(&self) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        let mut s = self.lock();
        let _ = tx.send(quiet(&s.screen.iter().copied().collect::<Vec<_>>()));
        s.windows.push(tx);
        rx
    }

    /// Wait until Claude Code is ready for a message.
    fn ready(&self) -> Result<bool, String> {
        let (start, mut told) = (Instant::now(), false);
        let mut s = self.lock();
        loop {
            if s.over {
                return Err("Stopped".into());
            }
            if s.up || s.gone {
                return Ok(s.up);
            }
            if !told && start.elapsed() > LOOK {
                told = true;
                drop(s);
                self.ears.note(LOOK_TEXT);
                s = self.lock();
                continue;
            }
            s = self.wait(s, Duration::from_millis(500));
        }
    }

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
                let why = [text("last_assistant_message"), text("error_details"), text("error")].into_iter().find(|t| !t.is_empty()).unwrap_or("it stopped").to_string();
                // The words Trio knows a used-up plan by.
                let why = if text("error") == "rate_limit" && crate::agents::limits::limit_stop(&why, chrono::Local::now()).is_none() { format!("You've hit your usage limit. {why}") } else { why };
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
        let done: Vec<u64> = s.asks.iter().filter(|(_, a)| a.2.is_none() && about.is_none_or(|(t, i)| a.0 == t && a.1 == *i)).map(|(id, _)| *id).collect();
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

impl Agent for Claude {
    fn session(self: Arc<Self>, earlier: Option<&str>, tools: Value, wanted: Option<&str>) -> Result<Session, String> {
        let mode = match self.mode.as_str() {
            modes::READ => "plan",
            modes::AUTO => "auto",
            _ => "default",
        };
        let mut model = wanted.map(str::to_string);
        let mut moved = None;
        let mut from = earlier.map(str::to_string);
        for _ in 0..4 {
            let id = from.clone().unwrap_or_else(crate::base::ids::uuid_v4);
            let files = self.files(&tools)?;
            let [settings, team, _] = &files;
            let mut args = vec!["--settings".to_string(), settings.display().to_string(), "--mcp-config".into(), team.display().to_string(), "--permission-mode".into(), mode.into()];
            args.extend([if from.is_some() { "--resume" } else { "--session-id" }.to_string(), id.clone()]);
            args.extend(model.iter().flat_map(|m| ["--model".to_string(), m.clone()]));
            // The person's own additions, as Air has them for its terminal agents.
            args.extend(std::env::var("TRIO_CLAUDE_ARGS").unwrap_or_default().split_whitespace().map(str::to_string));
            self.open(&args, files, from.is_some())?;
            if !self.ready()? {
                // It ended before it was ready: an old session that is gone, or the person left it.
                if from.take().is_some() {
                    continue;
                }
                return Err(format!("{NAME} was closed before it was ready. Open its terminal and see what it asks."));
            }
            let on = {
                let mut s = self.lock();
                s.again = false;
                s.model.clone()
            };
            // Only a model the person picked may be a metered one. It says which it is on once it is up,
            // before it was asked anything.
            if wanted.is_none() && model.is_none() && on.as_deref().is_none_or(|m| crate::agents::metered::family(m).is_some()) {
                moved = Some(on.map_or_else(|| format!("Using {PLAIN}: Claude Code did not say which model it is set to."), |on| format!("Using {PLAIN} instead of {on}, which is a metered model.")));
                model = Some(PLAIN.into());
                self.lock().again = true;
                self.close();
                continue;
            }
            return Ok(Session { id, continued: from.is_some(), model: on, moved, own: Some(mode.into()) });
        }
        Err(format!("{NAME} did not start"))
    }

    fn prompt(&self, _: &str, text: &str) -> Result<String, String> {
        let clean: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        let mut s = self.lock();
        if !std::mem::take(&mut s.begun) {
            s.ended = None;
            s.refuse = false;
            s.sent = Some(bare(&clean));
            let draft = std::mem::take(&mut s.draft);
            drop(s);
            // What the person was writing is put aside; Claude Code brings it back afterwards.
            if draft {
                self.type_in("\u{13}");
                std::thread::sleep(Duration::from_millis(150));
            }
            self.send(&clean);
            s = self.lock();
        }
        let (mut since, mut told) = (Instant::now(), false);
        loop {
            if let Some(e) = s.ended.take() {
                return e;
            }
            if s.gone {
                return Err(format!("{NAME} was closed. Your next message starts it again."));
            }
            if s.sent.is_none() {
                since = Instant::now();
            } else if !told && since.elapsed() > LOOK {
                // Never press Enter again: it could answer a question that only the terminal shows.
                told = true;
                drop(s);
                self.ears.note(LOOK_TEXT);
                s = self.lock();
                continue;
            }
            s = self.wait(s, Duration::from_millis(500));
        }
    }

    fn cancel(&self, _: &str) {
        let mut s = self.lock();
        if s.sent.is_some() {
            s.refuse = true;
            return;
        }
        drop(s);
        self.type_in("\u{1b}");
    }

    fn reply(&self, id: &Value, outcome: Value) {
        let mut s = self.lock();
        if let Some(a) = id.as_u64().and_then(|i| s.asks.get_mut(&i)).filter(|a| a.2.is_none()) {
            a.2 = Some(match outcome["optionId"].as_str() {
                Some("yes") => Some(true),
                Some(_) => Some(false),
                None => None,
            });
        }
        drop(s);
        self.turned.notify_all();
    }

    fn alive(&self) -> bool {
        let s = self.lock();
        !s.over && !s.gone
    }

    fn stop(&self) {
        self.lock().over = true;
        self.close();
        self.lock().windows.clear();
        self.turned.notify_all();
    }

    fn begun(&self) -> bool {
        self.lock().begun
    }

    fn watched(&self) -> bool {
        let mut s = self.lock();
        // An empty piece shows nothing and tells whether the window is still there.
        s.windows.retain(|w| w.send(Vec::new()).is_ok());
        !s.windows.is_empty()
    }

    fn terminal(self: Arc<Self>) -> Option<Arc<Claude>> {
        Some(self)
    }

    fn now_on(&self) -> Option<String> {
        self.lock().session.clone()
    }
}

impl Claude {
    /// End the program and wait until it is gone.
    fn close(&self) {
        let mut s = self.lock();
        if let Some(mut k) = s.kill.take() {
            let _ = k.kill();
        }
        let until = Instant::now() + Duration::from_secs(3);
        while !s.gone && s.master.is_some() && Instant::now() < until {
            s = self.wait(s, Duration::from_millis(200));
        }
    }
}
