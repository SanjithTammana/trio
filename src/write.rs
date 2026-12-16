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

/// A handle or item id as part of a branch and folder name: lowercase (Windows and macOS fold
/// case, so `XF1` and `xf1` must not be two folders), a leading `#` dropped, anything other
/// than letters, digits, `.` and `_` made `-`.
fn slug(s: &str) -> Result<String, String> {
    let out: String = s.trim_start_matches('#').chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') { c.to_ascii_lowercase() } else { '-' }).collect();
    let out = out.trim_matches(['-', '.']).to_string();
    if out.is_empty() || out.len() > 80 || out.contains("..") {
        return Err(format!("{s}: not usable in a branch name"));
    }
    Ok(out)
}

/// A run with write access: what it works on, where, and how its changes are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteRun {
    pub item: String,
    pub wt: Worktree,
    pub mode: Mode,
}

/// Changes an agent made, frozen as a git tree when the run ended, waiting for your decision.
/// The branch is never stored: it is `Worktree::branch_for(agent, item)` again at commit time,
/// so an edited gates file cannot point a commit at another branch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gate {
    pub agent: String,
    pub item: String,
    pub tree: String,
    pub files: usize,
    pub summary: String,
}

impl Gate {
    pub fn name(&self) -> String {
        format!("{}-{}", self.agent, self.item)
    }

    pub fn branch(&self) -> Result<String, String> {
        Worktree::branch_for(&self.agent, &self.item)
    }

    /// Commit the frozen tree on the agent's branch in `repo`: the short sha.
    pub fn commit(&self, repo: &Path) -> Result<String, String> {
        commit_tree(repo, &self.branch()?, &self.tree, &format!("{} {}", self.item, self.summary))
    }
}

/// Commit `tree` as the next commit of `branch`, moving the branch only if it is still where
/// it was read (compare-and-swap). Plumbing only: no checkout, no hooks, no other ref touched.
fn commit_tree(repo: &Path, branch: &str, tree: &str, message: &str) -> Result<String, String> {
    let r = format!("refs/heads/{branch}");
    let parent = git_result(repo, &["rev-parse", "--verify", &r])?;
    let sha = git_result(repo, &["commit-tree", tree, "-p", &parent, "-m", message])?;
    git_result(repo, &["update-ref", &r, &sha, &parent])?;
    Ok(sha.chars().take(7).collect())
}

/// Two item ids that make the same branch.
pub fn same_item(a: &str, b: &str) -> bool {
    slug(a).is_ok_and(|x| slug(b).is_ok_and(|y| x == y))
}

impl Worktree {
    pub fn name(handle: &str, item: &str) -> Result<String, String> {
        Ok(format!("{}-{}", slug(handle)?, slug(item)?))
    }

    pub fn branch_for(handle: &str, item: &str) -> Result<String, String> {
        Ok(format!("{}/trio-{}", slug(handle)?, slug(item)?))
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

    /// The worktree at `path`: cut now on a new branch, or the one Trio cut there before. A
    /// branch of that name Trio did not cut, or a folder that is some other checkout, is refused.
    pub fn ensure(repo: &Path, path: PathBuf, handle: &str, item: &str, base: &str) -> Result<Self, String> {
        // Git and the agents' CLIs take the plain form, not Windows' `\\?\` one.
        let path = PathBuf::from(crate::roomid::display(&path));
        // A wake fills {…} in its arguments, and Codex reads the path inside a TOML '…' string.
        let shown = path.display().to_string();
        if shown.contains(['{', '}', '\'']) {
            return Err(format!("{shown}: a worktree path cannot hold {{, }} or '"));
        }
        let wt = Self { path, branch: Self::branch_for(handle, item)? };
        if wt.path.join(".git").exists() {
            let head = git_result(&wt.path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default();
            let same_repo = |p: &Path| git_result(p, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok().and_then(|d| std::fs::canonicalize(d).ok());
            if head != wt.branch || same_repo(&wt.path).is_none() || same_repo(&wt.path) != same_repo(repo) {
                return Err(format!("{shown} is not Trio's worktree of {} on {}", wt.branch, repo.display()));
            }
            return Ok(wt);
        }
        if git_result(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", wt.branch)]).is_ok() {
            return Err(format!("branch {} exists, and Trio only works on branches it cuts: rename or delete it", wt.branch));
        }
        if let Some(parent) = wt.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        git_result(repo, &["worktree", "add", "-b", &wt.branch, &wt.path.to_string_lossy(), base])?;
        Ok(wt)
    }

    /// Freeze everything in the worktree as a tree: (tree, files changed), or None when nothing
    /// changed since its branch's last commit.
    pub fn snapshot(&self) -> Result<Option<(String, usize)>, String> {
        git_result(&self.path, &["add", "-A"])?;
        let files = git_result(&self.path, &["diff", "--cached", "--name-only"])?.lines().count();
        if files == 0 {
            return Ok(None);
        }
        Ok(Some((git_result(&self.path, &["write-tree"])?, files)))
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
    fn names_fold_case_and_odd_characters() {
        assert_eq!(Worktree::name("Codex", "XF1").unwrap(), "codex-xf1");
        assert_eq!(Worktree::branch_for("codex", "#cleanup").unwrap(), "codex/trio-cleanup");
        assert_eq!(Worktree::name("codex", "item 16").unwrap(), "codex-item-16");
        assert_eq!(Worktree::name("codex", "web:XF1").unwrap(), "codex-web-xf1");
        for (h, i) in [("codex", "../"), ("", "XF1"), ("codex", "--"), ("codex", "a..b")] {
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
        assert_eq!(wt.branch, "codex/trio-xf1");
        assert_eq!(wt.snapshot().unwrap(), None, "nothing changed");
        std::fs::write(wt.path.join("a.txt"), "x").unwrap();
        let (tree, files) = wt.snapshot().unwrap().unwrap();
        assert_eq!(files, 1);
        // Edits after the snapshot are not part of what gets committed.
        std::fs::write(wt.path.join("later.txt"), "y").unwrap();
        let gate = Gate { agent: "codex".into(), item: "XF1".into(), tree, files, summary: "add a".into() };
        let sha = gate.commit(&repo).unwrap();
        assert!(!sha.is_empty());
        assert_eq!(g(&["log", "-1", "--format=%s", "codex/trio-xf1"]), "XF1 add a");
        assert_eq!(g(&["ls-tree", "--name-only", "codex/trio-xf1"]), "a.txt", "only what was frozen");
        assert_eq!(g(&["log", "-1", "--format=%s", "main"]), "base", "main is untouched");
        assert_eq!(Worktree::ensure(&repo, at.clone(), "codex", "XF1", "main").unwrap(), wt, "reused");
        // A branch Trio did not cut is never adopted, and another checkout is never taken for its own.
        g(&["branch", "codex/trio-mine"]);
        assert!(Worktree::ensure(&repo, home.join("trio").join("codex-mine"), "codex", "mine", "main").unwrap_err().contains("only works on branches it cuts"));
        assert!(Worktree::ensure(&repo, repo.clone(), "codex", "XF1", "main").is_err(), "the main checkout is not codex's worktree");
        let _ = g(&["worktree", "remove", "--force", &wt.path.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(home);
    }
}
