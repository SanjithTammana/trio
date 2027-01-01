//! The part of the gates that takes time: run the tests while nobody changes the folder, and find a reviewer.

use super::{At, gate::Place};
use crate::team::check::{Check, Checking, How, run, wish};
use crate::team::hub::Hub;
use crate::team::modes;
use crate::team::review::act::another;
use crate::team::store::now;
use std::sync::Arc;

impl Hub {
    /// Whatever the steps at their gates need now. Comes along whenever something ended.
    pub(crate) fn prove(self: &Arc<Self>, chat: &str) {
        self.test_steps(chat);
        // Somebody adds one already.
        let need = self.with(chat, |r| if r.hiring { None } else { r.ask_reviews().inspect(|_| r.hiring = true) }).flatten();
        let Some(((at, i), agents, by)) = need else { return };
        let (hub, chat) = (self.clone(), chat.to_string());
        std::thread::spawn(move || {
            let new = hub.add(&chat, "Reviewer", another(&agents, &by).as_deref(), None, None, Some(modes::READ));
            hub.with(&chat, |r| {
                r.hiring = false;
                if let Err(e) = new {
                    r.chat.plans[at].steps[i].cut = Some(format!("Nobody here can review it, and no reviewer could be added: {e}"));
                }
            });
            hub.go_on(&chat);
        });
    }

    fn test_steps(self: &Arc<Self>, chat: &str) {
        let Some(c) = self.chat(chat).filter(|c| c.plans.iter().any(|p| p.proving() && p.steps.iter().any(|s| s.state == At::Tests)))
        else {
            return;
        };
        let command = wish(&c.cwd).command;
        if command.is_empty() {
            // You took the command away since: nothing to hold the work against.
            self.with(chat, |r| {
                for at in r.to_test() {
                    r.chat.plans[at.0].steps[at.1].breaks = true;
                    r.pass(at);
                }
            });
            return;
        }
        // Somebody still writes in there. Their end comes here again.
        let Ok(held) = self.hold_for_tests(c.place()) else { return };
        let begun = self
            .with(chat, |r| {
                if r.checking.on() {
                    // Of work that is not the latest any more.
                    r.checking.stop();
                    return None;
                }
                let all: Vec<Place> = r.to_test();
                if all.is_empty() {
                    return None;
                }
                let k = Check::begun(&command);
                all.iter().for_each(|(a, i)| r.chat.plans[*a].steps[*i].check = Some(k.clone()));
                let run = Arc::new(run::Run::default());
                r.checking = Checking::of(run.clone());
                r.wrapping += 1;
                r.rev += 1;
                r.touch();
                Some((run, all, k))
            })
            .flatten();
        let Some((run, all, k)) = begun else { return };
        let (hub, chat, dir) = (self.clone(), chat.to_string(), c.place().to_string());
        std::thread::spawn(move || {
            let end = run.go(&command, &dir, run::LIMIT);
            hub.with(&chat, |r| {
                r.tests_ended(&all, &Check { state: end.how, secs: end.secs, output: end.output, ..k });
                r.checking = Checking::default();
                r.wrapping = r.wrapping.saturating_sub(1);
            });
            drop(held);
            hub.go_on(&chat);
            hub.settle(&chat);
        });
    }

    /// Whether steps of this plan are tested.
    pub fn plan_tests(self: &Arc<Self>, chat: &str, plan: &str, on: bool) -> Result<(), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        if on && wish(&c.cwd).command.is_empty() {
            return Err("Trio does not know yet how to test this project. Write the command after `/test`.".into());
        }
        self.with(chat, |r| {
            r.plan(Some(plan))?.tests = on;
            r.rev += 1;
            r.touch();
            Ok::<_, String>(())
        })
        .ok_or("That chat is gone")?
    }
}

impl Check {
    pub(crate) fn begun(command: &str) -> Self {
        Self { command: command.into(), at: now(), state: How::Running, secs: 0, output: String::new(), old: false, sent: false }
    }
}
