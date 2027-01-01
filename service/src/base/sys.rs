//! The one place Trio starts programs and replaces files: no shell reads what Trio assembled, no
//! two writers share a temporary file, and links and permissions are kept. Clippy refuses these
//! calls anywhere else (clippy.toml).

#![allow(clippy::disallowed_methods)]

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// A program, started directly (no shell): its arguments reach it as given.
#[track_caller]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    crate::base::slow::begins("a program");
    Command::new(program)
}

/// `command`, with no console window on Windows (for background helpers the app starts).
#[track_caller]
pub fn hidden(program: impl AsRef<OsStr>) -> Command {
    crate::base::slow::begins("a program");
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

/// True when `meta` (from `symlink_metadata`) represents a symlink or Windows reparse point.
pub fn is_reparse_meta(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// True when `path` is a symlink or Windows reparse point (does not follow links).
pub fn is_reparse_or_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| is_reparse_meta(&m))
}

/// Replace `path` with `bytes`, all or nothing:
/// - through a temp file no other writer can share (pid, counter and time in its name, created
///   new), flushed to disk before it takes the name;
/// - at the real file when `path` is a symlink (a dotfiles link stays a link);
/// - with the permissions the file had (a private file stays private).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_whole(path, bytes, true)
}

/// The same for a file of the person's own project: a new one is as open as their other files are.
pub fn write_atomic_open(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_whole(path, bytes, false)
}

fn write_whole(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    crate::base::slow::writes("writing a file");
    let target = real_target(path);
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = temp_beside(&target);
    let result = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Ok(meta) = std::fs::metadata(&target) {
            f.set_permissions(meta.permissions())?;
        } else if private {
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

/// Files that `write_atomic` left beside `path` because the computer failed in the middle. Only while nobody writes it.
pub fn clear_left(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().map(|n| n.to_string_lossy().to_string())) else { return };
    let left = |n: &str| {
        let mid = n.strip_prefix(&name).and_then(|n| n.strip_prefix('.')).and_then(|n| n.strip_suffix(".tmp"));
        mid.is_some_and(|m| m.split('.').count() == 3 && m.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
    };
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| left(&f.file_name().to_string_lossy())) {
        let _ = std::fs::remove_file(f.path());
    }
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
    fn only_what_was_left_behind_is_cleared() {
        let d = dir("left");
        let p = d.join("a.txt");
        for f in ["a.txt", "a.txt.tmp", "a.txt.1.2.tmp", "a.txt.1.x.3.tmp", "b.txt.1.2.3.tmp"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        std::fs::write(temp_beside(&p), "half").unwrap();
        clear_left(&p);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 5);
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
}
