//! Read-only local harness storage hygiene inspector (`trio storage [room-dir] [--json]`).
//!
//! Measures disk usage across Trio caches/worktrees/ledger and known Claude/Codex history
//! locations without ever deleting files.

use serde::Serialize;
use std::path::{Path, PathBuf};

const MAX_FILES_PER_BUCKET: usize = 10_000;
const ADVISORY_BYTES: u64 = 250 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct StorageBucket {
    pub label: String,
    pub path: String,
    pub exists: bool,
    pub bytes: u64,
    pub files: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageReport {
    pub total_bytes: u64,
    pub buckets: Vec<StorageBucket>,
    pub hints: Vec<String>,
}

fn measure_path(label: &str, path: &Path) -> StorageBucket {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return StorageBucket {
            label: label.into(),
            path: path.display().to_string(),
            exists: false,
            bytes: 0,
            files: 0,
            truncated: false,
        };
    };
    if crate::sys::is_reparse_meta(&meta) {
        return StorageBucket {
            label: label.into(),
            path: path.display().to_string(),
            exists: true,
            bytes: 0,
            files: 0,
            truncated: false,
        };
    }
    if meta.is_file() {
        return StorageBucket {
            label: label.into(),
            path: path.display().to_string(),
            exists: true,
            bytes: meta.len(),
            files: 1,
            truncated: false,
        };
    }

    let mut bytes = 0u64;
    let mut files = 0usize;
    let mut visited = 0usize;
    let mut truncated = false;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited >= MAX_FILES_PER_BUCKET || files >= MAX_FILES_PER_BUCKET {
                truncated = true;
                break;
            }
            let p = entry.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if crate::sys::is_reparse_meta(&m) {
                continue;
            }
            if m.is_dir() {
                if stack.len() < 2000 {
                    stack.push(p);
                } else {
                    truncated = true;
                    break;
                }
            } else if m.is_file() {
                bytes = bytes.saturating_add(m.len());
                files += 1;
            }
        }
        if truncated {
            break;
        }
    }
    StorageBucket {
        label: label.into(),
        path: path.display().to_string(),
        exists: true,
        bytes,
        files,
        truncated,
    }
}

/// Inspect Trio, Claude, and Codex storage footprints (strictly read-only).
pub fn inspect(room_root: &Path) -> StorageReport {
    let mut buckets = Vec::new();
    let trio_dir = room_root.join(".trio");
    if std::fs::symlink_metadata(&trio_dir).is_ok_and(|m| !crate::sys::is_reparse_meta(&m)) {
        buckets.push(measure_path("room ledger", &trio_dir.join("room.jsonl")));
    }
    if let Some(th) = crate::paths::trio_home() {
        buckets.push(measure_path("trio shared cache", &th.join("cache")));
        buckets.push(measure_path("trio worktrees", &th.join("worktrees")));
    }
    if let Some(home) = crate::paths::home() {
        buckets.push(measure_path("claude file-history", &home.join(".claude").join("file-history")));
        buckets.push(measure_path("codex thread history db", &home.join(".codex").join("thread_history_1.sqlite")));
        buckets.push(measure_path("codex state db", &home.join(".codex").join("state_5.sqlite")));
    }

    let total_bytes: u64 = buckets.iter().map(|b| b.bytes).sum();
    let hints: Vec<String> = buckets
        .iter()
        .filter(|b| b.bytes >= ADVISORY_BYTES)
        .map(|b| {
            let mb = b.bytes as f64 / (1024.0 * 1024.0);
            format!("{} is {mb:.0} MiB ({}): consider archiving or pruning old history/worktrees", b.label, b.path)
        })
        .collect();

    StorageReport { total_bytes, buckets, hints }
}

/// CLI entry point for `trio storage [room-dir] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_arg: Option<String> = None;
    let mut json_out = false;
    for a in args {
        match a.as_str() {
            "--json" => json_out = true,
            s if s.starts_with('-') => return Err("usage: trio storage [room-dir] [--json]".into()),
            _ if room_arg.is_none() => room_arg = Some(a.clone()),
            _ => return Err("usage: trio storage [room-dir] [--json]".into()),
        }
    }
    let root = match room_arg {
        Some(p) => PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let report = inspect(&root);
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        println!("total tracked: {:.1} MiB", report.total_bytes as f64 / (1024.0 * 1024.0));
        for b in &report.buckets {
            if b.exists {
                let mb = b.bytes as f64 / (1024.0 * 1024.0);
                println!("  {:24} {:7.1} MiB ({} files{})", b.label, mb, b.files, if b.truncated { "+" } else { "" });
            }
        }
        if !report.hints.is_empty() {
            println!("hints:");
            for h in &report.hints {
                println!("  - {h}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_path_reports_bytes_and_skips_missing() {
        let dir = std::env::temp_dir().join(format!("trio-storage-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir");
        std::fs::write(dir.join(".trio").join("room.jsonl"), vec![b'a'; 1024]).expect("write");

        let b = measure_path("ledger", &dir.join(".trio").join("room.jsonl"));
        assert!(b.exists);
        assert_eq!(b.bytes, 1024);
        assert_eq!(b.files, 1);

        let missing = measure_path("none", &dir.join("missing.db"));
        assert!(!missing.exists);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
