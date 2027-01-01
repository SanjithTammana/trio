//! The place of one agent in an open chat: what it does, and what waits for it.

use crate::team::seat::Agent;
use crate::team::store::Line;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

/// Something waiting for a seat: from the person (None) or a teammate, and the task it is listed as.
pub(crate) struct Note {
    pub(crate) from: Option<String>,
    pub(crate) text: String,
    /// True when the sender gave work and expects the result back.
    pub(crate) work: bool,
    pub(crate) task: String,
    /// The message of the person it came from.
    pub(crate) say: Option<String>,
}

#[derive(Default)]
pub(crate) struct Desk {
    pub(crate) agent: Option<Arc<dyn Agent>>,
    /// Its session has not been told yet who it is.
    pub(crate) unbriefed: bool,
    /// Its mode was changed while it worked: start it anew for the next turn.
    pub(crate) renew: bool,
    pub(crate) queue: VecDeque<Note>,
    pub(crate) working: bool,
    /// This turn began with leave to change files.
    pub(crate) writes: bool,
    /// It is in a copy of its own (`saved/side`).
    pub(crate) apart: bool,
    pub(crate) stopping: bool,
    /// Its turn was ended only so that it reads something else first.
    pub(crate) redirected: bool,
    pub(crate) lines: Vec<Line>,
    pub(crate) used: Option<Instant>,
    /// Out of usage until then (epoch seconds); what waits for it is kept.
    pub(crate) out: Option<i64>,
    /// How this turn goes: failures that repeat, and whether the person was told.
    pub(crate) trouble: crate::agents::trouble::Trouble,
    /// What steps of this turn really are, by id, where their line does not say it all: nobody says yes to
    /// half a command, or to a nicer name for one. True when it is the command itself.
    pub(crate) full: HashMap<String, (bool, String)>,
    /// Steps of this turn that run in another folder than the team's.
    pub(crate) away: BTreeSet<String>,
    /// The files steps of this turn name, by id.
    pub(crate) files: HashMap<String, BTreeSet<String>>,
    pub(crate) told: bool,
    /// Results in a row it gave without having done anything.
    pub(crate) talk: u32,
    /// Its agent just took over by itself and has not finished a turn yet.
    pub(crate) stands: bool,
    /// The files as they were when this turn began, while it may change them.
    pub(crate) mark: Option<String>,
    /// What it was shown to review in this turn.
    pub(crate) seen: Option<crate::team::review::scope::Seen>,
}

impl Desk {
    /// Its agent starts again before its next turn. The answer is one to end now.
    pub(crate) fn start_anew(&mut self) -> Option<Arc<dyn Agent>> {
        if self.working {
            self.renew = true;
            return None;
        }
        self.agent.take()
    }
}
