//! A chat's own copy of the project: made, looked through, put into the project, thrown away.

use crate::git::gitwatch::git_result;
use crate::team::hub::Hub;
use crate::team::saved::carry::Carried;
use crate::team::saved::changes::{ONE, all, count, same_lines};
use crate::team::saved::snap::{File, Snap};
use crate::team::store::Copy;
use std::path::Path;
use std::sync::Arc;

/// Whether copies of this project can be made.
pub(crate) fn possible(cwd: &str) -> Result<String, String> {
    let at = Path::new(cwd);
    let repo = git_result(at, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "A copy needs a Git project. Work in the project itself, or run `git init` first.")?;
    git_result(at, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "A copy starts from your last commit, and there is none yet.")?;
    Ok(repo)
}

/// Cut a copy of the project for a chat, or for one seat in it: a Git worktree on a branch of its own, from the last commit.
pub(crate) fn cut(cwd: &str, chat: &str, seat: Option<&str>) -> Result<(Copy, String), String> {
    let at = Path::new(cwd);
    let repo = possible(cwd)?;
    let inside = git_result(at, &["rev-parse", "--show-prefix"])?;
    let short: String = chat.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    let short = seat.map_or(short.clone(), |s| format!("{short}-{s}"));
    let name = Path::new(&repo).file_name().map_or("project".into(), |n| n.to_string_lossy().into_owned());
    let path = crate::team::store::home()?.join("copies").join(&short).join(name);
    if !path.exists() {
        // Git may still know one there that somebody deleted by hand.
        let _ = git_result(Path::new(&repo), &["worktree", "prune"]);
    }
    let w = crate::git::write::Worktree::ensure(Path::new(&repo), path, "team", &short, "HEAD", chat)?;
    let work = w.path.join(inside.trim_end_matches('/'));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let work = work.display().to_string().trim_end_matches(['/', '\\']).to_string();
    let base = Snap::of(cwd, &work)?.save()?;
    let open = git_result(at, &["status", "--porcelain"]).map_or(0, |s| s.lines().count());
    let mut note = "This chat works in its own copy, from your last commit. Your project changes only when you say so.".to_string();
    if open > 0 {
        note += &format!(" {} you have not committed {} not in it.", count(open), if open == 1 { "is" } else { "are" });
    }
    Ok((Copy { repo, path: w.path.display().to_string(), work, branch: w.branch, base, owed: Vec::new(), step: None }, note))
}

/// Take links out of a folder that is about to go, so that nothing behind one goes with it.
fn unlink(dir: &Path) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let kind = std::fs::symlink_metadata(&p)?.file_type();
        if kind.is_symlink() {
            std::fs::remove_dir(&p).or_else(|_| std::fs::remove_file(&p))?;
        } else if kind.is_dir() {
            unlink(&p)?;
        }
    }
    Ok(())
}

pub(crate) fn discard(c: &Copy) -> Result<(), String> {
    let path = Path::new(&c.path);
    // Only ever a folder Trio made, where it makes them.
    if !path.starts_with(crate::team::store::home()?.join("copies")) {
        return Err(format!("{} is not one of Trio's copies", c.path));
    }
    if path.exists() {
        // Not Git: what it cannot take away whole it does not know any more afterwards, so it cannot try again.
        unlink(path).and_then(|()| std::fs::remove_dir_all(path)).map_err(|e| format!("The copy stays at {}: {e}", c.path))?;
    }
    let _ = git_result(Path::new(&c.repo), &["worktree", "remove", "--force", &c.path]);
    // Its branch goes only when nothing on it would be lost.
    let _ = git_result(Path::new(&c.repo), &["branch", "-d", &c.branch]);
    if let Some(d) = path.parent() {
        let _ = std::fs::remove_dir_all(d.join(crate::team::saved::hand::MINE));
        let _ = std::fs::remove_dir(d);
    }
    Ok(())
}

/// The same, when an agent that was just ended may still hold a file for a moment. What stays all the same goes with the next `tidy`.
pub(crate) fn discard_soon(c: &Copy) -> Result<(), String> {
    for _ in 0..20 {
        if discard(c).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    discard(c)
}

impl Hub {
    /// What the chat's copy has that the project does not.
    pub fn review(&self, chat: &str) -> Result<(String, Vec<File>), String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let copy = c.copy.as_ref().ok_or("This chat works in your project itself: there is nothing to put into it.")?;
        let snap = Snap::of(&c.cwd, &copy.work)?;
        let state = snap.save()?;
        let files = snap.changed(&copy.base, &state)?;
        Ok((state, files))
    }

    /// Files in the copy that no review shows, because Git ignores them or they are too big.
    pub(crate) fn unseen(&self, chat: &str) -> Result<Vec<String>, String> {
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let copy = c.copy.as_ref().ok_or("no copy")?;
        Snap::of(&c.cwd, &copy.work)?.left_out()
    }

    /// Put the copy's work into the project. `state` is what the person looked at; anything else is refused.
    pub fn apply(self: &Arc<Self>, chat: &str, state: &str) -> Result<String, String> {
        self.when_tidy(chat);
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        self.with(chat, |r| r.still()).ok_or("That chat is gone")??;
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let (_project, _copy) = (self.hold(&c.cwd)?, self.hold(c.place())?);
        let (have, files) = self.review(chat)?;
        if have != state {
            return Err("The copy changed after you looked at it. Look again first.".into());
        }
        if files.is_empty() {
            return Err("There is nothing new to put into your project.".into());
        }
        let c = self.chat(chat).ok_or("That chat is gone")?;
        let copy = c.copy.as_ref().ok_or("This chat has no copy")?;
        let snap = Snap::of(&c.cwd, &c.cwd)?;
        let (before, after) = match snap.carry(&copy.base, state, &all(&files))? {
            Carried::To(before, after) => (before, after),
            Carried::Stuck(files) => return Err(same_lines(&files, "in your project too")),
        };
        let done = snap.changed(&before, &after)?;
        self.with(chat, |r| {
            if let Some(x) = r.chat.copy.as_mut() {
                x.base = state.into();
            }
            r.chat.finishes.iter_mut().for_each(|f| f.accepted = true);
            if !done.is_empty() {
                r.changed("you", before, after, done, true);
            }
            r.say(Some("trio"), None, &format!("{} went into your project. Nothing was committed.", count(files.len())));
        });
        Ok(count(files.len()))
    }
}
