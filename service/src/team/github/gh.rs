//! Talking to GitHub through its own tool, `gh`, and to Git. Both use the sign-in the person has there: Trio never sees a key.
//! Nothing else in Trio needs them, so without `gh`, a network or a project there, all the rest goes on.

use serde_json::Value;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Longer than a slow network, and long enough for a check of the person's own before a push.
const LIMIT: Duration = Duration::from_secs(120);

/// Run one of the two. `text` is what it reads; `index` is a list of files of its own, in place of the one you stage into.
fn run(program: &str, dir: &str, args: &[&str], text: &str, index: Option<&Path>) -> Result<String, String> {
    let bin = crate::base::programs::which(program).ok_or("no program")?;
    let mut c = crate::base::sys::command(bin);
    c.args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Nobody is there to answer a question, and a window for one would wait for ever.
    for (k, v) in
        [("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1"), ("NO_COLOR", "1"), ("GIT_TERMINAL_PROMPT", "0"), ("LC_ALL", "C")]
    {
        c.env(k, v);
    }
    if let Some(i) = index {
        c.env("GIT_INDEX_FILE", i);
    }
    let (mut child, mut tree) = crate::base::proctree::spawn_std(&mut c).map_err(|e| e.to_string())?;
    let (mut to, text) = (child.stdin.take().ok_or("no stdin")?, text.to_string());
    std::thread::spawn(move || drop(to.write_all(text.as_bytes())));
    let listen = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            r.into_iter().for_each(|mut r| drop(r.read_to_end(&mut b)));
            String::from_utf8_lossy(&b).into_owned()
        })
    };
    let out = listen(child.stdout.take().map(|s| Box::new(s) as _));
    let err = listen(child.stderr.take().map(|s| Box::new(s) as _));
    let from = Instant::now();
    let ok = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s.success(),
            None if from.elapsed() > LIMIT => {
                tree.kill();
                let _ = child.wait();
                return Err(format!("{program} did not answer in {} s", LIMIT.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    tree.kill();
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if ok { Ok(out) } else { Err(if err.trim().is_empty() { out } else { err }) }
}

pub(super) fn gh(dir: &str, args: &[&str], text: &str) -> Result<String, String> {
    run("gh", dir, args, text, None).map_err(|e| plain(&e))
}

pub(super) fn ask(dir: &str, args: &[&str]) -> Result<Value, String> {
    serde_json::from_str(&gh(dir, args, "")?).map_err(|_| "GitHub gave an answer Trio cannot read.".into())
}

pub(super) fn git(dir: &str, args: &[&str], text: &str, index: Option<&Path>) -> Result<String, String> {
    run("git", dir, args, text, index).map(|s| s.trim().to_string()).map_err(|e| plain(&e))
}

/// What went wrong, and what the person can do about it.
fn plain(e: &str) -> String {
    let has = |all: &[&str]| all.iter().any(|w| e.contains(w));
    if e == "no program" {
        return "This needs GitHub's own tool, `gh`. Get it from https://cli.github.com and run `gh auth login` once.".into();
    }
    if has(&["gh auth login", "authentication", "Authentication failed", "HTTP 401"]) {
        return "You are not signed in to GitHub here. Run `gh auth login` once in a terminal.".into();
    }
    if has(&["error connecting", "dial tcp", "no such host", "Could not resolve host", "connection refused", "i/o timeout"]) {
        return "GitHub cannot be reached now. Everything else here goes on without it.".into();
    }
    if has(&["no git remotes", "none of the git remotes", "not a git repository"]) {
        return "This project is not on GitHub.".into();
    }
    if has(&["non-fast-forward", "fetch first"]) {
        return "Somebody else added to this pull request on GitHub. Get their work into your project first.".into();
    }
    if has(&["API rate limit"]) {
        return "GitHub wants a pause: too many questions in an hour.".into();
    }
    let line = e.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("hint:")).unwrap_or("no word why");
    format!("That did not work: {}", crate::team::store::short(line, 300))
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn what_went_wrong_is_said_in_plain_words() {
        for (e, says) in [
            ("To get started with GitHub CLI, please run:  gh auth login", "not signed in"),
            ("Post \"https://api.github.com/graphql\": dial tcp: lookup api.github.com: no such host", "cannot be reached"),
            ("no git remotes found", "not on GitHub"),
            (" ! [rejected] x -> x (non-fast-forward)", "Somebody else"),
            ("hint: x\n\nGraphQL: Something odd", "did not work: GraphQL: Something odd"),
            ("", "no word why"),
        ] {
            assert!(plain(e).contains(says), "{e} -> {}", plain(e));
        }
    }
}
