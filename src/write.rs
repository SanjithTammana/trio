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
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: String,
}

/// A handle or item id as part of a branch and folder name, one-to-one except for case (Windows
/// and macOS fold it, so `XF1` and `xf1` are one item here): letters lowercased, digits and
/// `. - _` kept, a space `+`, `#` `@`, anything else `=<hex>=`.
fn slug(s: &str) -> Result<String, String> {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            'a'..='z' | '0'..='9' | '.' | '-' | '_' => out.push(c),
            'A'..='Z' => out.push(c.to_ascii_lowercase()),
            ' ' => out.push('+'),
            '#' => out.push('@'),
            c => out.push_str(&format!("={:x}=", c as u32)),
        }
    }
    if out.is_empty() || out.len() > 80 || out.starts_with(['-', '.']) || out.ends_with('.') || out.contains("..") || out.ends_with(".lock") {
        return Err(format!("{s}: not usable in a branch name"));
    }
    Ok(out)
}

/// Two item ids that make the same branch.
pub fn same_item(a: &str, b: &str) -> bool {
    slug(a).is_ok_and(|x| slug(b).is_ok_and(|y| x == y))
}

/// A run with write access: what it works on, where, and how its changes are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteRun {
    pub item: String,
    pub wt: Worktree,
    pub mode: Mode,
}

/// Changes an agent made, frozen as a git tree on top of `parent` when the run ended, waiting
/// for your decision. The branch is not stored: it is `Worktree::branch_for(agent, item)` again
/// at commit time, and it must still be Trio's (`owner`) and still at `parent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gate {
    pub agent: String,
    pub item: String,
    pub repo: PathBuf,
    pub parent: String,
    pub tree: String,
    pub files: usize,
    pub summary: String,
}

impl Gate {
    /// One gate per agent and item, named by its branch.
    pub fn name(&self) -> String {
        self.branch().unwrap_or_default()
    }

    /// This change and no other: what it froze, on what.
    pub fn id(&self) -> String {
        format!("{}:{}", self.parent, self.tree)
    }

    pub fn branch(&self) -> Result<String, String> {
        Worktree::branch_for(&self.agent, &self.item)
    }

    /// Commit the frozen tree as the next commit of the agent's branch: the short sha.
    /// Plumbing only (no checkout, no hooks), and the branch moves only from `parent`.
    pub fn commit(&self, owner: &str) -> Result<String, String> {
        let branch = self.branch()?;
        owned(&self.repo, &branch, owner)?;
        let sha = git_result(&self.repo, &["commit-tree", &self.tree, "-p", &self.parent, "-m", &format!("{} {}", self.item, self.summary)])?;
        git_result(&self.repo, &["update-ref", "--no-deref", &format!("refs/heads/{branch}"), &sha, &self.parent])
            .map_err(|_| format!("{branch} moved since this change was made: reject it and ask again"))?;
        Ok(sha.chars().take(7).collect())
    }
}

/// The mark Trio leaves on a branch it cut: `branch.<name>.trio = <room key> <name>` in the
/// repo's config. Git drops it with the branch, and a copy (`git branch -c`) carries the old
/// name in its value, so it does not match.
fn marker(branch: &str) -> String {
    format!("branch.{branch}.trio")
}

fn mark(branch: &str, owner: &str) -> String {
    format!("{owner} {branch}")
}

/// `branch` carries this room's mark.
pub(crate) fn owned(repo: &Path, branch: &str, owner: &str) -> Result<(), String> {
    match git_result(repo, &["config", "--get", &marker(branch)]) {
        Ok(o) if o == mark(branch, owner) => Ok(()),
        _ => Err(format!("{branch} was not cut by Trio for this room, and Trio only works on branches it cuts: rename or delete it")),
    }
}

impl Worktree {
    /// Its folder under the room's worktrees: `<handle>/<item>`, one-to-one like the branch.
    pub fn folder(handle: &str, item: &str) -> Result<PathBuf, String> {
        Ok(Path::new(&slug(handle)?).join(slug(item)?))
    }

    pub fn branch_for(handle: &str, item: &str) -> Result<String, String> {
        Ok(format!("{}/trio-{}", slug(handle)?, slug(item)?))
    }

    /// The room's worktree for `handle` on `item`: under `dir` when the room sets one, else
    /// under Trio's home (`paths::worktree`). Owned by the room's key.
    pub fn for_room(repo: &Path, room: &Path, dir: Option<&Path>, handle: &str, item: &str, base: &str) -> Result<Self, String> {
        let folder = Self::folder(handle, item)?;
        let path = match dir {
            Some(d) => room.join(d).join(&folder),
            None => crate::paths::worktree(room, &folder).ok_or("no home folder for worktrees")?,
        };
        Self::ensure(repo, path, handle, item, base, &crate::paths::room_key(room))
    }

    /// The worktree at `path`: cut now on a new branch marked as `owner`'s, or the one cut
    /// there before. A branch without that mark, or a folder that is some other checkout, is
    /// refused.
    pub fn ensure(repo: &Path, path: PathBuf, handle: &str, item: &str, base: &str, owner: &str) -> Result<Self, String> {
        // Git and the agents' CLIs take the plain form, not Windows' `\\?\` one.
        let path = PathBuf::from(crate::roomid::display(&path));
        let repo = PathBuf::from(crate::roomid::display(repo));
        // A wake fills {…} in its arguments, and Codex reads the path inside a TOML '…' string.
        let shown = path.display().to_string();
        if shown.contains(['{', '}', '\'']) {
            return Err(format!("{shown}: a worktree path cannot hold {{, }} or '"));
        }
        let wt = Self { repo, path, branch: Self::branch_for(handle, item)? };
        let exists = git_result(&wt.repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", wt.branch)]).is_ok();
        if exists {
            owned(&wt.repo, &wt.branch, owner)?;
        }
        if wt.path.join(".git").exists() {
            let common = |p: &Path| git_result(p, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok().and_then(|d| std::fs::canonicalize(d).ok());
            if !exists || wt.head().as_deref() != Ok(wt.branch.as_str()) || common(&wt.path).is_none() || common(&wt.path) != common(&wt.repo) {
                return Err(format!("{shown} is not Trio's worktree of {}", wt.branch));
            }
            return Ok(wt);
        }
        if let Some(parent) = wt.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let p = wt.path.to_string_lossy();
        if exists {
            git_result(&wt.repo, &["worktree", "add", &p, &wt.branch])?;
        } else {
            git_result(&wt.repo, &["worktree", "add", "-b", &wt.branch, &p, base])?;
            git_result(&wt.repo, &["config", &marker(&wt.branch), &mark(&wt.branch, owner)])?;
        }
        Ok(wt)
    }

    fn head(&self) -> Result<String, String> {
        git_result(&self.path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
    }

    /// Freeze everything in the worktree, staged, as a tree on its branch's tip:
    /// (tree, parent, files changed), or None when nothing changed.
    pub fn snapshot(&self) -> Result<Option<(String, String, usize)>, String> {
        if self.head()? != self.branch {
            return Err(format!("the worktree is no longer on {}", self.branch));
        }
        git_result(&self.path, &["add", "-A"])?;
        let files = git_result(&self.path, &["diff", "--cached", "--name-only"])?.lines().count();
        if files == 0 {
            return Ok(None);
        }
        let parent = git_result(&self.path, &["rev-parse", "HEAD"])?;
        Ok(Some((git_result(&self.path, &["write-tree"])?, parent, files)))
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
    fn names_are_one_to_one_but_for_case() {
        assert_eq!(Worktree::folder("Codex", "XF1").unwrap(), Path::new("codex").join("xf1"));
        assert_eq!(Worktree::branch_for("codex", "#cleanup").unwrap(), "codex/trio-@cleanup");
        assert_eq!(Worktree::branch_for("codex", "item 16").unwrap(), "codex/trio-item+16");
        assert_ne!(Worktree::folder("a", "b-c").unwrap(), Worktree::folder("a-b", "c").unwrap());
        let ids = ["#item-16", "item 16", "item-16", "web:XF1", "web-XF1", "web_XF1", "a b", "a+b", "a=2b=", "a@b", "#a"];
        let mut seen = std::collections::HashMap::new();
        for id in ids {
            let s = slug(id).unwrap();
            assert!(seen.insert(s.clone(), id).is_none(), "{id} and {} share {s}", seen[&s]);
        }
        assert!(same_item("XF1", "xf1"));
        for (h, i) in [("codex", "../"), ("", "XF1"), ("codex", "-x"), ("codex", "a..b"), ("codex", "x.lock")] {
            assert!(Worktree::folder(h, i).is_err(), "{h} {i}");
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
        let ensure = |p: &std::path::PathBuf, item: &str| Worktree::ensure(&repo, p.clone(), "codex", item, "main", "room1");
        let wt = ensure(&at, "XF1").unwrap();
        assert_eq!(wt.branch, "codex/trio-xf1");
        assert_eq!(wt.snapshot().unwrap(), None, "nothing changed");
        std::fs::write(wt.path.join("a.txt"), "x").unwrap();
        let (tree, parent, files) = wt.snapshot().unwrap().unwrap();
        assert_eq!(files, 1);
        // Edits after the snapshot are not part of what gets committed.
        std::fs::write(wt.path.join("later.txt"), "y").unwrap();
        let gate = Gate { agent: "codex".into(), item: "XF1".into(), repo: wt.repo.clone(), parent, tree, files, summary: "add a".into() };
        assert!(gate.commit("room2").unwrap_err().contains("not cut by Trio for this room"));
        assert!(!gate.commit("room1").unwrap().is_empty());
        assert_eq!(g(&["log", "-1", "--format=%s", "codex/trio-xf1"]), "XF1 add a");
        assert_eq!(g(&["ls-tree", "--name-only", "codex/trio-xf1"]), "a.txt", "only what was frozen");
        assert_eq!(g(&["log", "-1", "--format=%s", "main"]), "base", "main is untouched");
        assert!(gate.commit("room1").unwrap_err().contains("moved since"), "a gate commits onto the tip it was made on, once");
        assert_eq!(ensure(&at, "XF1").unwrap(), wt, "reused");
        // A branch Trio did not cut is never adopted, with or without a checkout where Trio would cut one.
        g(&["branch", "codex/trio-mine"]);
        assert!(ensure(&home.join("trio").join("codex-mine"), "mine").unwrap_err().contains("only works on branches it cuts"));
        let theirs = home.join("trio").join("codex-theirs");
        g(&["worktree", "add", "-q", "-b", "codex/trio-theirs", &theirs.to_string_lossy(), "main"]);
        assert!(ensure(&theirs, "theirs").is_err(), "a matching checkout is not proof Trio cut it");
        g(&["branch", "-c", "codex/trio-xf1", "codex/trio-copy"]);
        assert!(ensure(&home.join("trio").join("codex-copy"), "copy").is_err(), "a copy does not inherit the mark");
        assert!(ensure(&repo, "XF1").is_err(), "the main checkout is not codex's worktree");
        let _ = g(&["worktree", "remove", "--force", &theirs.to_string_lossy()]);
        let _ = g(&["worktree", "remove", "--force", &wt.path.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(home);
    }
}
