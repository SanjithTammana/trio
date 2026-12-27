//! One run of a command the person confirmed: in the folder of the work, without your keys, and never longer than a limit.

use crate::team::check::How;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) const LIMIT: Duration = Duration::from_secs(600);
/// Kept of the output while it runs, and of that on the card.
const HEARD: usize = 256 * 1024;
const KEPT: usize = 6000;

#[derive(Default)]
pub(crate) struct Run {
    tree: Mutex<Option<crate::base::proctree::Tree>>,
    stopped: AtomicBool,
}

pub(crate) struct End {
    pub(crate) how: How,
    pub(crate) secs: u64,
    pub(crate) output: String,
}

/// The person wrote it as in a terminal, so a shell reads it.
fn shell(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut c = crate::base::sys::command(std::path::Path::new(&root).join("System32").join("cmd.exe"));
        // As cmd wants it: everything between the outer quotes is the command.
        c.raw_arg("/D /S /C \"").raw_arg(command).raw_arg("\"");
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = crate::base::sys::command("/bin/sh");
        c.arg("-c").arg(command);
        c
    }
}

/// Tests are code the agents wrote, and have no business with your keys.
fn secret(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["TOKEN", "_KEY", "SECRET", "PASSWORD", "CREDENTIALS"].iter().any(|end| n.ends_with(end))
        || ["GH_", "ANTHROPIC_", "OPENAI_", "CODEX_"].iter().any(|start| n.starts_with(start))
}

/// The shell did not find the program. That is no failed test, and nobody can fix it in the work.
fn missing(code: Option<i32>, text: &str) -> bool {
    matches!(code, Some(127 | 9009))
        || code == Some(1) && text.lines().count() < 3 && text.contains("is not recognized as an internal or external command")
}

fn listen(mut from: impl Read + Send + 'static, to: &Arc<Mutex<VecDeque<u8>>>) -> std::thread::JoinHandle<()> {
    let to = to.clone();
    std::thread::spawn(move || {
        let mut b = [0; 8192];
        while let Ok(n @ 1..) = from.read(&mut b) {
            let mut all = to.lock().unwrap_or_else(|e| e.into_inner());
            all.extend(&b[..n]);
            let over = all.len().saturating_sub(HEARD);
            all.drain(..over);
        }
    })
}

/// Without the marks that colour a terminal.
fn plain(b: &[u8]) -> String {
    let (text, mut out) = (String::from_utf8_lossy(b), String::new());
    let mut all = text.chars().peekable();
    while let Some(c) = all.next() {
        match c {
            '\u{1b}' if all.peek() == Some(&'[') => {
                all.next();
                while all.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
            '\r' if all.peek() == Some(&'\n') => {}
            // A line that was written over and over: only how it ended.
            '\r' => out.truncate(out.rfind('\n').map_or(0, |i| i + 1)),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

impl Run {
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(t) = self.tree.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            t.kill();
        }
    }

    fn was_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub(crate) fn go(&self, command: &str, dir: &str, limit: Duration) -> End {
        let from = Instant::now();
        let end = |how, output: String| End { how, secs: from.elapsed().as_secs(), output };
        let mut c = shell(command);
        c.current_dir(dir).env("NO_COLOR", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, _) in std::env::vars_os().filter(|(k, _)| secret(&k.to_string_lossy())) {
            c.env_remove(k);
        }
        let (mut child, tree) = match crate::base::proctree::spawn_std(&mut c) {
            Ok(x) => x,
            Err(e) => return end(How::Broken, format!("It could not start: {e}")),
        };
        *self.tree.lock().unwrap_or_else(|e| e.into_inner()) = Some(tree);
        let heard = Arc::new(Mutex::new(VecDeque::new()));
        let ears: Vec<_> = [child.stdout.take().map(|s| listen(s, &heard)), child.stderr.take().map(|s| listen(s, &heard))].into();
        let mut late = false;
        let code = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s.code(),
                Err(_) => break None,
                Ok(None) => {}
            }
            // Also when it was stopped just before it began.
            late = from.elapsed() > limit;
            if late || self.was_stopped() {
                if let Some(t) = self.tree.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    t.kill();
                }
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        // Whatever it left running ends too, and with it the last who could write.
        drop(self.tree.lock().unwrap_or_else(|e| e.into_inner()).take());
        ears.into_iter().flatten().for_each(|e| drop(e.join()));
        let text = plain(heard.lock().unwrap_or_else(|e| e.into_inner()).make_contiguous());
        let output = crate::base::text::prune_detail(&text, KEPT);
        if late {
            return end(How::Broken, format!("It took longer than {} minutes.\n{output}", limit.as_secs() / 60));
        }
        if self.was_stopped() {
            return end(How::Stopped, output);
        }
        if missing(code, &text) {
            return end(How::Broken, output);
        }
        let ok = code == Some(0) && !crate::agents::trouble::says_failed(&text);
        end(if ok { How::Passed } else { How::Failed }, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(command: &str) -> End {
        Run::default().go(command, ".", LIMIT)
    }

    #[test]
    fn it_ends_as_the_command_did() {
        let e = go("echo one && echo \"two  three\"");
        assert!(e.how == How::Passed && e.output.contains("one") && e.output.contains("two  three"), "{}", e.output);
        assert!(go("exit 3").how == How::Failed);
        assert!(go("echo 2 failed, 1 passed").how == How::Failed, "a pipe can hide how it ended");
        assert!(go("no-such-program-here").how == How::Broken, "no failed test");
        assert!(Run::default().go("echo x", "no/such/folder", LIMIT).how == How::Broken);
    }

    #[test]
    fn it_ends_when_told_and_at_its_limit() {
        let long = if cfg!(windows) { "ping -n 60 127.0.0.1" } else { "sleep 60" };
        let e = Run::default().go(long, ".", Duration::from_millis(300));
        assert!(e.how == How::Broken && e.secs < 20);
        let run = Arc::new(Run::default());
        let same = run.clone();
        let t = std::thread::spawn(move || same.go(long, ".", LIMIT));
        std::thread::sleep(Duration::from_millis(400));
        run.stop();
        assert!(t.join().unwrap().how == How::Stopped);
        let run = Run::default();
        run.stop();
        assert!(run.go(long, ".", LIMIT).how == How::Stopped, "stopped before it began");
    }

    #[test]
    fn keys_stay_out_and_colours_too() {
        for k in ["GITHUB_TOKEN", "MY_API_KEY", "ANTHROPIC_BASE_URL", "db_password"] {
            assert!(secret(k), "{k}");
        }
        for k in ["PATH", "HOME", "KEYBOARD", "npm_config_cache"] {
            assert!(!secret(k), "{k}");
        }
        assert_eq!(plain(b"\x1b[32mok\x1b[0m\r\n10%\r50%\rdone\n"), "ok\ndone");
    }
}
