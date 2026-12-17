//! Read agents' replies aloud with the system's own voices, on the device (nothing leaves it).
//!
//! Windows: SAPI, the voices Narrator uses, on a worker thread of its own so the window never
//! waits. macOS: `say`. Linux: `spd-say` when speech-dispatcher is installed. Each new line cuts
//! the one being spoken, so a burst of replies never queues minutes of speech.

use std::sync::mpsc;

enum Cmd {
    Say(String),
    Stop,
}

pub struct Speaker {
    tx: mpsc::Sender<Cmd>,
}

impl Speaker {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<Cmd>();
        if crate::effects::recording() {
            // Under the control crawler: what would be said is noted, nothing is spoken.
            std::thread::spawn(move || {
                for c in rx {
                    if let Cmd::Say(t) = c {
                        crate::effects::outside(&format!("speak {t}"), || (), || ());
                    }
                }
            });
        } else {
            std::thread::spawn(move || run(rx));
        }
        Self { tx }
    }

    /// Speak `text`, cutting off whatever is being spoken.
    pub fn say(&self, text: &str) {
        let _ = self.tx.send(Cmd::Say(text.to_string()));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

/// What a reply sounds like: who, then the line; ids and paths read badly, so they are shortened.
pub fn spoken(who: &str, summary: &str) -> String {
    let words: Vec<String> = summary
        .split_whitespace()
        .map(|w| if w.contains(['/', '\\']) && w.len() > 24 { "a path".to_string() } else { w.to_string() })
        .collect();
    format!("{who}: {}", words.join(" "))
}

#[cfg(windows)]
fn run(rx: mpsc::Receiver<Cmd>) {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    // SAFETY: COM is initialised on this thread before the voice is created, and the voice is
    // only ever used from this thread.
    let voice: Option<ISpVoice> = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok()
    };
    let Some(voice) = voice else {
        // No speech engine: drain the commands so senders never block.
        for _ in rx {}
        return;
    };
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    for cmd in rx {
        let (text, flags) = match cmd {
            Cmd::Say(t) => (t, SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0),
            Cmd::Stop => (String::new(), SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0),
        };
        let w = wide(&text);
        // SAFETY: `w` is NUL-terminated UTF-16 that outlives the call; SPF_ASYNC copies it.
        unsafe {
            let _ = voice.Speak(PCWSTR(w.as_ptr()), flags as u32, None);
        }
    }
}

#[cfg(not(windows))]
fn run(rx: mpsc::Receiver<Cmd>) {
    let tool = if cfg!(target_os = "macos") { "say" } else { "spd-say" };
    let mut child: Option<std::process::Child> = None;
    loop {
        // Wake now and then to reap a finished voice, so none lingers as a zombie.
        let cmd = match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(c) => Some(c),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if let Some(c) = &mut child {
            if cmd.is_some() {
                let _ = c.kill();
            }
            if cmd.is_some() || c.try_wait().is_ok_and(|done| done.is_some()) {
                let _ = c.wait();
                child = None;
            }
        }
        if let Some(Cmd::Say(text)) = cmd {
            child = std::process::Command::new(tool).arg(text).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().ok();
        }
    }
    // The window closed: stop whatever is still speaking.
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_paths_are_not_read_out() {
        let s = super::spoken("Claude", "Saved C:\\Users\\x\\project\\target\\release\\out.csv for you");
        assert_eq!(s, "Claude: Saved a path for you");
    }
}
