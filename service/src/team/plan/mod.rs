//! A plan: tasks for several agents, in order. The lead proposes one, the person starts it, and Trio hands the
//! tasks out (`run`). Nothing in it begins before the person's yes, and a new plan needs a new yes.

mod run;

use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::{Chat, LEAD, now, short};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

const MOST: usize = 12;
/// The longest a step can say what to do.
const LONG: usize = 4000;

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
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum At {
    Waits,
    /// It has been handed out.
    Works,
    Done,
    Failed,
    /// The person, or the end of the service, came between.
    Stopped,
    /// The person left it out. What comes after it goes on without.
    Skipped,
}

impl Step {
    /// It ended without being done, so it is tried again when the plan goes on.
    pub(crate) fn undone(&self) -> bool {
        matches!(self.state, At::Failed | At::Stopped)
    }
}

impl Plan {
    /// Whether tasks of it are handed out, or will be again.
    pub(crate) fn runs(&self) -> bool {
        matches!(self.state, State::Going | State::Held)
    }

    fn over(&self, step: usize) -> bool {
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
                At::Done => ", done",
                At::Failed => ", did not work",
                At::Stopped => ", stopped",
                At::Skipped => ", left out",
            };
            format!("{}. {}: {}{after}{state}", i + 1, c.name(&s.seat), short(&s.text, 200))
        };
        format!("{}\n\n{}", self.goal, self.steps.iter().enumerate().map(line).collect::<Vec<_>>().join("\n"))
    }
}

/// The steps as the lead gave them. Each can only wait for ones before it, so no two wait for each other.
fn read(steps: &Value) -> Result<Vec<Step>, String> {
    let all = steps.as_array().filter(|a| !a.is_empty()).ok_or("A plan has at least one step.")?;
    if all.len() > MOST {
        return Err(format!("At most {MOST} steps. Put small ones together."));
    }
    all.iter()
        .enumerate()
        .map(|(i, s)| {
            let n = i + 1;
            let get = |k: &str| s[k].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or(format!("Step {n}: {k} is missing."));
            let mut after = Vec::new();
            for a in s["after"].as_array().into_iter().flatten() {
                let a = a.as_u64().filter(|a| (1..n as u64).contains(a));
                let a = a.ok_or(format!("Step {n}: `after` has the numbers of steps before it, so 1 to {}.", n - 1))? as usize - 1;
                if !after.contains(&a) {
                    after.push(a);
                }
            }
            Ok(Step {
                seat: get("to")?.trim_start_matches('@').to_lowercase(),
                text: get("task")?.chars().take(LONG).collect(),
                after,
                state: At::Waits,
                task: None,
                result: String::new(),
            })
        })
        .collect()
}

impl Room {
    /// The plan with this id, or the newest one.
    fn plan(&mut self, id: Option<&str>) -> Result<&mut Plan, String> {
        let plans = &mut self.chat.plans;
        match id {
            Some(id) => plans.iter_mut().find(|p| p.id == id),
            None => plans.last_mut(),
        }
        .ok_or_else(|| "There is no plan here. `/plan` and what you want asks the lead for one.".into())
    }

    fn propose(&mut self, goal: &str, steps: Vec<Step>) -> Result<(), String> {
        if let Some((i, s)) = steps.iter().enumerate().find(|(_, s)| self.chat.seat(&s.seat).is_none()) {
            return Err(format!("Step {}: there is no {}. The team is:\n{}", i + 1, s.seat, self.team()));
        }
        for p in self.chat.plans.iter_mut().filter(|p| p.state == State::Proposed) {
            p.state = State::Dropped;
        }
        let id = self.chat.id_for("p");
        let mut p = Plan { id, at: now(), goal: short(goal, 200), steps, state: State::Proposed, says: Vec::new(), paused: false };
        let text = format!("The lead proposes a plan: {}\n\n`/go` starts it. Or write what should be different.", p.words(&self.chat));
        p.says.push(self.say(Some("trio"), None, &text));
        self.chat.plans.push(p);
        Ok(())
    }

    /// Nothing more of it is handed out. What works now ends as usual, and answers the lead.
    fn drop_plan(&mut self, id: &str) {
        let Ok(p) = self.plan(Some(id)) else { return };
        p.state = State::Dropped;
        let tasks: Vec<String> = p.steps.iter().filter(|s| s.state == At::Works).filter_map(|s| s.task.clone()).collect();
        let waiting: Vec<String> = self
            .chat
            .tasks
            .iter()
            .filter(|t| t.started.is_none() && t.ended.is_none() && tasks.contains(&t.id))
            .map(|t| t.id.clone())
            .collect();
        self.desks.values_mut().for_each(|d| d.queue.retain(|n| !waiting.contains(&n.task)));
        self.end_tasks(&waiting, crate::team::store::End::Stopped);
    }
}

impl Hub {
    pub fn propose_plan(&self, chat: &str, from: &str, goal: &str, steps: &Value) -> Result<String, String> {
        if from != LEAD {
            return Err("Only the lead proposes a plan. Give your own teammates work with `give_task`.".into());
        }
        let steps = read(steps)?;
        self.with(chat, |r| r.propose(goal, steps)).ok_or("That chat is gone")??;
        Ok("The person sees it on a card and can change it, so do not repeat it. Do none of it yourself now. End your turn: once they start it, Trio hands out the steps, and what came out is sent to you at the end.".into())
    }

    /// The person's yes: start a plan, or go on with one that waits. What did not work is tried again.
    pub fn go(self: &Arc<Self>, chat: &str, plan: Option<&str>) -> Result<(), String> {
        self.with(chat, |r| {
            let p = r.plan(plan)?;
            match p.state {
                State::Proposed | State::Held => {}
                State::Going => return Err("The plan is under way already.".to_string()),
                State::Done => return Err("The plan is done.".into()),
                State::Dropped => return Err("That plan was dropped.".into()),
            }
            if p.steps.iter().all(|s| s.state == At::Skipped) {
                return Err("Every step of it is left out.".into());
            }
            if p.state == State::Held && p.steps.iter().any(|s| s.state == At::Works) {
                return Err("One of its steps is still ending. Try again in a moment.".into());
            }
            for s in p.steps.iter_mut().filter(|s| s.undone()) {
                (s.state, s.task) = (At::Waits, None);
            }
            let id = p.id.clone();
            (p.state, p.paused) = (State::Going, false);
            // One plan at a time.
            for old in r.chat.plans.iter().filter(|o| o.id != id && o.runs()).map(|o| o.id.clone()).collect::<Vec<_>>() {
                r.drop_plan(&old);
            }
            r.afresh();
            Ok(())
        })
        .ok_or("That chat is gone")??;
        self.go_on(chat);
        Ok(())
    }

    /// Not this plan. With `why`, the lead makes another one.
    pub fn drop_plan(self: &Arc<Self>, chat: &str, plan: &str, why: &str) -> Result<(), String> {
        self.with(chat, |r| {
            if matches!(r.plan(Some(plan))?.state, State::Done | State::Dropped) {
                return Err("That plan is over already.".to_string());
            }
            r.drop_plan(plan);
            Ok(())
        })
        .ok_or("That chat is gone")??;
        if !why.trim().is_empty() {
            self.say(chat, &format!("Not this plan. {}", why.trim()), Some(LEAD))?;
        }
        self.go_on(chat);
        self.settle(chat);
        Ok(())
    }

    /// Change one step that is not done: who does it, what to do, or leave it out.
    pub fn step(self: &Arc<Self>, chat: &str, plan: &str, step: usize, m: &Value) -> Result<(), String> {
        self.with(chat, |r| {
            let to = m["to"].as_str();
            if let Some(to) = to.filter(|t| r.chat.seat(t).is_none()) {
                return Err(format!("There is no {to} on the team."));
            }
            let p = r.plan(Some(plan))?;
            if matches!(p.state, State::Done | State::Dropped) {
                return Err("That plan is over.".into());
            }
            let s = p.steps.get_mut(step).ok_or("There is no such step.")?;
            match s.state {
                At::Works => return Err("Somebody works on it. Stop that first.".into()),
                At::Done => return Err("It is done already.".into()),
                _ => {}
            }
            if let Some(text) = m["text"].as_str() {
                let text = text.trim();
                if text.is_empty() {
                    return Err("Say what to do.".into());
                }
                s.text = text.chars().take(LONG).collect();
            }
            if let Some(to) = to {
                s.seat = to.into();
            }
            match m["skip"].as_bool() {
                Some(true) => s.state = At::Skipped,
                Some(false) if s.state == At::Skipped => s.state = At::Waits,
                _ => {}
            }
            r.rev += 1;
            r.touch();
            Ok(())
        })
        .ok_or("That chat is gone")??;
        self.go_on(chat);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_step_only_waits_for_ones_before_it() {
        let step = |after: Value| json!({ "to": "@Builder", "task": " x ", "after": after });
        let ok = read(&json!([step(json!([])), step(json!([1, 1])), step(Value::Null)])).unwrap();
        assert_eq!((ok[0].seat.as_str(), ok[0].text.as_str(), &ok[1].after[..], &ok[2].after[..]), ("builder", "x", &[0][..], &[][..]));
        for bad in [json!([1]), json!([0]), json!([-1]), json!([3]), json!(["1"]), json!([1.5])] {
            assert!(read(&json!([step(bad.clone()), step(json!([]))])).is_err(), "{bad}");
        }
        for bad in [json!([]), Value::Null, json!("x"), json!([{ "to": "builder" }]), json!([{ "to": " ", "task": "x" }]), json!([7])] {
            assert!(read(&bad).is_err(), "{bad}");
        }
        assert!(read(&Value::Array(vec![step(json!([])); MOST + 1])).is_err());
    }
}
