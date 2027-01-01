//! What can take long: starting a program, Git, writing to the disk. None of it may happen while somebody holds the one lock of the
//! chats, or on the line that Stop uses. With `TRIO_STRICT` in the environment, as in every test, each time it does is printed.

use std::cell::Cell;
use std::sync::OnceLock;

thread_local! {
    static LOCKED: Cell<bool> = const { Cell::new(false) };
    static QUICK: Cell<Option<&'static str>> = const { Cell::new(None) };
}

fn strict() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TRIO_STRICT").is_some())
}

/// This thread has the lock of the chats now, or has it no more.
pub(crate) fn locked(on: bool) {
    LOCKED.set(on);
}

/// Everything until the answer is given on a line on which others wait.
pub(crate) fn quick<T>(f: impl FnOnce() -> T) -> T {
    QUICK.set(Some("the quick line"));
    let out = f();
    QUICK.set(None);
    out
}

/// Something that takes long begins here.
#[track_caller]
pub(crate) fn begins(what: &str) {
    if !strict() {
        return;
    }
    if let Some(who) = LOCKED.get().then_some("the chats").or(QUICK.get()) {
        eprintln!("trio team: held up: {who} by {what} at {}", std::panic::Location::caller());
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
    }
}

/// The same for what is written while the chats are locked. On the quick line a chat is saved on purpose.
#[track_caller]
pub(crate) fn writes(what: &str) {
    if LOCKED.get() {
        begins(what);
    }
}
