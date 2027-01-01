//! One turn of one seat: start its agent if needed, put the prompt together, wait for the end, note
//! what changed in the files, and pass the result on.

use crate::team::desk::Note;
use crate::team::hub::{Hub, ONLY_TALK};
use crate::team::room::Room;
use crate::team::saved::changes::Marks;
use crate::team::seat::{self, Agent, Place};
use crate::team::store::{End, LEAD, Trouble};
use crate::team::turn::hear::SeatEars;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

impl Hub {
    /// The seat's agent with an open session.
    pub(crate) fn agent(self: &Arc<Self>, chat: &str, seat: &str) -> Result<(Arc<dyn Agent>, String), String> {
        self.own_copy(chat, seat)?;
        let (s, cwd, project, have) = self
            .with(chat, |r| {
                let (cwd, team) = (r.spot(seat).to_string(), r.chat.place().to_string());
                let s = r.chat.seat_mut(seat)?;
                let d = r.desks.get_mut(seat)?;
                // An agent stays in the folder it was started in. In another one it starts anew.
                let moved = s.home.as_ref().unwrap_or(&team) != &cwd;
                if moved {
                    s.session = None;
                }
                s.home = Some(cwd.clone()).filter(|c| *c != team);
                // With another mode or other tools it starts anew, unless the person just wrote in its own window.
                let have = d.agent.clone().filter(|a| a.alive() && !moved && (!d.renew || a.begun()));
                d.renew &= have.is_some();
                Some((r.chat.seat(seat)?.clone(), cwd, r.chat.cwd.clone(), have))
            })
            .flatten()
            .ok_or("It was removed")?;
        if let (Some(a), Some(id)) = (have, &s.session) {
            return Ok((a, id.clone()));
        }
        if !std::path::Path::new(&cwd).is_dir() {
            return Err(format!("The folder is gone: {cwd}"));
        }
        let ears = Arc::new(SeatEars { hub: self.clone(), chat: chat.into(), seat: seat.into() });
        // The one before is still there, on the settings it had. It must not go on with them.
        let not_yet = |e: String| {
            self.with(chat, |r| r.desks.get_mut(seat).map(|d| d.renew |= d.agent.is_some()));
            e
        };
        let a = seat::start(&s.agent, &Place { chat, seat, cwd: &cwd, mode: &s.mode }, ears).map_err(not_yet)?;
        // Now, so that Stop reaches it while it starts, and so that a terminal can be opened: it may be
        // waiting for the person.
        let Some(old) = self
            .with(chat, |r| {
                // Stop can also have come before there was anything to stop.
                let d = r.desks.get_mut(seat).filter(|d| !d.stopping)?;
                Some(d.agent.replace(a.clone()))
            })
            .flatten()
        else {
            a.stop();
            return Err(not_yet("Stopped".into()));
        };
        if let Some(old) = old {
            old.stop();
        }
        let failed = |e: String| {
            // Whoever comes next must not take it for one that works.
            self.with(chat, |r| r.desks.get_mut(seat).map(|d| d.agent.take_if(|now| Arc::ptr_eq(now, &a))));
            a.stop();
            e
        };
        let exe = std::env::current_exe().map_err(|e| failed(e.to_string()))?;
        let (port, key) = crate::team::link::wire::key("tools", chat, seat);
        let env = json!([{ "name": "TRIO_PORT", "value": port.to_string() }, { "name": "TRIO_KEY", "value": key }]);
        let mut tools = json!([{ "name": "trio", "command": exe, "args": ["team", "tools", "--chat", chat, "--seat", seat], "env": env }]);
        // One that only reads gets none: Trio cannot tell which of their tools change something.
        if s.mode != crate::team::modes::READ {
            let given = self.handed(chat);
            let more = if s.agent == crate::team::claude::KEY {
                vec![json!({ "claude": crate::team::mcp::claude(&project, &given) })]
            } else {
                crate::team::mcp::acp(&s.agent, &project, &given)
            };
            tools.as_array_mut().into_iter().for_each(|t| t.extend(more.clone()));
        }
        let got = a.clone().session(s.session.as_deref(), tools, s.model.as_deref()).map_err(failed)?;
        crate::team::models::keep(&s.agent, &got.offers);
        let kept = self
            .with(chat, |r| {
                if let Some(m) = &got.moved {
                    r.line(seat, "text", |l| {
                        l.id = Some("trio".into());
                        l.text = m.clone();
                    });
                }
                let me = r.chat.seat_mut(seat)?;
                me.session = Some(got.id.clone());
                me.on = got.model.clone();
                me.own = got.own.clone();
                me.look = false;
                let changed = me.mode != s.mode || me.model != s.model;
                if !got.continued {
                    (me.full, me.bill) = (None, 0.0);
                    me.seen = 0;
                }
                let d = r.desks.get_mut(seat)?;
                // Taken away while it started.
                d.agent.as_ref().filter(|now| Arc::ptr_eq(now, &a))?;
                d.renew |= changed;
                d.unbriefed |= !got.continued;
                (!d.stopping).then_some(())
            })
            .flatten();
        if kept.is_none() {
            a.stop();
            return Err("Stopped".into());
        }
        Ok((a, got.id))
    }

    pub(crate) fn turn(self: &Arc<Self>, chat: &str, seat: &str, notes: Vec<Note>) {
        let marks = Marks::before(self, chat, seat);
        let mut apart = false;
        let stopped = || self.with(chat, |r| r.desks.get(seat).is_none_or(|d| d.stopping)) != Some(false);
        let result = self.agent(chat, seat).and_then(|(a, session)| {
            // The person wrote in its own window: it is at work already.
            let left = if a.begun() { None } else { self.up_to_date(chat, seat)? };
            apart = self.with(chat, |r| r.apart(seat)) == Some(true);
            // Stopped while it was started and the files were looked at: there is nothing yet that an agent could stop.
            let go = self.with(chat, |r| (!r.desks.get(seat)?.stopping).then(|| r.prompt(seat, &notes, a.begun())));
            let (text, from) = go.ok_or("That chat is gone")?.ok_or("Stopped")?;
            let owes = left.is_some();
            let text = left.map_or(text.clone(), |l| format!("About your work from before, which did not get in. {l}\n\n---\n\n{text}"));
            let mut why = a.prompt(&session, &text, &stopped);
            if owes {
                self.has_put_in_again(chat, seat, &why);
            }
            for _ in 0..crate::team::saved::hand::AGAIN {
                if !apart || why.is_err() || stopped() {
                    break;
                }
                let Some(again) = self.hand_in(chat, seat)? else { break };
                why = a.prompt(&session, &again, &stopped);
                self.has_put_in_again(chat, seat, &why);
            }
            if let Some(now) = a.now_on() {
                self.with(chat, |r| r.chat.seat_mut(seat).map(|s| s.session = Some(now)));
            }
            Ok((why?, from))
        });
        marks.after(self, chat, seat);
        // What it has goes in, also when it was stopped or broke off.
        let broke = result.is_err();
        let result = if apart { self.last_hand_in(chat, seat, result) } else { result };
        let mut limit = true;
        let stop = result.as_ref().err().and_then(|e| {
            // One that just took over and cannot even start is as good as out: the next one tries.
            let stands = || broke && self.with(chat, |r| r.desks.get(seat).is_some_and(|d| d.stands)).unwrap_or(false);
            let out = crate::agents::limits::limit_stop(e, &jiff::ZonedDateTime::now());
            limit = out.is_some();
            out.or_else(|| {
                stands().then(|| crate::agents::limits::Stop {
                    until: jiff::Timestamp::now().as_second() + crate::team::turn::stand::BROKEN,
                    reason: e.clone(),
                })
            })
        });
        if let Some(stop) = stop
            && self.with(chat, |r| r.keep_for_later(seat, &notes, &stop)).unwrap_or(false)
        {
            self.stand_in(chat, seat, stop.until.max(jiff::Timestamp::now().as_second() + 30), &stop.reason, limit);
            self.go_on(chat);
            return;
        }
        let old = self.with(chat, |r| r.close_turn(seat, &notes, &result));
        // Ending one can take seconds, and nobody else has to wait for that.
        if let Some(a) = old.flatten() {
            a.stop();
        }
        if let (Ok(_), Some(s)) = (&result, self.chat(chat).and_then(|c| c.seat(seat).cloned())) {
            self.is_back(&s.agent);
        }
        self.go_on(chat);
        self.wrap(chat);
        self.tidy(chat);
    }
}

/// How a turn ended, in words for the chat.
struct Ended<'a> {
    ok: bool,
    stopped: bool,
    end: &'a str,
    words: &'a str,
    /// How many turns in a row it only talked.
    talk: u32,
}

impl Room {
    /// Write down how the turn ended and tell whoever waits for it. The answer is an agent to be ended.
    pub(crate) fn close_turn(&mut self, seat: &str, notes: &[Note], result: &Result<(String, usize), String>) -> Option<Arc<dyn Agent>> {
        let ids: Vec<String> = notes.iter().map(|n| n.task.clone()).collect();
        let stopped = self.desks.get(seat).is_some_and(|d| d.stopping) || matches!(result, Ok((why, _)) if why == "cancelled");
        let (ok, end, words) = match result {
            _ if stopped => (false, "Stopped".to_string(), String::new()),
            Ok((why, from)) => {
                let w = self.words_at_home(seat, &self.last_words(seat, *from));
                match why.as_str() {
                    "end_turn" => (true, "Done".into(), w),
                    "refusal" => (false, "Declined to go on".into(), w),
                    other => (false, format!("Ended early: {}", other.replace('_', " ")), w),
                }
            }
            Err(e) => (false, e.clone(), String::new()),
        };
        for a in self.chat.asks.iter().filter(|a| a.seat == seat && a.answered.is_none()).map(|a| a.id.clone()).collect::<Vec<_>>() {
            self.answer(&a, None);
        }
        self.line(seat, "end", |l| {
            l.ok = Some(ok);
            l.text = end.clone();
        });
        self.end_tasks(
            &ids,
            if stopped {
                End::Stopped
            } else if ok {
                End::Done
            } else {
                End::Failed
            },
        );
        self.step_results(notes, ok, &end, &words);
        self.wrapping += 1;
        let old = self.desks.get_mut(seat).and_then(|d| {
            (d.working, d.writes, d.stopping, d.stands, d.used) = (false, false, false, false, Some(Instant::now()));
            if std::mem::take(&mut d.renew) { d.agent.take() } else { None }
        });
        if self.chat.seat(seat).is_none() {
            return old;
        }
        // Whether it did anything besides writing and handing work around.
        let from = self.desks[seat].lines.iter().rposition(|l| l.kind == "start").unwrap_or(0);
        let did = self.desks[seat].lines[from..].iter().any(|l| l.kind == "tool" && l.tool.as_deref() != Some("other"));
        let talk = self.desks.get_mut(seat).map_or(0, |d| {
            d.talk = if did { 0 } else { d.talk + 1 };
            d.talk
        });
        if self.desks.get_mut(seat).is_some_and(|d| std::mem::take(&mut d.redirected)) {
            self.not_fixed(seat, notes, "it was interrupted");
            self.still_owed(seat, notes);
            self.desks.get_mut(seat).map(|d| d.seen.take());
            return old;
        }
        self.looked(seat, notes, ok, &words);
        self.not_fixed(seat, notes, &words);
        self.gate(notes, ok, if ok { &words } else { &end });
        self.pass_on(seat, notes, &Ended { ok, stopped, end: &end, words: &words, talk });
        old
    }

    fn pass_on(&mut self, seat: &str, notes: &[Note], e: &Ended) {
        let Ended { ok, stopped, end, words, talk } = *e;
        // The lead always answers the person; a teammate answers whoever wrote to it. When the person leads, all answer them,
        // and they decide what comes of it. A plan says itself what went wrong with a step.
        let mine = self.chat.mine;
        let planned = notes.iter().any(|n| self.planned(&n.task));
        if seat == LEAD || notes.iter().any(|n| n.from.is_none()) || mine && !(planned && !ok) {
            if !words.is_empty() {
                self.say(Some(seat), None, words);
            }
            if stopped {
                let who = self.chat.name(seat);
                self.say(Some("trio"), None, &format!("{who} stopped."));
            } else if !ok {
                let who = self.chat.name(seat);
                let yours: Vec<&str> = notes.iter().filter(|n| n.from.is_none()).map(|n| n.text.as_str()).collect();
                self.alarm(
                    &format!("{who}: {end}"),
                    Trouble::failed(seat, if yours.is_empty() { "Go on.".into() } else { yours.join("\n\n") }),
                );
            }
        }
        // A plan has the results of its steps, and goes on with them.
        if ok && planned && seat != LEAD && !words.is_empty() && !mine {
            self.say(Some(seat), Some(LEAD), &(words.to_string() + &self.found_now(seat)));
        }
        let givers: BTreeSet<String> = notes
            .iter()
            .filter(|n| n.work && !self.planned(&n.task))
            .filter_map(|n| n.from.clone())
            .filter(|g| self.chat.seat(g).is_some())
            .collect();
        for g in givers.into_iter().filter(|_| !stopped && !mine) {
            let text = if ok && !words.is_empty() { words.to_string() } else { format!("{end}. {words}").trim().to_string() };
            let text = text + &self.found_now(seat);
            self.say(Some(seat), Some(&g), &text);
            if talk > ONLY_TALK {
                let note = format!(
                    "{} and {} went back and forth {ONLY_TALK} times without doing anything, so I stopped them. Write to go on.",
                    self.chat.name(seat),
                    self.chat.name(&g)
                );
                self.alarm(&note, Trouble::paused());
                continue;
            }
            self.queue(&g, Some(seat), &text, false);
        }
    }
}
