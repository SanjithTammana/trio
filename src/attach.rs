//! Files you attach to a message (any file: images, archives, documents, data).
//!
//! The window sends the bytes; the server copies them into `<room>/.trio/files/` under a
//! timestamped, sanitized name and the message carries a line with the file's absolute path, so
//! an agent reads it with its own tools (Claude Code and Codex both open images and text by path).
//! The folder holds a `.gitignore` of `*`: an attachment is never committed by accident.
//!
//! `[attachments]` in room.toml:
//!   enabled = true            off: the room refuses attachments (a room whose material agents
//!                             must not see); the room menu toggles it
//!   max_mb  = 25
//!   convert = ["<cmd>", .., "{file}", "-o", "{out}"]
//!                             optional: a converter for documents (PDF, Office, HTML, EPub, CSV,
//!                             JSON). Its markdown is offered beside the file, for agents that
//!                             read text better than the original. ClaudeOS's ingest converter
//!                             fits as is: ["node", "<ClaudeOS>/_meta/tools/resolve-python.mjs",
//!                             "--run", "<ClaudeOS>/library/ingest/convert.py", "{file}", "-o", "{out}"]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(default)]
pub struct AttachCfg {
    pub enabled: bool,
    pub max_mb: u64,
    pub convert: Vec<String>,
}

impl Default for AttachCfg {
    fn default() -> Self {
        Self { enabled: true, max_mb: 25, convert: Vec::new() }
    }
}

/// The folder under `.trio` that holds a room's attachments.
pub const DIR: &str = "files";
/// How long a converter may run before it is stopped.
const CONVERT_LIMIT: Duration = Duration::from_secs(60);

/// What was saved, for the message line.
#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub kind: &'static str,
    pub bytes: usize,
    /// The converter's markdown, when it ran and wrote some.
    pub text: Option<PathBuf>,
    /// Why there is no text version, when a converter was configured and failed.
    pub note: Option<String>,
}

impl Saved {
    /// The line a message carries: what it is, how big, and where.
    pub fn line(&self) -> String {
        let mut s = format!("Attached {} ({}): {}", self.kind, size(self.bytes), crate::roomid::display(&self.path));
        if let Some(t) = &self.text {
            s.push_str(&format!(" \u{b7} as text: {}", crate::roomid::display(t)));
        }
        if let Some(n) = &self.note {
            s.push_str(&format!(" \u{b7} {n}"));
        }
        s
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

/// Formats a converter is asked about; the rest are already text or not documents.
fn convertible(name: &str) -> bool {
    matches!(ext(name).as_str(), "pdf" | "docx" | "xlsx" | "xlsm" | "pptx" | "epub" | "html" | "htm" | "csv" | "tsv" | "json")
}

/// A file name safe on every platform: letters, digits, `.`, `-` and `_`; no leading dot, no
/// path, at most 80 characters (the extension kept).
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().take(NAME_MAX).map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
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

/// The largest per-room limit honoured, whatever room.toml says.
pub const MAX_MB_CAP: u64 = 2048;
/// The longest file name accepted, before it is cleaned.
pub const NAME_MAX: usize = 255;

impl AttachCfg {
    /// The room's limit in bytes (capped).
    pub fn max_bytes(&self) -> u64 {
        self.max_mb.min(MAX_MB_CAP).saturating_mul(1024 * 1024)
    }
}

/// A file being received: created under its final name, filled by the caller, then `finish`ed.
pub struct Incoming {
    pub path: PathBuf,
    pub file: std::fs::File,
    clean: String,
}

/// Refuse a folder that is a link: a symlink or junction would send attachments (and converter
/// output) outside the room.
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
        return Err(format!("{} is a link or not a folder: attachments stay inside the room", dir.display()));
    }
    Ok(())
}

/// Start receiving `name` into the room at `root` (an already canonical path).
pub fn begin(root: &Path, cfg: &AttachCfg, name: &str) -> Result<Incoming, String> {
    if !cfg.enabled {
        return Err("Attachments are off in this room: turn them on in the room menu".into());
    }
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
    Ok(Incoming { path, file, clean })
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

    /// The file is complete (`bytes` long): convert it when the room asks for that.
    pub async fn finish(self, cfg: &AttachCfg, bytes: u64) -> Result<Saved, String> {
        let Incoming { path, file, clean } = self;
        let synced = file.sync_all();
        drop(file);
        if bytes == 0 || synced.is_err() {
            let _ = std::fs::remove_file(&path);
            return Err(if bytes == 0 { format!("{clean}: the file is empty") } else { format!("{clean}: could not be written") });
        }
        let (mut text, mut note) = (None, None);
        if !cfg.convert.is_empty() && convertible(&clean) {
            // The text copy gets a name of its own, made here: a converter never writes over
            // another attachment, and only this file is removed when conversion fails.
            let dir = path.parent().unwrap_or(Path::new("."));
            let base = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            match create_unique(dir, |n| if n == 1 { format!("{base}.md") } else { format!("{base}.{n}.md") }) {
                Ok((out, f)) => {
                    drop(f);
                    match convert(&cfg.convert, &path, &out).await {
                        Ok(()) if std::fs::metadata(&out).is_ok_and(|m| m.len() > 0) => text = Some(out),
                        r => {
                            let _ = std::fs::remove_file(&out);
                            note = Some(match r {
                                Ok(()) => "the converter wrote no text".into(),
                                Err(e) => format!("not converted: {e}"),
                            });
                        }
                    }
                }
                Err(e) => note = Some(format!("not converted: {e}")),
            }
        }
        Ok(Saved { path, kind: kind_of(&clean), bytes: bytes as usize, text, note })
    }
}

/// Save `data` whole (the window streams instead; this is for tests and small callers).
#[cfg(test)]
pub async fn save(root: &Path, cfg: &AttachCfg, name: &str, data: &[u8]) -> Result<Saved, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if data.len() as u64 > cfg.max_bytes() {
        return Err(format!("{name}: {} is over this room's {} MB limit", size(data.len()), cfg.max_mb));
    }
    let mut inc = begin(&root, cfg, name)?;
    if let Err(e) = inc.file.write_all(data) {
        inc.abandon();
        return Err(e.to_string());
    }
    inc.finish(cfg, data.len() as u64).await
}

/// Run the room's converter on `file`, writing `out`. Its whole process tree is owned and ended
/// after it exits or after a minute, so a converter's helpers never outlive it.
async fn convert(argv: &[String], file: &Path, out: &Path) -> Result<(), String> {
    let fill = |a: &String| a.replace("{file}", &file.display().to_string()).replace("{out}", &out.display().to_string());
    let args: Vec<String> = argv.iter().map(fill).collect();
    let mut cmd = tokio::process::Command::new(&args[0]);
    cmd.args(&args[1..]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let (mut child, mut tree) = crate::proctree::spawn(&mut cmd).map_err(|e| format!("{}: {e}", args[0]))?;
    let r = match tokio::time::timeout(CONVERT_LIMIT, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(format!("the converter exited {}", status.code().unwrap_or(-1))),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the converter took over a minute".into()),
    };
    tree.kill();
    let _ = child.wait().await;
    r
}

/// Turn attachments on or off in room.toml, keeping the rest of the file as written.
pub fn set_enabled(root: &Path, enabled: bool) -> Result<(), String> {
    let path = root.join(".trio").join("room.toml");
    let _lock = crate::oslock::hold(&path.with_extension("toml.lock"), Duration::from_secs(5))?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    if !doc.contains_key("attachments") {
        doc["attachments"] = toml_edit::table();
    }
    let table = doc["attachments"].as_table_mut().ok_or("room.toml: [attachments] is not a table")?;
    table["enabled"] = toml_edit::value(enabled);
    // A temp file made new here (never one already there, which could be a link) then renamed.
    let dir = path.parent().unwrap_or(Path::new("."));
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let (tmp, mut f) = create_unique(dir, |n| format!("room.toml.{}-{nanos}-{n}.tmp", std::process::id()))?;
    if let Err(e) = f.write_all(doc.to_string().as_bytes()).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    drop(f);
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let r = std::env::temp_dir().join(format!("trio-attach-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(r.join(".trio")).unwrap();
        r
    }

    #[test]
    fn names_are_cleaned_and_never_escape_the_folder() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Users\\x\\lot 4 (day).png"), "lot_4__day_.png");
        assert_eq!(clean_name(".env"), "env");
        assert_eq!(clean_name("..."), "file");
        assert_eq!(clean_name(""), "file");
        let long = format!("{}.jpeg", "a".repeat(200));
        let c = clean_name(&long);
        assert!(c.ends_with(".jpeg") && c.chars().count() <= 80, "{c}");
    }

    #[tokio::test]
    async fn a_file_is_saved_under_a_new_name_and_kept_out_of_git() {
        let r = root("save");
        let cfg = AttachCfg::default();
        let a = save(&r, &cfg, "../shot.png", b"png bytes").await.unwrap();
        let b = save(&r, &cfg, "shot.png", b"other bytes").await.unwrap();
        assert_ne!(a.path, b.path, "never overwrites");
        assert_eq!(a.path.parent(), Some(r.canonicalize().unwrap().join(".trio").join(DIR).as_path()));
        assert_eq!(std::fs::read(&a.path).unwrap(), b"png bytes");
        assert_eq!(a.kind, "image");
        assert!(std::fs::read_to_string(r.join(".trio/files/.gitignore")).unwrap().contains('*'));
        assert!(a.line().starts_with("Attached image (9 B): "), "{}", a.line());
        let _ = std::fs::remove_dir_all(r);
    }

    #[tokio::test]
    async fn an_off_room_or_an_oversized_file_is_refused() {
        let r = root("refuse");
        let off = AttachCfg { enabled: false, ..Default::default() };
        assert!(save(&r, &off, "a.txt", b"x").await.unwrap_err().contains("off in this room"));
        let small = AttachCfg { max_mb: 0, ..Default::default() };
        assert!(save(&r, &small, "a.txt", b"x").await.unwrap_err().contains("limit"));
        assert!(save(&r, &AttachCfg::default(), "a.txt", b"").await.unwrap_err().contains("empty"));
        assert!(!r.join(".trio").join(DIR).join("a.txt").exists());
        let _ = std::fs::remove_dir_all(r);
    }

    #[tokio::test]
    async fn a_failing_converter_is_noted_and_the_file_still_kept() {
        let r = root("convert");
        let cfg = AttachCfg { convert: vec!["trio-no-such-converter".into(), "{file}".into(), "-o".into(), "{out}".into()], ..Default::default() };
        let s = save(&r, &cfg, "report.pdf", b"%PDF").await.unwrap();
        assert!(s.text.is_none() && s.note.as_deref().is_some_and(|n| n.starts_with("not converted")), "{:?}", s.note);
        assert!(s.path.exists());
        // An image is never sent to the converter.
        let img = save(&r, &cfg, "a.png", b"x").await.unwrap();
        assert!(img.note.is_none());
        let _ = std::fs::remove_dir_all(r);
    }

    /// A converter's output never lands on another attachment, and a failed one removes only
    /// what it made: `report.pdf.md` then `report.pdf` in one second keeps the first intact.
    #[tokio::test]
    async fn a_conversion_never_touches_another_attachment() {
        let r = root("collide");
        let cfg = AttachCfg { convert: vec!["trio-no-such-converter".into(), "{file}".into(), "-o".into(), "{out}".into()], ..Default::default() };
        let mut names = Vec::new();
        for _ in 0..5 {
            let md = save(&r, &cfg, "report.pdf.md", b"first, kept").await.unwrap();
            let pdf = save(&r, &cfg, "report.pdf", b"%PDF").await.unwrap();
            assert!(pdf.note.is_some());
            names.push(md.path.clone());
            assert_eq!(std::fs::read(&md.path).unwrap(), b"first, kept", "{}", md.path.display());
        }
        let _ = std::fs::remove_dir_all(r);
    }

    /// The attachments folder may not be a link out of the room.
    #[tokio::test]
    async fn a_linked_attachments_folder_is_refused() {
        let r = root("link");
        let outside_root = root("outside");
        let outside = outside_root.join("target");
        std::fs::create_dir(&outside).unwrap();
        let link = r.join(".trio").join(DIR);
        #[cfg(windows)]
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&outside).output().is_ok_and(|o| o.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&outside, &link).is_ok();
        assert!(made, "could not make the link");
        let e = save(&r, &AttachCfg::default(), "a.txt", b"x").await.unwrap_err();
        assert!(e.contains("link"), "{e}");
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "something was written outside the room");
        #[cfg(windows)]
        let _ = std::fs::remove_dir(&link);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_dir_all(r);
        let _ = std::fs::remove_dir_all(outside_root);
    }

    #[test]
    fn a_long_name_is_cleaned_quickly_and_limited() {
        let dots = ".".repeat(200_000) + "x.png";
        let t = std::time::Instant::now();
        assert_eq!(clean_name(&dots), "file");
        assert!(t.elapsed() < std::time::Duration::from_millis(200));
        assert!(begin(Path::new("."), &AttachCfg::default(), &"a".repeat(NAME_MAX + 1)).is_err_and(|e| e.contains("characters")));
    }

    #[test]
    fn the_toggle_keeps_the_rest_of_room_toml() {
        let r = root("toggle");
        let toml = r.join(".trio/room.toml");
        std::fs::write(&toml, "# my notes\nme = 'sanjith'\n[attachments]\nmax_mb = 5\n").unwrap();
        set_enabled(&r, false).unwrap();
        let text = std::fs::read_to_string(&toml).unwrap();
        assert!(text.contains("# my notes") && text.contains("max_mb = 5") && text.contains("enabled = false"), "{text}");
        let cfg: crate::room::RoomCfg = toml::from_str(&text).unwrap();
        assert!(!cfg.attachments.enabled && cfg.attachments.max_mb == 5);
        let _ = std::fs::remove_dir_all(r);
    }
}
