//! Autonomy: how much an agent's wake may change, and the worktree it changes.
//!
//! An agent only ever edits. Trio makes every commit itself, on the agent's own branch, after
//! the run: at once in `worktree` mode, or when you approve it in `supervised` mode. Merges,
//! pushes and deletes are never Trio's.

use crate::gitwatch::git_result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Ordered from least to most allowed, so a room's cap is a `min`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Read, review, plan and reply. The default, for agents and rooms.
    #[default]
    Read,
    /// Edit in its worktree; each commit waits for your approval.
    Supervised,
    /// Edit in its worktree; Trio commits after each run.
    Worktree,
}

impl Mode {
    pub fn writes(self) -> bool {
        self != Mode::Read
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Read => "read",
            Mode::Supervised => "supervised",
            Mode::Worktree => "worktree",
        }
    }
}

/// An agent's worktree for one item: branch `<handle>/trio-<item>`, cut from the room's base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
}

/// Item ids and handles become a branch and a folder name: plain characters only.
fn plain(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(['-', '.']) && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl Worktree {
    pub fn name(handle: &str, item: &str) -> Result<String, String> {
        if !plain(handle) || !plain(item) {
            return Err(format!("{handle} on {item}: only letters, digits, - _ . make a branch name"));
        }
        Ok(format!("{handle}-{item}"))
    }

    /// The room's worktree for `handle` on `item`: under `dir` when the room sets one, else
    /// under Trio's home (`paths::worktree`).
    pub fn for_room(repo: &Path, room: &Path, dir: Option<&Path>, handle: &str, item: &str, base: &str) -> Result<Self, String> {
        let name = Self::name(handle, item)?;
        let path = match dir {
            Some(d) => room.join(d).join(&name),
            None => crate::paths::worktree(room, &name).ok_or("no home folder for worktrees")?,
        };
        Self::ensure(repo, path, handle, item, base)
    }

    /// The worktree at `path`, cut now if it does not exist (an existing one is reused as it is).
    pub fn ensure(repo: &Path, path: PathBuf, handle: &str, item: &str, base: &str) -> Result<Self, String> {
        Self::name(handle, item)?;
        // Git and the agents' CLIs take the plain form, not Windows' `\\?\` one.
        let path = PathBuf::from(crate::roomid::display(&path));
        // A wake fills {…} in its arguments, and Codex reads the path inside a TOML '…' string.
        let shown = path.display().to_string();
        if shown.contains(['{', '}', '\'']) {
            return Err(format!("{shown}: a worktree path cannot hold {{, }} or '"));
        }
        let wt = Self { path, branch: format!("{handle}/trio-{item}") };
        if wt.path.join(".git").exists() {
            return Ok(wt);
        }
        if let Some(parent) = wt.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let exists = git_result(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", wt.branch)]).is_ok();
        let p = wt.path.to_string_lossy();
        let args: Vec<&str> = if exists { vec!["worktree", "add", &p, &wt.branch] } else { vec!["worktree", "add", "-b", &wt.branch, &p, base] };
        git_result(repo, &args)?;
        Ok(wt)
    }

    /// Uncommitted changes, as `git status --porcelain` lines.
    pub fn changes(&self) -> Result<Vec<String>, String> {
        Ok(git_result(&self.path, &["status", "--porcelain", "--untracked-files=all"])?.lines().map(str::to_string).collect())
    }

    /// Commit everything in the worktree; the short sha.
    pub fn commit(&self, message: &str) -> Result<String, String> {
        git_result(&self.path, &["add", "-A"])?;
        git_result(&self.path, &["commit", "-q", "-m", message])?;
        git_result(&self.path, &["rev-parse", "--short", "HEAD"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_cap_is_a_min() {
        assert_eq!(Mode::Worktree.min(Mode::Supervised), Mode::Supervised);
        assert_eq!(Mode::Supervised.min(Mode::Read), Mode::Read);
        assert!(!Mode::default().writes());
    }

    #[test]
    fn names_are_plain() {
        assert_eq!(Worktree::name("codex", "XF1").unwrap(), "codex-XF1");
        for (h, i) in [("codex", "web:XF1"), ("codex", "../x"), ("-x", "XF1"), ("codex", "a b")] {
            assert!(Worktree::name(h, i).is_err(), "{h} {i}");
        }
    }

    #[test]
    fn a_worktree_is_cut_reused_and_committed_on_its_own_branch() {
        let home = std::env::temp_dir().join(format!("trio-wt-{}", std::process::id()));
        let repo = home.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| git_result(&repo, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        g(&["commit", "--allow-empty", "-qm", "base"]);
        let at = home.join("trio").join("codex-XF1");
        let wt = Worktree::ensure(&repo, at.clone(), "codex", "XF1", "main").unwrap();
        assert_eq!(wt.branch, "codex/trio-XF1");
        assert!(wt.changes().unwrap().is_empty());
        std::fs::write(wt.path.join("a.txt"), "x").unwrap();
        assert_eq!(wt.changes().unwrap().len(), 1);
        let sha = wt.commit("XF1 add a").unwrap();
        assert!(!sha.is_empty() && wt.changes().unwrap().is_empty());
        assert_eq!(g(&["log", "-1", "--format=%s", "codex/trio-XF1"]), "XF1 add a");
        assert_eq!(g(&["log", "-1", "--format=%s", "main"]), "base", "main is untouched");
        assert_eq!(Worktree::ensure(&repo, at, "codex", "XF1", "main").unwrap(), wt, "reused");
        let _ = g(&["worktree", "remove", "--force", &wt.path.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(home);
    }
}
