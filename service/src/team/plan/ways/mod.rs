//! Every order in which things can happen to a small plan, tried on the real code: whoever ends a turn how, tests and reviews that
//! pass, fail or break off, and a person who stops, goes on, changes steps, takes work back and closes issues in between.
//! What must be so then, and why it always is, stands in `proofs.md`.

mod moment;

use super::{At, Plan, State, Step};
use crate::team::check::How;
use moment::{Event, Moment};
use std::collections::{HashMap, VecDeque};

impl Moment {
    /// The claims.
    fn wrong(&self) -> Option<String> {
        let (r, c) = (&self.room, &self.room.chat);
        for p in &c.plans {
            for (i, s) in p.steps.iter().enumerate() {
                let work = c.wrote(s);
                if s.state == At::Done && !work.is_empty() && !self.taken.contains(&i) {
                    if s.review && work.iter().any(|w| w.reviewed.is_none()) {
                        return Some(format!("G1 step {i} of {} is done, and nobody reviewed it", p.id));
                    }
                    if p.tests && s.check.as_ref().is_none_or(|k| k.state != How::Passed || work.iter().any(|w| w.at > k.at)) {
                        return Some(format!("G1 step {i} of {} is done, and no test passed since", p.id));
                    }
                }
                if s.rounds > super::gate::ROUNDS + 1 {
                    return Some("G2 it goes back again and again".into());
                }
                // Open is right only when work on it was taken back, or somebody else is still at it.
                let back = |x: &str| {
                    c.plans
                        .iter()
                        .flat_map(|p| &p.steps)
                        .any(|s| s.closes.iter().any(|i| i == x) && !s.wrote.is_empty() && c.wrote(s).is_empty())
                };
                if s.state == At::Done
                    && c.issues.iter().any(|x| s.closes.contains(&x.id) && x.open() && !back(&x.id) && !c.at_issue(&x.id))
                {
                    return Some(format!("G4 step {i} is done, and its issue is open"));
                }
            }
            if p.state == State::Going {
                let waits = c.tasks.iter().any(|t| t.ended.is_none() && t.started.is_none());
                if !waits && self.turns.is_empty() && self.tests.is_none() && !r.hiring && r.to_test().is_empty() {
                    return Some(format!("G3 {} is under way, and nothing will ever happen", p.id));
                }
            }
            if p.state == State::Done && p.steps.iter().any(|s| !matches!(s.state, At::Done | At::Skipped)) {
                return Some("G5 a plan is done, but not its steps".into());
            }
            for s in p.steps.iter().filter(|s| s.state == At::Works) {
                if !c.tasks.iter().any(|t| Some(&t.id) == s.task.as_ref() && t.ended.is_none()) {
                    return Some("G6 a step is worked on by nobody".into());
                }
            }
        }
        if let Some(x) = c.issues.iter().find(|x| x.done) {
            let by = |p: &Plan| {
                p.steps.iter().any(|s| s.state == At::Done && s.closes.contains(&x.id) && (s.wrote.is_empty() || !c.wrote(s).is_empty()))
            };
            if !c.plans.iter().any(by) {
                return Some("G4 an issue counts as done, and nothing of it is there".into());
            }
        }
        let at = |s: &&Step| !matches!(s.state, At::Done | At::Skipped);
        for x in c.plans.iter().filter(|p| p.runs()).flat_map(|p| &p.steps).filter(at).flat_map(|s| &s.closes) {
            if c.issues.iter().any(|i| i.id == *x && !i.open()) {
                return Some("G4 an issue is closed, and somebody is at it".into());
            }
        }
        if c.plans.iter().filter(|p| p.runs()).count() > 1 {
            return Some("G7 two plans at once".into());
        }
        None
    }
}

/// How many moments there are, or what goes wrong and how it comes to that.
fn every(first: Moment) -> Result<usize, String> {
    let mut seen: HashMap<String, usize> = HashMap::from([(first.key(), 0)]);
    let mut came: Vec<(usize, Option<Event>)> = vec![(0, None)];
    let mut todo = VecDeque::from([(0, first)]);
    let (mut into, mut on): (Vec<u32>, Vec<Vec<usize>>) = (vec![0], vec![vec![]]);
    while let Some((me, m)) = todo.pop_front() {
        let path = |mut at: usize| {
            let mut out = vec![];
            while let (from, Some(e)) = &came[at] {
                out.push(format!("{e:?}"));
                at = *from;
            }
            out.reverse();
            out.join(" → ")
        };
        if let Some(why) = m.wrong() {
            return Err(format!("{why}: {}", path(me)));
        }
        for e in m.next() {
            let Some(n) = m.after(&e) else { continue };
            let key = n.key();
            let id = seen.get(&key).copied().unwrap_or_else(|| {
                came.push((me, Some(e)));
                into.push(0);
                on.push(vec![]);
                seen.insert(key, came.len() - 1);
                todo.push_back((came.len() - 1, n));
                came.len() - 1
            });
            into[id] += 1;
            on[me].push(id);
        }
    }
    // Every moment is taken away once nothing leads to it any more. If some stay, it can go in a circle.
    let (mut free, mut gone) = (vec![0], 0);
    while let Some(i) = free.pop() {
        gone += 1;
        for n in &on[i] {
            into[*n] -= 1;
            if into[*n] == 0 {
                free.push(*n);
            }
        }
    }
    if gone == came.len() { Ok(gone) } else { Err("G2 it can go on for ever".into()) }
}

fn step(to: &str, after: &[usize], review: bool, closes: &[&str]) -> Step {
    let closes = closes.iter().map(|c| c.to_string()).collect();
    Step { after: after.to_vec(), review, closes, ..Step::new(to, "do it") }
}

/// Everything at once for a person who does [`OFTEN`] things, and each shape of plan with one who does as many.
const REVIEWER: &[(&str, &str)] = &[("Reviewer", "read")];
const OFTEN: u8 = 3;

#[test]
fn claim_g_one_step() {
    let n = every(Moment::first(vec![step("builder", &[], true, &["i1"])], REVIEWER, OFTEN)).unwrap();
    println!("{n} moments");
}

#[test]
fn claim_g_two_steps() {
    let n = every(Moment::first(vec![step("builder", &[], true, &["i1"]), step("", &[0], false, &[])], REVIEWER, OFTEN)).unwrap();
    println!("{n} moments");
}

/// For whoever is free, while both who could are on hold, out of usage, and there again.
#[test]
fn claim_g_whoever_is_free() {
    let n = every(Moment::first(vec![step("", &[], false, &["i1"])], &[("Tester", "auto")], OFTEN + 1)).unwrap();
    println!("{n} moments");
}

/// A plan that stopped over one step goes on once the person took that step, and only when it was the last such one.
#[test]
fn a_taken_step_lets_the_plan_go_on() {
    use crate::team::plan::kept::{At, State};
    for (other, then) in [(At::Waits, State::Going), (At::Failed, State::Held), (At::Stopped, State::Held)] {
        let mut m = Moment::first(vec![step("builder", &[], false, &[]), step("lead", &[], false, &[])], &[], 1);
        let p = &mut m.room.chat.plans[0];
        p.state = State::Held;
        (p.steps[0].state, p.steps[1].state) = (At::Failed, other);
        m.room.take_step((0, 0));
        assert_eq!(m.room.chat.plans[0].state, then, "{other:?}");
    }
    let mut m = Moment::first(vec![step("builder", &[], false, &[])], &[], 1);
    m.room.chat.plans[0].state = State::Dropped;
    m.room.take_step((0, 0));
    assert_eq!(m.room.chat.plans[0].state, State::Dropped, "what the person put aside stays there");
}

/// What the next one and the lead read about a step, and which tasks belong to a plan.
#[test]
fn a_step_in_words_and_whose_task_it_is() {
    use crate::team::plan::kept::State;
    let mut m = Moment::first(vec![step("builder", &[], false, &[])], &[], 1);
    let file = |n: usize| serde_json::json!({ "path": format!("f{n:02}"), "how": "M", "add": 1, "del": 0 });
    for (n, want) in [(0, String::new()), (2, "\nIt changed: f00, f01".into()), (20, String::new()), (23, " and 3 more".into())] {
        let files: Vec<_> = (0..n).map(file).collect();
        let change =
            serde_json::json!({ "id": "c1", "seat": "builder", "at": 1, "project": false, "before": "a", "after": "b", "files": files });
        m.room.chat.changes = vec![serde_json::from_value(change).unwrap()];
        m.room.chat.plans[0].steps[0].wrote = vec!["c1".into()];
        let said = m.room.chat.files_of(&m.room.chat.plans[0].steps[0]);
        assert!(said.ends_with(&want) && said.contains(" more") == (n > 20), "{n}: {said}");
    }
    let s = &mut m.room.chat.plans[0].steps[0];
    (s.task, s.looks) = (Some("t1".into()), Some("t2".into()));
    for (state, runs) in [(State::Going, true), (State::Dropped, false)] {
        m.room.chat.plans[0].state = state;
        assert_eq!([m.room.planned("t1"), m.room.planned("t2"), m.room.planned("t3")], [runs, runs, false]);
    }
}

/// Two steps settle one issue together.
#[test]
fn claim_g_shared_issue() {
    let n = every(Moment::first(vec![step("builder", &[], false, &["i1"]), step("lead", &[], false, &["i1"])], &[], OFTEN - 1)).unwrap();
    println!("{n} moments");
}

#[test]
fn claim_g_nobody_reviews() {
    let n = every(Moment::first(vec![step("", &[], true, &["i1"]), step("builder", &[], false, &[])], &[], OFTEN - 1)).unwrap();
    println!("{n} moments");
}
