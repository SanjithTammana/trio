//! What a step has to pass before anything builds on it, as a pull request does: the project's tests, then a review by
//! somebody else. What does not pass goes back to who wrote it, and the lead hears nothing of that.
//!
//!   works ──▶ tests ──▶ review ──▶ done          (only a step that changed files has gates)
//!     ▲         │          │
//!     └─────────┴──────────┴── at most `ROUNDS` times, then the plan waits for the person

use super::{At, Plan, State, Step};
use crate::team::check::{Check, How};
use crate::team::desk::Note;
use crate::team::review::act::Who;
use crate::team::review::find;
use crate::team::room::Room;
use crate::team::store::{Change, Chat, now, short};

/// So often a step goes back to its author by itself.
pub(super) const ROUNDS: u32 = 2;
/// Of what failed tests printed, what the author gets.
const PRINTED: usize = 4000;

/// A step, by the place of its plan and its own.
pub(crate) type Place = (usize, usize);

impl Plan {
    /// What findings about this step carry.
    pub(super) fn key(&self, step: usize) -> String {
        format!("{}.{}", self.id, step + 1)
    }

    fn tested(&self, s: &Step) -> bool {
        self.tests && !s.breaks
    }

    /// Whether a step is at a gate now.
    pub(crate) fn proving(&self) -> bool {
        self.state == State::Going && self.steps.iter().any(|s| matches!(s.state, At::Tests | At::Review))
    }
}

impl Chat {
    /// What this step changed and what still stands of it.
    pub(crate) fn wrote(&self, s: &Step) -> Vec<&Change> {
        self.changes.iter().filter(|c| s.wrote.contains(&c.id) && c.stands()).collect()
    }

    /// The step this seat reviews now, and what findings about it carry.
    pub(crate) fn step_looked_at(&self, seat: &str) -> Option<(&Step, String)> {
        let now = |id: &String| self.tasks.iter().any(|t| t.id == *id && t.seat == seat && t.started.is_some() && t.ended.is_none());
        let all = self.plans.iter().flat_map(|p| p.steps.iter().enumerate().map(move |(i, s)| (p, i, s)));
        all.filter(|(_, _, s)| s.looks.as_ref().is_some_and(now)).map(|(p, i, s)| (s, p.key(i))).next_back()
    }

    /// The tests that Trio ran on a step, if they passed and nothing changed since.
    pub(crate) fn still_passes(&self) -> Option<Check> {
        let last = self.changes.iter().map(|c| c.at).max()?;
        let all = self.plans.iter().flat_map(|p| &p.steps).filter_map(|s| s.check.as_ref());
        all.filter(|k| k.state == How::Passed && !k.old && k.at >= last).max_by_key(|k| k.at).cloned()
    }

    pub(super) fn gates(&self, state: At) -> Vec<Place> {
        let going = self.plans.iter().enumerate().filter(|(_, p)| p.state == State::Going);
        going.flat_map(|(a, p)| p.steps.iter().enumerate().filter(move |(_, s)| s.state == state).map(move |(i, _)| (a, i))).collect()
    }
}

impl Room {
    /// Steps whose tests have not run yet. Until they did, nobody begins to change files beside them.
    pub(crate) fn to_test(&self) -> Vec<Place> {
        self.chat.gates(At::Tests)
    }

    /// A turn ended. Was it a step, it comes to its gates; was it the review of one, that says what becomes of the step.
    pub(crate) fn gate(&mut self, notes: &[Note], ok: bool, words: &str) {
        let of = |id: &Option<String>| id.as_ref().is_some_and(|t| notes.iter().any(|n| n.task == *t));
        for at in 0..self.chat.plans.len() {
            for i in 0..self.chat.plans[at].steps.len() {
                let s = &self.chat.plans[at].steps[i];
                if s.state == At::Done && of(&s.task) {
                    self.handed_in((at, i), words);
                } else if s.state == At::Review && of(&s.looks) {
                    self.judged((at, i), ok, words);
                }
            }
        }
    }

    /// The author is done with it.
    fn handed_in(&mut self, (at, i): Place, words: &str) {
        let s = &self.chat.plans[at].steps[i];
        let from = self.chat.tasks.iter().find(|t| Some(&t.id) == s.task.as_ref()).and_then(|t| t.started).unwrap_or(0);
        let new: Vec<String> = self
            .chat
            .changes
            .iter()
            .filter(|c| c.seat == s.seat && c.at >= from && c.stands() && !s.wrote.contains(&c.id))
            .map(|c| c.id.clone())
            .collect();
        let who = self.chat.name(&s.seat);
        let s = &mut self.chat.plans[at].steps[i];
        if !s.back.is_empty() && new.is_empty() {
            // It sees no problem, or cannot mend it. Once more would end the same way.
            (s.state, s.result) = (At::Failed, short(&format!("{who} was asked to fix it and changed nothing. {words}"), 600));
            return;
        }
        s.wrote.extend(new);
        s.back.clear();
        s.check = None;
        self.pass((at, i));
    }

    /// On to the next gate that is still shut, or through.
    pub(super) fn pass(&mut self, (at, i): Place) {
        let p = &self.chat.plans[at];
        let s = &p.steps[i];
        let wrote = self.chat.wrote(s);
        let state = if wrote.is_empty() && !s.wrote.is_empty() {
            // You took back what it did, so nothing of it is done.
            At::Skipped
        } else if wrote.is_empty() {
            At::Done
        } else if p.tested(s) && s.check.as_ref().is_none_or(|k| k.state != How::Passed) {
            At::Tests
        } else if s.review && wrote.iter().any(|c| c.reviewed.is_none()) {
            At::Review
        } else {
            At::Done
        };
        let s = &mut self.chat.plans[at].steps[i];
        s.state = state;
        if state == At::Done {
            let closes = s.closes.clone();
            self.issues_done(&closes, &format!("Done in step {} of \"{}\"", i + 1, self.chat.plans[at].goal));
        }
        self.rev += 1;
        self.touch();
    }

    /// The person takes a step as it is, whatever its gates say.
    pub(super) fn take_step(&mut self, (at, i): Place) {
        let key = self.chat.plans[at].key(i);
        self.chat.close_findings(|f| f.about.as_ref() == Some(&key));
        let p = &mut self.chat.plans[at];
        let s = &mut p.steps[i];
        s.back.clear();
        (s.looks, s.state) = (None, At::Done);
        let closes = s.closes.clone();
        if p.state == State::Held && !p.steps.iter().any(Step::undone) {
            p.state = State::Going;
        }
        self.issues_done(&closes, "You took the work as it is");
    }

    /// The author has to do something about it.
    fn send_back(&mut self, (at, i): Place, text: &str, why: &str) {
        let s = &mut self.chat.plans[at].steps[i];
        s.rounds += 1;
        s.asked = false;
        s.back = text.into();
        (s.state, s.task) = (At::Waits, None);
        if s.rounds > ROUNDS {
            (s.state, s.result) = (At::Failed, format!("After {ROUNDS} tries to fix it, {why}"));
        }
        self.rev += 1;
        self.touch();
    }

    fn judged(&mut self, (at, i): Place, ok: bool, words: &str) {
        let key = self.chat.plans[at].key(i);
        let s = &self.chat.plans[at].steps[i];
        let missed = self.chat.wrote(s).iter().any(|c| c.reviewed.is_none());
        if !ok || missed {
            let why = if words.is_empty() { "It ended without a word" } else { words };
            self.chat.plans[at].steps[i].cut = Some(short(why, 300));
            return;
        }
        let of = |f: &&find::Finding| f.about.as_ref() == Some(&key) && f.open();
        // Sent to be fixed, and the reviewer has not said whether it is.
        let silent = self.chat.findings.iter().filter(of).any(|f| f.state == find::State::Sent);
        let s = &mut self.chat.plans[at].steps[i];
        s.looks = None;
        if silent && !s.asked {
            s.asked = true;
            return;
        }
        let must = |f: &&find::Finding| of(f) && f.level != find::Level::Small;
        if !self.chat.findings.iter().filter(of).any(|f| f.level == find::Level::Must) {
            return self.pass((at, i));
        }
        let all: Vec<String> = self.chat.findings.iter().filter(must).map(|f| f.line_for_agents()).collect();
        let first = self.chat.findings.iter().filter(of).min_by_key(|f| f.level).map(|f| f.title.clone()).unwrap_or_default();
        let ids: Vec<String> = self.chat.findings.iter().filter(must).map(|f| f.id.clone()).collect();
        self.chat.findings.iter_mut().filter(|f| ids.contains(&f.id)).for_each(|f| f.state = find::State::Sent);
        let text = format!(
            "A review found this. Fix it, and only that. If one of them is wrong, change nothing for it and say why.\n{}",
            all.join("\n")
        );
        self.send_back((at, i), &text, &format!("the review still finds: {first}"));
    }

    /// Tests ran on everything that waited for them.
    pub(super) fn tests_ended(&mut self, all: &[Place], k: &Check) {
        let all: Vec<Place> =
            all.iter().copied().filter(|(a, i)| self.chat.plans[*a].steps[*i].state == At::Tests && self.chat.plans[*a].runs()).collect();
        for (a, i) in &all {
            self.chat.plans[*a].steps[*i].check = None;
        }
        let Some(&last) = all.last() else { return };
        match k.state {
            How::Passed => {
                for at in all {
                    self.chat.plans[at.0].steps[at.1].check = Some(k.clone());
                    self.pass(at);
                }
            }
            How::Failed => {
                // Two at once only when each wrote in its own copy. Whose file is named had a part in it, else who came last.
                let named = |(a, i): &&Place| {
                    let s = &self.chat.plans[*a].steps[*i];
                    self.chat
                        .wrote(s)
                        .iter()
                        .flat_map(|c| &c.files)
                        .any(|f| k.output.contains(f.path.rsplit('/').next().unwrap_or(&f.path)))
                };
                let whose = all.iter().rev().find(named).copied().unwrap_or(last);
                self.chat.plans[whose.0].steps[whose.1].check = Some(k.clone());
                let text = format!(
                    "The project's tests fail now: `{}`. Fix what is wrong with the work, not the tests, unless a test itself is wrong. \
                     If they failed before your work as well, change nothing and say so. Trio runs them again after you.\n\n```\n{}\n```",
                    k.command,
                    crate::base::text::prune_detail(&k.output, PRINTED)
                );
                let line = k.output.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no word why");
                self.send_back(whose, &text, &format!("the tests still fail: {}", short(line, 200)));
            }
            How::Stopped => self.hold_if_going(last.0, "The tests were stopped. `/go` runs them again.", false),
            How::Broken | How::Running => {
                let text = format!("The plan waits: the tests did not finish. {}\n\n`/go` runs them again.", short(&k.output, 300));
                self.hold_if_going(last.0, &text, true)
            }
        }
    }

    fn hold_if_going(&mut self, at: usize, text: &str, alarm: bool) {
        if self.chat.plans[at].state == State::Going {
            self.hold(at, text, alarm);
        }
        self.rev += 1;
        self.touch();
    }

    /// A review that did not come through: the person decides whether there is another one.
    pub(super) fn cut_reviews(&mut self, at: usize) -> bool {
        let Some(i) = self.chat.plans[at].steps.iter().position(|s| s.state == At::Review && s.cut.is_some()) else { return false };
        let s = &mut self.chat.plans[at].steps[i];
        let why = s.cut.take().unwrap_or_default();
        s.looks = None;
        let text = format!("The plan waits: step {} is not reviewed yet. {why}\n\n`/go` asks for the review again.", i + 1);
        self.hold(at, &text, false);
        true
    }

    /// Give the next step that waits for a review to a reviewer. Is nobody here who can, the answer is whom to add.
    pub(crate) fn ask_reviews(&mut self) -> Option<(Place, Vec<String>, Vec<String>)> {
        for (at, i) in self.chat.gates(At::Review) {
            let p = &self.chat.plans[at];
            let s = &p.steps[i];
            if s.looks.is_some() {
                continue;
            }
            let wrote = self.chat.wrote(s);
            if wrote.is_empty() {
                self.pass((at, i));
                continue;
            }
            let to = match self.reviewer_for(&wrote) {
                Who::Seat(h) => h,
                Who::New(agents, by) => return Some(((at, i), agents, by)),
            };
            let text = if s.asked {
                "You did not say whether what you found before is fixed now. Look with `what_changed`, and say it for each with `judge_finding`.".into()
            } else {
                format!(
                    "Review step {} of the plan \"{}\", by {}. `what_changed` has only the changes of this step{}. The step was:\n{}",
                    i + 1,
                    p.goal,
                    self.chat.name(&s.seat),
                    if s.rounds > 0 { ", and of them only what is new since the last look" } else { "" },
                    short(&s.text, 1000)
                )
            };
            self.queue(&to, Some("trio"), &text, true);
            let task = self.chat.tasks.last_mut().map(|t| {
                t.goal = format!("reviews step {}", i + 1);
                t.id.clone()
            });
            self.chat.plans[at].steps[i].looks = task;
        }
        None
    }

    /// Who takes a step that is for whoever is free: a teammate who may change files, and the lead when there is none.
    pub(super) fn free(&self) -> Option<String> {
        let may = |s: &&crate::team::store::Seat| s.mode != crate::team::modes::READ && !crate::team::review::reviews(&s.role);
        let all: Vec<&str> = self.chat.seats.iter().filter(may).map(|s| s.handle.as_str()).collect();
        let mates: Vec<&str> = all.iter().copied().filter(|h| *h != crate::team::store::LEAD).collect();
        let all = if mates.is_empty() { all } else { mates };
        let has = |h: &str| self.chat.plans.iter().filter(|p| p.runs()).flat_map(|p| &p.steps).any(|s| s.seat == h && s.at_it());
        let out = |h: &str| self.desks[h].out.is_some_and(|u| u > now() / 1000);
        let still = |h: &str| !self.desks[h].working && self.desks[h].queue.is_empty() && !has(h);
        // Who is ready; else nobody yet, when one of those will be. Is none of them, one that is out of usage gets it, and with it whoever
        // takes over there. Is there none either, one on hold: you see it wait there, and can let that one go on.
        let ready: Vec<&str> = all.iter().copied().filter(|h| !self.held(h) && !out(h)).collect();
        let spent: Vec<&str> = all.iter().copied().filter(|h| !self.held(h)).collect();
        let from = [ready, spent, all].into_iter().find(|l| !l.is_empty())?;
        from.into_iter().find(|h| still(h)).map(String::from)
    }

    /// Whether anybody on the team could ever take a step that is for whoever is free.
    pub(super) fn somebody_writes(&self) -> bool {
        self.chat.seats.iter().any(|s| s.mode != crate::team::modes::READ && !crate::team::review::reviews(&s.role))
    }
}
