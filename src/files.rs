//! Read-only Markdown viewer and git diff inspector for Trio rooms.
//!
//! Strictly bounds directory depth, scanned entries, file count, byte size,
//! and non-symlink ancestry, and disables Git external diff/textconv helpers.

use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[cfg(test)]
const MAX_DEPTH: usize = 4;
#[cfg(test)]
const MAX_LIST_FILES: usize = 200;
#[cfg(test)]
const MAX_SCAN_ENTRIES: usize = 2000;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_DIFF_BYTES: usize = 256 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize)]
pub struct FileView {
    pub path: String,
    pub bytes: usize,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffView {
    pub stat: String,
    pub diff: String,
    pub truncated: bool,
}

fn skip_dir(name: &str) -> bool {
    matches!(name, ".git" | ".trio" | "node_modules" | "target" | "_local" | "dist")
}

fn is_forbidden_component(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    matches!(lower.as_str(), ".git" | ".trio" | ".env") || lower.starts_with(".env.")
}

fn is_viewable_source(path: &Path) -> bool {
    if let Some(name) = path.file_name().and_then(|s| s.to_str())
        && matches!(name, "Dockerfile" | "Makefile" | "LICENSE")
    {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "md" | "rs"
                    | "ts"
                    | "tsx"
                    | "js"
                    | "mjs"
                    | "cjs"
                    | "jsx"
                    | "css"
                    | "html"
                    | "json"
                    | "toml"
                    | "yaml"
                    | "yml"
                    | "py"
                    | "go"
                    | "java"
                    | "c"
                    | "h"
                    | "cpp"
                    | "hpp"
                    | "sh"
                    | "ps1"
                    | "sql"
            )
        })
}

const MAX_SOURCE_DEPTH: usize = 5;
const MAX_SOURCE_FILES: usize = 400;
const MAX_SOURCE_SCAN: usize = 4000;

/// List up to `MAX_SOURCE_FILES` safe text/source files inside `room_root` (depth <= 5, bounded scan).
pub fn list_source_files(room_root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut scanned = 0usize;
    walk_source(room_root, room_root, 0, &mut scanned, &mut out);
    out.sort();
    Ok(out)
}

fn walk_source(
    root: &Path,
    dir: &Path,
    depth: usize,
    scanned: &mut usize,
    out: &mut Vec<String>,
) {
    if depth > MAX_SOURCE_DEPTH || out.len() >= MAX_SOURCE_FILES || *scanned >= MAX_SOURCE_SCAN {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        if *scanned >= MAX_SOURCE_SCAN {
            break;
        }
        *scanned += 1;
        children.push(entry.path());
    }
    children.sort();
    for path in children {
        if out.len() >= MAX_SOURCE_FILES {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_or_symlink(&meta) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if is_forbidden_component(name) {
            continue;
        }
        if meta.is_dir() {
            if !skip_dir(name) {
                walk_source(root, &path, depth + 1, scanned, out);
            }
        } else if meta.is_file()
            && is_viewable_source(&path)
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Read a single relative viewable source file inside `room_root`, rejecting `.trio`/`.git`/`.env*`,
/// symlinks/reparse points, path traversal, and files above `MAX_FILE_BYTES`.
pub fn read_source_file(room_root: &Path, rel: &str) -> Result<FileView, String> {
    if rel.is_empty() || !is_viewable_source(Path::new(rel)) {
        return Err("unsupported or empty file path".into());
    }
    read_checked(room_root, rel)
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    crate::sys::is_reparse_meta(meta)
}

/// List up to `MAX_LIST_FILES` Markdown files inside `room_root` (depth <= 4, bounded scan).
#[cfg(test)]
pub fn list_markdown(room_root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut scanned = 0usize;
    walk_md(room_root, room_root, 0, &mut scanned, &mut out);
    out.sort();
    Ok(out)
}

#[cfg(test)]
fn walk_md(
    root: &Path,
    dir: &Path,
    depth: usize,
    scanned: &mut usize,
    out: &mut Vec<String>,
) {
    if depth > MAX_DEPTH || out.len() >= MAX_LIST_FILES || *scanned >= MAX_SCAN_ENTRIES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        if *scanned >= MAX_SCAN_ENTRIES {
            break;
        }
        *scanned += 1;
        children.push(entry.path());
    }
    children.sort();
    for path in children {
        if out.len() >= MAX_LIST_FILES {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_or_symlink(&meta) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if meta.is_dir() {
            if !skip_dir(name) {
                walk_md(root, &path, depth + 1, scanned, out);
            }
        } else if meta.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn open_regular_nofollow(path: &Path) -> Result<File, String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    opts.open(path).map_err(|e| e.to_string())
}

/// Read a single relative `.md` file inside `room_root`, validating every component,
/// rejecting symlinks/reparse points/FIFOs, and re-verifying containment after open.
#[cfg(test)]
pub fn read_markdown(room_root: &Path, rel: &str) -> Result<FileView, String> {
    if rel.is_empty() || !rel.to_ascii_lowercase().ends_with(".md") {
        return Err("only relative .md files may be viewed".into());
    }
    read_checked(room_root, rel)
}

fn read_checked(room_root: &Path, rel: &str) -> Result<FileView, String> {
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err("path must be relative to the room root".into());
    }
    let root_canon = std::fs::canonicalize(room_root).map_err(|e| e.to_string())?;
    let mut cur = room_root.to_path_buf();
    for comp in p.components() {
        match comp {
            Component::Normal(part) => {
                if part.to_str().is_none_or(is_forbidden_component) {
                    return Err("forbidden path component".into());
                }
                cur.push(part);
            }
            _ => return Err("invalid path component".into()),
        }
        let meta = std::fs::symlink_metadata(&cur).map_err(|e| e.to_string())?;
        if is_reparse_or_symlink(&meta) {
            return Err("symlinks are not allowed".into());
        }
    }
    let f = open_regular_nofollow(&cur)?;
    let canon = std::fs::canonicalize(&cur).map_err(|e| e.to_string())?;
    if !canon.starts_with(&root_canon) {
        return Err("path escapes room root".into());
    }
    let post_meta = std::fs::symlink_metadata(&canon).map_err(|e| e.to_string())?;
    if is_reparse_or_symlink(&post_meta) {
        return Err("symlinks are not allowed".into());
    }
    let fmeta = f.metadata().map_err(|e| e.to_string())?;
    if !fmeta.is_file() {
        return Err("not a regular file".into());
    }
    if fmeta.len() > MAX_FILE_BYTES {
        return Err(format!("file exceeds {MAX_FILE_BYTES} byte limit"));
    }
    let mut content = String::new();
    f.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut content)
        .map_err(|e| e.to_string())?;
    if content.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("file exceeds {MAX_FILE_BYTES} byte limit"));
    }
    Ok(FileView {
        path: rel.to_string(),
        bytes: content.len(),
        content,
    })
}

/// Inspect `git diff --stat -p` scoped strictly to `room_root` with external diff/textconv disabled.
pub fn git_diff(room_root: &Path) -> Result<DiffView, String> {
    let git = crate::tools::find_in_path("git")
        .ok_or_else(|| "git not found on PATH".to_string())?;
    let mut cmd = crate::sys::safe_git_command(&git, room_root);
    cmd.args([
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--relative",
        "--stat",
        "-p",
        "--",
        ".",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_h = std::thread::spawn(move || {
        let Some(r) = stdout else { return Vec::new() };
        let mut buf = Vec::new();
        let _ = r.take((MAX_DIFF_BYTES + 1) as u64).read_to_end(&mut buf);
        buf
    });
    let err_h = std::thread::spawn(move || {
        let Some(r) = stderr else { return Vec::new() };
        let mut buf = Vec::new();
        let _ = r.take(16 * 1024).read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + GIT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git diff timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => break Err(e.to_string()),
        }
    }?;

    let mut raw = out_h.join().unwrap_or_default();
    let _err = err_h.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("git diff exited with {status}"));
    }
    let truncated = raw.len() > MAX_DIFF_BYTES;
    if truncated {
        raw.truncate(MAX_DIFF_BYTES);
    }
    let full = String::from_utf8_lossy(&raw).into_owned();
    let (stat, diff) = match full.find("\ndiff --git ") {
        Some(idx) => (full[..idx].trim_end().to_string(), full[idx + 1..].to_string()),
        None if full.starts_with("diff --git ") => (String::new(), full),
        None => (full.trim_end().to_string(), String::new()),
    };
    Ok(DiffView { stat, diff, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_and_read_markdown_blocks_traversal_and_non_md() {
        let dir = std::env::temp_dir().join(format!("trio-files-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("room");
        std::fs::create_dir_all(root.join("docs")).expect("mkdir docs");
        std::fs::write(root.join("README.md"), "# Hello\n").expect("write readme");
        std::fs::write(root.join("docs").join("guide.md"), "# Guide\n").expect("write guide");
        std::fs::write(dir.join("secret.md"), "SECRET\n").expect("write outside");
        std::fs::write(root.join("secret.txt"), "TEXT\n").expect("write txt");

        let list = list_markdown(&root).expect("list");
        assert_eq!(list, vec!["README.md", "docs/guide.md"]);

        let view = read_markdown(&root, "docs/guide.md").expect("read guide");
        assert_eq!(view.content, "# Guide\n");

        assert!(read_markdown(&root, "../secret.md").is_err());
        assert!(read_markdown(&root, "secret.txt").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_and_read_source_blocks_trio_env_and_traversal() {
        let dir = std::env::temp_dir().join(format!("trio-source-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("room");
        std::fs::create_dir_all(root.join("src")).expect("mkdir src");
        std::fs::create_dir_all(root.join(".trio")).expect("mkdir .trio");
        std::fs::write(root.join("src").join("main.rs"), "fn main() {}\n").expect("write rs");
        std::fs::write(root.join("README.md"), "# Trio\n").expect("write md");
        std::fs::write(root.join(".trio").join("room.toml"), "secret = true\n").expect("write room.toml");
        std::fs::write(root.join(".env"), "KEY=123\n").expect("write .env");
        std::fs::write(root.join(".env.local"), "KEY=456\n").expect("write .env.local");
        std::fs::write(dir.join("outside.rs"), "fn bad() {}\n").expect("write outside");

        let list = list_source_files(&root).expect("list");
        assert_eq!(list, vec!["README.md", "src/main.rs"]);
        assert_eq!(read_source_file(&root, "src/main.rs").unwrap().content, "fn main() {}\n");
        assert!(read_source_file(&root, ".trio/room.toml").is_err());
        assert!(read_source_file(&root, ".env").is_err());
        assert!(read_source_file(&root, ".env.local").is_err());
        assert!(read_source_file(&root, "../outside.rs").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
