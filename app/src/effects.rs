//! Everything the window does outside itself goes through here: new windows, the system's file
//! dialogs, the speaker, and `trio` commands that act on accounts (`bind` runs a real agent turn).
//!
//! The click-through crawler (crawl.rs) presses every control there is. While it runs, each of
//! these is recorded instead of done, so a test never opens a dialog, starts an agent, or speaks.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static RECORDING: AtomicBool = AtomicBool::new(false);
static DONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Run `act`, or, while recording, note `what` and return `instead`.
pub fn outside<T>(what: &str, act: impl FnOnce() -> T, instead: impl FnOnce() -> T) -> T {
    if RECORDING.load(Ordering::Relaxed) {
        DONE.lock().unwrap_or_else(|e| e.into_inner()).push(what.to_string());
        instead()
    } else {
        act()
    }
}

/// Whether outside effects are being recorded (the speaker checks this once, at creation).
pub fn recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

/// Start recording (for the crawler; nothing turns it off within a test process).
#[cfg(test)]
pub fn record() {
    RECORDING.store(true, Ordering::Relaxed);
}

/// What was recorded since the last call.
#[cfg(test)]
pub fn take() -> Vec<String> {
    std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()))
}
