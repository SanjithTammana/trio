//! Git worktree snapshots and safe restores for room rewind.
//!
//! Snapshots use a temporary `GIT_INDEX_FILE` so the worktree's real index, `HEAD`, and stash
//! are never touched. Snapshot commits live under `refs/trio/<room>/<tag>`.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// A git snapshot of a worktree at a point in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snap {
    pub git_ref: String,
    pub commit: String,
    pub head: String,
    pub tree: String,
}

struct TempIndex(PathBuf);

impl TempIndex {
    fn new() -> Self {
        let p = crate::sys::temp_beside(&std::env::temp_dir().join("trio-snap-index"));
        let _ = std::fs::remove_file(&p);
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Run `git -C <dir> <args...>` with a sanitized git environment and extra environment
/// variables, returning trimmed stdout or git's error message.
pub fn git_env(dir: &Path, args: &[&str], envs: &[(&str, &OsStr)]) -> Result<String, String> {
    let mut cmd = crate::sys::command("git");
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR"] {
        cmd.env_remove(var);
    }
    cmd.arg("-C").arg(dir).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(crate::model::clip(&String::from_utf8_lossy(&out.stderr).split_whitespace().collect::<Vec<_>>().join(" "), 200))
    }
}

/// Sanitize a ref segment so `refs/trio/<room>/<tag>` is always a valid git ref component.
pub fn safe_ref_part(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(80));
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
        } else {
            out.push('-');
        }
    }
    while out.contains("..") {
        out = out.replace("..", ".");
    }
    let trimmed = out.trim_matches(['.', '-']);
    let mut part: String = trimmed.chars().take(80).collect();
    while part.ends_with(".lock") {
        part.truncate(part.len() - 5);
    }
    let part = part.trim_matches(['.', '-']).to_string();
    if part.is_empty() { "snap".into() } else { part }
}

/// Compute `(head_sha, working_tree_sha)` of `wt_path` including untracked files, using a
/// temporary `GIT_INDEX_FILE` so the worktree's real index, `HEAD`, and stash are untouched.
pub fn worktree_tree(wt_path: &Path) -> Result<(String, String), String> {
    let head = git_env(wt_path, &["rev-parse", "HEAD"], &[])?;
    let idx = TempIndex::new();
    let envs = [("GIT_INDEX_FILE", idx.path().as_os_str())];
    git_env(wt_path, &["add", "-A"], &envs)?;
    let tree = git_env(wt_path, &["write-tree"], &envs)?;
    Ok((head, tree))
}

/// Fingerprint `(head_sha, working_tree_sha, real_index_tree_sha)` so staged-only edits are also
/// detected by the dirty check before `reset --hard` overwrites the index.
pub fn worktree_fingerprint(wt_path: &Path) -> Result<(String, String, String), String> {
    let (head, tree) = worktree_tree(wt_path)?;
    let index_tree = git_env(wt_path, &["write-tree"], &[])?;
    Ok((head, tree, index_tree))
}

/// Snapshot `wt_path` (tracked + untracked) into `refs/trio/<room_key>/<tag>` in `repo`.
pub fn snapshot_worktree(wt_path: &Path, repo: &Path, room_key: &str, tag: &str, message: &str) -> Result<Snap, String> {
    let (head, tree) = worktree_tree(wt_path)?;
    let commit = git_env(
        repo,
        &["-c", "user.name=Trio", "-c", "user.email=trio@local", "-c", "commit.gpgsign=false", "commit-tree", &tree, "-p", &head, "-m", message],
        &[],
    )?;
    let git_ref = format!("refs/trio/{}/{}", safe_ref_part(room_key), safe_ref_part(tag));
    git_env(repo, &["update-ref", &git_ref, &commit], &[])?;
    Ok(Snap { git_ref, commit, head, tree })
}

/// Verify `wt_path` is a Trio-owned worktree of `repo` on `branch` and `target_ref` resolves.
pub fn preflight_restore(wt_path: &Path, repo: &Path, branch: &str, owner: &str, target_ref: &str) -> Result<(), String> {
    verify_trio_worktree(wt_path, repo, branch, owner)?;
    git_env(repo, &["rev-parse", "--verify", "--quiet", &format!("{target_ref}^{{commit}}")], &[])
        .map_err(|_| format!("snapshot ref {target_ref} is missing"))?;
    Ok(())
}

fn verify_trio_worktree(wt_path: &Path, repo: &Path, branch: &str, owner: &str) -> Result<(), String> {
    crate::write::owned(repo, branch, owner)?;
    if !wt_path.join(".git").exists() {
        return Err(format!("{} is not a Trio worktree", wt_path.display()));
    }
    let toplevel = git_env(wt_path, &["rev-parse", "--show-toplevel"], &[])?;
    let wt_canon = std::fs::canonicalize(wt_path).map_err(|e| e.to_string())?;
    let top_canon = std::fs::canonicalize(&toplevel).map_err(|e| e.to_string())?;
    if wt_canon != top_canon {
        return Err(format!("{} is not the git worktree root ({})", wt_path.display(), toplevel));
    }
    let head = git_env(wt_path, &["symbolic-ref", "--quiet", "--short", "HEAD"], &[])?;
    if head != branch {
        return Err(format!("worktree is on {head}, expected {branch}"));
    }
    let common = |p: &Path| git_env(p, &["rev-parse", "--path-format=absolute", "--git-common-dir"], &[]).ok().and_then(|d| std::fs::canonicalize(d).ok());
    let wt_common = common(wt_path);
    let repo_common = common(repo);
    if wt_common.is_none() || wt_common != repo_common {
        return Err(format!("{} does not belong to {}", wt_path.display(), repo.display()));
    }
    Ok(())
}

fn safe_rel_path(raw: &str) -> Option<PathBuf> {
    let p = Path::new(raw);
    if p.as_os_str().is_empty() || p.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(seg) => clean.push(seg),
            _ => return None,
        }
    }
    (!clean.as_os_str().is_empty()).then_some(clean)
}

/// Restore `wt_path` to the parent commit and tree of the verified snapshot commit `target_ref`.
pub fn restore_worktree(wt_path: &Path, repo: &Path, branch: &str, owner: &str, target_ref: &str) -> Result<(), String> {
    preflight_restore(wt_path, repo, branch, owner, target_ref)?;
    let snap_commit = git_env(repo, &["rev-parse", "--verify", "--quiet", &format!("{target_ref}^{{commit}}")], &[])?;
    let target_head = git_env(repo, &["rev-parse", "--verify", "--quiet", &format!("{snap_commit}^")], &[])?;
    let target_tree = git_env(repo, &["rev-parse", "--verify", "--quiet", &format!("{snap_commit}^{{tree}}")], &[])?;

    git_env(wt_path, &["reset", "--hard", &target_head], &[])?;
    git_env(wt_path, &["clean", "-fd"], &[])?;

    let head_tree = git_env(wt_path, &["rev-parse", "HEAD^{tree}"], &[])?;
    if head_tree != target_tree {
        // Remove tracked files that were absent in `target_tree` before checking out `target_tree`.
        let mut cmd = crate::sys::command("git");
        for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR"] {
            cmd.env_remove(var);
        }
        let out = cmd
            .arg("-C")
            .arg(wt_path)
            .args(["diff-tree", "-r", "--name-only", "--diff-filter=D", "-z", &head_tree, &target_tree])
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !out.status.success() {
            return Err(crate::model::clip(&String::from_utf8_lossy(&out.stderr), 200));
        }
        for chunk in out.stdout.split(|&b| b == 0) {
            if chunk.is_empty() {
                continue;
            }
            let raw = std::str::from_utf8(chunk).map_err(|_| "non-utf8 path in snapshot diff")?;
            let rel = safe_rel_path(raw).ok_or_else(|| format!("unsafe path in snapshot diff: {raw}"))?;
            let full = wt_path.join(&rel);
            if full.symlink_metadata().is_ok() {
                std::fs::remove_file(&full).map_err(|e| format!("could not remove {}: {e}", rel.display()))?;
            }
        }
        let idx = TempIndex::new();
        let envs = [("GIT_INDEX_FILE", idx.path().as_os_str())];
        git_env(wt_path, &["read-tree", &target_tree], &envs)?;
        git_env(wt_path, &["checkout-index", "-a", "-f"], &envs)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gitwatch::git_result;
    use crate::write::Worktree;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let d = std::env::temp_dir().join(format!("trio-rewind-{tag}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn init_repo(dir: &Path) {
        let g = |args: &[&str]| git_result(dir, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        g(&["config", "commit.gpgsign", "false"]);
        g(&["config", "core.autocrlf", "false"]);
        std::fs::write(dir.join("tracked.txt"), "v1\n").unwrap();
        std::fs::write(dir.join("to_delete.txt"), "bye\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "base"]);
    }

    #[test]
    fn snapshot_captures_tracked_and_untracked_without_touching_index_head_or_stash() {
        let tmp = TempDir::new("snap");
        let repo = tmp.0.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);

        let wt = Worktree::ensure(&repo, tmp.0.join("wt"), "claude", "XF1", "main", "room1").unwrap();
        std::fs::write(wt.path.join("tracked.txt"), "staged\n").unwrap();
        git_result(&wt.path, &["add", "tracked.txt"]).unwrap();
        std::fs::write(wt.path.join("tracked.txt"), "unstaged\n").unwrap();
        std::fs::write(wt.path.join("untracked.txt"), "u1\n").unwrap();

        let head_before = git_result(&wt.path, &["rev-parse", "HEAD"]).unwrap();
        let staged_before = git_result(&wt.path, &["diff", "--cached", "--name-only"]).unwrap();
        let stash_before = git_result(&wt.path, &["stash", "list"]).unwrap();

        let snap = snapshot_worktree(&wt.path, &repo, "room1", "pre-1", "before run").unwrap();

        assert_eq!(git_result(&wt.path, &["rev-parse", "HEAD"]).unwrap(), head_before);
        assert_eq!(git_result(&wt.path, &["diff", "--cached", "--name-only"]).unwrap(), staged_before);
        assert_eq!(git_result(&wt.path, &["stash", "list"]).unwrap(), stash_before);
        assert_eq!(git_result(&repo, &["show", &format!("{}:tracked.txt", snap.commit)]).unwrap(), "unstaged");
        assert_eq!(git_result(&repo, &["show", &format!("{}:untracked.txt", snap.commit)]).unwrap(), "u1");
    }

    #[test]
    fn restore_reverts_commits_edits_untracked_and_deleted_files() {
        let tmp = TempDir::new("restore");
        let repo = tmp.0.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);

        let wt = Worktree::ensure(&repo, tmp.0.join("wt"), "claude", "XF2", "main", "room1").unwrap();
        std::fs::write(wt.path.join("tracked.txt"), "pre-edit\n").unwrap();
        std::fs::write(wt.path.join("pre_untracked.txt"), "keep-me\n").unwrap();
        std::fs::remove_file(wt.path.join("to_delete.txt")).unwrap();

        let snap = snapshot_worktree(&wt.path, &repo, "room1", "pre-2", "before run").unwrap();

        // Make later changes and a later commit.
        std::fs::write(wt.path.join("tracked.txt"), "post-edit\n").unwrap();
        std::fs::write(wt.path.join("post_untracked.txt"), "remove-me\n").unwrap();
        std::fs::write(wt.path.join("to_delete.txt"), "recreated\n").unwrap();
        git_result(&wt.path, &["add", "tracked.txt", "to_delete.txt"]).unwrap();
        git_result(&wt.path, &["commit", "-qm", "later commit"]).unwrap();
        assert_ne!(git_result(&wt.path, &["rev-parse", "HEAD"]).unwrap(), snap.head);

        restore_worktree(&wt.path, &repo, &wt.branch, "room1", &snap.git_ref).unwrap();

        assert_eq!(git_result(&wt.path, &["rev-parse", "HEAD"]).unwrap(), snap.head);
        assert_eq!(std::fs::read_to_string(wt.path.join("tracked.txt")).unwrap(), "pre-edit\n");
        assert_eq!(std::fs::read_to_string(wt.path.join("pre_untracked.txt")).unwrap(), "keep-me\n");
        assert!(!wt.path.join("post_untracked.txt").exists());
        assert!(!wt.path.join("to_delete.txt").exists());
    }

    #[test]
    fn restore_refuses_branch_not_owned_by_room() {
        let tmp = TempDir::new("unowned");
        let repo = tmp.0.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);

        let wt = Worktree::ensure(&repo, tmp.0.join("wt"), "claude", "XF3", "main", "room1").unwrap();
        let snap = snapshot_worktree(&wt.path, &repo, "room1", "pre-3", "before run").unwrap();

        let err = restore_worktree(&wt.path, &repo, &wt.branch, "other-room", &snap.git_ref).unwrap_err();
        assert!(err.contains("not cut by Trio"));
    }
}
