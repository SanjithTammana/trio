//! The agent in a seat, started on its first message: a process that speaks ACP (here), or Claude
//! Code in a terminal (`claude`).

use crate::team::claude::{self, Claude};
use crate::team::modes;
use crate::team::setup;
use serde_json::Value;
use std::sync::Arc;

/// What the agent sends besides answers. Both are called on its reader thread, in order.
pub trait Ears: Send + Sync {
    fn update(&self, update: &Value);
    /// A question for the person. Its answer goes to `Agent::reply`.
    fn permission(&self, id: Value, params: &Value);
    /// That question was answered somewhere else.
    fn settled(&self, _id: &Value, _ok: bool) {}
    /// The person wrote to the agent in its own window. `fresh`: a turn started with it.
    /// The person typed this in the agent's own window. Answers whether that began a turn here.
    fn typed(&self, _text: &str, _fresh: bool) -> bool {
        false
    }
    /// Something the person should know.
    fn note(&self, _text: &str) {}
}

pub trait Agent: Send + Sync {
    /// Continue `earlier` when the agent can, else open a new session.
    fn session(self: Arc<Self>, earlier: Option<&str>, tools: Value, wanted: Option<&str>) -> Result<Session, String>;
    /// One turn. Returns why it ended. It asks `stopped` once a `cancel` would reach this turn: one that came earlier
    /// had nothing to stop yet, and none can fall in between.
    fn prompt(&self, session: &str, text: &str, stopped: &dyn Fn() -> bool) -> Result<String, String>;
    fn cancel(&self, session: &str);
    /// Once more, for one that may not have heard it. Not in a terminal, where a second Esc means something else.
    fn cancel_again(&self, _session: &str) {}
    fn reply(&self, id: &Value, outcome: Value);
    fn alive(&self) -> bool;
    fn stop(&self);
    /// The person already started the turn that `prompt` is about to be called for.
    fn begun(&self) -> bool {
        false
    }
    /// It can go on in its session after it was ended.
    fn resumes(&self) -> bool {
        false
    }
    /// Somebody has its window open.
    fn watched(&self) -> bool {
        false
    }
    fn terminal(self: Arc<Self>) -> Option<Arc<Claude>> {
        None
    }
    /// The session it is on now, when that can change.
    fn now_on(&self) -> Option<String> {
        None
    }
}

/// Start `key` and open a session, without a message: that costs nothing, and tells whether it is
/// installed and signed in.
pub fn check(key: &str) -> Result<(), String> {
    struct Deaf;
    impl Ears for Deaf {
        fn update(&self, _: &Value) {}
        fn permission(&self, _: Value, _: &Value) {}
    }
    if key == claude::KEY {
        claude::program().ok_or("Claude Code is not installed on this computer")?;
        return if setup::signed_in() {
            Ok(())
        } else {
            Err("Claude Code is not signed in. Run `claude` in a terminal once and sign in there.".into())
        };
    }
    // An empty folder: nothing of a project is read.
    let dir = crate::team::store::home()?.join("check");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let a = crate::team::acp::Acp::start(
        key,
        &Place { chat: "", seat: "", cwd: &dir.display().to_string(), mode: modes::READ },
        Arc::new(Deaf),
    )?;
    let r = a.tried();
    a.stop();
    r
}

/// Who sits where: what an agent needs to know to start.
pub struct Place<'a> {
    pub chat: &'a str,
    pub seat: &'a str,
    pub cwd: &'a str,
    pub mode: &'a str,
}

/// The agent `key` names, ready to open a session.
pub fn start(key: &str, at: &Place, ears: Arc<dyn Ears>) -> Result<Arc<dyn Agent>, String> {
    if key == claude::KEY {
        return Ok(Claude::new(at.cwd, at.chat, at.seat, at.mode, ears));
    }
    Ok(crate::team::acp::Acp::start(key, at, ears)?)
}

pub struct Session {
    pub id: String,
    /// False when the earlier session could not be continued.
    pub continued: bool,
    pub model: Option<String>,
    /// Said when Trio moved it off a metered model.
    pub moved: Option<String>,
    /// The agent's own name for the mode it is in. None: it has no such setting.
    pub own: Option<String>,
    /// The models it offers.
    pub offers: Vec<crate::team::models::Offer>,
}
