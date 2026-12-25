//! A chat's own copy of the project: a Git worktree on a branch Trio cuts. Trio works only on
//! branches that carry its mark.

use crate::git::gitwatch::git_result;
use std::path::{Path, PathBuf};

/// An agent's worktree for one item: branch `<handle>/trio-<item>`, cut from the project's last commit.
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
    if out.is_empty() || out.len() > 80 || out.starts_with(['-', '.']) || out.ends_with('.') || out.contains("..") || out.ends_with(".lock")
    {
        return Err(format!("{s}: not usable in a branch name"));
    }
    Ok(out)
}

/// The mark Trio leaves on a branch it cut: `branch.<name>.trio = <chat> <name>` in the
/// repo's config. Git drops it with the branch, and a copy (`git branch -c`) carries the old
/// name in its value, so it does not match.
fn marker(branch: &str) -> String {
    format!("branch.{branch}.trio")
}

fn mark(branch: &str, owner: &str) -> String {
    format!("{owner} {branch}")
}

/// `branch` carries this chat's mark.
pub(crate) fn owned(repo: &Path, branch: &str, owner: &str) -> Result<(), String> {
    match git_result(repo, &["config", "--get", &marker(branch)]) {
        Ok(o) if o == mark(branch, owner) => Ok(()),
        _ => Err(format!("{branch} was not cut by Trio for this chat, and Trio only works on branches it cuts: rename or delete it")),
    }
}

impl Worktree {
    pub fn branch_for(handle: &str, item: &str) -> Result<String, String> {
        Ok(format!("{}/trio-{}", slug(handle)?, slug(item)?))
    }

    /// The worktree at `path`: cut now on a new branch marked as `owner`'s, or the one cut
    /// there before. A branch without that mark, or a folder that is some other checkout, is
    /// refused.
    pub fn ensure(repo: &Path, path: PathBuf, handle: &str, item: &str, base: &str, owner: &str) -> Result<Self, String> {
        // Git and the agents' CLIs take the plain form, not Windows' `\\?\` one.
        let path = PathBuf::from(crate::base::paths::display(&path));
        let repo = PathBuf::from(crate::base::paths::display(repo));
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
            let common = |p: &Path| {
                git_result(p, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok().and_then(|d| std::fs::canonicalize(d).ok())
            };
            if !exists
                || wt.head().as_deref() != Ok(wt.branch.as_str())
                || common(&wt.path).is_none()
                || common(&wt.path) != common(&wt.repo)
            {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_is_cut_reused_and_never_adopted() {
        let home = std::env::temp_dir().join(format!("trio-wt-{}", std::process::id()));
        let repo = home.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| git_result(&repo, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        g(&["commit", "--allow-empty", "-qm", "base"]);
        let at = home.join("trio").join("team-one");
        let ensure = |p: &Path, item: &str| Worktree::ensure(&repo, p.to_path_buf(), "team", item, "main", "chat1");
        let wt = ensure(&at, "One").unwrap();
        assert_eq!(wt.branch, "team/trio-one");
        assert_eq!(ensure(&at, "One").unwrap(), wt, "reused");
        assert!(Worktree::ensure(&repo, at.clone(), "team", "One", "main", "chat2").is_err(), "another chat's copy");
        // A branch Trio did not cut is never adopted, with or without a checkout.
        g(&["branch", "team/trio-mine"]);
        assert!(ensure(&home.join("trio").join("mine"), "mine").unwrap_err().contains("only works on branches it cuts"));
        g(&["branch", "-c", "team/trio-one", "team/trio-copy"]);
        assert!(ensure(&home.join("trio").join("copy"), "copy").is_err(), "a copy does not inherit the mark");
        assert!(ensure(&repo, "One").is_err(), "the main checkout is not a chat's copy");
        for bad in ["../", "-x", "a..b", "x.lock", ""] {
            assert!(Worktree::branch_for("team", bad).is_err(), "{bad}");
        }
        let _ = g(&["worktree", "remove", "--force", &wt.path.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(home);
    }
}
