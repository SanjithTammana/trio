//! A value that is slow to read (a CLI that takes seconds, a socket that may not answer), served
//! from memory and re-read on a background thread when it is older than its time to live. The
//! caller never waits on the read: the first call gets None and starts it, later calls get the
//! last value while the next read runs. One read at a time; a read that panics leaves the old
//! value and is tried again on the next call.

use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Bg<T: Clone + Send + 'static> {
    slot: Mutex<Slot<T>>,
    ttl: Duration,
    read: fn() -> T,
}

struct Slot<T> {
    value: Option<T>,
    at: Option<Instant>,
    busy: bool,
}

impl<T: Clone + Send + 'static> Bg<T> {
    pub const fn new(ttl: Duration, read: fn() -> T) -> Self {
        Bg { slot: Mutex::new(Slot { value: None, at: None, busy: false }), ttl, read }
    }

    /// The last value read, if any; starts a background read when it is stale or missing.
    pub fn get(&'static self) -> Option<T> {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let stale = s.at.is_none_or(|t| t.elapsed() >= self.ttl);
        if stale && !s.busy {
            s.busy = true;
            std::thread::spawn(move || {
                let v = std::panic::catch_unwind(self.read).ok();
                let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(v) = v {
                    s.value = Some(v);
                    s.at = Some(Instant::now());
                }
                s.busy = false;
            });
        }
        s.value.clone()
    }

    /// The last value read, without starting a read.
    pub fn peek(&self) -> Option<T> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).value.clone()
    }

    /// Read now, on this thread (a command that prints once, like `trio doctor`), and keep it.
    pub fn now(&self) -> T {
        let v = (self.read)();
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        s.value = Some(v.clone());
        s.at = Some(Instant::now());
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static READS: AtomicU32 = AtomicU32::new(0);
    fn slow() -> u32 {
        std::thread::sleep(Duration::from_millis(50));
        READS.fetch_add(1, Ordering::SeqCst) + 1
    }
    static CACHE: Bg<u32> = Bg::new(Duration::from_secs(3600), slow);

    #[test]
    fn a_read_never_blocks_and_runs_once_while_fresh() {
        let t = Instant::now();
        assert_eq!(CACHE.get(), None, "the first call starts the read and returns at once");
        assert!(t.elapsed() < Duration::from_millis(40));
        assert_eq!(CACHE.get(), None, "a second call while it runs does not start another");
        let end = Instant::now() + Duration::from_secs(5);
        while CACHE.peek().is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(CACHE.get(), Some(1));
        assert_eq!(READS.load(Ordering::SeqCst), 1, "fresh: not read again");
    }
}
