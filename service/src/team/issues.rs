//! What somebody saw on the way and nobody does yet: written down instead of lost, and done as a step of a plan.
//! An agent can open one. Only a step that is done closes it, or the person.

use crate::team::hub::Hub;
use crate::team::plan::{At, Plan, State as PlanState, Step};
use crate::team::room::Room;
use crate::team::store::{Chat, now, short};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Open ones in one chat. With more nobody looks at them.
const MOST: usize = 50;
/// The closed ones that are kept.
const KEPT: usize = 100;
/// How an agent is told of them.
const TOLD: usize = 12;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Issue {
    /// `i12`. People and agents write it as #12.
    pub id: String,
    /// Who saw it: a handle, or "you".
    pub seat: String,
    pub at: i64,
    pub title: String,
    pub text: String,
    /// When it was closed, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<i64>,
    #[serde(default)]
    pub why: String,
    /// Closed because it was done, not because nobody wants it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Where it is on GitHub, if it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<crate::team::github::Link>,
}

impl Issue {
    pub(crate) fn open(&self) -> bool {
        self.closed.is_none()
    }

    /// As people and agents write it: `#12`, and `GH-12` for one that has its number from GitHub.
    pub(crate) fn name(&self) -> String {
        self.link.as_ref().map_or_else(|| format!("#{}", self.id.trim_start_matches('i')), |l| format!("GH-{}", l.number))
    }
}

/// `12`, `#12` and `i12` are the same one.
fn id(text: &str) -> String {
    format!("i{}", text.trim().trim_start_matches(['#', 'i']))
}

/// The number in `GH-12`.
fn there(text: &str) -> Option<u64> {
    let t = text.trim().trim_start_matches('#');
    t.get(..3).filter(|g| g.eq_ignore_ascii_case("GH-")).and(t.get(3..))?.parse().ok()
}

impl Chat {
    /// The issue with this number, however it is written.
    pub(crate) fn issue(&self, text: &str) -> Option<&Issue> {
        let (here, there) = (id(text), there(text));
        self.issues.iter().rev().find(|i| if there.is_some() { i.link.as_ref().map(|l| l.number) == there } else { i.id == here })
    }

    /// Whether a plan under way does this one.
    pub(super) fn at_issue(&self, id: &str) -> bool {
        let closes = |p: &Plan| p.steps.iter().any(|s| s.closes.iter().any(|c| c == id) && !matches!(s.state, At::Done | At::Skipped));
        self.plans.iter().filter(|p| p.runs()).any(closes)
    }

    /// The open ones in words. `since`: only what came after that.
    pub(crate) fn issue_words(&self, since: i64) -> Option<String> {
        let all: Vec<&Issue> = self.issues.iter().filter(|i| i.open() && i.at >= since).collect();
        let line = |i: &&Issue| {
            let by = if i.seat == "you" { "you".into() } else { self.name(&i.seat) };
            format!("- {} {} ({by}{})", i.name(), i.title, if self.at_issue(&i.id) { ", under way" } else { "" })
        };
        let mut out: Vec<String> = all.iter().take(TOLD).map(line).collect();
        if all.len() > TOLD {
            out.push(format!("- and {} more", all.len() - TOLD));
        }
        (!out.is_empty()).then(|| out.join("\n"))
    }

    /// What others wrote down since this one last worked. Who does not know of it writes it down again, in other words.
    pub(crate) fn issues_new_to(&self, seat: &str) -> Option<String> {
        let since = self.tasks.iter().filter(|t| t.seat == seat).filter_map(|t| t.ended).max().unwrap_or(0);
        let new = self.issues.iter().filter(|i| i.open() && i.seat != seat && i.at >= since).rev().take(TOLD);
        let all: Vec<String> = new.map(|i| format!("{} {}", i.name(), i.title)).collect();
        (!all.is_empty()).then(|| format!("Written down as issues already, not your work now: {}", all.join("; ")))
    }

    /// Numbers in a plan, as the issues they are.
    pub(crate) fn issues_named(&self, all: &[String]) -> Result<Vec<String>, String> {
        let one = |n: &String| {
            let i = self.issue(n).filter(|i| i.open());
            i.map(|i| i.id.clone()).ok_or_else(|| {
                format!("There is no open issue {}{}.", if there(n).is_some() { "" } else { "#" }, n.trim_start_matches(['#', 'i']))
            })
        };
        all.iter().map(one).collect()
    }
}

impl Room {
    fn open_issue(&mut self, seat: &str, title: &str, text: &str) -> Result<String, String> {
        let title = short(title.trim(), 140);
        if title.is_empty() {
            return Err("Say in a few words what it is.".into());
        }
        let like = |i: &&crate::team::issues::Issue| i.title.trim_end_matches('.').eq_ignore_ascii_case(title.trim_end_matches('.'));
        if let Some(i) = self.chat.issues.iter().filter(|i| i.open()).find(like) {
            return Err(format!("That is {} already.", i.name()));
        }
        if self.chat.issues.iter().filter(|i| i.open()).count() >= MOST {
            return Err(format!("There are {MOST} open issues already. Leave this one out, or say it in your last message."));
        }
        let id = self.chat.id_for("i");
        let text = text.trim().chars().take(4000).collect();
        self.chat.issues.push(Issue {
            id: id.clone(),
            seat: seat.into(),
            at: now(),
            title,
            text,
            closed: None,
            why: String::new(),
            done: false,
            link: None,
        });
        // The oldest closed ones go.
        let closed: Vec<String> = self.chat.issues.iter().filter(|i| !i.open()).map(|i| i.id.clone()).collect();
        let gone = &closed[..closed.len().saturating_sub(KEPT)];
        self.chat.issues.retain(|i| !gone.contains(&i.id));
        self.rev += 1;
        self.touch();
        Ok(id)
    }

    /// One from GitHub. Taken before, it is the same one, open again.
    pub(crate) fn take_issue(&mut self, link: crate::team::github::Link, title: &str, text: &str) -> Result<String, String> {
        let had = self.chat.issues.iter().position(|i| i.link.as_ref().is_some_and(|l| l.number == link.number));
        let at = if let Some(at) = had {
            at
        } else {
            let id = self.open_issue("you", title, text)?;
            self.chat.issues.iter().position(|i| i.id == id).ok_or("It is gone")?
        };
        let i = &mut self.chat.issues[at];
        (i.at, i.closed, i.done, i.why, i.link) = (now(), None, false, String::new(), Some(link));
        let id = i.id.clone();
        self.rev += 1;
        self.touch();
        Ok(id)
    }

    pub(crate) fn closed_by(&mut self, all: &[String], why: &str, done: bool) {
        for i in self.chat.issues.iter_mut().filter(|i| i.open() && all.contains(&i.id)) {
            (i.closed, i.why, i.done) = (Some(now()), short(why, 300), done);
        }
    }

    pub(crate) fn close_issue(&mut self, issue: &str, why: &str) -> Result<(), String> {
        let all = self.chat.issues_named(&[issue.to_string()])?;
        if self.chat.at_issue(&all[0]) {
            return Err("Somebody is at it. Leave that step out first.".to_string());
        }
        self.closed_by(&all, if why.trim().is_empty() { "You closed it" } else { why.trim() }, false);
        self.rev += 1;
        self.touch();
        Ok(())
    }

    /// A step is through that was for these. One that somebody else is still at is done when that one is.
    pub(crate) fn issues_done(&mut self, all: &[String], why: &str) {
        let all: Vec<String> = all.iter().filter(|i| !self.chat.at_issue(i)).cloned().collect();
        self.closed_by(&all, why, true);
    }

    /// Steps for these are not done any more. What others did for them may be all of it now.
    pub(crate) fn issues_left(&mut self, all: &[String]) {
        let ended = |s: &Step| self.chat.tasks.iter().find(|t| Some(&t.id) == s.task.as_ref()).and_then(|t| t.ended).unwrap_or(0);
        let did = |i: &Issue| {
            let steps = self.chat.plans.iter().flat_map(|p| &p.steps).filter(|s| s.state == At::Done && s.closes.contains(&i.id));
            steps.filter(|s| ended(s) >= i.at).any(|s| s.wrote.is_empty() || !self.chat.wrote(s).is_empty())
        };
        let all: Vec<String> = self.chat.issues.iter().filter(|i| all.contains(&i.id) && did(i)).map(|i| i.id.clone()).collect();
        self.issues_done(&all, "Done, and the rest was left out");
    }

    /// Work was taken back, or put there again. What a step did for an issue is then not there any more, or is again.
    pub(crate) fn issues_follow(&mut self, change: &str) {
        let steps = self.chat.plans.iter().flat_map(|p| &p.steps).filter(|s| s.state == At::Done && s.wrote.iter().any(|c| c == change));
        let (there, gone): (Vec<&Step>, Vec<&Step>) = steps.partition(|s| !self.chat.wrote(s).is_empty());
        let of = |all: Vec<&Step>| all.into_iter().flat_map(|s| s.closes.clone()).collect::<Vec<_>>();
        let (there, gone) = (of(there), of(gone));
        let all = self.chat.plans.iter().flat_map(|p| &p.steps).filter(|s| s.state == At::Done && !self.chat.wrote(s).is_empty());
        let others: Vec<String> = all.flat_map(|s| s.closes.clone()).collect();
        for i in self.chat.issues.iter_mut().filter(|i| i.done && gone.contains(&i.id) && !others.contains(&i.id)) {
            (i.closed, i.done, i.why) = (None, false, String::new());
        }
        self.issues_done(&there, "Its work is there again");
    }

    /// An issue becomes a step: of the plan under way, or of a new one.
    pub(crate) fn do_issue(&mut self, id: &str, to: &str, tests: bool) -> Result<(), String> {
        let i = self.chat.issue(id).filter(|i| i.open()).cloned().ok_or("That issue is closed or gone.")?;
        if self.chat.at_issue(&i.id) {
            return Err(format!("{} is under way already.", i.name()));
        }
        let more = match &i.link {
            Some(l) if !l.by.is_empty() && !i.text.is_empty() => crate::team::github::quoted(&l.by, &i.text),
            _ => i.text.clone(),
        };
        let text = format!("Issue {}: {}\n{more}", i.name(), i.title);
        let review = self.chat.seats.iter().any(|s| crate::team::review::reviews(&s.role));
        let step = Step { review, closes: vec![i.id.clone()], ..Step::new(to, text.trim()) };
        self.take_on(&format!("{} {}", i.name(), i.title), step, tests)
    }

    /// A step nobody planned: for the plan under way, or a new one with this goal. The person asked for it, so it begins.
    pub(crate) fn take_on(&mut self, goal: &str, step: Step, tests: bool) -> Result<(), String> {
        if !step.seat.is_empty() && self.chat.seat(&step.seat).is_none() {
            return Err(format!("There is no {} on the team.", step.seat));
        }
        if let Some(p) = self.chat.plans.iter_mut().rev().find(|p| p.runs()) {
            p.steps.push(step);
            // The one that waited goes on with it. What did not work in it still waits for the person.
            (p.state, p.paused) = (PlanState::Going, false);
        } else {
            let p = Plan { id: self.chat.id_for("p"), state: PlanState::Going, tests, ..Plan::new(goal, vec![step]) };
            self.chat.plans.push(p);
            let id = self.say(Some("trio"), None, &format!("Doing {goal}"));
            self.chat.plans.iter_mut().last().into_iter().for_each(|p| p.says.push(id.clone()));
        }
        self.afresh();
        self.rev += 1;
        self.touch();
        Ok(())
    }
}

impl Hub {
    /// `open_issue`, and the person's own.
    pub fn open_issue(&self, chat: &str, seat: &str, title: &str, text: &str) -> Result<String, String> {
        let id = self.with(chat, |r| r.open_issue(seat, title, text)).ok_or("That chat is gone")??;
        Ok(format!("It is #{}. Leave it there and go on with your own work.", id.trim_start_matches('i')))
    }

    pub fn close_issue(&self, chat: &str, issue: &str, why: &str) -> Result<(), String> {
        self.with(chat, |r| r.close_issue(issue, why)).ok_or("That chat is gone")?
    }

    /// Have one done, by `to` or by whoever is free first.
    pub fn do_issue(self: &Arc<Self>, chat: &str, issue: &str, to: Option<&str>) -> Result<(), String> {
        let tests = self.tests_by_itself(chat);
        self.with(chat, |r| r.do_issue(issue, to.unwrap_or(""), tests)).ok_or("That chat is gone")??;
        self.go_on(chat);
        Ok(())
    }

    /// `/issues`, `/issue <words>`, `/do 12` and `/close 12 <why>`, for where there are no buttons. The answer is said in the chat.
    pub(crate) fn issue_order(self: &Arc<Self>, chat: &str, text: &str) -> Result<String, String> {
        let (what, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = rest.trim();
        match what {
            "/issue" if !rest.is_empty() => {
                let (title, more) = rest.split_once('\n').unwrap_or((rest, ""));
                let whole = if title.chars().count() > 140 { rest } else { more };
                self.open_issue(chat, "you", title, whole)?;
                let c = self.chat(chat).ok_or("That chat is gone")?;
                Ok(c.issues
                    .last()
                    .map_or(String::new(), |i| format!("It is {}. `/do {}` has it done.", i.name(), i.name().trim_start_matches('#'))))
            }
            "/do" if !rest.is_empty() => {
                let (n, to) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let to = to.trim().trim_start_matches('@').to_lowercase();
                // One that is only on GitHub yet.
                let known = self.chat(chat).ok_or("That chat is gone")?.issue(n).is_some_and(Issue::open);
                if let Some(g) = there(n).filter(|_| !known) {
                    self.take_issue(chat, g)?;
                }
                self.do_issue(chat, n, Some(to.as_str()).filter(|t| !t.is_empty())).map(|()| String::new())
            }
            "/close" if !rest.is_empty() => {
                let (n, why) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                self.close_issue(chat, n, why).map(|()| format!("Closed {n}."))
            }
            _ => {
                let c = self.chat(chat).ok_or("That chat is gone")?;
                Ok(c.issue_words(0).map_or("No open issues. `/issue` and a few words opens one.".into(), |w| {
                    format!("Open issues:\n{w}\n\n`/do` and its number has one done, `/close` and its number closes it.")
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_the_same_however_it_is_written() {
        assert!(["12", "#12", "i12", " #12 "].iter().all(|n| id(n) == "i12" && there(n).is_none()));
        assert!(["GH-12", "gh-12", " #GH-12"].iter().all(|n| there(n) == Some(12)));
        assert!(["GH-", "GH-x", "é", "", "GH12"].iter().all(|n| there(n).is_none()));
    }
}
