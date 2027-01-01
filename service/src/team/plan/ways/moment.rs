//! One moment of a chat with a plan: what can happen next in it, and what it is after that.

use crate::team::check::{Check, How};
use crate::team::desk::{Desk, Note};
use crate::team::plan::gate::Place;
use crate::team::plan::{At, Plan, State, Step};
use crate::team::review::find::{Finding, Level, State as Found};
use crate::team::review::scope::Seen;
use crate::team::room::Room;
use crate::team::store::Change;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// A moment: the room as the service has it, and what runs outside of it.
pub(super) struct Moment {
    pub(super) room: Room,
    /// Who is in a turn, with what it was given.
    pub(super) turns: BTreeMap<String, Vec<Note>>,
    pub(super) tests: Option<Vec<Place>>,
    clock: i64,
    /// Steps the person took as they were: their gates stayed shut.
    pub(super) taken: BTreeSet<usize>,
    /// How often the person may still do something.
    person: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Event {
    Begin(String),
    /// A turn ends: whether it came through, and whether it changed files.
    Ends(String, bool, bool),
    /// A review ends.
    Judges(String, Verdict),
    TestsBegin,
    Tests(How),
    Hired(bool),
    /// The person.
    Go,
    Stop,
    StopOne(String),
    Write,
    Hold(String, bool),
    /// Its usage is used up, or there again.
    Out(String, bool),
    Skip(usize, bool),
    Give(usize, &'static str),
    Take(usize),
    Drop,
    Undo(usize),
    Close,
    Do,
    /// The team reached its limit, or the service ended and was started again.
    Paused(String),
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Verdict {
    Good,
    /// What was found before is fixed, and there is something new.
    Bad,
    /// It says nothing about what was found before.
    Silent,
    /// It never looked.
    Blind,
    Broke,
}

fn note(n: &Note) -> Note {
    Note { from: n.from.clone(), text: n.text.clone(), work: n.work, task: n.task.clone(), say: n.say.clone() }
}

impl Moment {
    pub(super) fn first(steps: Vec<Step>, mates: &[(&str, &str)], person: u8) -> Self {
        let seat =
            |h: &str, role: &str, mode: &str| json!({ "handle": h, "name": h, "agent": h, "provider": "X", "role": role, "mode": mode });
        let mut seats = vec![seat("lead", "Lead", "read"), seat("builder", "Builder", "auto")];
        seats.extend(mates.iter().map(|(role, mode)| seat(&role.to_lowercase(), role, mode)));
        let issue = json!({ "id": "i1", "seat": "you", "at": 1, "title": "x", "text": "", "closed": null, "why": "", "done": false });
        let chat = json!({ "id": "c", "cwd": "/none", "title": "t", "request": "", "since": 0, "started": 0, "tasks": [], "says": [],
            "asks": [], "next": 10, "created": 0, "updated": 0, "seats": seats, "issues": [issue], "stand_ins": ["other"] });
        let mut room = Room::new(serde_json::from_value(chat).unwrap(), false);
        room.chat.plans.push(Plan { id: "p1".into(), tests: true, ..Plan::new("g", steps) });
        Self { room, turns: BTreeMap::new(), tests: None, clock: 10, taken: BTreeSet::new(), person }
    }

    fn copy(&self) -> Self {
        let mut room = Room::new(self.room.chat.clone(), false);
        for (h, d) in &self.room.desks {
            let now = Desk {
                queue: d.queue.iter().map(note).collect(),
                working: d.working,
                stopping: d.stopping,
                writes: d.writes,
                out: d.out,
                ..Desk::default()
            };
            room.desks.insert(h.clone(), now);
        }
        room.hiring = self.room.hiring;
        let turns = self.turns.iter().map(|(h, n)| (h.clone(), n.iter().map(note).collect())).collect();
        Self { room, turns, tests: self.tests.clone(), clock: self.clock, taken: self.taken.clone(), person: self.person }
    }

    /// What tells one moment from another. Names of tasks and times do not.
    pub(super) fn key(&self) -> String {
        let c = &self.room.chat;
        let p = &c.plans;
        let step = |(a, i): (usize, usize)| {
            let s = &p[a].steps[i];
            let live = |t: &Option<String>| {
                t.as_ref().and_then(|t| c.tasks.iter().find(|x| x.id == *t)).map(|t| (t.started.is_some(), t.ended.is_some()))
            };
            let wrote: Vec<_> =
                s.wrote.iter().filter_map(|w| c.changes.iter().find(|x| x.id == *w)).map(|x| (x.stands(), x.reviewed.is_some())).collect();
            let found: Vec<_> =
                c.findings.iter().filter(|f| f.open() && f.about == Some(p[a].key(i))).map(|f| (f.state, f.level)).collect();
            format!(
                "{:?}{}{}{}{:?}{}{:?}{:?}{:?}{:?}{}{:?}",
                s.state,
                s.seat,
                s.rounds,
                s.asked,
                s.looks.is_some().then(|| live(&s.looks)),
                s.cut.is_some(),
                live(&s.task),
                !s.back.is_empty(),
                wrote,
                s.check.as_ref().map(|k| k.state),
                s.review,
                found
            )
        };
        let plans: Vec<_> =
            p.iter().enumerate().map(|(a, p)| (p.state, p.paused, (0..p.steps.len()).map(|i| step((a, i))).collect::<Vec<_>>())).collect();
        let desks: BTreeMap<_, _> = self
            .room
            .desks
            .iter()
            .map(|(h, d)| {
                (
                    h,
                    d.working,
                    d.stopping,
                    d.queue.iter().map(|n| self.room.planned(&n.task)).collect::<Vec<_>>(),
                    self.room.held(h),
                    d.out.is_some(),
                )
            })
            .map(|x| (x.0, format!("{x:?}")))
            .collect();
        let issues: Vec<_> = c.issues.iter().map(|i| (i.open(), i.done)).collect();
        format!("{plans:?}{desks:?}{issues:?}{:?}{}{:?}{}", self.tests, self.room.hiring, self.taken, self.person)
    }

    fn tick(&mut self) -> i64 {
        self.clock += 10;
        self.clock
    }

    /// All that can happen now.
    pub(super) fn next(&self) -> Vec<Event> {
        let r = &self.room;
        let mut out = Vec::new();
        for h in r.waiting() {
            let d = &r.desks[&h];
            let writes = r.chat.seat(&h).is_some_and(|s| s.mode != "read");
            // As in `Hub::pump`.
            if !d.working
                && !d.queue.is_empty()
                && !r.held(&h)
                && d.out.is_none()
                && r.writer(&h).is_none()
                && !(writes && (!r.to_test().is_empty() || self.tests.is_some()))
            {
                out.push(Event::Begin(h.clone()));
            }
        }
        for h in self.turns.keys() {
            if r.chat.step_looked_at(h).is_some() {
                out.extend(
                    [Verdict::Good, Verdict::Bad, Verdict::Silent, Verdict::Blind, Verdict::Broke].map(|v| Event::Judges(h.clone(), v)),
                );
            } else if h == "builder" || h == "tester" {
                out.extend([(true, true), (true, false), (false, true), (false, false)].map(|(ok, w)| Event::Ends(h.clone(), ok, w)));
            } else {
                out.push(Event::Ends(h.clone(), true, false));
            }
        }
        if self.tests.is_some() {
            out.extend([How::Passed, How::Failed, How::Stopped, How::Broken].map(Event::Tests));
        } else if !r.to_test().is_empty() && !r.desks.values().any(|d| d.working && d.writes) {
            out.push(Event::TestsBegin);
        }
        if r.hiring {
            out.extend([Event::Hired(true), Event::Hired(false)]);
        }
        if self.person > 0 {
            let p = &r.chat.plans[0];
            if matches!(p.state, State::Proposed | State::Held) {
                out.push(Event::Go);
            }
            if p.state != State::Done && p.state != State::Dropped {
                for i in 0..p.steps.len() {
                    out.extend([Event::Skip(i, true), Event::Skip(i, false), Event::Give(i, "lead"), Event::Give(i, ""), Event::Take(i)]);
                }
                out.extend([
                    Event::Stop,
                    Event::StopOne("builder".into()),
                    Event::Write,
                    Event::Drop,
                    Event::Close,
                    Event::Do,
                    Event::Restart,
                ]);
                for h in r.desks.keys().filter(|h| !["lead", "reviewer"].contains(&h.as_str())) {
                    out.extend([Event::Hold(h.clone(), !r.held(h)), Event::Out(h.clone(), r.desks[h].out.is_none())]);
                }
                out.extend(r.waiting().into_iter().map(Event::Paused));
                out.extend((0..r.chat.changes.len()).filter(|c| r.chat.changes[*c].stands()).map(Event::Undo));
            }
        }
        out
    }

    /// It happens. None: it was refused, so nothing did.
    pub(super) fn after(&self, e: &Event) -> Option<Self> {
        let mut m = self.copy();
        let r = &mut m.room;
        let asked = |m: &mut Self, v: Value, i: usize| m.room.change_step("p1", i, &v).ok();
        match e {
            Event::Begin(h) => {
                let notes: Vec<Note> = r.desks.get_mut(h)?.queue.drain(..).collect();
                r.begin(h, &notes);
                let t = m.tick();
                // The clock of the computer is too coarse for this.
                m.room.chat.tasks.iter_mut().filter(|x| notes.iter().any(|n| n.task == x.id)).for_each(|x| x.started = Some(t));
                m.room.desks.get_mut(h)?.lines.iter_mut().for_each(|l| l.at = t);
                m.turns.insert(h.clone(), notes);
            }
            Event::Ends(h, ok, wrote) => m.ends(h, *ok, *wrote),
            Event::Judges(h, v) => m.judges(h, *v),
            Event::TestsBegin => {
                let all = r.to_test();
                all.iter().for_each(|(a, i)| r.chat.plans[*a].steps[*i].check = Some(Check::begun("t")));
                m.tests = Some(all);
            }
            Event::Tests(how) => {
                let all = m.tests.take()?;
                let at = m.tick();
                m.room.tests_ended(&all, &Check { at, state: *how, output: "no".into(), ..Check::begun("t") });
            }
            Event::Hired(ok) => {
                r.hiring = false;
                let at = r.chat.gates(At::Review).into_iter().find(|(a, i)| r.chat.plans[*a].steps[*i].looks.is_none());
                if *ok {
                    let mut s = r.chat.seats[0].clone();
                    (s.handle, s.name, s.role, s.agent) = ("reviewer".into(), "reviewer".into(), "Reviewer".into(), "other".into());
                    r.chat.seats.push(s);
                    r.desks.insert("reviewer".into(), Desk::default());
                } else if let Some((a, i)) = at {
                    r.chat.plans[a].steps[i].cut = Some("no".into());
                }
            }
            Event::Go => r.start_plan(Some("p1")).ok()?,
            Event::Stop => {
                r.desks.keys().cloned().collect::<Vec<_>>().iter().for_each(|h| r.halt(h));
                r.hold_plans();
            }
            Event::StopOne(h) => r.halt(h),
            Event::Write => r.afresh(),
            Event::Hold(h, on) => r.chat.seat_mut(h)?.held = *on,
            Event::Out(h, on) => r.desks.get_mut(h)?.out = on.then_some(i64::MAX),
            Event::Skip(i, on) => asked(&mut m, json!({ "skip": on }), *i)?,
            Event::Give(i, to) => asked(&mut m, json!({ "to": to }), *i)?,
            Event::Take(i) => {
                asked(&mut m, json!({ "pass": true }), *i)?;
                m.taken.insert(*i);
            }
            Event::Drop => r.drop_plan("p1"),
            Event::Undo(c) => {
                let c = r.chat.changes.get_mut(*c)?;
                c.undone = vec!["f".into()];
                let id = c.id.clone();
                r.issues_follow(&id);
            }
            Event::Close => r.close_issue("i1", "").ok()?,
            Event::Do => r.do_issue("i1", "", true).ok()?,
            Event::Paused(_) => {
                r.chat.limit.turns = 0;
                r.may_go_on();
                r.chat.limit.turns = 60;
            }
            Event::Restart => {
                let mut chat = r.chat.clone();
                chat.cut_short();
                m.room = Room::new(chat, false);
                (m.turns, m.tests) = Default::default();
            }
        }
        let by_you =
            !matches!(e, Event::Begin(_) | Event::Ends(..) | Event::Judges(..) | Event::TestsBegin | Event::Tests(_) | Event::Hired(_));
        m.person -= by_you as u8;
        // As in `Hub::go_on`.
        m.room.alone = 0;
        m.room.plans_on();
        if !m.room.hiring && m.room.ask_reviews().is_some() {
            m.room.hiring = true;
        }
        m.room.plans_on();
        Some(m)
    }

    fn close(&mut self, h: &str, ok: bool, words: &str) {
        let notes = self.turns.remove(h).unwrap_or_default();
        let from = self.room.desks[h].lines.len();
        self.room.line(h, "text", |l| l.text = words.into());
        let result = if ok { Ok(("end_turn".to_string(), from)) } else { Err("broke".to_string()) };
        self.room.close_turn(h, &notes, &result);
    }

    fn ends(&mut self, h: &str, ok: bool, wrote: bool) {
        if wrote {
            let at = self.tick();
            let id = self.room.chat.id_for("c");
            let change = json!({ "id": id, "seat": h, "at": at, "project": true, "before": "a", "after": "b", "total": 1, "agent": h,
                "files": [{ "path": "f", "how": "M", "add": 1, "del": 0 }] });
            self.room.chat.changes.push(serde_json::from_value::<Change>(change).unwrap());
        }
        self.close(h, ok, "did it");
    }

    fn judges(&mut self, h: &str, v: Verdict) {
        let (step, key) = self.room.chat.step_looked_at(h).map(|(s, k)| (s.clone(), k)).unwrap();
        let had: Vec<String> = self.room.chat.wrote(&step).iter().filter(|c| c.reviewed.is_none()).map(|c| c.id.clone()).collect();
        if v != Verdict::Blind {
            self.room.desks.get_mut(h).unwrap().seen = Some(Seen { had, about: Some(key.clone()), files: BTreeMap::new() });
        }
        if matches!(v, Verdict::Good | Verdict::Bad) {
            self.room.chat.findings.iter_mut().filter(|f| f.open() && f.about.as_ref() == Some(&key)).for_each(|f| f.state = Found::Fixed);
        }
        if v == Verdict::Bad {
            let id = self.room.chat.id_for("f");
            let f = json!({ "id": id, "seat": h, "at": self.clock, "path": "f", "line": 1, "end": 1, "level": Level::Must, "title": "x", "why": "",
                "fix": "", "state": Found::Open, "about": key });
            self.room.chat.findings.push(serde_json::from_value::<Finding>(f).unwrap());
        }
        self.close(h, v != Verdict::Broke, "looked");
    }
}
