//! Files you attach to a message (any file: images, archives, documents, data).
//!
//! The window sends the path; the service copies the file into `<project>/.trio/files/` under a
//! timestamped, sanitized name and the message carries a line with the file's absolute path, so
//! an agent reads it with its own tools (Claude Code and Codex both open images and text by path).
//! The folder holds a `.gitignore` of `*`: an attachment is never committed by accident.

use std::io::Write;
use std::path::{Path, PathBuf};
/// The folder under `.trio` that holds the attachments.
pub const DIR: &str = "files";

/// What was saved, for the message line.
#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub kind: &'static str,
    pub bytes: usize,
}

impl Saved {
    /// The line a message carries: what it is, how big, and where.
    pub fn line(&self) -> String {
        format!("Attached {} ({}): {}", self.kind, size(self.bytes), crate::base::paths::display(&self.path))
    }
}

fn ext(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// A word for what the file is, from its extension.
pub fn kind_of(name: &str) -> &'static str {
    match ext(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "svg" => "image",
        "zip" | "tar" | "gz" | "tgz" | "7z" | "rar" | "xz" | "bz2" => "archive",
        "pdf" | "docx" | "doc" | "xlsx" | "xlsm" | "xls" | "pptx" | "ppt" | "epub" | "html" | "htm" => "document",
        "csv" | "tsv" | "json" | "jsonl" | "parquet" | "npy" | "npz" => "data",
        "mp3" | "wav" | "m4a" | "flac" | "ogg" => "audio",
        "mp4" | "mov" | "mkv" | "webm" | "avi" => "video",
        _ => "file",
    }
}

/// A file name safe on every platform: letters, digits, `.`, `-` and `_`; no leading dot, no
/// path, at most 80 characters (the extension kept).
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String =
        base.chars().take(NAME_MAX).map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    let mut out = cleaned.trim_start_matches('.').to_string();
    if out.chars().count() > 80 {
        let e = ext(&out);
        let keep = 80 - e.len().min(16) - 1;
        let stem: String = out.chars().take(keep).collect();
        out = if e.is_empty() || e.len() > 16 { stem } else { format!("{stem}.{e}") };
    }
    if out.trim_matches(['.', '_']).is_empty() {
        out = "file".into();
    }
    out
}

fn size(n: usize) -> String {
    match n {
        n if n < 1024 => format!("{n} B"),
        n if n < 1024 * 1024 => format!("{} KB", n.div_ceil(1024)),
        n => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
    }
}

/// The longest file name accepted, before it is cleaned.
pub const NAME_MAX: usize = 255;

/// A file being received: created under its final name, filled by the caller.
pub struct Incoming {
    pub path: PathBuf,
    pub file: std::fs::File,
}

/// Refuse a folder that is a link: a symlink or junction would send attachments outside the project.
fn plain_dir(dir: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    #[cfg(windows)]
    let linked = {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT: symlinks and junctions
    };
    #[cfg(not(windows))]
    let linked = m.file_type().is_symlink();
    if linked || !m.is_dir() {
        return Err(format!("{} is a link or not a folder: attachments stay inside the project", dir.display()));
    }
    Ok(())
}

/// Start receiving `name` into the project at `root` (an already canonical path).
pub fn begin(root: &Path, name: &str) -> Result<Incoming, String> {
    if name.chars().count() > NAME_MAX {
        return Err(format!("the file name is over {NAME_MAX} characters"));
    }
    let trio = root.join(".trio");
    plain_dir(&trio)?;
    let dir = trio.join(DIR);
    if std::fs::symlink_metadata(&dir).is_err() {
        std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    plain_dir(&dir)?;
    let ignore = dir.join(".gitignore");
    if std::fs::symlink_metadata(&ignore).is_err()
        && let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&ignore)
    {
        let _ = f.write_all(b"# Attachments stay out of git.\n*\n");
    }
    let clean = clean_name(name);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    // A new name every time: never overwrite an earlier attachment, even one sent this second.
    let (path, file) = create_unique(&dir, |n| if n == 1 { format!("{stamp}-{clean}") } else { format!("{stamp}-{n}-{clean}") })?;
    // The folder was checked before the file was made; check where the file really landed too.
    let landed = path.parent().and_then(|p| p.canonicalize().ok());
    if landed.as_deref() != Some(dir.as_path()) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err("the attachments folder moved while saving; nothing was kept".into());
    }
    Ok(Incoming { path, file })
}

/// Create a file that did not exist, trying names from `name(1)`, `name(2)`, ...
fn create_unique(dir: &Path, name: impl Fn(u32) -> String) -> Result<(PathBuf, std::fs::File), String> {
    let mut n = 1;
    loop {
        let candidate = dir.join(name(n));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(f) => return Ok((candidate, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(format!("{}: {e}", candidate.display())),
        }
    }
}

impl Incoming {
    /// Give up on this file: it is removed.
    pub fn abandon(self) {
        drop(self.file);
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_and_nothing_is_overwritten() {
        assert_eq!(clean_name("../../.ssh/id rsa.pub"), "id_rsa.pub");
        assert_eq!(clean_name(&(".".repeat(200_000) + "x.png")), "file");
        let root = std::env::temp_dir().join(format!("trio-attach-{}", std::process::id()));
        std::fs::create_dir_all(root.join(".trio")).unwrap();
        let root = root.canonicalize().unwrap();
        let (one, two) = (begin(&root, "a.png").unwrap(), begin(&root, "a.png").unwrap());
        assert_ne!(one.path, two.path);
        assert!(root.join(".trio/files/.gitignore").is_file());
        let gone = one.path.clone();
        one.abandon();
        assert!(!gone.exists() && two.path.exists());
        assert!(begin(&root, &"a".repeat(NAME_MAX + 1)).is_err_and(|e| e.contains("characters")));
        drop(two);
        let _ = std::fs::remove_dir_all(root);
    }
}
