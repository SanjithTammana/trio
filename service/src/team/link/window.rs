//! A window onto the terminal an agent runs in: any number may show it, none is needed.

use crate::team::claude::{Claude, KEY};
use crate::team::hub::Hub;
use crate::team::link::wire::Out;
use crate::team::seat::Agent;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

impl Hub {
    fn screen(&self, chat: &str, seat: &str) -> Option<Arc<Claude>> {
        let a = self.lock().rooms.get(chat)?.desks.get(seat)?.agent.clone()?;
        a.alive().then_some(a)?.terminal()
    }

    /// What Claude Code reports from the terminal of this seat.
    pub fn hook(&self, chat: &str, seat: &str, event: &Value) -> Value {
        self.screen(chat, seat).map_or_else(|| json!({}), |c| c.hook(event))
    }

    /// Show the seat's terminal in a window, and pass on what the person types. Starts Claude Code
    /// when it is not running.
    pub fn window(self: &Arc<Self>, hello: &Value, lines: impl Iterator<Item = String>, out: &Out) {
        let (chat, seat) = (hello["chat"].as_str().unwrap_or(""), hello["seat"].as_str().unwrap_or(""));
        // The one before it may still be ending.
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && self.with(chat, |r| r.ending.contains(seat)) == Some(true) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let free = self.screen(chat, seat).is_none()
            && self
                .with(chat, |r| {
                    r.chat.seat(seat).filter(|s| s.agent == KEY)?;
                    let d = r.desks.get_mut(seat).filter(|d| !d.working)?;
                    d.working = true;
                    Some(())
                })
                .flatten()
                .is_some();
        if free {
            let (hub, c, s) = (self.clone(), chat.to_string(), seat.to_string());
            std::thread::spawn(move || {
                let r = hub.agent(&c, &s);
                hub.with(&c, |r2| {
                    if let Some(d) = r2.desks.get_mut(&s) {
                        (d.working, d.stopping, d.used) = (false, false, Some(Instant::now()));
                    }
                    if let Err(e) = r {
                        r2.say(Some("trio"), None, &e);
                    }
                });
                hub.go_on(&c);
            });
        }
        let until = Instant::now() + Duration::from_secs(10);
        let claude = loop {
            match self.screen(chat, seat) {
                Some(c) => break c,
                None if Instant::now() > until => {
                    out.raw(b"This terminal is not running.\r\n");
                    return;
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let show = claude.watch();
        let (to, open) = (out.clone(), Arc::new(AtomicBool::new(true)));
        let shut = open.clone();
        std::thread::spawn(move || {
            while let Ok(b) = show.recv() {
                // `watched` sends an empty piece now and then; that wakes this after the window was closed.
                if !shut.load(Ordering::Relaxed) || !to.raw(&b) {
                    return;
                }
            }
            to.close();
        });
        for l in lines {
            let m: Value = serde_json::from_str(&l).unwrap_or_default();
            if let Some(t) = m["type"].as_str() {
                claude.keys(t);
            }
            if let (Some(c), Some(r)) = (m["cols"].as_u64(), m["rows"].as_u64()) {
                claude.resize(c.min(500) as u16, r.min(300) as u16);
            }
        }
        open.store(false, Ordering::Relaxed);
        claude.watched();
    }
}
