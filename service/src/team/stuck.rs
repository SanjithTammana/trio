//! Notices when the service stands still. Everything it does goes through one lock. If nobody gets it any more, this writes down where
//! it was last taken, so that the fault can be found, in `stuck.txt` next to the chats.

use crate::team::hub::Hub;
use crate::team::store;
use std::panic::Location;
use std::sync::{Mutex, TryLockError, Weak};
use std::time::{Duration, Instant};

/// Longer than anything that is done while the lock is held.
const LONG: Duration = Duration::from_secs(10);

static TAKEN: Mutex<Option<&'static Location<'static>>> = Mutex::new(None);

/// Somebody has the lock now, and this is where they took it.
#[track_caller]
pub(crate) fn taken() {
    *TAKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Location::caller());
}

/// Whether nobody could take `m` for so long.
fn stuck<T>(m: &Mutex<T>) -> bool {
    let from = Instant::now();
    while from.elapsed() < LONG {
        if !matches!(m.try_lock(), Err(TryLockError::WouldBlock)) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

pub(crate) fn watch(hub: Weak<Hub>) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let Some(h) = hub.upgrade() else { return };
            let what = if stuck(&h.inner) {
                "the chats"
            } else if stuck(&h.saving) {
                "saving"
            } else {
                continue;
            };
            let at = TAKEN.lock().unwrap_or_else(|e| e.into_inner()).map(ToString::to_string).unwrap_or_default();
            let said = format!("{} stuck at {what}, last taken in {at}\n", jiff::ZonedDateTime::now().strftime("%F %T"));
            eprintln!("trio team: {said}");
            let _ = store::home().map(|d| std::fs::write(d.join("stuck.txt"), said));
        }
    });
}
