//! The project's own tests, run by Trio when a team is done. What an agent says it ran is its word; this is what Trio saw.
//!
//!   ideas ──▶ you say which command ──▶ kept beside the chats ──▶ run in the folder of the work ──▶ on the card
//!
//! Only a command that the person confirmed is ever run. Neither a project nor an agent can set one.

pub(crate) mod ideas;
pub(crate) mod run;

use crate::team::hub::Hub;
use crate::team::review::act::hands;
use crate::team::saved::snap;
use crate::team::store::{self, now, short};
use run::Run;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Of the output, what an agent gets to fix it with.
const FOR_AGENT: usize = 4000;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Check {
    pub command: String,
    pub at: i64,
    pub state: How,
    pub secs: u64,
    /// The start and the end of what it printed.
    pub output: String,
    /// Files changed while it ran.
    pub old: bool,
    /// It failed, and somebody was told to fix that.
    pub sent: bool,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Running,
    Passed,
    Failed,
    /// You, or the end of the service.
    Stopped,
    /// It could not start, or took too long.
    Broken,
}

impl Check {
    pub(crate) fn words(&self) -> String {
        let how = match self.state {
            How::Running => return format!("Trio runs `{}`.", self.shown()),
            How::Passed => "Tests passed",
            How::Failed => "Tests failed",
            How::Stopped => "The tests were stopped",
            How::Broken => "The tests did not finish",
        };
        let old = if self.old { ", but files changed while they ran" } else { "" };
        let why = match self.state {
            How::Broken => format!("\n{}", short(&self.output, 300)),
            How::Failed => {
                self.output.lines().rev().find(|l| !l.trim().is_empty()).map_or(String::new(), |l| format!("\n{}", short(l, 300)))
            }
            _ => String::new(),
        };
        format!("{how}, run by Trio: `{}`, {} s{old}{why}", self.shown(), self.secs)
    }

    fn shown(&self) -> String {
        short(&self.command, 80).replace('`', "'")
    }
}

/// What the person said about the tests of a project.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Wish {
    pub(crate) command: String,
    /// Whenever a team is done.
    #[serde(default)]
    auto: bool,
}

fn file(project: &str) -> Result<PathBuf, String> {
    Ok(store::home()?.join("checks").join(format!("{}.json", snap::name(project))))
}

pub(crate) fn wish(project: &str) -> Wish {
    file(project).ok().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn keep(project: &str, w: &Wish) -> Result<(), String> {
    let f = file(project)?;
    std::fs::create_dir_all(f.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    crate::base::sys::write_atomic(&f, &serde_json::to_vec_pretty(w).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{}: {e}", f.display()))
}

/// The run that goes on in a chat. It ends with the chat.
#[derive(Default)]
pub(crate) struct Checking(Option<Arc<Run>>);

impl Checking {
    pub(crate) fn of(run: Arc<Run>) -> Self {
        Self(Some(run))
    }

    pub(crate) fn on(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn stop(&self) {
        if let Some(r) = &self.0 {
            r.stop();
        }
    }
}

impl Drop for Checking {
    fn drop(&mut self) {
        self.stop();
    }
}

impl crate::team::store::Chat {
    /// The service ended while tests ran.
    pub(crate) fn cut_checks(&mut self) {
        for c in self.finishes.iter_mut().filter_map(|f| f.check.as_mut()).filter(|c| c.state == How::Running) {
            c.state = How::Stopped;
        }
    }
}

impl Hub {
    /// What the tests of this chat's project are, and what they may be.
    pub fn checks(&self, chat: &str) -> Result<Value, String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let w = wish(&c.cwd);
        Ok(json!({ "command": w.command, "auto": w.auto, "ideas": ideas::ideas(c.place()) }))
    }

    /// The person says which command it is, and whether it runs by itself.
    pub fn set_check(&self, chat: &str, command: &str, auto: bool) -> Result<(), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let command = command.trim();
        if command.contains(['\n', '\r', '\0']) || command.len() > 1000 {
            return Err("The tests have to be one line.".into());
        }
        keep(&c.cwd, &Wish { command: command.into(), auto: auto && !command.is_empty() })
    }

    /// Whether the person wants the tests run without being asked.
    pub(crate) fn tests_by_itself(&self, chat: &str) -> bool {
        self.chat(chat).is_some_and(|c| wish(&c.cwd).auto)
    }

    /// Run the tests on what the team has done. `tell`: say in the chat how it went.
    pub fn check(self: &Arc<Self>, chat: &str, tell: bool) -> Result<(), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let command = wish(&c.cwd).command;
        if command.is_empty() {
            return Err("Trio does not know yet how to test this project.".into());
        }
        let (run, id, dir) = self
            .with(chat, |r| {
                if r.checking.0.is_some() {
                    return Err("The tests are running already.");
                }
                if !r.over() {
                    return Err("The team is still working.");
                }
                let place = r.chat.place().to_string();
                let cwd = r.chat.cwd.clone();
                let stands: Vec<String> = r.chat.changes.iter().filter(|c| c.stands()).map(|c| c.id.clone()).collect();
                let f = r.chat.finishes.last_mut().ok_or("There is no finished work to test yet.")?;
                if !f.changes.iter().any(|c| stands.contains(c)) {
                    return Err("That work was taken back.");
                }
                f.check = Some(Check::begun(&command));
                let (id, dir) = (f.id.clone(), if f.project { cwd } else { place });
                let run = Arc::new(Run::default());
                r.checking = Checking(Some(run.clone()));
                // The team is not done before this is known.
                r.wrapping += 1;
                r.rev += 1;
                r.touch();
                Ok((run, id, dir))
            })
            .ok_or("That chat is gone")??;
        let (hub, chat) = (self.clone(), chat.to_string());
        std::thread::spawn(move || {
            let from = now();
            let end = run.go(&command, &dir, run::LIMIT);
            let wrote = hub.wrote_in(&dir, from);
            hub.with(&chat, |r| {
                let mut said = String::new();
                if let Some(k) = r.chat.finishes.iter_mut().find(|f| f.id == id).and_then(|f| f.check.as_mut()) {
                    (k.state, k.secs, k.output, k.old) = (end.how, end.secs, end.output, wrote);
                    said = k.words();
                }
                if tell && !said.is_empty() {
                    r.say(Some("trio"), None, &said);
                }
                r.checking = Checking::default();
                r.wrapping = r.wrapping.saturating_sub(1);
                r.rev += 1;
                r.touch();
            });
            // A step may have waited to be tested.
            hub.go_on_at(Some(&dir));
        });
        Ok(())
    }

    /// Whether a team changed something in this folder since `from`, or may be doing so.
    fn wrote_in(&self, dir: &str, from: i64) -> bool {
        self.lock()
            .rooms
            .values()
            .any(|r| crate::base::disk::overlap(dir, r.chat.place()) && (r.writes_here() || r.chat.changes.iter().any(|c| c.at >= from)))
    }

    /// There is a new card: test it when the person wants that always, or had a failure fixed.
    pub(crate) fn check_new(self: &Arc<Self>, chat: &str) {
        // The tests of its last step were the same.
        let Some(c) = self.chat(chat).filter(|c| c.finishes.last().is_some_and(|f| f.check.is_none())) else { return };
        let fixed = c.finishes.iter().rev().nth(1).and_then(|f| f.check.as_ref()).is_some_and(|k| k.sent);
        if !fixed && !wish(&c.cwd).auto {
            return;
        }
        // One that still tests the work before this.
        for _ in 0..50 {
            let running = self.with(chat, |r| {
                r.checking.stop();
                r.checking.0.is_some()
            });
            if running != Some(true) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Somebody may have begun again, and then there will be another card.
        let _ = self.check(chat, false);
    }

    /// Have whoever wrote the work mend what failed.
    pub fn fix_check(self: &Arc<Self>, chat: &str) -> Result<(), String> {
        let (seat, text) = self
            .with(chat, |r| {
                if !r.over() {
                    return Err("The team is still working.".to_string());
                }
                let f = r.chat.finishes.last().ok_or("That is gone")?;
                let k = f.check.as_ref().filter(|k| k.state == How::Failed).ok_or("No test failed here.")?;
                let wrote = r.chat.changes.iter().rev().find(|c| f.changes.contains(&c.id)).map(|c| c.seat.clone());
                let text = format!(
                    "The project's tests fail: `{}`. Fix what is wrong with the work, not the tests, unless a test itself is wrong. Trio runs them again after you.\n\n```\n{}\n```",
                    k.command,
                    crate::base::text::prune_detail(&k.output, FOR_AGENT)
                );
                let (sent, seat) = (k.sent, hands(r, wrote.as_deref()));
                // On hold it has not read the first one yet.
                if sent && r.desks.get(&seat).is_some_and(|d| !d.queue.is_empty()) {
                    return Err(format!("{} has it already.", r.chat.name(&seat)));
                }
                if let Some(k) = r.chat.finishes.last_mut().and_then(|f| f.check.as_mut()) {
                    k.sent = true;
                }
                r.rev += 1;
                r.touch();
                Ok::<_, String>((seat, text))
            })
            .ok_or("That chat is gone")??;
        self.say(chat, &text, Some(&seat)).map(|_| ())
    }

    /// `/test`, and `/test <command>`, for where there is no card.
    pub(crate) fn test_order(self: &Arc<Self>, chat: &str, command: &str) -> Result<(), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let w = wish(&c.cwd);
        if !command.is_empty() {
            self.set_check(chat, command, w.auto)?;
        } else if w.command.is_empty() {
            return Err(match ideas::ideas(c.place()).first() {
                Some(i) => format!("Trio does not know yet how to test this project. If it is this, send it: `/test {i}`"),
                None => "Trio does not know yet how to test this project. Write the command after `/test`.".into(),
            });
        }
        self.check(chat, true)
    }
}
