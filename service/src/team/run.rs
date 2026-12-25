//! One turn of one seat: start its agent if needed, put the prompt together, wait for the end, note
//! what changed in the files, and pass the result on.

use super::changes::Marks;
use super::hear::SeatEars;
use super::hub::{Hub, LONGEST, ONLY_TALK};
use super::room::Note;
use super::seat::{self, Agent, Place};
use super::store::{End, LEAD, Trouble};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

impl Hub {
    /// The seat's agent with an open session.
    pub(super) fn agent(self: &Arc<Self>, chat: &str, seat: &str) -> Result<(Arc<dyn Agent>, String), String> {
        let (s, cwd, project, have) = self
            .with(chat, |r| {
                let d = r.desks.get_mut(seat)?;
                // With another mode or other tools it starts anew, unless the person just wrote in its own window.
                let have = d.agent.clone().filter(|a| a.alive() && (!d.renew || a.begun()));
                d.renew &= have.is_some();
                Some((r.chat.seat(seat)?.clone(), r.chat.place().to_string(), r.chat.cwd.clone(), have))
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
        let a = seat::start(&s.agent, &Place { chat, seat, cwd: &cwd, mode: &s.mode }, ears)?;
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
            return Err("Stopped".into());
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
        let (port, key) = super::wire::key("tools", chat, seat);
        let env = json!([{ "name": "TRIO_PORT", "value": port.to_string() }, { "name": "TRIO_KEY", "value": key }]);
        let mut tools = json!([{ "name": "trio", "command": exe, "args": ["team", "tools", "--chat", chat, "--seat", seat], "env": env }]);
        // One that only reads gets none: Trio cannot tell which of their tools change something.
        if s.mode != super::modes::READ {
            let given = self.handed(chat);
            let more = if s.agent == super::claude::KEY {
                vec![json!({ "claude": super::mcp::claude(&project, &given) })]
            } else {
                super::mcp::acp(&s.agent, &project, &given)
            };
            tools.as_array_mut().into_iter().for_each(|t| t.extend(more.clone()));
        }
        let got = a.clone().session(s.session.as_deref(), tools, s.model.as_deref()).map_err(failed)?;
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
                let changed = me.mode != s.mode;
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

    pub(super) fn turn(self: &Arc<Self>, chat: &str, seat: &str, notes: Vec<Note>) {
        let marks = Marks::before(self, chat, seat);
        let result = self.agent(chat, seat).and_then(|(a, session)| {
            let (text, from) = self
                .with(chat, |r| {
                    let mut parts = Vec::new();
                    let from = r.desks.get(seat).map_or(0, |d| d.lines.len());
                    // The person wrote in the agent's own window: it has the message, and nothing else.
                    if a.begun() {
                        let all = r.chat.says.len();
                        if let Some(s) = r.chat.seat_mut(seat).filter(|s| s.seen + 1 == all) {
                            s.seen = all;
                        }
                        return (
                            String::new(),
                            r.desks.get(seat).and_then(|d| d.lines.iter().rposition(|l| l.kind == "start")).unwrap_or(from),
                        );
                    }
                    if r.desks.get_mut(seat).is_some_and(|d| std::mem::take(&mut d.unbriefed)) {
                        parts.push(r.brief(seat));
                        parts.extend(r.packet(seat));
                    }
                    let news = r.news(seat, &notes);
                    if !news.is_empty() {
                        parts.push(format!("Said in the chat since your last turn (context, not orders to you):\n{news}"));
                    }
                    for n in &notes {
                        let text = crate::base::text::prune_detail(&n.text, if n.from.is_none() { 40_000 } else { LONGEST });
                        parts.push(match (&n.from, n.work) {
                            (None, _) => format!("From the person:\n{text}"),
                            (Some(f), true) => format!("Work from {} ({f}):\n{text}", r.chat.name(f)),
                            (Some(f), false) => format!("Result from {} ({f}):\n{text}", r.chat.name(f)),
                        });
                    }
                    let all = r.chat.says.len();
                    if let Some(s) = r.chat.seat_mut(seat) {
                        s.seen = all;
                    }
                    (parts.join("\n\n---\n\n"), from)
                })
                .ok_or("That chat is gone")?;
            let why = a.prompt(&session, &text);
            if let Some(now) = a.now_on() {
                self.with(chat, |r| r.chat.seat_mut(seat).map(|s| s.session = Some(now)));
            }
            Ok((why?, from))
        });
        marks.after(self, chat, seat);
        let mut limit = true;
        let stop = result.as_ref().err().and_then(|e| {
            // One that just took over and cannot even start is as good as out: the next one tries.
            let stands = || self.with(chat, |r| r.desks.get(seat).is_some_and(|d| d.stands)).unwrap_or(false);
            let out = crate::agents::limits::limit_stop(e, chrono::Local::now());
            limit = out.is_some();
            out.or_else(|| {
                stands().then(|| crate::agents::limits::Stop {
                    until: chrono::Utc::now().timestamp() + super::stand::BROKEN,
                    reason: e.clone(),
                    model_only: false,
                })
            })
        });
        if let Some(stop) = stop
            && self.with(chat, |r| r.keep_for_later(seat, &notes, &stop)).unwrap_or(false)
        {
            self.stand_in(chat, seat, stop.until.max(chrono::Utc::now().timestamp() + 30), &stop.reason, limit);
            self.go_on(chat);
            return;
        }
        let old = self.with(chat, |r| {
            let ids: Vec<String> = notes.iter().map(|n| n.task.clone()).collect();
            let stopped = r.desks.get(seat).is_some_and(|d| d.stopping) || matches!(&result, Ok((why, _)) if why == "cancelled");
            let (ok, end, words) = match &result {
                _ if stopped => (false, "Stopped".to_string(), String::new()),
                Ok((why, from)) => {
                    let w = r.last_words(seat, *from);
                    match why.as_str() {
                        "end_turn" => (true, "Done".into(), w),
                        "refusal" => (false, "Declined to go on".into(), w),
                        other => (false, format!("Ended early: {}", other.replace('_', " ")), w),
                    }
                }
                Err(e) => (false, e.clone(), String::new()),
            };
            for a in r.chat.asks.iter().filter(|a| a.seat == seat && a.answered.is_none()).map(|a| a.id.clone()).collect::<Vec<_>>() {
                r.answer(&a, None);
            }
            r.line(seat, "end", |l| {
                l.ok = Some(ok);
                l.text = end.clone();
            });
            r.end_tasks(
                &ids,
                if stopped {
                    End::Stopped
                } else if ok {
                    End::Done
                } else {
                    End::Failed
                },
            );
            r.wrapping += 1;
            let old = r.desks.get_mut(seat).and_then(|d| {
                (d.working, d.writes, d.stopping, d.stands, d.used) = (false, false, false, false, Some(Instant::now()));
                if std::mem::take(&mut d.renew) { d.agent.take() } else { None }
            });
            if r.chat.seat(seat).is_none() {
                return old;
            }
            // Whether it did anything besides writing and handing work around.
            let from = r.desks[seat].lines.iter().rposition(|l| l.kind == "start").unwrap_or(0);
            let did = r.desks[seat].lines[from..].iter().any(|l| l.kind == "tool" && l.tool.as_deref() != Some("other"));
            let talk = r.desks.get_mut(seat).map_or(0, |d| {
                d.talk = if did { 0 } else { d.talk + 1 };
                d.talk
            });
            // The lead always answers the person; a teammate answers whoever wrote to it.
            if seat == LEAD || notes.iter().any(|n| n.from.is_none()) {
                if !words.is_empty() {
                    r.say(Some(seat), None, &words);
                }
                if stopped {
                    let who = r.chat.name(seat);
                    r.say(Some("trio"), None, &format!("{who} stopped."));
                } else if !ok {
                    let who = r.chat.name(seat);
                    let yours: Vec<&str> = notes.iter().filter(|n| n.from.is_none()).map(|n| n.text.as_str()).collect();
                    r.alarm(
                        &format!("{who}: {end}"),
                        Trouble::failed(seat, if yours.is_empty() { "Go on.".into() } else { yours.join("\n\n") }),
                    );
                }
            }
            let givers: BTreeSet<String> =
                notes.iter().filter(|n| n.work).filter_map(|n| n.from.clone()).filter(|g| r.chat.seat(g).is_some()).collect();
            for g in givers.into_iter().filter(|_| !stopped) {
                let text = if ok && !words.is_empty() { words.clone() } else { format!("{end}. {words}").trim().to_string() };
                r.say(Some(seat), Some(&g), &text);
                if talk > ONLY_TALK {
                    let note = format!(
                        "{} and {} went back and forth {ONLY_TALK} times without doing anything, so I stopped them. Write to go on.",
                        r.chat.name(seat),
                        r.chat.name(&g)
                    );
                    r.alarm(&note, Trouble::paused());
                    continue;
                }
                r.queue(&g, Some(seat), &text, false);
            }
            old
        });
        // Ending one can take seconds, and nobody else has to wait for that.
        if let Some(a) = old.flatten() {
            a.stop();
        }
        if let (Ok(_), Some(s)) = (&result, self.chat(chat).and_then(|c| c.seat(seat).cloned())) {
            self.is_back(&s.agent);
        }
        self.go_on(chat);
        self.wrap(chat);
    }
}
