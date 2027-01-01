//! A plan and its steps, as they are kept and shown.

use super::LONG;
use crate::team::store::{Chat, now, short};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Plan {
    pub id: String,
    pub at: i64,
    pub goal: String,
    pub steps: Vec<Step>,
    pub state: State,
    /// The messages that stand for it in the chat, the newest last. That is where a window shows it.
    pub says: Vec<String>,
    /// It only waits because the team was paused: any word of the person goes on with it.
    #[serde(default)]
    pub paused: bool,
    /// The project's tests have to pass after each step.
    #[serde(default)]
    pub tests: bool,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Waits for the person's yes.
    Proposed,
    Going,
    /// Began, and waits for the person.
    Held,
    Done,
    /// The person did not want it, or another one took its place.
    Dropped,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Step {
    /// Whose it is. "": whoever is free first, and theirs from then on.
    pub seat: String,
    pub text: String,
    /// The steps that must be done before, by their place in the plan, from 0.
    pub after: Vec<usize>,
    pub state: At,
    /// The task it became.
    #[serde(default)]
    pub task: Option<String>,
    /// What came out, or why it did not work.
    #[serde(default)]
    pub result: String,
    /// Somebody else has to find it good.
    #[serde(default)]
    pub review: bool,
    /// The tests cannot pass yet after it.
    #[serde(default)]
    pub breaks: bool,
    /// The issues it settles.
    #[serde(default)]
    pub closes: Vec<String>,
    /// The changes it made.
    #[serde(default)]
    pub wrote: Vec<String>,
    /// What is still wrong with it, for its author.
    #[serde(default)]
    pub back: String,
    /// How often it went back.
    #[serde(default)]
    pub rounds: u32,
    /// The last run of the tests on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<crate::team::check::Check>,
    /// The task of its reviewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looks: Option<String>,
    /// The reviewer was asked once more what became of its findings.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// Why its review did not come through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum At {
    Waits,
    /// It has been handed out.
    Works,
    /// Its author is done, and the project's tests run.
    Tests,
    /// Somebody else looks at it.
    Review,
    Done,
    Failed,
    /// The person, or the end of the service, came between.
    Stopped,
    /// The person left it out. What comes after it goes on without.
    Skipped,
}

impl Step {
    pub(crate) fn new(seat: &str, text: &str) -> Self {
        Self {
            seat: seat.into(),
            text: text.chars().take(LONG).collect(),
            after: Vec::new(),
            state: At::Waits,
            task: None,
            result: String::new(),
            review: false,
            breaks: false,
            closes: Vec::new(),
            wrote: Vec::new(),
            back: String::new(),
            rounds: 0,
            check: None,
            looks: None,
            asked: false,
            cut: None,
        }
    }

    /// Its author may be wanted for it again.
    pub(crate) fn at_it(&self) -> bool {
        matches!(self.state, At::Works | At::Tests | At::Review) || self.state == At::Waits && !self.back.is_empty()
    }

    /// It ended without being done, so it is tried again when the plan goes on.
    pub(crate) fn undone(&self) -> bool {
        matches!(self.state, At::Failed | At::Stopped)
    }
}

impl Plan {
    pub(crate) fn new(goal: &str, steps: Vec<Step>) -> Self {
        Self {
            id: String::new(),
            at: now(),
            goal: short(goal, 200),
            steps,
            state: State::Proposed,
            says: Vec::new(),
            paused: false,
            tests: false,
        }
    }

    /// Whether tasks of it are handed out, or will be again.
    pub(crate) fn runs(&self) -> bool {
        matches!(self.state, State::Going | State::Held)
    }

    /// Steps that were only there for issues that are closed by now. The answer is what is left out.
    pub(super) fn leave_out_closed(&mut self, open: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for (i, s) in self.steps.iter_mut().enumerate().filter(|(_, s)| s.state == At::Waits && !s.closes.is_empty()) {
            s.closes.retain(|c| open.contains(c));
            if s.closes.is_empty() && s.wrote.is_empty() {
                s.state = At::Skipped;
                out.push(format!("step {}, {}", i + 1, short(&s.text, 80)));
            }
        }
        out
    }

    pub(super) fn over(&self, step: usize) -> bool {
        matches!(self.steps[step].state, At::Done | At::Skipped)
    }

    /// As the chat, an editor or an agent reads it.
    pub(crate) fn words(&self, c: &Chat) -> String {
        let line = |(i, s): (usize, &Step)| {
            let after = match &s.after[..] {
                [] => String::new(),
                a => format!(" (after {})", a.iter().map(|n| (n + 1).to_string()).collect::<Vec<_>>().join(", ")),
            };
            let state = match s.state {
                At::Waits => "",
                At::Works => ", handed out",
                At::Tests => ", being tested",
                At::Review => ", being reviewed",
                At::Done => ", done",
                At::Failed => ", did not work",
                At::Stopped => ", stopped",
                At::Skipped => ", left out",
            };
            let who = if s.seat.is_empty() { "Whoever is free".into() } else { c.name(&s.seat) };
            let gates = if s.review && matches!(s.state, At::Waits | At::Works) { ", then reviewed" } else { "" };
            format!("{}. {who}: {}{after}{gates}{state}", i + 1, short(&s.text, 200))
        };
        format!("{}\n\n{}", self.goal, self.steps.iter().enumerate().map(line).collect::<Vec<_>>().join("\n"))
    }
}
