//! A plan under way: a step is handed out when the ones before it are done, with what came out of them. One that
//! does not work holds what comes after it, and the person decides.

use super::{At, Plan, State};
use crate::team::hub::LONGEST;
use crate::team::room::{Note, Room};
use crate::team::store::{Chat, End, LEAD, short};

impl Plan {
    /// Step `at` as it is handed out.
    fn order(&self, at: usize, c: &Chat) -> String {
        let s = &self.steps[at];
        let mut out = format!("Step {} of {} of the plan \"{}\":\n{}", at + 1, self.steps.len(), self.goal, s.text);
        let each = LONGEST / 2 / s.after.len().max(1);
        for (n, b) in s.after.iter().map(|n| (n + 1, &self.steps[*n])) {
            out += &match b.state {
                At::Skipped => format!("\n\nStep {n} was left out by the person: {}", short(&b.text, 200)),
                _ => {
                    format!("\n\nWhat came out of step {n}, by {}:\n{}", c.name(&b.seat), crate::base::text::prune_detail(&b.result, each))
                }
            };
        }
        out
    }

    /// What the lead gets at the end.
    fn sum(&self, c: &Chat) -> String {
        let each = LONGEST * 3 / 4 / self.steps.len().max(1);
        let one = |(i, s): (usize, &super::Step)| {
            let what =
                if s.state == At::Skipped { "left out by the person".into() } else { crate::base::text::prune_detail(&s.result, each) };
            format!("{}. {}, {}:\n{what}", i + 1, c.name(&s.seat), short(&s.text, 100))
        };
        format!(
            "The plan \"{}\" is done. Look whether the parts fit together, then tell the person what came out.\n\n{}",
            self.goal,
            self.steps.iter().enumerate().map(one).collect::<Vec<_>>().join("\n\n")
        )
    }
}

impl Chat {
    /// The service ended while plans were under way.
    pub(crate) fn cut_plans(&mut self) {
        for p in self.plans.iter_mut().filter(|p| p.runs()) {
            p.state = State::Held;
            for s in p.steps.iter_mut().filter(|s| s.state == At::Works) {
                (s.state, s.result) = (At::Stopped, "Trio stopped".into());
            }
        }
    }
}

impl Room {
    /// Whether a task is a step of a plan under way: then the plan has its result, and nobody else waits for it.
    pub(crate) fn planned(&self, task: &str) -> bool {
        self.chat.plans.iter().any(|p| p.runs() && p.steps.iter().any(|s| s.task.as_deref() == Some(task)))
    }

    /// These tasks ended: so did the steps they were.
    pub(crate) fn steps_ended(&mut self, tasks: &[String], how: End) {
        for p in &mut self.chat.plans {
            for s in p.steps.iter_mut().filter(|s| s.state == At::Works && s.task.as_ref().is_some_and(|t| tasks.contains(t))) {
                (s.state, s.result) = match how {
                    End::Done => (At::Done, String::new()),
                    End::Failed => (At::Failed, String::new()),
                    End::Stopped => (At::Stopped, "Stopped".into()),
                    // It never began, so it is not tried again but for the first time.
                    End::Paused => (At::Waits, String::new()),
                };
                if how == End::Paused && p.state == State::Going {
                    (p.state, p.paused) = (State::Held, true);
                }
            }
        }
    }

    /// What came out of the steps in this turn.
    pub(crate) fn step_results(&mut self, notes: &[Note], ok: bool, end: &str, words: &str) {
        let text = if ok && !words.is_empty() { words.to_string() } else { format!("{end}. {words}").trim().to_string() };
        for s in self.chat.plans.iter_mut().flat_map(|p| &mut p.steps) {
            if (s.state == At::Done || s.undone()) && s.task.as_ref().is_some_and(|t| notes.iter().any(|n| n.task == *t)) {
                s.result = crate::base::text::prune_detail(&text, LONGEST);
            }
        }
    }

    /// The task goes on as another one.
    pub(crate) fn step_goes_on(&mut self, was: &str, now: Option<String>) {
        for s in self.chat.plans.iter_mut().flat_map(|p| &mut p.steps).filter(|s| s.task.as_deref() == Some(was)) {
            (s.state, s.task, s.result) = (At::Works, now.clone(), String::new());
        }
    }

    /// The person stopped the team, so nothing new begins.
    pub(crate) fn hold_plans(&mut self) {
        for at in 0..self.chat.plans.len() {
            if self.chat.plans[at].state == State::Going {
                self.hold(at, "You stopped the plan. `/go` goes on with it.", false);
            }
        }
    }

    fn hold(&mut self, at: usize, text: &str, alarm: bool) {
        let id = self.say(Some("trio"), None, text);
        if let Some(s) = self.chat.says.last_mut() {
            s.alarm = alarm;
        }
        let p = &mut self.chat.plans[at];
        p.state = State::Held;
        p.says.push(id);
    }

    /// Hand out what can begin now, and see whether a plan is through or stuck.
    pub(crate) fn plans_on(&mut self) {
        for at in 0..self.chat.plans.len() {
            if self.chat.plans[at].state != State::Going {
                continue;
            }
            for i in 0..self.chat.plans[at].steps.len() {
                let p = &self.chat.plans[at];
                let s = &p.steps[i];
                // One after another for the same agent: in one turn nobody could tell what belongs to which.
                let busy = p.steps.iter().any(|o| o.state == At::Works && o.seat == s.seat);
                if s.state != At::Waits || busy || !s.after.iter().all(|n| p.over(*n)) {
                    continue;
                }
                let (seat, order, goal) = (s.seat.clone(), p.order(i, &self.chat), short(&s.text, 90));
                if self.chat.seat(&seat).is_none() {
                    let s = &mut self.chat.plans[at].steps[i];
                    (s.state, s.result) = (At::Failed, format!("{seat} is not on the team any more"));
                    continue;
                }
                self.queue(&seat, Some(LEAD), &order, true);
                let task = self.chat.tasks.last_mut().map(|t| {
                    t.goal = goal;
                    t.id.clone()
                });
                let s = &mut self.chat.plans[at].steps[i];
                (s.state, s.task) = (At::Works, task);
            }
            let p = &self.chat.plans[at];
            if p.steps.iter().any(|s| s.state == At::Works) {
                continue;
            }
            if let Some(i) = p.steps.iter().position(|s| s.undone()) {
                let s = &p.steps[i];
                let text = format!(
                    "The plan waits: step {} {}. {}: {}\n\n`/go` tries it again.",
                    i + 1,
                    if s.state == At::Stopped { "was stopped" } else { "did not work out" },
                    self.chat.name(&s.seat),
                    short(&s.result, 300)
                );
                let stopped = s.state == At::Stopped;
                self.hold(at, &text, !stopped);
                continue;
            }
            // Its last words were to the person already.
            let last = p.steps.iter().filter(|s| s.state == At::Done).filter_map(|s| {
                let t = self.chat.tasks.iter().find(|t| Some(&t.id) == s.task.as_ref())?;
                Some((t.ended, s.seat.as_str()))
            });
            let told = last.max().is_none_or(|l| l.1 == LEAD);
            let sum = p.sum(&self.chat);
            self.chat.plans[at].state = State::Done;
            if !told && !self.chat.mine {
                self.queue(LEAD, Some("trio"), &sum, false);
                if let Some(t) = self.chat.tasks.last_mut() {
                    t.goal = "sums up the plan".into();
                }
            }
            self.rev += 1;
            self.touch();
        }
    }

    /// The person wrote: a plan that only waited because the team was paused goes on.
    pub(crate) fn plans_afresh(&mut self) {
        for p in self.chat.plans.iter_mut().filter(|p| p.state == State::Held && p.paused) {
            (p.state, p.paused) = (State::Going, false);
        }
    }
}
