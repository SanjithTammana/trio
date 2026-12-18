//! Participants and agents.
//!
//!   Entity <- Participant <- Agent
//! `Agent::wake_if_allowed` is the inherited template method: it runs every guard in order and
//! only then calls the implementor's `spawn`. Delivery itself is a `Waker` (strategy), so a new
//! harness route (Claude channels, Codex app-server, a plain command) is one more impl.

use crate::model::Entity;
use futures_util::FutureExt;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Bytes of a reply kept from stdout; the rest is drained and dropped so the child never blocks.
const OUT_CAP: u64 = 64 * 1024;

pub trait Participant: Entity {
    #[allow(dead_code)]
    fn handle(&self) -> &str;
    /// Identity colour token name the UI maps to its palette.
    fn hue(&self) -> &'static str;
}

#[allow(dead_code)] // the human participant; used once Trio lists members
pub struct Human {
    pub name: String,
}
impl Entity for Human {
    fn id(&self) -> &str {
        &self.name
    }
    fn kind(&self) -> &'static str {
        "human"
    }
}
impl Participant for Human {
    fn handle(&self) -> &str {
        &self.name
    }
    fn hue(&self) -> &'static str {
        "ink"
    }
}

/// Why a wake did or did not happen; recorded so the chat can show it.
#[derive(Debug, PartialEq, Eq)]
pub enum WakeDecision {
    Started,
    Disabled,
    Paused,
    Busy,
    Running,
    OverBudget { hop: u32, budget: u32 },
    Failed(String),
}

pub struct Guard {
    pub paused: bool,
    pub hop: u32,
    pub budget: u32,
    pub from_human: bool,
}

pub trait Agent: Participant {
    fn binding(&self) -> &AgentConfig;
    fn mirror(&self) -> &dyn Mirror;
    fn is_running(&self) -> bool;
    /// Start the run. Implementors only deliver; guards live in `wake_if_allowed`.
    fn spawn(&mut self, prompt: &str) -> Result<(), String>;

    /// Whether a wake would start now, guards aside: enabled, idle, and its transcript free.
    fn ready(&self) -> bool {
        self.binding().enabled && !self.is_running() && !self.mirror().busy()
    }

    /// Inherited guard sequence: enabled -> paused -> budget -> running -> mirror busy -> spawn.
    fn wake_if_allowed(&mut self, prompt: &str, g: &Guard) -> WakeDecision {
        if !self.binding().enabled {
            return WakeDecision::Disabled;
        }
        if g.paused {
            return WakeDecision::Paused;
        }
        if !g.from_human && g.hop > g.budget {
            return WakeDecision::OverBudget { hop: g.hop, budget: g.budget };
        }
        if self.is_running() {
            return WakeDecision::Running;
        }
        if self.mirror().busy() {
            return WakeDecision::Busy;
        }
        match self.spawn(prompt) {
            Ok(()) => WakeDecision::Started,
            Err(e) => WakeDecision::Failed(e),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AgentConfig {
    /// Off until you turn it on for a room.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub session: String,
    /// argv template. `{session}` and `{out}` (a reply file in `cwd`) are substituted. Without a
    /// `{prompt}` argument the prompt goes in on stdin, so chat text is never parsed as argv.
    /// `@codex` as the program resolves the installed Codex CLI (see `resolve_bin`).
    #[serde(default)]
    pub wake: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// The session file the desktop app shows, used to tell whether it is mid-turn.
    #[serde(default)]
    pub transcript: Option<PathBuf>,
    /// Which CLI this agent runs on (`harness.rs`): claude, codex, antigravity, or command.
    /// Unset: the handle, when it names one (`[agents.codex]` is Codex), else command.
    #[serde(default)]
    pub harness: Option<String>,
    /// The model `trio bind` sets up; informational once bound (the wake argv carries it).
    #[serde(default)]
    pub model: Option<String>,
    /// The reasoning effort `trio bind` set up (low … max, as the harness offers); informational.
    #[serde(default)]
    pub effort: Option<String>,
    /// How much a wake may change (`read`, `supervised`, `worktree`), capped by the room's
    /// `max_mode`. Default: read.
    #[serde(default)]
    pub mode: crate::write::Mode,
    /// What the agent is allocated to: `@<role>` wakes the best available agent holding it, and
    /// an agent that runs out hands its work to one that shares a role. Default: build, review.
    #[serde(default)]
    pub roles: Vec<String>,
    /// The usage pool the agent draws on (one subscription or API key). Agents sharing an
    /// account share its limits: when one hits it, all are out. Default: the harness name.
    #[serde(default)]
    pub account: Option<String>,
    /// This agent's daily spend cap in dollars, where its runs report cost.
    #[serde(default)]
    pub usd_day: Option<f64>,
}

pub const DEFAULT_ROLES: [&str; 2] = ["build", "review"];

impl AgentConfig {
    pub fn harness(&self, handle: &str) -> &'static crate::harness::Preset {
        crate::harness::of(handle, self.harness.as_deref())
    }

    /// A `command` agent is its own account: nothing ties two of your own scripts together.
    pub fn account(&self, handle: &str) -> String {
        let model = || self.model.clone().or_else(|| crate::usage::model_of(&self.wake));
        self.account.clone().unwrap_or_else(|| match self.harness(handle).name {
            "command" => handle.to_string(),
            // Each Antigravity model group has limits of its own (`agy.rs`).
            "antigravity" => crate::agy::account_of(model().as_deref()),
            // A model on a local server Trio found draws on that server alone (`local.rs`).
            "acp" => model().and_then(|m| crate::local::account_of(&m)).unwrap_or_else(|| "acp".into()),
            h => h.to_string(),
        })
    }

    pub fn roles(&self) -> Vec<String> {
        if self.roles.is_empty() {
            DEFAULT_ROLES.iter().map(|r| r.to_string()).collect()
        } else {
            self.roles.iter().map(|r| r.to_ascii_lowercase()).collect()
        }
    }
}

// ---- Mirror: is the bound session busy? ----------------------------------------------------

pub trait Mirror {
    fn transcript(&self) -> Option<&PathBuf>;
    /// Unknown reads as busy, never as idle.
    fn busy(&self) -> bool {
        let Some(p) = self.transcript() else { return false };
        match std::fs::metadata(p).and_then(|m| m.modified()) {
            Ok(t) => SystemTime::now().duration_since(t).map(|d| d < Duration::from_secs(20)).unwrap_or(true),
            Err(_) => true,
        }
    }
}

pub struct FileMirror(pub Option<PathBuf>);
impl Mirror for FileMirror {
    fn transcript(&self) -> Option<&PathBuf> {
        self.0.as_ref()
    }
}

// ---- One concrete agent; the harness difference is data (the wake template) ---------------

struct Run {
    child: tokio::process::Child,
    /// The run's whole process tree; dropping the run kills whatever is still in it.
    tree: crate::proctree::Tree,
    /// Captured stdout: its first `OUT_CAP` bytes, whether that was all of it, and (when it was
    /// not) its last `OUT_TAIL` bytes, where structured output puts the turn's outcome.
    out: tokio::task::JoinHandle<Captured>,
    /// What the run is doing, updated line by line as its output arrives.
    live: std::sync::Arc<std::sync::Mutex<crate::live::Live>>,
    /// The last ERR_TAIL bytes of stderr, read only for usage-limit messages.
    err: tokio::task::JoinHandle<String>,
    file: Option<PathBuf>,
    exit: Option<(i32, Instant)>,
    /// The model this run was started on (an override can differ from the agent's own), for
    /// pricing its tokens.
    model: Option<String>,
    /// The worktree this run may write in, when it may.
    write: Option<crate::write::WriteRun>,
    /// It resumed a session whose running totals its output reports (`usage::Totals`).
    cumulative: bool,
    /// This run started from a rewind (forked or fresh session), so a new session id is adopted.
    was_rewind: bool,
}

/// A finished run. `reply` is set only for a successful, complete answer; anything else is a
/// `problem`, which the room shows as a status line and never posts as the agent.
#[derive(Debug, PartialEq)]
pub struct Reaped {
    pub exit: i32,
    pub reply: Option<String>,
    pub problem: Option<String>,
    /// Dollars the run cost, when its output says (Claude) or its tokens price it (Codex).
    pub cost: Option<f64>,
    /// The run failed on a usage limit: out until then.
    pub stop: Option<crate::usage::Stop>,
    /// The worktree the run could write in: its changes are Trio's to commit or gate.
    pub write: Option<crate::write::WriteRun>,
    /// What the run did, from its structured output.
    pub live: crate::live::Live,
    /// This run's tokens and the context fill after it, where the harness reports them.
    pub tokens: Option<crate::usage::Tokens>,
    /// The session's running totals after it (a resumed Claude or Codex session).
    pub totals: Option<crate::usage::Totals>,
    /// The session id the run reported (e.g. Claude's `session_id` or Codex's `thread_id`).
    pub session: Option<String>,
    /// True when this run was the first wake after a rewind (forked or fresh session).
    pub rewound: bool,
}

/// A run's stdout as captured: its first `OUT_CAP` bytes, whether that was all, the last
/// `OUT_TAIL` bytes and whether they follow the head directly, and the outcome lines its
/// structured output ended with (`live::Tap::outcome`), kept whole whatever was cut.
struct Captured {
    head: String,
    complete: bool,
    tail: String,
    contiguous: bool,
    outcome: Option<String>,
}

const ERR_TAIL: usize = 8 * 1024;
const OUT_TAIL: usize = 16 * 1024;

/// What structured output is parsed from: all of it, or for truncated output the head plus the
/// whole lines of the tail, so a final `turn.completed`, `turn.failed` or `error` is still seen.
/// `contiguous`: the tail starts right where the head ended (nothing between was dropped).
fn parse_text(head: &str, complete: bool, tail: &str, contiguous: bool) -> String {
    if complete || tail.is_empty() {
        return head.to_string();
    }
    if contiguous {
        return format!("{head}{tail}");
    }
    let whole = tail.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
    format!("{head}\n{whole}")
}

impl Reaped {
    fn judge(exit: i32, reply: Option<(String, bool)>) -> Self {
        let (reply, problem) = match reply {
            _ if exit != 0 => (None, Some(format!("run failed (exit {exit}); output not posted"))),
            Some((_, false)) => (None, Some(format!("reply over {} KB; not posted", OUT_CAP / 1024))),
            Some((t, true)) if !t.trim().is_empty() => (Some(t), None),
            _ => (None, Some("finished without a reply".into())),
        };
        Self { exit, reply, problem, cost: None, stop: None, write: None, live: Default::default(), tokens: None, totals: None, session: None, rewound: false }
    }
}

/// Read at most `OUT_CAP` bytes of `f`; the bool says the whole file fit. Removes the file.
fn read_reply_file(f: &Path) -> Option<(String, bool)> {
    use std::io::Read;
    let mut buf = Vec::new();
    let read = std::fs::File::open(f).and_then(|h| h.take(OUT_CAP + 1).read_to_end(&mut buf));
    let _ = std::fs::remove_file(f);
    read.ok()?;
    let complete = buf.len() as u64 <= OUT_CAP;
    buf.truncate(OUT_CAP as usize);
    Some((String::from_utf8_lossy(&buf).into_owned(), complete)).filter(|(t, _)| !t.trim().is_empty())
}

pub struct CliAgent {
    pub name: String,
    pub hue: &'static str,
    pub cfg: AgentConfig,
    mirror: FileMirror,
    run: Option<Run>,
    /// A wake for the next run only (a per-message model override); cleared after the attempt.
    pub once: Option<Vec<String>>,
    /// Write access for the next run only; it belongs to the run once that starts, so an
    /// attempt that never starts leaves no writer behind.
    pub write_next: Option<crate::write::WriteRun>,
    /// Compact the session's context at the start of the next run only (`Compact`).
    pub compact_next: Option<Compact>,
    /// Rewind context for the next run only (cleared after the attempt).
    pub rewind_next: Option<RewindWake>,
    /// The session's running totals after its last run, to take this run's share from.
    pub totals: Option<crate::usage::Totals>,
    /// The Codex session log found for this agent's session, so it is searched for once.
    codex_log: Option<(String, PathBuf)>,
    /// How long the room keeps caches warm between wakes (its `cache_ttl`, `local_keep_alive`).
    pub warm: Warm,
    /// Room root + toggle for shared dependency/build caches across agent worktrees.
    cache_room: Option<PathBuf>,
    shared_cache: bool,
}

/// How long caches stay warm between wakes: the room's `cache_ttl` (Claude's prompt cache,
/// `1h` or `5m`) and `local_keep_alive` (how long Ollama keeps a local model loaded).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Warm {
    pub cache_ttl: Option<String>,
    pub local_keep_alive: Option<String>,
}

/// Claude Code's main-conversation cache TTL (v2.1.242+, `5m` or `1h`;
/// https://code.claude.com/docs/en/prompt-caching#choose-the-ttl-yourself).
pub const CLAUDE_TTL_ENV: &str = "CLAUDE_CODE_PROMPT_CACHE_TTL";
/// What `trio acp-run` reads to keep an Ollama model loaded after a turn (`local::keep_warm`).
pub const KEEP_ALIVE_ENV: &str = "TRIO_LOCAL_KEEP_ALIVE";

/// The variables a run gets to keep its caches warm. A Claude wake gets the room's TTL unless
/// the user's own environment already chose one (`CLAUDE_CODE_PROMPT_CACHE_TTL`, or
/// `FORCE_PROMPT_CACHING_5M`, which Claude Code ranks first); `user(name)` says whether it is set.
/// An ACP wake (local models) gets the keep-alive, when it is a duration Ollama accepts.
pub fn warm_env(harness: &str, w: &Warm, user: impl Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    match harness {
        "claude" => {
            if let Some(ttl) = w.cache_ttl.as_deref().filter(|t| matches!(*t, "1h" | "5m"))
                && !user(CLAUDE_TTL_ENV)
                && !user("FORCE_PROMPT_CACHING_5M")
            {
                out.push((CLAUDE_TTL_ENV, ttl.to_string()));
            }
        }
        "acp" => {
            if let Some(k) = w.local_keep_alive.as_deref().filter(|k| crate::local::keep_alive_ok(k)) {
                out.push((KEEP_ALIVE_ENV, k.to_string()));
            }
        }
        _ => {}
    }
    out
}

/// Set (non-empty) in this process's environment.
fn user_env(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// Ask the CLI to compact the session before it answers: Claude through
/// `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` (compact past `pct` percent of the window), Codex through
/// `model_auto_compact_token_limit` (`pct` percent of `window` tokens). Both are the CLI's own
/// compaction, run at a point the room picks: the start of a wake, between tasks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compact {
    pub pct: u8,
    pub window: Option<u64>,
}

/// How the first wake after a rewind resumes or forks its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindWake {
    pub session: Option<String>,
}

impl CliAgent {
    pub fn new(name: &str, hue: &'static str, cfg: AgentConfig) -> Self {
        let mirror = FileMirror(cfg.transcript.clone());
        Self { name: name.to_string(), hue, cfg, mirror, run: None, once: None, write_next: None, compact_next: None, rewind_next: None, totals: None, codex_log: None, warm: Warm::default(), cache_room: None, shared_cache: false }
    }

    pub fn set_shared_cache(&mut self, room_root: &Path, enabled: bool) {
        self.cache_room = Some(room_root.to_path_buf());
        self.shared_cache = enabled;
    }

    /// Reap a finished run once. The reply is the run's own `{out}` file when the template has
    /// one and it is non-empty, else captured stdout; both are capped at `OUT_CAP`.
    pub fn reap(&mut self) -> Option<Reaped> {
        let run = self.run.as_mut()?;
        if run.exit.is_none() {
            let code = match run.child.try_wait() {
                Ok(Some(st)) => st.code().unwrap_or(-1),
                Ok(None) => return None,
                Err(_) => -1,
            };
            run.exit = Some((code, Instant::now()));
        }
        let (code, at) = run.exit?;
        // A grandchild can hold the pipe open after exit; give the reader 5 s, then kill the
        // tree (which closes the pipe) rather than leave the grandchild running unowned.
        if !run.out.is_finished() && at.elapsed() < Duration::from_secs(5) {
            return None;
        }
        let mut run = self.run.take()?;
        run.tree.kill(); // anything the run started and left behind
        let stdout = if run.out.is_finished() {
            run.out.now_or_never().and_then(|r| r.ok())
        } else {
            run.out.abort();
            None // the reader never finished: whatever it holds is incomplete
        };
        let err = if run.err.is_finished() {
            run.err.now_or_never().and_then(|r| r.ok()).unwrap_or_default()
        } else {
            run.err.abort();
            String::new()
        };
        // Structured output (`stream-json`, `--json`) carries the reply, the cost and any error;
        // plain output is the reply itself. Its outcome lines are read whole, so a long run's
        // reply survives the cap on everything before it.
        let text: String = stdout.as_ref().map(|c| c.head.clone()).unwrap_or_default();
        // Only a CLI that speaks one of the tapped protocols has outcome lines; a command whose
        // output merely contains one keeps its whole stdout as its reply.
        let structured = matches!(self.cfg.harness(&self.name).name, "claude" | "codex");
        let outcome = stdout.as_ref().and_then(|c| c.outcome.clone()).filter(|_| structured);
        let complete = outcome.is_some() || stdout.as_ref().is_none_or(|c| c.complete);
        let source = match &outcome {
            Some(o) => o.clone(),
            None => stdout.as_ref().map(|c| parse_text(&c.head, c.complete, &c.tail, c.contiguous)).unwrap_or_default(),
        };
        let harness = self.cfg.harness(&self.name).name;
        let rates = run.model.as_deref().and_then(crate::usage::codex_rates).or_else(|| (harness == "codex").then_some(crate::usage::CODEX_TOP_RATES));
        let parsed = crate::usage::parse_output(&source, rates);
        let (cost, tokens, totals) = self.run_share(&parsed, run.cumulative, rates);
        let stdout = stdout.map(|c| (c.head, c.complete));
        let stdout = if parsed.structured { parsed.reply.clone().map(|r| (r, complete)) } else { stdout };
        let code = if parsed.error && code == 0 { 1 } else { code };
        let reply = run.file.as_deref().and_then(read_reply_file).or(stdout);
        let mut r = Reaped::judge(code, reply);
        r.cost = cost;
        r.tokens = tokens;
        r.totals = totals;
        r.write = run.write.take();
        r.live = run.live.lock().map(|l| l.clone()).unwrap_or_default();
        r.session = parsed.session;
        r.rewound = run.was_rewind;
        if code != 0 {
            let plain = if parsed.structured { "" } else { text.as_str() };
            // A structured report (Claude's watchdog) names the window and exact reset; else the text.
            r.stop = parsed.limit.clone().map(crate::usage::stop_from_limit).or_else(|| crate::usage::limit_stop(&format!("{}\n{err}\n{plain}", parsed.error_text), chrono::Local::now()));
        }
        Some(r)
    }

    /// This run's cost and tokens from what its output reports. A resumed Claude or Codex session
    /// reports running totals: this run's share is the difference from the last run's (kept in
    /// `totals`, which the room restores from the ledger). A Codex run's context fill is read
    /// from its session log, the only place Codex reports it.
    fn run_share(&mut self, parsed: &crate::usage::RunOut, cumulative: bool, rates: Option<(f64, f64, f64)>) -> (Option<f64>, Option<crate::usage::Tokens>, Option<crate::usage::Totals>) {
        let harness = self.cfg.harness(&self.name).name;
        let mut cost = parsed.cost;
        let mut tokens = parsed.tokens.clone();
        let mut totals = None;
        // Only totals from the bound session itself (as the run reports it) are a running total
        // to take a difference from; any other session's are counted whole.
        let bound = parsed.session.as_deref().is_some_and(|s| s == self.cfg.session);
        if let Some(now) = parsed.totals.clone().filter(|_| cumulative && bound && matches!(harness, "claude" | "codex")) {
            let now = crate::usage::Totals { session: self.cfg.session.clone(), ..now };
            let share = crate::usage::per_run(&now, self.totals.as_ref());
            if harness == "claude" {
                cost = share.cost;
            } else if let (Some(input), Some(cached), Some(output)) = (share.input, share.cached, share.output) {
                cost = rates.map(|r| crate::usage::price(r, input, cached, output));
                tokens = Some(crate::usage::Tokens { input: Some(input.saturating_sub(cached)), output: Some(output), cache_read: Some(cached), ..crate::usage::Tokens::default() });
            }
            self.totals = Some(now.clone());
            totals = Some(now);
        }
        if harness == "codex" && !self.cfg.session.is_empty() && parsed.structured {
            let session = self.cfg.session.clone();
            let log = match &self.codex_log {
                Some((s, p)) if *s == session && p.is_file() => Some(p.clone()),
                _ => codex_home().and_then(|h| crate::usage::codex_log_of(&h.join("sessions"), &session)),
            };
            if let Some(p) = log {
                if let Some((used, window)) = crate::usage::codex_context(&p) {
                    let t = tokens.get_or_insert_with(Default::default);
                    t.context = Some(used);
                    t.window = Some(window);
                }
                self.codex_log = Some((session, p));
            }
        }
        (cost, tokens, totals)
    }

    /// What the current run has done so far, if one is running.
    pub fn live(&self) -> Option<crate::live::Live> {
        self.run.as_ref().and_then(|r| r.live.lock().ok().map(|l| l.clone()))
    }

    /// The worktree the current run may write in.
    pub fn writing(&self) -> Option<&crate::write::WriteRun> {
        self.run.as_ref().and_then(|r| r.write.as_ref())
    }

    /// Kill the run and everything it started (the CLI's own children included).
    pub fn kill(&mut self) {
        let Some(r) = self.run.as_mut() else { return };
        r.tree.kill();
        let _ = r.child.start_kill();
    }
}

/// True when the wake resumes the bound session itself: `{session}` is a whole argument and the
/// value of a resume selector (`--resume {session}`, `-r {session}`, `--session {session}`, the
/// same with `=`, or Codex's `resume [--json] {session}`), and nothing in the wake picks another
/// thread (`--fork-session`, `--last`, `--continue`). A `{session}` anywhere else (a system
/// prompt, a note) does not say which session runs.
pub fn resumes_bound_session(wake: &[String]) -> bool {
    const SELECTORS: [&str; 3] = ["--resume", "-r", "--session"];
    // Flags Codex's `exec resume` takes without a value, between `resume` and the id.
    const BARE: [&str; 3] = ["--json", "--skip-git-repo-check", "--all"];
    // Only Trio's own command: after `--` the arguments are the agent's (acp-run).
    let wake = &wake[..wake.iter().position(|a| a == "--").unwrap_or(wake.len())];
    if wake.iter().any(|a| matches!(a.as_str(), "--fork-session" | "--last" | "--continue")) {
        return false;
    }
    // A second selector could pick another session (the last one wins): not resuming.
    let selectors = wake.iter().filter(|a| SELECTORS.contains(&a.as_str()) || a.as_str() == "resume" || a.split_once('=').is_some_and(|(f, _)| SELECTORS.contains(&f))).count();
    if selectors != 1 {
        return false;
    }
    wake.iter().enumerate().any(|(i, a)| {
        if let Some((flag, v)) = a.split_once('=') {
            return v == "{session}" && SELECTORS.contains(&flag);
        }
        if a != "{session}" || i == 0 {
            return false;
        }
        if SELECTORS.contains(&wake[i - 1].as_str()) {
            return true;
        }
        let mut j = i;
        while j > 0 && BARE.contains(&wake[j - 1].as_str()) {
            j -= 1;
        }
        // Codex's subcommand (`exec resume`), not an option's value (`-o resume`).
        j > 1 && wake[j - 1] == "resume" && wake[j - 2] == "exec"
    })
}

impl Entity for CliAgent {
    fn id(&self) -> &str {
        &self.name
    }
    fn kind(&self) -> &'static str {
        "agent"
    }
}
impl Participant for CliAgent {
    fn handle(&self) -> &str {
        &self.name
    }
    fn hue(&self) -> &'static str {
        self.hue
    }
}
impl Agent for CliAgent {
    fn binding(&self) -> &AgentConfig {
        &self.cfg
    }
    fn mirror(&self) -> &dyn Mirror {
        &self.mirror
    }
    fn is_running(&self) -> bool {
        self.run.is_some()
    }
    fn spawn(&mut self, prompt: &str) -> Result<(), String> {
        let mut wake = self.once.take().unwrap_or_else(|| self.cfg.wake.clone());
        // A read run is locked here, at the one place every run starts, so a wake bound before
        // the lock existed (or edited by hand) gets it too. A write run carries its own edits.
        let preset = self.cfg.harness(&self.name);
        wake = preset.locked(&wake, self.write_next.is_some()).map_err(|e| format!("not run: {e}"))?;
        let mut was_rewind = false;
        let mut session_override: Option<String> = None;
        if let Some(rw) = self.rewind_next.take() {
            was_rewind = true;
            session_override = rw.session.filter(|s| !s.is_empty());
            match preset.name {
                "claude" => {
                    if !wake.iter().any(|a| a == "--fork-session") {
                        wake.push("--fork-session".into());
                    }
                }
                "acp" => {
                    wake = strip_flag_before(&wake, "--session", Some("--"));
                }
                "antigravity" => {
                    wake = strip_flag_before(&wake, "-r", None);
                }
                _ => {}
            }
        }
        let effective_session = session_override.as_deref().unwrap_or(&self.cfg.session);
        // Running totals come back only from a resumed session, and are only told apart when the
        // wake names the bound session (`--last` or a fork could be another thread each time).
        let cumulative = !effective_session.is_empty() && resumes_bound_session(&wake) && matches!(preset.name, "claude" | "codex");
        let (w, compact_env) = compacting(preset.name, wake, self.compact_next.take());
        wake = w;
        if effective_session.is_empty() && wake.iter().any(|a| a.contains("{session}")) {
            return Err("no session bound".into());
        }
        // A prompt passed as an argument must fit the OS command line (32K chars on Windows).
        if wake.iter().any(|a| a.contains("{prompt}")) && prompt.len() > 30_000 {
            return Err("prompt too long to pass as an argument".into());
        }
        // A fresh reply file per run, so a stale or half-written one is never read as this reply.
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let file = self.cfg.cwd.as_ref().map(|d| d.join(format!("{}.reply.{stamp}.md", self.name)));
        let uses_file = wake.iter().any(|a| a.contains("{out}"));
        let prompt_arg = wake.iter().any(|a| a.contains("{prompt}"));
        let model = crate::usage::model_of(&wake);
        let out_path = file.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
        let argv: Vec<String> = wake
            .iter()
            .map(|a| a.replace("{session}", effective_session).replace("{out}", &out_path).replace("{prompt}", prompt))
            .collect();
        let (bin, args) = argv.split_first().ok_or("no wake command configured")?;
        let bin = resolve_bin(bin)?;
        let mut cmd = tokio::process::Command::from(crate::sys::command(&bin));
        cmd.args(args)
            .stdin(if prompt_arg { Stdio::null() } else { Stdio::piped() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = &self.cfg.cwd {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            cmd.current_dir(dir);
        }
        if let Some(pct) = &compact_env {
            cmd.env("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE", pct);
        }
        for (k, v) in warm_env(preset.name, &self.warm, user_env) {
            cmd.env(k, v);
        }
        if let Some(root) = &self.cache_room {
            for (k, v) in crate::cache::cache_env(root, self.shared_cache, |k| std::env::var_os(k).is_some()) {
                cmd.env(k, v);
            }
        }
        // The run owns its whole tree from the first instruction, or it does not start.
        let (mut child, tree) = crate::proctree::spawn(&mut cmd).map_err(|e| format!("{}: {e}", bin.display()))?;
        if let Some(mut stdin) = child.stdin.take() {
            let p = prompt.to_string();
            tokio::spawn(async move {
                let _ = stdin.write_all(p.as_bytes()).await;
                let _ = stdin.shutdown().await; // EOF ends the prompt
            });
        }
        let stderr = child.stderr.take();
        let err = tokio::spawn(async move {
            // Drain it all (a full pipe would stall the run) and keep the tail.
            let mut tail: Vec<u8> = Vec::new();
            if let Some(mut se) = stderr {
                let mut chunk = [0u8; 4096];
                while let Ok(n) = se.read(&mut chunk).await {
                    if n == 0 {
                        break;
                    }
                    tail.extend_from_slice(&chunk[..n]);
                    if tail.len() > 2 * ERR_TAIL {
                        tail.drain(..tail.len() - ERR_TAIL);
                    }
                }
            }
            let cut = tail.len().saturating_sub(ERR_TAIL);
            String::from_utf8_lossy(&tail[cut..]).into_owned()
        });
        let stdout = child.stdout.take();
        let live = std::sync::Arc::new(std::sync::Mutex::new(crate::live::Live::default()));
        let shared = live.clone();
        let out = tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut tail: Vec<u8> = Vec::new();
            let mut rest = 0usize;
            let mut tap = crate::live::Tap::default();
            if let Some(mut so) = stdout {
                let mut chunk = [0u8; 8192];
                while let Ok(n) = so.read(&mut chunk).await {
                    if n == 0 {
                        break;
                    }
                    let bytes = &chunk[..n];
                    tap.feed(bytes);
                    if let Ok(mut l) = shared.lock() {
                        l.clone_from(&tap.live);
                    }
                    // The first OUT_CAP bytes whole, then a rolling tail.
                    let room = (OUT_CAP as usize).saturating_sub(buf.len()).min(n);
                    buf.extend_from_slice(&bytes[..room]);
                    if room < n {
                        rest += n - room;
                        tail.extend_from_slice(&bytes[room..]);
                        if tail.len() > 2 * OUT_TAIL {
                            tail.drain(..tail.len() - OUT_TAIL);
                        }
                    }
                }
            }
            tap.finish();
            if let Ok(mut l) = shared.lock() {
                l.clone_from(&tap.live);
            }
            let cut = tail.len().saturating_sub(OUT_TAIL);
            let kept = tail.len() - cut;
            Captured { head: String::from_utf8_lossy(&buf).into_owned(), complete: rest == 0, tail: String::from_utf8_lossy(&tail[cut..]).into_owned(), contiguous: kept == rest, outcome: tap.outcome() }
        });
        self.run = Some(Run { child, tree, out, live, err, file: if uses_file { file } else { None }, exit: None, model, write: self.write_next.take(), cumulative, was_rewind });
        Ok(())
    }
}

/// Remove `flag` and its value (or `flag=...`) from `wake`, stopping at `stop_at` (such as `--`).
fn strip_flag_before(wake: &[String], flag: &str, stop_at: Option<&str>) -> Vec<String> {
    let mut out = Vec::with_capacity(wake.len());
    let mut i = 0;
    let eq = format!("{flag}=");
    while i < wake.len() {
        if stop_at.is_some_and(|s| wake[i] == s) {
            out.extend_from_slice(&wake[i..]);
            break;
        }
        if wake[i] == flag {
            i += 2;
            continue;
        }
        if wake[i].starts_with(&eq) {
            i += 1;
            continue;
        }
        out.push(wake[i].clone());
        i += 1;
    }
    out
}

/// A wake asked to compact first (`Compact`): Claude's as an environment variable for the run,
/// Codex's as a `-c` setting. Returns the wake and the Claude variable's value.
fn compacting(harness: &str, wake: Vec<String>, compact: Option<Compact>) -> (Vec<String>, Option<String>) {
    match (harness, compact) {
        ("claude", Some(c)) => (wake, Some(c.pct.clamp(1, 99).to_string())),
        ("codex", Some(Compact { pct, window: Some(w) })) => {
            let mut a = crate::argv::Argv::new(&wake);
            a.set(crate::argv::Setting::Config("model_auto_compact_token_limit"), &(w * u64::from(pct.clamp(1, 99)) / 100).to_string());
            (a.0, None)
        }
        _ => (wake, None),
    }
}

/// Codex's home: `CODEX_HOME` when set (as the CLI reads it), else ~/.codex.
fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| crate::paths::home().map(|h| h.join(".codex")))
}

/// `@codex` resolves to CODEX_CLI_PATH from ~/.codex/config.toml, else (Windows) the newest
/// installed codex.exe, else (macOS/Linux) `codex` on PATH. `@claude` and `@agy` resolve to an
/// absolute path through PATH's absolute entries, then where their installers put them, and
/// fail when neither has one. Plain `claude` / `agy` (wakes bound before these existed) try the
/// same, then fall back to the bare name as before. Anything else is used as given.
pub fn resolve_bin(bin: &str) -> Result<PathBuf, String> {
    // `@trio`: this trio (acp-run and other bridges), wherever it is installed.
    if bin == "@trio" {
        return std::env::current_exe().map_err(|e| e.to_string());
    }
    match bin {
        "@claude" | "claude" | "@agy" | "agy" => {
            let name = bin.trim_start_matches('@');
            let found = on_path(name).or_else(|| if name == "claude" { claude_install() } else { agy_install() });
            return match found {
                Some(p) => Ok(p),
                None if !bin.starts_with('@') => Ok(PathBuf::from(bin)),
                None => Err(format!("{name} not found on PATH or where its installer puts it")),
            };
        }
        "@codex" => {}
        _ => return Ok(PathBuf::from(bin)),
    }
    codex_bin()
}

/// `name` in PATH's absolute entries, with Windows' executable extensions. Relative and empty
/// entries (`.`) are skipped, so the result never depends on the current folder.
pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file() && runnable(p))
}

/// On Unix, a file only counts if it has an execute bit (a stray non-executable `codex` earlier
/// on PATH must not hide the real one). Windows decides by extension, checked above.
fn runnable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = p;
        true
    }
}

/// %LOCALAPPDATA%, else <home>/AppData/Local.
fn local_appdata() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| crate::paths::home().map(|h| h.join("AppData").join("Local")))
}

fn newest(paths: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    paths.filter(|p| p.is_file()).max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// The newest file matching `<dir>/*/.../<leaf>` at `depth` levels below `dir`, by modified time.
fn newest_below(dir: &Path, depth: usize, leaf: &str) -> Option<PathBuf> {
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..depth {
        level = level.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    }
    newest(level.into_iter().map(|d| d.join(leaf)))
}

/// Claude Code where its installers put it: the native installer (~/.local/bin), WinGet, or the
/// copy the Claude desktop app ships (Claude-Data/claude_*/claude-code/<version>/<build>).
fn claude_install() -> Option<PathBuf> {
    let home = crate::paths::home()?;
    let exe = if cfg!(windows) { "claude.exe" } else { "claude" };
    let local = home.join(".local").join("bin").join(exe);
    if local.is_file() {
        return Some(local);
    }
    if !cfg!(windows) {
        return None;
    }
    let appdata = local_appdata()?;
    let winget = appdata.join("Microsoft").join("WinGet").join("Packages");
    let from_winget = newest(
        std::fs::read_dir(&winget).ok().into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("Anthropic.ClaudeCode_")))
            .filter_map(|p| Some(p.join(exe)).filter(|x| x.is_file()).or_else(|| newest_below(&p, 1, exe))),
    );
    from_winget.or_else(|| {
        newest(std::fs::read_dir(appdata.join("Claude-Data")).ok().into_iter().flatten().flatten().filter_map(|e| newest_below(&e.path().join("claude-code"), 2, exe)))
    })
}

/// Antigravity's CLI where its installer puts it: %LOCALAPPDATA%\agy\bin on Windows,
/// ~/.local/bin elsewhere.
fn agy_install() -> Option<PathBuf> {
    let p = if cfg!(windows) { local_appdata()?.join("agy").join("bin").join("agy.exe") } else { crate::paths::home()?.join(".local").join("bin").join("agy") };
    p.is_file().then_some(p)
}

fn codex_bin() -> Result<PathBuf, String> {
    let home = crate::paths::home().ok_or("no home dir")?;
    if let Ok(cfg) = std::fs::read_to_string(home.join(".codex").join("config.toml")) {
        for line in cfg.lines() {
            if let Some(rest) = line.trim().strip_prefix("CODEX_CLI_PATH") {
                let v = rest.trim_start().trim_start_matches('=').trim().trim_matches(|c| c == '\'' || c == '"');
                if Path::new(v).is_file() {
                    return Ok(PathBuf::from(v));
                }
            }
        }
    }
    // Windows: the desktop app's own CLI first, so nothing on PATH displaces a working install.
    let dir = home.join("AppData").join("Local").join("OpenAI").join("Codex").join("bin");
    let desktop = std::fs::read_dir(&dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|d| d.path().join("codex.exe"))
        .filter(|p| cfg!(windows) && p.is_file())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    // Then PATH, where the npm, Homebrew and standalone installs put it.
    match desktop.or_else(|| on_path("codex")) {
        Some(p) => Ok(p),
        None if !cfg!(windows) => Ok(PathBuf::from("codex")),
        None => Err("codex.exe not found (no CODEX_CLI_PATH, no install dir, not on PATH)".into()),
    }
}

/// What a wake prompt is built from, beyond the agent and its room.
#[derive(Default)]
pub struct WakeParts<'a> {
    /// Chat lines the agent has not seen: since its last run, or a window when its session
    /// cannot hold them (its first wake, a fresh session, a handed-over task).
    pub recent: &'a [String],
    /// How many newer-than-its-last-run lines did not fit in `recent`.
    pub unshown: usize,
    /// True when `recent` is everything new since the agent's last run (its session holds the rest).
    pub delta: bool,
    /// Work done since this agent last ran (commits, verdicts, claims).
    pub since: &'a [String],
    /// A handoff packet, when the task comes from another agent (`Room::packet`).
    pub packet: &'a [String],
    pub detail: Option<&'a str>,
    /// The full reply contract: a session's first wake, or after its context was compacted. A
    /// resumed session has it already and gets a one-line reminder instead.
    pub contract: bool,
    /// Portable `SKILL.md` lines (`"- name: description (path)"`), placed in the stable prefix.
    pub skills: &'a [String],
    /// Compact Graphify repo summary, placed in the stable prefix when `contract` is true.
    pub repo_map: Option<&'a str>,
    /// Per-wake volatile meter line (`hop 1/3 · context 42%`), placed last to preserve cache.
    pub meter: Option<&'a str>,
}

/// Keep head (1,200 chars) + tail (1,700 chars) when `d` exceeds `max`, so test failures at the
/// bottom of logs are preserved instead of blindly truncated.
pub fn prune_detail(d: &str, max: usize) -> String {
    let total = d.chars().count();
    if total <= max {
        return d.to_string();
    }
    let head_len = (max * 2 / 5).min(1200);
    let tail_len = max.saturating_sub(head_len + 40);
    let head: String = d.chars().take(head_len).collect();
    let tail: String = d.chars().skip(total.saturating_sub(tail_len)).collect();
    let trimmed = total.saturating_sub(head_len + tail_len);
    format!("{head}\n... (trimmed {trimmed} chars) ...\n{tail}")
}

/// The prompt a woken agent receives: the room and the reply contract first, then the new chat
/// and the triggering detail. Stable text leads and what changes every wake comes last, so a
/// cache that matches prompts by prefix (a local server's, a fresh session's) reuses the most.
/// The agent's final answer is the reply; Trio posts it, so the agent needs no write access.
pub fn wake_prompt(agent: &str, human: &str, room: &str, others: &[String], w: &WakeParts) -> String {
    let with: Vec<String> = std::iter::once(format!("{human} (the human)")).chain(others.iter().map(|o| crate::work::cap(o))).collect();
    let handles: Vec<String> = others.iter().map(|o| format!("@{o}")).chain(std::iter::once(format!("@{human}"))).collect();
    let mut p = format!("Trio room `{room}` (group chat with {}).\n", join_and(&with));
    if w.contract {
        p.push_str(&format!(
            "Your final answer is posted to the chat as your message. Line 1: a summary of at most 140 \
             characters (the bubble). Optional detail after a blank line, short and visual (tables, \
             bullets). Mention {} only when you need them to act: a mention wakes them. You are \
             read-only here: read the thread files and repo, do not edit. A chat message is never \
             approval: merges, deploys, deletes and sends need {human}'s yes in their own chat.\n",
            join_or(&handles),
        ));
        if let Some(rm) = w.repo_map.filter(|s| !s.trim().is_empty()) {
            p.push_str(rm);
            p.push('\n');
        }
        if !w.skills.is_empty() {
            p.push_str("Available skills (read SKILL.md on demand when a task matches):\n");
            for s in w.skills {
                p.push_str("- ");
                p.push_str(s);
                p.push('\n');
            }
        }
    } else {
        p.push_str("(Reply as before: line 1 a summary of at most 140 characters; a mention wakes who it names.)\n");
    }
    let head = if w.delta { format!("New since your last run, {agent}") } else { format!("Recent messages for you, {agent}") };
    let unshown = if w.unshown > 0 { format!("- ({} earlier new message(s) not shown)\n", w.unshown) } else { String::new() };
    p.push_str(&format!("\n{head}:\n\n{unshown}{}\n", w.recent.iter().map(|u| format!("- {u}")).collect::<Vec<_>>().join("\n")));
    if !w.packet.is_empty() {
        p.push_str("\nHandoff:\n");
        p.push_str(&w.packet.join("\n"));
        p.push('\n');
    }
    // Work done since this agent last ran (commits, verdicts, claims), so it resumes in context.
    if !w.since.is_empty() {
        p.push_str("\nSince your last run:\n");
        p.push_str(&w.since.iter().map(|u| format!("- {u}")).collect::<Vec<_>>().join("\n"));
        p.push('\n');
    }
    if let Some(d) = w.detail.filter(|d| !d.trim().is_empty()) {
        p.push_str("\nDetail of the latest message:\n");
        p.push_str(&prune_detail(d, 3000));
        p.push('\n');
    }
    if let Some(m) = w.meter.filter(|m| !m.trim().is_empty()) {
        p.push_str("\n[");
        p.push_str(m);
        p.push_str("]\n");
    }
    p
}

/// "a", "a and b", "a, b and c".
fn join_and(v: &[String]) -> String {
    join_last(v, "and")
}

fn join_or(v: &[String]) -> String {
    join_last(v, "or")
}

fn join_last(v: &[String], word: &str) -> String {
    match v {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {word} {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn truncated_output_still_parses_the_outcome_at_its_end() {
        let head = "{\"type\":\"thread.started\"}\n{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"half";
        let tail = "partial line\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"You've hit your usage limit\"}}\n";
        let parsed = crate::usage::parse_output(&super::parse_text(head, false, tail, false), None);
        assert!(parsed.error, "the failure in the tail is seen");
        assert!(parsed.error_text.contains("usage limit"));
        assert_eq!(super::parse_text("all", true, "ignored", true), "all");
        // Only just over the cap: the tail is the one line after a head that ended on a newline.
        let head = "{\"type\":\"thread.started\"}\n";
        let tail = "{\"type\":\"turn.failed\",\"error\":{\"message\":\"usage limit\"}}\n";
        assert!(crate::usage::parse_output(&super::parse_text(head, false, tail, true), None).error, "a one-line tail is kept whole");
    }

    use super::*;

    fn agent(enabled: bool) -> CliAgent {
        CliAgent::new("codex", "moss", AgentConfig { enabled, session: "s".into(), wake: vec!["definitely-not-a-binary-xyz".into()], ..Default::default() })
    }

    #[tokio::test]
    async fn guards_run_in_order_before_spawn() {
        let ok = Guard { paused: false, hop: 0, budget: 3, from_human: true };
        assert_eq!(agent(false).wake_if_allowed("p", &ok), WakeDecision::Disabled);
        assert_eq!(agent(true).wake_if_allowed("p", &Guard { paused: true, ..ok }), WakeDecision::Paused);
        let over = Guard { paused: false, hop: 4, budget: 3, from_human: false };
        assert_eq!(agent(true).wake_if_allowed("p", &over), WakeDecision::OverBudget { hop: 4, budget: 3 });
        // A human message ignores the hop budget; this one reaches spawn, which fails cleanly.
        let human = Guard { from_human: true, ..over };
        assert!(matches!(agent(true).wake_if_allowed("p", &human), WakeDecision::Failed(_)));
    }

    #[test]
    fn only_a_resume_selector_naming_the_session_resumes_it() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        for yes in [
            v(&["claude", "-p", "--resume", "{session}"]),
            v(&["claude", "-p", "--resume={session}"]),
            v(&["@codex", "exec", "resume", "--json", "{session}", "-m", "gpt-6.2-sol", "-c", "x=1", "-"]),
            v(&["@agy", "-p={prompt}", "-r", "{session}"]),
            v(&["@trio", "acp-run", "--session", "{session}", "--", "opencode", "acp"]),
        ] {
            assert!(resumes_bound_session(&yes), "{yes:?}");
        }
        for no in [
            v(&["claude", "-p", "--continue", "--append-system-prompt", "session {session}"]),
            v(&["claude", "-p", "--continue", "--append-system-prompt", "{session}"]),
            v(&["claude", "-p", "--resume", "{session}", "--fork-session"]),
            v(&["x", "--note", "{session}"]),
            v(&["@codex", "exec", "resume", "--last", "{session}"]),
            v(&["@codex", "exec", "resume", "-m", "{session}"]),
            v(&["@codex", "exec", "-o", "resume", "{session}"]),
            v(&["@trio", "acp-run", "--session", "{session}", "--session", "other", "--", "x"]),
            v(&["@trio", "acp-run", "--", "agent", "--resume", "{session}"]),
            v(&["{session}"]),
        ] {
            assert!(!resumes_bound_session(&no), "{no:?}");
        }
    }

    #[test]
    fn running_totals_from_another_session_are_not_taken_as_a_difference() {
        let mut a = CliAgent::new("claude", "clay", AgentConfig { enabled: true, session: "s".into(), ..Default::default() });
        let claude = |total: f64, session: &str| crate::usage::parse_output(&format!(r#"{{"type":"result","result":"ok","total_cost_usd":{total},"session_id":"{session}"}}"#), None);
        assert_eq!(a.run_share(&claude(5.0, "s"), true, None).0, Some(5.0));
        // The wake landed in another session: its total is not the bound one's running total.
        let (cost, _, totals) = a.run_share(&claude(5.25, "other"), true, None);
        assert_eq!((cost, totals), (Some(5.25), None));
        assert_eq!(a.totals.as_ref().and_then(|t| t.cost), Some(5.0), "the bound session's baseline is kept");
        // No session reported: nothing to check against, so no difference either.
        let none = crate::usage::parse_output(r#"{"type":"result","result":"ok","total_cost_usd":6.0}"#, None);
        assert_eq!(a.run_share(&none, true, None).2, None);
        let (cost, _, _) = a.run_share(&claude(6.0, "s"), true, None);
        assert!((cost.unwrap() - 1.0).abs() < 1e-9, "{cost:?}");
    }

    #[test]
    fn a_resumed_sessions_running_totals_become_each_runs_share() {
        let mut a = CliAgent::new("claude", "clay", AgentConfig { enabled: true, session: "s".into(), ..Default::default() });
        let claude = |total: f64| crate::usage::parse_output(&format!(r#"{{"type":"result","result":"ok","session_id":"s","total_cost_usd":{total},"usage":{{"input_tokens":2,"output_tokens":4}}}}"#), None);
        // The first run after binding counts the session so far (the intro turn included).
        assert_eq!(a.run_share(&claude(0.0201), true, None).0, Some(0.0201));
        let (cost, tokens, totals) = a.run_share(&claude(0.0211), true, None);
        assert!((cost.unwrap() - 0.001).abs() < 1e-9, "{cost:?}");
        assert_eq!(tokens.unwrap().output, Some(4), "Claude's usage is the run's own");
        assert_eq!(totals.unwrap().session, "s");
        // A run that does not resume reports its own cost, and keeps no totals.
        assert_eq!(a.run_share(&claude(0.5), false, None), (Some(0.5), Some(crate::usage::Tokens { input: Some(2), output: Some(4), ..Default::default() }), None));
        // A new session starts over.
        a.cfg.session = "s2".into();
        let s2 = crate::usage::parse_output(r#"{"type":"result","result":"ok","session_id":"s2","total_cost_usd":0.03}"#, None);
        assert_eq!(a.run_share(&s2, true, None).0, Some(0.03));

        let mut c = CliAgent::new("codex", "moss", AgentConfig { enabled: true, session: "zz-not-a-thread".into(), ..Default::default() });
        let codex = |i: u64, k: u64, o: u64| crate::usage::parse_output(&format!("{{\"type\":\"thread.started\",\"thread_id\":\"zz-not-a-thread\"}}\n{{\"type\":\"turn.completed\",\"usage\":{{\"input_tokens\":{i},\"cached_input_tokens\":{k},\"output_tokens\":{o}}}}}\n"), Some(crate::usage::CODEX_TOP_RATES));
        c.run_share(&codex(20938, 13184, 5), true, Some(crate::usage::CODEX_TOP_RATES));
        let (cost, tokens, _) = c.run_share(&codex(44348, 34119, 10), true, Some(crate::usage::CODEX_TOP_RATES));
        let t = tokens.unwrap();
        assert_eq!((t.input, t.cache_read, t.output), (Some(23410 - 20935), Some(20935), Some(5)));
        assert!((cost.unwrap() - crate::usage::price(crate::usage::CODEX_TOP_RATES, 23410, 20935, 5)).abs() < 1e-12);
    }

    #[test]
    fn a_compacting_wake_keeps_codex_read_only_and_sets_its_limit() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let wake = v(&["@codex", "exec", "resume", "--json", "{session}", "-m", "gpt-6.2-sol", "-c", "sandbox_mode=\"read-only\"", "-o", "{out}", "-"]);
        let (w, env) = compacting("codex", wake.clone(), Some(Compact { pct: 75, window: Some(400_000) }));
        assert_eq!(env, None);
        assert!(w.windows(2).any(|p| p[0] == "-c" && p[1] == "model_auto_compact_token_limit=300000"), "{w:?}");
        assert!(w.contains(&"sandbox_mode=\"read-only\"".to_string()) && w.last().map(String::as_str) == Some("-"), "{w:?}");
        assert_eq!(compacting("codex", wake.clone(), Some(Compact { pct: 75, window: None })).0, wake, "no window: not asked");
        assert_eq!(compacting("claude", wake.clone(), Some(Compact { pct: 75, window: None })), (wake.clone(), Some("75".into())));
        assert_eq!(compacting("antigravity", wake.clone(), Some(Compact { pct: 75, window: Some(1) })), (wake, None));
    }

    #[test]
    fn unknown_transcript_reads_busy() {
        assert!(FileMirror(Some(PathBuf::from("Z:/nope/never.jsonl"))).busy());
        assert!(!FileMirror(None).busy());
    }

    #[test]
    fn strip_flag_before_removes_session_flags_for_fresh_rewind_wakes() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let acp = v(&["@trio", "acp-run", "--session", "s1", "--cwd", ".", "--", "opencode", "--session", "keep"]);
        assert_eq!(strip_flag_before(&acp, "--session", Some("--")), v(&["@trio", "acp-run", "--cwd", ".", "--", "opencode", "--session", "keep"]));
        let agy = v(&["@agy", "-p={prompt}", "-r", "conv1", "--mode", "plan"]);
        assert_eq!(strip_flag_before(&agy, "-r", None), v(&["@agy", "-p={prompt}", "--mode", "plan"]));
    }

    #[test]
    fn warm_env_respects_user_overrides_and_harnesses() {
        let w = Warm { cache_ttl: Some("1h".into()), local_keep_alive: Some("30m".into()) };
        assert_eq!(warm_env("claude", &w, |_| false), vec![(CLAUDE_TTL_ENV, "1h".into())]);
        assert!(warm_env("claude", &w, |k| k == "FORCE_PROMPT_CACHING_5M").is_empty());
        assert!(warm_env("claude", &w, |k| k == CLAUDE_TTL_ENV).is_empty());
        assert!(warm_env("claude", &Warm { cache_ttl: None, local_keep_alive: None }, |_| false).is_empty());
        assert_eq!(warm_env("acp", &w, |_| false), vec![(KEEP_ALIVE_ENV, "30m".into())]);
        assert!(warm_env("acp", &Warm { cache_ttl: None, local_keep_alive: Some("bad".into()) }, |_| false).is_empty());
        assert!(warm_env("codex", &w, |_| false).is_empty());
    }

    #[test]
    fn wake_prompt_keeps_stable_prefix_first() {
        let skills = vec!["check: run tests (skills/check/SKILL.md)".to_string()];
        let p1 = wake_prompt("claude", "sanjith", "/repo", &["codex".into()], &WakeParts {
            recent: &["sanjith: msg A".into()],
            contract: true,
            skills: &skills,
            repo_map: Some("Repo graph: .trio/graph.json (10 nodes, 20 edges; hubs: Room)"),
            meter: Some("hop 1/3 · context 20%"),
            ..Default::default()
        });
        let p2 = wake_prompt("claude", "sanjith", "/repo", &["codex".into()], &WakeParts {
            recent: &["sanjith: msg B".into()],
            detail: Some("extra detail"),
            contract: true,
            skills: &skills,
            repo_map: Some("Repo graph: .trio/graph.json (10 nodes, 20 edges; hubs: Room)"),
            meter: Some("hop 2/3 · context 45%"),
            ..Default::default()
        });
        let cut1 = p1.find("sanjith: msg A").unwrap();
        let cut2 = p2.find("sanjith: msg B").unwrap();
        assert_eq!(&p1[..cut1], &p2[..cut2], "stable room/contract/skills/repo_map prefix must be byte-identical");
        assert!(p1[..cut1].contains("Line 1: a summary of at most 140"), "reply contract must be in the stable prefix");
        assert!(p1[..cut1].contains("Available skills"), "skills must be in the stable prefix");
        assert!(p1[..cut1].contains("Repo graph:"), "repo_map must be in the stable prefix");
        assert!(p1.ends_with("[hop 1/3 · context 20%]\n"), "meter must be in the volatile tail");
    }

    #[test]
    fn prune_detail_preserves_head_and_tail_failures() {
        let head = "HEADER_LINE\n".repeat(300);
        let tail = "FAIL: assertion failed at line 99";
        let big = format!("{head}{tail}");
        let pruned = prune_detail(&big, 3000);
        assert!(pruned.contains("HEADER_LINE"));
        assert!(pruned.contains("trimmed "));
        assert!(pruned.contains(tail));
    }
}
