//! The terminal Claude Code runs in: starting it, what it shows, and what is typed into it.

use crate::team::claude::words::{quiet, visible};
use crate::team::claude::{Claude, KEPT, program};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

impl Claude {
    /// `files` go when it ends. With `again`, windows stay open when it ends: another try follows.
    pub(crate) fn open(self: &Arc<Self>, args: &[String], files: [PathBuf; 3], again: bool) -> Result<(), String> {
        let program = program().ok_or("Claude Code is not installed on this computer")?;
        let mut c = CommandBuilder::new(program);
        c.args(args);
        c.cwd(&self.cwd);
        for k in crate::team::setup::left_out(crate::team::setup::variables()) {
            c.env_remove(k);
        }
        c.env("TERM", "xterm-256color");
        c.env("COLORTERM", "truecolor");
        let mut s = self.lock();
        if s.over {
            return Err("Stopped".into());
        }
        let size = PtySize { cols: s.size.0, rows: s.size.1, pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size).map_err(|e| format!("no terminal: {e}"))?;
        let mut child = pair.slave.spawn_command(c).map_err(|e| format!("Claude Code could not start: {e}"))?;
        drop(pair.slave);
        let mut read = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut to = pair.master.take_writer().map_err(|e| e.to_string())?;
        // A terminal whose program does not read makes whoever writes to it wait, and resizing or closing
        // one waits for what it shows to be read. So nobody does any of that while holding the state.
        let (write, typed) = channel::<String>();
        let left = Arc::new(AtomicUsize::new(0));
        s.unwritten = left.clone();
        std::thread::spawn(move || {
            while let Ok(t) = typed.recv() {
                if to.write_all(t.as_bytes()).and_then(|()| to.flush()).is_err() {
                    return;
                }
                left.fetch_sub(1, Ordering::Relaxed);
            }
        });
        s.write = Some(write);
        s.master = Some(Arc::new(Mutex::new(pair.master)));
        s.kill = Some(child.clone_killer());
        (s.up, s.gone, s.busy, s.sent, s.ended, s.again) = (false, false, false, None, None, again);
        s.run += 1;
        let run = s.run;
        drop(s);
        let me = self.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 16 * 1024];
            while let Ok(n) = read.read(&mut b) {
                if n == 0 {
                    break;
                }
                me.shown(&b[..n]);
            }
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            // What it still writes comes first.
            std::thread::sleep(Duration::from_millis(200));
            // They can hold keys, and nobody reads them any more.
            files.iter().for_each(|f| drop(std::fs::remove_file(f)));
            let mut s = me.lock();
            if s.run != run {
                return;
            }
            s.gone = true;
            // Dropping the terminal ends its reader too.
            let ended = (s.write.take(), s.master.take(), s.kill.take());
            s.asks.values_mut().for_each(|a| a.2 = Some(None));
            if !std::mem::take(&mut s.again) {
                s.windows.clear();
            }
            drop(s);
            me.turned.notify_all();
            drop(ended);
        });
        Ok(())
    }

    fn shown(&self, b: &[u8]) {
        let mut s = self.lock();
        s.screen.extend(b);
        let over = s.screen.len().saturating_sub(KEPT);
        s.screen.drain(..over);
        s.windows.retain(|w| w.send(b.to_vec()).is_ok());
        s.drawn = (s.drawn.0 + u64::from(visible(b)), Some(Instant::now()));
    }

    /// Paste the text and send it. Claude Code drops keys for a moment after it was interrupted, so this
    /// waits for a still screen, and presses Enter once, only after the paste is to be seen.
    pub(crate) fn send(&self, text: &str) {
        let nap = || std::thread::sleep(Duration::from_millis(50));
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) && self.lock().drawn.1.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            nap();
        }
        for _ in 0..5 {
            let before = self.lock().drawn.0;
            self.type_in(&format!("\u{1b}[200~{text}\u{1b}[201~"));
            let mut at = Instant::now();
            while at.elapsed() < Duration::from_millis(1500) {
                nap();
                let s = self.lock();
                if s.gone || s.over {
                    return;
                }
                // Not even there yet: pasting it again would only send it twice.
                if s.unwritten.load(Ordering::Relaxed) > 0 {
                    at = Instant::now();
                }
                if s.drawn.0 != before {
                    drop(s);
                    std::thread::sleep(Duration::from_millis(250));
                    self.type_in("\r");
                    return;
                }
            }
        }
    }

    pub(crate) fn type_in(&self, text: &str) {
        let s = self.lock();
        if let Some(w) = &s.write {
            s.unwritten.fetch_add(1, Ordering::Relaxed);
            let _ = w.send(text.into());
        }
    }

    /// The person types in a window that shows the terminal.
    pub fn keys(&self, text: &str) {
        self.lock().draft = !text.ends_with(['\r', '\u{3}']);
        self.type_in(text);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let mut s = self.lock();
        let to = (cols.clamp(20, 500), rows.clamp(5, 300));
        if s.size != to {
            s.size = to;
            let master = s.master.clone();
            drop(s);
            if let Some(m) = master {
                let m = m.lock().unwrap_or_else(|e| e.into_inner());
                // It may have changed again while another window did the same.
                let (cols, rows) = self.lock().size;
                let _ = m.resize(PtySize { cols, rows, pixel_width: 0, pixel_height: 0 });
            }
        }
    }

    /// Everything it shows from here on, after what it showed so far.
    pub fn watch(&self) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        let mut s = self.lock();
        let _ = tx.send(quiet(&s.screen.iter().copied().collect::<Vec<_>>()));
        s.windows.push(tx);
        rx
    }
}
