//! Claude Code's status line and Trio: the status line is the only documented source of an
//! account's 5-hour and weekly windows, so `trio statusline` copies them for rooms to read.
//!
//! Trio never edits Claude Code's settings itself. Doing that safely needs a lock only Claude Code
//! holds (it may save the same file at the same moment), and the file can hold secrets. Instead
//! `trio statusline setup` (and the app's button) gives one line to paste into Claude Code's
//! `/statusline`, and Claude Code makes the change, keeping any status line already there by
//! running it after `--`.

use std::path::{Path, PathBuf};

/// Set while a kept status line runs, so a line that itself calls `trio statusline` cannot run
/// Trio again (and again) on every refresh.
const CHAINED_ENV: &str = "TRIO_STATUSLINE_CHAINED";

/// The command for `exe`, read the same by every shell Claude Code may use (Git Bash, PowerShell,
/// sh): an unquoted path of plain characters, else `trio` when that is this program on PATH.
pub fn command_for(exe: &Path, on_path: Option<&Path>) -> Option<String> {
    let path = exe.display().to_string().replace('\\', "/");
    let plain = !path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-:".contains(c));
    if plain {
        return Some(format!("{path} statusline"));
    }
    // Spaces or other characters need quoting, which the shells disagree on.
    on_path.filter(|p| same_file(p, exe)).map(|_| "trio statusline".to_string())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// What to paste into Claude Code: a `/statusline` request it carries out itself.
pub fn setup_line(command: &str) -> String {
    format!(
        "/statusline Set my status line command to `{command}`. If I already have a status line command, keep it: \
         append ` -- ` and my current command after it, so mine still shows."
    )
}

/// Run a kept status line (given after `--`) on `input` in the shell Claude Code uses, and return
/// what it printed. None when already inside one (no Trio from Trio).
pub fn run_chained(line: &str, input: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    if std::env::var_os(CHAINED_ENV).is_some() {
        return None;
    }
    let mut c = crate::sys::user_shell_line(line);
    c.env(CHAINED_ENV, "1").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = c.spawn().ok()?;
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(input);
    }
    child.wait_with_output().ok().map(|o| o.stdout)
}

/// The `trio` that PATH finds, if any.
fn trio_on_path() -> Option<PathBuf> {
    let name = if cfg!(windows) { "trio.exe" } else { "trio" };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

/// `trio statusline setup`: print the line to paste into Claude Code.
pub fn cmd_setup() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let command = command_for(&exe, trio_on_path().as_deref())
        .ok_or_else(|| format!("{} has characters shells read differently; put its folder on PATH and run this again", exe.display()))?;
    println!("Paste this into Claude Code (it edits its own settings and keeps your status line):\n\n{}", setup_line(&command));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_one_every_shell_reads_the_same() {
        assert_eq!(command_for(Path::new(r"C:\Users\me\.trio\bin\trio.exe"), None).as_deref(), Some("C:/Users/me/.trio/bin/trio.exe statusline"));
        // Spaces or $ need quoting, which Git Bash and PowerShell disagree on: refused, unless
        // the same program is on PATH.
        assert_eq!(command_for(Path::new("C:/Program Files/Trio/trio.exe"), None), None);
        assert_eq!(command_for(Path::new("/home/a$b/trio"), None), None);
        let line = setup_line("trio statusline");
        assert!(line.starts_with("/statusline ") && line.contains("`trio statusline`") && line.contains(" -- "));
    }

    #[test]
    fn a_kept_line_never_runs_trio_from_trio() {
        // SAFETY: the only test that touches CHAINED_ENV.
        unsafe { std::env::set_var(CHAINED_ENV, "1") };
        assert!(run_chained("echo hi", b"{}").is_none());
        unsafe { std::env::remove_var(CHAINED_ENV) };
        let out = run_chained("echo hi", b"{}").expect("ran");
        assert!(String::from_utf8_lossy(&out).contains("hi"));
    }
}
