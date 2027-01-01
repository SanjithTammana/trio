//! A plan: tasks for several agents, in order. The lead proposes one, the person starts it, and Trio hands the
//! tasks out (`run`). Nothing in it begins before the person's yes, and a new plan needs a new yes.

pub(crate) mod gate;
mod kept;
mod prove;
mod run;
#[cfg(test)]
mod ways;

pub use kept::{At, Plan, State, Step};

use crate::team::hub::Hub;
use crate::team::room::Room;
use crate::team::store::LEAD;
use serde_json::Value;
use std::sync::Arc;

const MOST: usize = 12;
/// The longest a step can say what to do.
pub(crate) const LONG: usize = 4000;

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
            let closes =
                s["closes"].as_array().into_iter().flatten().map(|n| n.as_str().map_or_else(|| n.to_string(), String::from)).collect();
            let seat = s["to"].as_str().unwrap_or("").trim().trim_start_matches('@').to_lowercase();
            Ok(Step { after, closes, review: s["review"] == true, breaks: s["breaks_tests"] == true, ..Step::new(&seat, get("task")?) })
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

    fn propose(&mut self, goal: &str, mut steps: Vec<Step>, tests: bool) -> Result<(), String> {
        for s in &mut steps {
            s.closes = self.chat.issues_named(&s.closes)?;
        }
        if let Some((i, s)) = steps.iter().enumerate().find(|(_, s)| !s.seat.is_empty() && self.chat.seat(&s.seat).is_none()) {
            return Err(format!("Step {}: there is no {}. The team is:\n{}", i + 1, s.seat, self.team()));
        }
        for p in self.chat.plans.iter_mut().filter(|p| p.state == State::Proposed) {
            p.state = State::Dropped;
        }
        let id = self.chat.id_for("p");
        let mut p = Plan { id, tests, ..Plan::new(goal, steps) };
        let text = format!("The lead proposes a plan: {}\n\n`/go` starts it. Or write what should be different.", p.words(&self.chat));
        p.says.push(self.say(Some("trio"), None, &text));
        self.chat.plans.push(p);
        Ok(())
    }

    fn start_plan(&mut self, plan: Option<&str>) -> Result<(), String> {
        let open: Vec<String> = self.chat.issues.iter().filter(|i| i.open()).map(|i| i.id.clone()).collect();
        let p = self.plan(plan)?;
        match p.state {
            State::Proposed | State::Held => {}
            State::Going => return Err("The plan is under way already.".to_string()),
            State::Done => return Err("The plan is done.".into()),
            State::Dropped => return Err("That plan was dropped.".into()),
        }
        let over = p.leave_out_closed(&open);
        if p.steps.iter().all(|s| s.state == At::Skipped) {
            return Err("Every step of it is left out.".into());
        }
        if p.state == State::Held && p.steps.iter().any(|s| s.state == At::Works) {
            return Err("One of its steps is still ending. Try again in a moment.".into());
        }
        for s in p.steps.iter_mut().filter(|s| s.undone()) {
            (s.state, s.task, s.rounds) = (At::Waits, None, 0);
        }
        let id = p.id.clone();
        (p.state, p.paused) = (State::Going, false);
        if !over.is_empty() {
            self.say(Some("trio"), None, &format!("Left out, because its issue is closed: {}.", over.join("; ")));
        }
        // One plan at a time.
        for old in self.chat.plans.iter().filter(|o| o.id != id && o.runs()).map(|o| o.id.clone()).collect::<Vec<_>>() {
            self.drop_plan(&old);
        }
        self.afresh();
        Ok(())
    }

    fn change_step(&mut self, plan: &str, step: usize, m: &Value) -> Result<(), String> {
        let to = m["to"].as_str();
        if let Some(to) = to.filter(|t| !t.is_empty() && self.chat.seat(t).is_none()) {
            return Err(format!("There is no {to} on the team."));
        }
        let at = self.chat.plans.iter().position(|p| p.id == plan).ok_or("There is no such plan.")?;
        let p = &self.chat.plans[at];
        if matches!(p.state, State::Done | State::Dropped) {
            return Err("That plan is over.".into());
        }
        let held = p.state == State::Held;
        let open: Vec<String> = self.chat.issues.iter().filter(|i| i.open()).map(|i| i.id.clone()).collect();
        let there = self.chat.plans[at].steps.get(step).is_some_and(|s| !self.chat.wrote(s).is_empty());
        let s = self.chat.plans[at].steps.get_mut(step).ok_or("There is no such step.")?;
        if m["pass"] == true {
            if !there || !(s.state == At::Failed || held && matches!(s.state, At::Tests | At::Review)) {
                return Err("There is nothing to take as it is.".into());
            }
            self.take_step((at, step));
            return Ok(());
        }
        match s.state {
            At::Tests | At::Review if !held => return Err("It is being tested or reviewed. Stop that first.".into()),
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
        s.review = m["review"].as_bool().unwrap_or(s.review);
        match m["skip"].as_bool() {
            Some(true) => {
                s.state = At::Skipped;
                let closes = s.closes.clone();
                self.issues_left(&closes);
            }
            Some(false) if s.state == At::Skipped => {
                (s.state, s.task, s.rounds) = (At::Waits, None, 0);
                // You want it all the same. What it was for is over.
                s.closes.retain(|c| open.contains(c));
            }
            _ => {}
        }
        self.rev += 1;
        self.touch();
        Ok(())
    }

    /// Nothing more of it is handed out. What works now ends as usual, and answers the lead.
    fn drop_plan(&mut self, id: &str) {
        let Ok(p) = self.plan(Some(id)) else { return };
        p.state = State::Dropped;
        let closes: Vec<String> = p.steps.iter().flat_map(|s| s.closes.clone()).collect();
        let tested = p.steps.iter().any(|s| s.state == At::Tests);
        let tasks: Vec<String> = p
            .steps
            .iter()
            .filter_map(|s| match s.state {
                At::Works => s.task.clone(),
                At::Review => s.looks.clone(),
                _ => None,
            })
            .collect();
        if tested {
            self.checking.stop();
        }
        self.issues_left(&closes);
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
        let tests = self.tests_by_itself(chat);
        self.with(chat, |r| r.propose(goal, steps, tests)).ok_or("That chat is gone")??;
        Ok("The person sees it on a card and can change it, so do not repeat it. Do none of it yourself now. End your turn: once they start it, Trio hands out the steps, and what came out is sent to you at the end.".into())
    }

    /// The person's yes: start a plan, or go on with one that waits. What did not work is tried again.
    pub fn go(self: &Arc<Self>, chat: &str, plan: Option<&str>) -> Result<(), String> {
        self.with(chat, |r| r.start_plan(plan)).ok_or("That chat is gone")??;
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
        self.with(chat, |r| r.change_step(plan, step, m)).ok_or("That chat is gone")??;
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
        for bad in [json!([]), Value::Null, json!("x"), json!([{ "to": "builder" }]), json!([{ "to": "x", "task": " " }]), json!([7])] {
            assert!(read(&bad).is_err(), "{bad}");
        }
        assert!(read(&Value::Array(vec![step(json!([])); MOST + 1])).is_err());
    }
}
