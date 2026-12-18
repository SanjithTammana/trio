//! The one place Trio starts programs and replaces files. Compiled into the server and the
//! native app (`#[path]`), and enforced by `tests/guards.rs`: `Command::new`, a shell (`cmd /C`,
//! `sh -c`) and `fs::rename` appear nowhere else outside tests.
//!
//! Why one place: every review of Trio found the same two kinds of bug in hand-written copies of
//! these. Programs started through a shell, or with text that a shell would re-read; and files
//! replaced through a fixed temp name (two writers corrupt each other), through a symlink
//! (replacing the link with a file), or with the default permissions (a private file made
//! readable). Here each is done once, correctly, and tested.

#![allow(dead_code)] // Each crate uses part of it.
#![allow(clippy::disallowed_methods)] // The one place these are allowed (clippy.toml).

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

/// A program, started directly (no shell): its arguments reach it as given.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

/// `command`, with no console window on Windows (for background helpers the app starts).
pub fn hidden(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// A command line the user wrote for their shell (a status line they already had): run by the
/// shell it was written for, on purpose. Never pass text Trio assembled from anything else.
/// On Windows that is the shell Claude Code runs status lines in: Git Bash when installed
/// (`CLAUDE_CODE_GIT_BASH_PATH`, else beside `git`), otherwise PowerShell.
pub fn user_shell_line(line: &str) -> Command {
    #[cfg(windows)]
    {
        match git_bash() {
            Some(bash) => {
                let mut c = hidden(bash);
                c.args(["-c", line]);
                c
            }
            None => {
                let mut c = hidden("powershell");
                c.args(["-NoProfile", "-NonInteractive", "-Command", line]);
                c
            }
        }
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.args(["-c", line]);
        c
    }
}

/// Git for Windows' bash: `CLAUDE_CODE_GIT_BASH_PATH`, else `<git>\..\..\bin\bash.exe` for the
/// `git.exe` on PATH (its `cmd` folder), never the WSL `bash.exe` in System32.
#[cfg(windows)]
fn git_bash() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let git = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("git.exe")).find(|p| p.is_file())?;
    let root = git.parent()?.parent()?;
    [root.join("bin").join("bash.exe"), root.join("usr").join("bin").join("bash.exe")].into_iter().find(|p| p.is_file())
}

/// Open a web address in the default browser, without a shell reading it (an `&` in a URL
/// would end a `cmd /C start` command and run what follows).
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) || url.chars().any(|c| c.is_control()) {
        return Err(std::io::Error::other("only http(s) addresses are opened"));
    }
    #[cfg(windows)]
    let mut c = {
        // rundll32 takes the address as one argument; no shell parses it.
        let mut c = hidden("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut c = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut c = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    c.spawn().map(|_| ())
}

/// True when `meta` (from `symlink_metadata`) represents a symlink or Windows reparse point.
pub fn is_reparse_meta(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// True when `path` is a symlink or Windows reparse point (does not follow links).
pub fn is_reparse_or_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| is_reparse_meta(&m))
}

/// Bounded recursive scan returning any symlinks or Windows reparse points inside `root`.
/// Fails closed (`Err`) if `root` itself is linked, any directory/metadata read fails,
/// or `max_entries` is reached before completing the walk. Never follows links.
pub fn has_reparse_points(root: &Path, max_entries: usize) -> std::io::Result<Vec<PathBuf>> {
    let root_meta = std::fs::symlink_metadata(root)?;
    if is_reparse_meta(&root_meta) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "worktree root itself is a symlink or reparse point",
        ));
    }
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut scanned = 0usize;
    while let Some(dir) = stack.pop() {
        let rd = std::fs::read_dir(&dir)?;
        for entry_res in rd {
            let entry = entry_res?;
            if scanned >= max_entries {
                return Err(std::io::Error::other(
                    "reparse scan cap reached before completing walk",
                ));
            }
            scanned += 1;
            let p = entry.path();
            let meta = std::fs::symlink_metadata(&p)?;
            if is_reparse_meta(&meta) {
                found.push(p);
            } else if meta.file_type().is_dir() {
                stack.push(p);
            }
        }
    }
    Ok(found)
}

/// A `git` command scoped to `repo` with ambient Git/config/diff overrides scrubbed and
/// `core.fsmonitor`, `diff.external`, and `diff.autoRefreshIndex` disabled.
pub fn safe_git_command(git_program: impl AsRef<OsStr>, repo: &Path) -> Command {
    let mut cmd = command(git_program);
    for var in [
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_SYSTEM",
        "GIT_EXTERNAL_DIFF",
        "GIT_DIFF_OPTS",
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        cmd.env_remove(var);
    }
    cmd.args([
        "-c",
        "core.fsmonitor=false",
        "-c",
        "diff.external=",
        "-c",
        "diff.autoRefreshIndex=false",
    ])
    .current_dir(repo)
    .stdin(Stdio::null());
    cmd
}

/// Read a regular, non-symlink/non-reparse UTF-8 file up to `max_bytes`.
/// Reads up to `max_bytes + 1` bytes so concurrent growth past the cap fails loudly.
pub fn read_file_bounded(path: &Path, max_bytes: u64) -> std::io::Result<String> {
    let meta = std::fs::symlink_metadata(path)?;
    if is_reparse_meta(&meta) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing to read symlink or reparse point",
        ));
    }
    if !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    if meta.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "file exceeds size bound",
        ));
    }
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    f.take(max_bytes.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "file grew past size bound while reading",
        ));
    }
    String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Atomically write `bytes` to `path`, refusing to follow any symlink/reparse point at `path`.
pub fn write_atomic_nofollow(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if is_reparse_or_symlink(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing to write through symlink or reparse point",
        ));
    }
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = temp_beside(path);
    let result = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Remove a directory link (junction on Windows, symlink on Unix) WITHOUT traversing its target.
pub fn unlink_dir_link(path: &Path) -> Result<(), String> {
    if !is_reparse_or_symlink(path) {
        return Ok(());
    }
    #[cfg(windows)]
    {
        // On Windows, RemoveDirectoryW (`remove_dir`) removes NTFS junctions and directory
        // symlinks without deleting target contents.
        std::fs::remove_dir(path)
            .or_else(|_| std::fs::remove_file(path))
            .map_err(|e| format!("failed to unlink {}: {e}", path.display()))
    }
    #[cfg(not(windows))]
    {
        std::fs::remove_file(path)
            .or_else(|_| std::fs::remove_dir(path))
            .map_err(|e| format!("failed to unlink {}: {e}", path.display()))
    }
}

/// Create a zero-copy directory link from `link` -> `target`.
/// Uses NTFS junctions on Windows via PowerShell env vars so paths never pass through
/// shell metacharacter expansion (`&`, `%`, quotes, or `cmd.exe` AutoRun).
pub fn create_dir_link(target: &Path, link: &Path) -> Result<(), String> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        let mut cmd = hidden("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "New-Item -ItemType Junction -Path $env:TRIO_LINK_DST -Target $env:TRIO_LINK_SRC -ErrorAction Stop | Out-Null",
        ])
        .env("TRIO_LINK_DST", link)
        .env("TRIO_LINK_SRC", target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
        let out = cmd.output().map_err(|e| format!("junction create failed: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "junction create failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
            .map_err(|e| format!("symlink {} -> {} failed: {e}", link.display(), target.display()))
    }
}

/// Replace `path` with `bytes`, all or nothing:
/// - through a temp file no other writer can share (pid, counter and time in its name, created
///   new), flushed to disk before it takes the name;
/// - at the real file when `path` is a symlink (a dotfiles link stays a link);
/// - with the permissions the file had (a private file stays private).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let target = real_target(path);
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = temp_beside(&target);
    let result = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Ok(meta) = std::fs::metadata(&target) {
            f.set_permissions(meta.permissions())?;
        } else {
            private_by_default(&f)?;
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Give a finished temp file (one written in pieces, e.g. a download) its final name.
pub fn replace(tmp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp, path)
}

/// Move a file out of the way (a running binary that cannot be overwritten).
pub fn move_aside(path: &Path, aside: &Path) -> std::io::Result<()> {
    std::fs::rename(path, aside)
}

/// A name beside `path` that no other writer, in this process or another, will pick.
pub fn temp_beside(path: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.{}.{nanos}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    path.with_file_name(name)
}

/// The file a symlink points to (followed to the end), else `path` itself.
fn real_target(path: &Path) -> PathBuf {
    let mut p = path.to_path_buf();
    for _ in 0..16 {
        match std::fs::read_link(&p) {
            Ok(next) => p = if next.is_absolute() { next } else { p.parent().unwrap_or(Path::new(".")).join(next) },
            Err(_) => break,
        }
    }
    p
}

#[cfg(unix)]
fn private_by_default(f: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn private_by_default(_: &std::fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod sys_tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trio-sys-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writers_never_share_a_temp_file() {
        let d = dir("race");
        let p = d.join("state.json");
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        write_atomic(&p, format!("{{\"writer\":{i},\"pad\":\"{}\"}}", "x".repeat(4000)).as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).expect("whole, never torn");
        assert!(v["writer"].is_u64());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temp files left behind");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn temp_names_differ_even_within_one_process() {
        let p = Path::new("x.json");
        assert_ne!(temp_beside(p), temp_beside(p));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_stays_a_link_and_a_private_file_stays_private() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let d = dir("link");
        let real = d.join("real.json");
        std::fs::write(&real, "{}").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = d.join("settings.json");
        symlink(&real, &link).unwrap();
        write_atomic(&link, b"{\"a\":1}").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{\"a\":1}");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_web_addresses_are_opened() {
        assert!(open_url("file:///etc/passwd").is_err());
        assert!(open_url("https://a.example/\r\nx").is_err());
    }

    #[test]
    fn read_file_bounded_checks_size_and_regular_file() {
        let d = dir("bounded");
        let p = d.join("small.txt");
        std::fs::write(&p, "hello").unwrap();
        assert_eq!(read_file_bounded(&p, 16).unwrap(), "hello");
        assert!(read_file_bounded(&p, 3).is_err());
        assert!(read_file_bounded(&d, 64).is_err());
        assert!(!is_reparse_or_symlink(&p));
        assert!(has_reparse_points(&d, 100).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn has_reparse_points_detects_symlink() {
        use std::os::unix::fs::symlink;
        let d = dir("reparse");
        let real = d.join("real.txt");
        std::fs::write(&real, "x").unwrap();
        let link = d.join("link.txt");
        symlink(&real, &link).unwrap();
        assert!(is_reparse_or_symlink(&link));
        let found = has_reparse_points(&d, 100).unwrap();
        assert_eq!(found, vec![link]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
