//! What is kept of a chat, as the files and the window have it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub created: i64,
    pub updated: i64,
    /// The person's latest request to the lead, and when it came.
    pub request: String,
    pub started: i64,
    /// Changes from here on are owed a finish card. Earlier than `started` when you wrote again before the last card was made.
    #[serde(default)]
    pub since: i64,
    pub seats: Vec<Seat>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub asks: Vec<Ask>,
    #[serde(default)]
    pub says: Vec<Say>,
    /// The next number for a task, question or message.
    #[serde(default)]
    pub next: u64,
    /// The chat's own copy of the project. None: the team works in the project itself.
    #[serde(default)]
    pub copy: Option<Copy>,
    /// Teammates who change files each do it in a copy of their own, so several can at once (`saved/side`).
    #[serde(default)]
    pub side: bool,
    /// Those copies, by seat.
    #[serde(default)]
    pub copies: std::collections::BTreeMap<String, Copy>,
    /// What turns changed in the files, oldest first.
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub limit: crate::team::turn::limits::Limit,
    #[serde(default)]
    pub cost: crate::team::turn::limits::Cost,
    /// Agents that may take over a seat whose agent runs out of usage, in this order.
    #[serde(default)]
    pub stand_ins: Vec<String>,
    /// Commands the person allowed for good in this chat.
    #[serde(default)]
    pub always: Vec<String>,
    /// What the team handed over each time it was done.
    #[serde(default)]
    pub finishes: Vec<crate::team::turn::finish::Finish>,
    /// Problems that were found in the work.
    #[serde(default)]
    pub findings: Vec<crate::team::review::find::Finding>,
    /// What the lead proposed to do, in order.
    #[serde(default)]
    pub plans: Vec<crate::team::plan::Plan>,
    /// The person leads: agents give each other no work, and results come to the person.
    #[serde(default)]
    pub mine: bool,
    /// Who the person wrote to last.
    #[serde(default)]
    pub last: Option<String>,
    /// What somebody saw and nobody does yet.
    #[serde(default)]
    pub issues: Vec<crate::team::issues::Issue>,
    /// The pull request with its work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<crate::team::github::Pull>,
}

/// A Git worktree of the project that belongs to one chat, or to one seat in it.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Copy {
    pub repo: String,
    /// The worktree, and the folder in it the team works in.
    pub path: String,
    pub work: String,
    pub branch: String,
    /// The saved state (`snap`) up to which its changes are in the project.
    pub base: String,
    /// What a seat has to put in again, because others changed the same lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owed: Vec<Owed>,
    /// What is being done between the folder and the seat's copy. Written down before the first file changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Step>,
}

/// The change of these files between two saved states.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Owed {
    pub from: String,
    pub to: String,
    pub files: Vec<String>,
}

/// A folder becomes another state. All of it is known before a file changes, so it can be finished after it was cut off.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Step {
    /// The team's folder gets the seat's work. Otherwise the seat's copy gets what is in the team's folder.
    pub folder: bool,
    pub from: String,
    pub to: String,
    /// `Copy::base` afterwards, and what is owed then.
    pub base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owed: Option<Owed>,
}

/// Files that changed during one turn, or when the person put the copy's work into the project.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Change {
    pub id: String,
    pub seat: String,
    pub at: i64,
    /// Whether it happened in the project itself, not in the copy.
    pub project: bool,
    pub before: String,
    pub after: String,
    pub files: Vec<crate::team::saved::snap::File>,
    /// Paths that were taken back.
    #[serde(default)]
    pub undone: Vec<String>,
    /// How many files it was; `files` lists only the first ones.
    #[serde(default)]
    pub total: usize,
    /// The agent that sat there then.
    #[serde(default)]
    pub agent: String,
    /// The seat that reviewed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<String>,
}

impl Change {
    /// Whether anything of it is still to be taken back.
    pub fn stands(&self) -> bool {
        self.undone.len() < self.total.max(self.files.len())
    }

    pub fn cut(&self) -> bool {
        self.total > self.files.len()
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Seat {
    pub handle: String,
    pub name: String,
    pub role: String,
    /// Which agent sits here (`choose`), and its name for people.
    pub agent: String,
    pub provider: String,
    /// The seat it belongs to; None belongs to the chat itself.
    pub under: Option<String>,
    /// The agent's own session, to continue after a restart.
    pub session: Option<String>,
    /// The folder that session was opened in. None: the team's.
    #[serde(default)]
    pub home: Option<String>,
    /// A model the person picked. None: the agent's default, unless that is a metered one.
    pub model: Option<String>,
    /// The model it last ran on, as it reported.
    #[serde(default)]
    pub on: Option<String>,
    /// How many messages of the chat its session has seen.
    #[serde(default)]
    pub seen: usize,
    #[serde(default)]
    pub switches: Vec<Switch>,
    /// What it may do without asking (`modes`).
    #[serde(default = "crate::team::modes::ask")]
    pub mode: String,
    /// The agent's own name for that mode, once it runs. None then: it has no such setting.
    #[serde(default)]
    pub own: Option<String>,
    /// It waits for the person in its own terminal.
    #[serde(default)]
    pub look: bool,
    /// How full its memory is, in percent, and what its session cost so far, as it reports them.
    #[serde(default)]
    pub full: Option<u8>,
    #[serde(default)]
    pub bill: f64,
    /// It begins nothing new until the person says so.
    #[serde(default)]
    pub held: bool,
    /// It was told that the person leads.
    #[serde(default)]
    pub mine: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Switch {
    pub at: i64,
    pub from: String,
    pub to: String,
    /// The key of the one before.
    #[serde(default)]
    pub agent: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Task {
    pub id: String,
    pub seat: String,
    pub goal: String,
    pub queued: i64,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    pub ok: Option<bool>,
    /// How it ended. Older chats only have `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<End>,
    /// From the person, and not from a teammate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
    /// How far it is, by the agent's own list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far: Option<Far>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub struct Far {
    pub done: usize,
    pub of: usize,
    /// What it is at.
    pub at: String,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Done,
    /// The person stopped it.
    Stopped,
    Failed,
    /// It never began: the team was paused first.
    Paused,
}

/// What a warning is about, so that nobody has to read it out of the words.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub struct Trouble {
    pub kind: Kind,
    /// The agent it is about. None is the team.
    pub seat: Option<String>,
    /// What to send that agent to try once more.
    pub again: Option<String>,
    /// Nobody goes on by themselves until the person does something. Closed once they do.
    pub open: bool,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The team waits for a word from the person.
    Paused,
    /// A turn ended with an error.
    Failed,
    /// Out of usage, or it does not start. Its messages are kept.
    Out,
    /// It gets nowhere, but it goes on.
    Looping,
    /// It changed files though it may only read.
    Wrote,
}

impl Trouble {
    pub fn paused() -> Self {
        Self { kind: Kind::Paused, seat: None, again: None, open: true }
    }
    pub fn failed(seat: &str, again: String) -> Self {
        Self { kind: Kind::Failed, seat: Some(seat.into()), again: Some(again), open: true }
    }
    pub fn out(seat: &str) -> Self {
        Self { kind: Kind::Out, seat: Some(seat.into()), again: None, open: true }
    }
    pub fn wrote(seat: &str) -> Self {
        Self { kind: Kind::Wrote, seat: Some(seat.into()), again: None, open: false }
    }
    pub fn looping(seat: &str) -> Self {
        Self { kind: Kind::Looping, seat: Some(seat.into()), again: None, open: false }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Ask {
    pub id: String,
    pub seat: String,
    pub command: String,
    pub at: i64,
    pub answered: Option<i64>,
    pub allowed: Option<bool>,
    #[serde(default)]
    pub wants: Wants,
    /// The agent offers no yes for just this once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lasting: bool,
    /// The very command it will run, so it can be allowed for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
}

/// What `Ask::command` is.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Wants {
    /// A shell command, or something nobody knows better.
    #[default]
    Command,
    /// A step with a tool, such as an edit.
    Step,
    /// A sentence of Trio's own, about the team.
    Team,
}

/// `from` None is the person, "trio" is a note from Trio. `to` None is the whole chat.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Say {
    pub id: String,
    pub at: i64,
    pub from: Option<String>,
    pub to: Option<String>,
    pub text: String,
    /// The team is stuck or paused: worth an alert.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alarm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trouble: Option<Trouble>,
    /// The message of an agent that went along with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// Taken back before anybody read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
}

/// One line of an agent's work. Kinds: start, text, tool, tool_end, ask, answer, end.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Line {
    pub seat: String,
    pub n: u64,
    /// Grows with every change in the chat, so a reader can ask for what is new.
    #[serde(default)]
    pub rev: u64,
    pub at: i64,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ok: Option<bool>,
}

impl Chat {
    pub fn seat(&self, handle: &str) -> Option<&Seat> {
        self.seats.iter().find(|s| s.handle == handle)
    }
    pub fn seat_mut(&mut self, handle: &str) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|s| s.handle == handle)
    }
    pub fn name(&self, handle: &str) -> String {
        self.seat(handle).map_or_else(|| handle.to_string(), |s| s.name.clone())
    }
    /// The folder the team works in.
    pub fn place(&self) -> &str {
        self.copy.as_ref().map_or(&self.cwd, |c| &c.work)
    }
    pub fn id_for(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}{}", self.next)
    }
    /// `handle` and every seat below it.
    pub fn below(&self, handle: &str) -> Vec<String> {
        let mut out = vec![handle.to_string()];
        let mut i = 0;
        while let Some(h) = out.get(i).cloned() {
            for s in &self.seats {
                if s.under.as_deref() == Some(h.as_str()) && !out.contains(&s.handle) {
                    out.push(s.handle.clone());
                }
            }
            i += 1;
        }
        out
    }
}
