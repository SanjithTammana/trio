//! Git, asked directly.

use std::path::Path;

/// As `git`, with git's own error text when it fails.
pub fn git_result(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = crate::base::sys::command("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(crate::base::text::clip(&String::from_utf8_lossy(&out.stderr).split_whitespace().collect::<Vec<_>>().join(" "), 200))
    }
}
