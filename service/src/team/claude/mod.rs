//! Claude Code as a teammate, in a real terminal: the program the person installed, unchanged and
//! signed in by themself. Trio never sees or handles that sign-in.
//!
//!   chat ──▶ typed into the terminal ──▶ claude ──▶ hooks (`trio team hook`) ──▶ chat
//!
//! Trio keeps the terminal, so it goes on while no window shows it. The person can open it at any
//! time and type there; what they type and what comes of it is part of the chat too. What Claude
//! says, each step, its questions and the end of a turn arrive through Claude Code's own hooks,
//! which are given to this one session only (`--settings`): no settings file is changed.

mod hooks;
mod talk;
mod terminal;
mod words;

use crate::team::modes;
use crate::team::seat::{Agent, Ears, Session};
use crate::team::store;
use portable_pty::MasterPty;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const KEY: &str = "claude-terminal";
pub const NAME: &str = "Claude Code";
/// How much of the terminal is shown again when a window opens it.
pub(crate) const KEPT: usize = 256 * 1024;
/// Without a sign of life for this long, the person is asked to look.
const LOOK: Duration = Duration::from_secs(15);
const LOOK_TEXT: &str =
    "Claude Code waits for you in its terminal. Open it there: it may ask about this folder, its tools or your sign-in.";
/// The plain model used when the person's own default is a metered one.
const PLAIN: &str = "sonnet";

#[derive(Default)]
pub(crate) struct State {
    /// What is typed goes to a thread of its own, and how many pieces that has not written yet.
    pub(crate) write: Option<Sender<String>>,
    pub(crate) unwritten: Arc<AtomicUsize>,
    pub(crate) master: Option<Arc<Mutex<Box<dyn MasterPty + Send>>>>,
    pub(crate) kill: Option<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    pub(crate) size: (u16, u16),
    pub(crate) screen: VecDeque<u8>,
    pub(crate) windows: Vec<Sender<Vec<u8>>>,
    /// How often it wrote something to read, and when it last drew at all.
    pub(crate) drawn: (u64, Option<Instant>),
    pub(crate) up: bool,
    pub(crate) gone: bool,
    /// Ended by Trio: it does not come back.
    pub(crate) over: bool,
    /// Ended by Trio to start it again at once: its windows stay.
    pub(crate) again: bool,
    pub(crate) model: Option<String>,
    /// The session as Claude Code names it now; `/clear` starts another.
    pub(crate) session: Option<String>,
    /// Typed by Trio, not yet confirmed by Claude Code.
    pub(crate) sent: Option<String>,
    /// Stopped before Claude Code took what is being typed: it is turned away there.
    pub(crate) refuse: bool,
    /// The person started this turn in the terminal; the next `prompt` only waits for its end.
    pub(crate) begun: bool,
    pub(crate) busy: bool,
    pub(crate) ended: Option<Result<String, String>>,
    /// Something the person typed stands in the input line.
    pub(crate) draft: bool,
    pub(crate) talk: talk::Talk,
    /// Its open questions: tool, input, answer.
    pub(crate) asks: HashMap<u64, (String, Value, Option<Option<bool>>)>,
    pub(crate) next: u64,
    /// Counts its programs: one that takes long to end must not touch what belongs to the next.
    pub(crate) run: u64,
}

impl State {
    pub(crate) fn taken(&mut self) {
        if self.sent.take().is_some() {
            self.busy = true;
        }
    }
}

pub struct Claude {
    pub(crate) cwd: String,
    pub(crate) mode: String,
    pub(crate) file: String,
    pub(crate) ears: Arc<dyn Ears>,
    pub(crate) state: Mutex<State>,
    pub(crate) turned: Condvar,
}

/// Letters only: Claude Code may show a pasted text with other white space.
pub(crate) fn bare(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).take(400).collect()
}

/// `claude` as the person installed it.
pub fn program() -> Option<PathBuf> {
    crate::base::programs::which("claude")
}

impl Claude {
    pub fn new(cwd: &str, chat: &str, seat: &str, mode: &str, ears: Arc<dyn Ears>) -> Arc<Self> {
        let state = State { size: (120, 36), ..State::default() };
        Arc::new(Self {
            cwd: cwd.into(),
            mode: mode.into(),
            file: format!("{chat}-{seat}"),
            ears,
            state: Mutex::new(state),
            turned: Condvar::new(),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn wait<'a>(&self, s: MutexGuard<'a, State>, most: Duration) -> MutexGuard<'a, State> {
        self.turned.wait_timeout(s, most).unwrap_or_else(|e| e.into_inner()).0
    }

    /// Ask the person to look at the terminal.
    fn call<'a>(&'a self, s: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        drop(s);
        self.ears.note(LOOK_TEXT);
        self.lock()
    }

    /// The hooks, the team tools and what needs no question, for this session only.
    fn files(&self, tools: &Value) -> Result<[PathBuf; 3], String> {
        let dir = store::home()?.join("claude");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let t = &tools[0];
        let env: serde_json::Map<String, Value> =
            t["env"].as_array().into_iter().flatten().filter_map(|e| Some((e["name"].as_str()?.to_string(), e["value"].clone()))).collect();
        let mut args = t["args"].clone();
        let mut team = json!({ "mcpServers": { "trio": { "type": "stdio", "command": t["command"], "args": args, "env": env } } });
        if let (Some(all), Some(more)) = (team["mcpServers"].as_object_mut(), tools[1]["claude"].as_object()) {
            all.extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        // The same program and seat, as a hook.
        args[1] = json!("hook");
        let file = format!("{}-{}", self.file, crate::base::ids::uuid_v4());
        let word = |i: usize| t["args"][i].as_str().unwrap_or("");
        let (port, key) = crate::team::link::wire::key("hook", word(3), word(5));
        let put = |name: String, text: &str| {
            let f = dir.join(name);
            // Only for this person to read.
            crate::base::sys::write_atomic(&f, text.as_bytes()).map(|()| f.clone()).map_err(|e| format!("{}: {e}", f.display()))
        };
        let pass = put(format!("{file}.pass"), &format!("{port} {key}"))?;
        args.as_array_mut().ok_or("no arguments")?.extend([json!("--pass"), json!(pass)]);
        let hook = |wait: u32| json!([{ "hooks": [{ "type": "command", "command": t["command"], "args": args, "timeout": wait }] }]);
        let mut hooks = serde_json::Map::new();
        for e in [
            "SessionStart",
            "UserPromptSubmit",
            "MessageDisplay",
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PermissionDenied",
            "Stop",
            "StopFailure",
            "Interrupt",
        ] {
            hooks.insert(e.into(), hook(20));
        }
        hooks.insert("PermissionRequest".into(), hook(86_400));
        // It asks in the chat, in words, where the person sees it: not in a menu only the terminal has.
        let settings = json!({ "hooks": hooks, "permissions": { "allow": ["mcp__trio"], "deny": ["AskUserQuestion", "ExitPlanMode"] } });
        Ok([put(format!("{file}.json"), &settings.to_string())?, put(format!("{file}.tools.json"), &team.to_string())?, pass])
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
                s = self.call(s);
                continue;
            }
            s = self.wait(s, Duration::from_millis(500));
        }
    }
}

impl Agent for Claude {
    fn resumes(&self) -> bool {
        true
    }

    fn session(self: Arc<Self>, earlier: Option<&str>, tools: Value, wanted: Option<&str>) -> Result<Session, String> {
        let mode = match self.mode.as_str() {
            modes::READ => "plan",
            modes::EDIT => "acceptEdits",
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
            let mut args = vec![
                "--settings".to_string(),
                settings.display().to_string(),
                "--mcp-config".into(),
                team.display().to_string(),
                "--permission-mode".into(),
                mode.into(),
            ];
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
                moved = Some(on.map_or_else(
                    || format!("Using {PLAIN}: Claude Code did not say which model it is set to."),
                    |on| format!("Using {PLAIN} instead of {on}, which is a metered model."),
                ));
                model = Some(PLAIN.into());
                self.lock().again = true;
                self.close();
                continue;
            }
            return Ok(Session { id, continued: from.is_some(), model: on, moved, own: Some(mode.into()), offers: Vec::new() });
        }
        Err(format!("{NAME} did not start"))
    }

    fn prompt(&self, _: &str, text: &str, stopped: &dyn Fn() -> bool) -> Result<String, String> {
        let clean: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        let mut s = self.lock();
        if !std::mem::take(&mut s.begun) {
            s.ended = None;
            s.refuse = false;
            s.sent = Some(bare(&clean));
            drop(s);
            if stopped() {
                self.lock().sent = None;
                return Ok("cancelled".into());
            }
            let draft = std::mem::take(&mut self.lock().draft);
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
                s = self.call(s);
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
        // In one that does nothing, Esc means something else.
        let busy = s.busy;
        drop(s);
        if busy {
            self.type_in("\u{1b}");
        }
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
        crate::base::slow::begins("ending a program");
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
