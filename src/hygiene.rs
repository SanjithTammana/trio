//! Deterministic, read-only codebase hygiene & cleanup analyzer (`trio hygiene`).
//!
//! Surfaces high-signal maintenance targets without modifying or deleting any files:
//! - Stray clutter (0-byte files, backup/temp suffixes, stray `tmp/` or `output/` dirs, >5 MiB files)
//! - Dead-code suppressions (`#![allow(dead_code)]`) and debug leftovers (`dbg!`, `breakpoint()`, etc.)
//! - Oversized monolith code files (>800 warn, >1500 high)
//! - Unreferenced `/api/...` routes in `src/server.rs`
//! - Orphan modules from `.trio/codemap.json` (when present)

use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_SCAN_FILES: usize = 5_000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const OVERSIZED_BYTES: u64 = 5 * 1024 * 1024;
const WARN_LINES: usize = 800;
const HIGH_LINES: usize = 1_500;

/// Routes intentionally called only by CLIs, hooks, or external bridges (never flagged as orphans).
const EXTERNAL_API_ROUTES: &[&str] = &[
    "/api/poke",
    "/api/is",
    "/api/seen",
    "/api/hygiene",
    "/api/codemap",
    "/api/profile",
];

#[derive(Debug, Clone, Serialize)]
pub struct HygieneFinding {
    pub severity: &'static str,
    pub category: &'static str,
    pub path: String,
    pub detail: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct HygieneSummary {
    pub high: usize,
    pub warn: usize,
    pub info: usize,
    pub todo_markers: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct HygieneReport {
    pub score: u8,
    pub files_scanned: usize,
    pub summary: HygieneSummary,
    pub findings: Vec<HygieneFinding>,
}

fn skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | ".trio" | "node_modules" | "target" | "_local" | "dist" | "build" | "__pycache__" | ".venv" | "venv"
    )
}

fn is_code_file(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    [".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".py"]
        .iter()
        .any(|ext| l.ends_with(ext))
}

fn is_junk_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    matches!(l.as_str(), ".ds_store" | "thumbs.db" | "desktop.ini")
        || [".bak", ".orig", ".tmp", ".swp", "~"]
            .iter()
            .any(|suf| l.ends_with(suf))
}

fn is_allowed_empty(name: &str) -> bool {
    matches!(name, ".gitkeep" | "__init__.py" | ".keep")
}

fn normalize_rel(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").trim_start_matches("./").to_string()
}

fn collect_files(root: &Path) -> Vec<(PathBuf, String, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if out.len() >= MAX_SCAN_FILES {
                return out;
            }
            let p = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if crate::sys::is_reparse_meta(&meta) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if meta.is_dir() {
                if !skip_dir(&name) {
                    stack.push(p);
                }
            } else if meta.is_file()
                && let Ok(rel) = p.strip_prefix(root)
            {
                out.push((p.clone(), normalize_rel(rel), meta.len()));
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn check_routes(root: &Path, files: &[(PathBuf, String, u64)], findings: &mut Vec<HygieneFinding>) {
    let server_rs = root.join("src").join("server.rs");
    let Ok(server_text) = crate::sys::read_file_bounded(&server_rs, MAX_FILE_BYTES) else {
        return;
    };
    let mut routes = BTreeSet::new();
    for line in server_text.lines() {
        let t = line.trim();
        if let Some(idx) = t.find(".route(\"/api/") {
            let after = &t[idx + 8..];
            if let Some(end) = after.find('"') {
                routes.insert(after[..end].to_string());
            }
        }
    }
    if routes.is_empty() {
        return;
    }

    let mut client_corpus = String::new();
    for (full, rel, len) in files {
        if *len <= MAX_FILE_BYTES
            && (rel.starts_with("web/src/") || rel.starts_with("app/src/") || rel.starts_with("extensions/"))
            && let Ok(txt) = crate::sys::read_file_bounded(full, MAX_FILE_BYTES)
        {
            client_corpus.push_str(&txt);
            client_corpus.push('\n');
        }
    }

    for route in routes {
        if EXTERNAL_API_ROUTES.contains(&route.as_str()) {
            continue;
        }
        if !client_corpus.contains(&route) {
            findings.push(HygieneFinding {
                severity: "info",
                category: "unused-route",
                path: "src/server.rs".into(),
                detail: format!("Route `{route}` is not referenced in web/src/, app/src/, or extensions/."),
                action: "Wire it into a UI surface, document it as CLI/external-only, or remove it.".into(),
            });
        }
    }
}

/// Analyze `root` for hygiene/cleanup opportunities (strictly read-only).
pub fn analyze(root: &Path) -> Result<HygieneReport, String> {
    let files = collect_files(root);
    let mut findings = Vec::new();
    let mut todo_markers = 0usize;

    // 1. Stray top-level scratch directories.
    for name in ["tmp", "output"] {
        let p = root.join(name);
        if p.is_dir() && !crate::sys::is_reparse_or_symlink(&p) {
            findings.push(HygieneFinding {
                severity: "warn",
                category: "stray-dir",
                path: format!("{name}/"),
                detail: format!("Top-level `{name}/` scratch directory present."),
                action: format!("Move durable outputs to their owning folder and remove `{name}/`."),
            });
        }
    }

    for (full, rel, len) in &files {
        let fname = Path::new(rel)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(rel);

        // 2. Clutter & oversized files.
        if is_junk_name(fname) {
            findings.push(HygieneFinding {
                severity: "warn",
                category: "clutter",
                path: rel.clone(),
                detail: "Backup, temporary, or OS metadata file.".into(),
                action: "Remove or add to .gitignore if intentionally local.".into(),
            });
        } else if *len == 0 && !is_allowed_empty(fname) {
            findings.push(HygieneFinding {
                severity: "info",
                category: "empty-file",
                path: rel.clone(),
                detail: "Empty 0-byte file.".into(),
                action: "Delete if unused or add content.".into(),
            });
        }
        if *len > OVERSIZED_BYTES {
            let mb = *len as f64 / (1024.0 * 1024.0);
            findings.push(HygieneFinding {
                severity: "warn",
                category: "oversized-file",
                path: rel.clone(),
                detail: format!("Large file ({mb:.1} MiB)."),
                action: "Verify whether this belongs in gitignore, LFS, or an external cache.".into(),
            });
        }

        if !is_code_file(rel) || *len > MAX_FILE_BYTES {
            continue;
        }
        let Ok(text) = crate::sys::read_file_bounded(full, MAX_FILE_BYTES) else {
            continue;
        };

        // 3. Monolith file line count.
        let line_count = text.lines().count();
        if line_count > HIGH_LINES {
            findings.push(HygieneFinding {
                severity: "high",
                category: "monolith",
                path: rel.clone(),
                detail: format!("{line_count} lines (>{HIGH_LINES})."),
                action: "Consider splitting into focused submodules as you touch this area.".into(),
            });
        } else if line_count > WARN_LINES {
            findings.push(HygieneFinding {
                severity: "info",
                category: "monolith",
                path: rel.clone(),
                detail: format!("{line_count} lines (>{WARN_LINES})."),
                action: "Candidate for future decomposition if complexity grows.".into(),
            });
        }

        // 4. Dead-code suppressions, debug leftovers, and TODO/FIXME counts (production code only).
        let prod = text.split("#[cfg(test)]").next().unwrap_or(&text);
        let is_test_file = rel.contains("/tests/") || rel.ends_with("_test.rs") || rel.ends_with(".test.ts");
        let is_sys_crate_helper = rel == "src/sys.rs";

        for (idx, line) in prod.lines().enumerate() {
            let t = line.trim();
            if t.starts_with("//") || t.starts_with('#') && !t.starts_with("#![") {
                if ["TODO", "FIXME", "HACK", "XXX"].iter().any(|m| t.contains(m)) {
                    todo_markers += 1;
                }
                continue;
            }
            if !is_sys_crate_helper
                && (t.starts_with("#![allow(dead_code)]") || t.starts_with("#![allow(unused)]"))
            {
                findings.push(HygieneFinding {
                    severity: "warn",
                    category: "dead-code-allow",
                    path: format!("{rel}:{}", idx + 1),
                    detail: format!("Crate-wide suppression `{t}` hides unused code."),
                    action: "Scope `#[allow(dead_code)]` to intentional stubs or prune unused items.".into(),
                });
            }
            if !is_test_file {
                for (pat, label) in [
                    ("dbg!(", "dbg!()"),
                    ("breakpoint()", "breakpoint()"),
                    ("pdb.set_trace()", "pdb.set_trace()"),
                ] {
                    if t.contains(pat) {
                        findings.push(HygieneFinding {
                            severity: "warn",
                            category: "debug-leftover",
                            path: format!("{rel}:{}", idx + 1),
                            detail: format!("Debug call `{label}` left in production code."),
                            action: "Remove before shipping.".into(),
                        });
                    }
                }
            }
        }
    }

    // 5. Unreferenced HTTP API routes (when server.rs exists).
    check_routes(root, &files, &mut findings);

    // 6. CodeMap orphan count when `.trio/codemap.json` exists.
    let cm_path = root.join(".trio").join("codemap.json");
    if cm_path.is_file() && !crate::sys::is_reparse_or_symlink(&cm_path) {
        let map = crate::codemap::load(root);
        let ov = crate::codemap::overview(&map, 5);
        for orphan in ov.orphans.into_iter().take(5) {
            findings.push(HygieneFinding {
                severity: "info",
                category: "codemap-orphan",
                path: orphan,
                detail: "No incoming imports found in .trio/codemap.json.".into(),
                action: "Confirm whether this is a CLI/entrypoint or dead module.".into(),
            });
        }
    }

    let mut summary = HygieneSummary {
        todo_markers,
        ..Default::default()
    };
    let mut penalty: i32 = 0;
    for f in &findings {
        match f.severity {
            "high" => {
                summary.high += 1;
                penalty += 10;
            }
            "warn" => {
                summary.warn += 1;
                penalty += 5;
            }
            _ => {
                summary.info += 1;
                penalty += 1;
            }
        }
    }
    let score = (100 - penalty).clamp(0, 100) as u8;

    findings.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "high" => 0,
            "warn" => 1,
            _ => 2,
        };
        rank(a.severity)
            .cmp(&rank(b.severity))
            .then_with(|| a.category.cmp(b.category))
            .then_with(|| a.path.cmp(&b.path))
    });

    Ok(HygieneReport {
        score,
        files_scanned: files.len(),
        summary,
        findings,
    })
}

/// CLI entrypoint: `trio hygiene [room-dir] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_dir: Option<PathBuf> = None;
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => {
                if room_dir.is_some() {
                    return Err("usage: trio hygiene [room-dir] [--json]".into());
                }
                room_dir = Some(PathBuf::from(s));
            }
        }
    }
    let root = room_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let report = analyze(&root)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        println!(
            "hygiene score: {}/100 ({} files scanned | {} high, {} warn, {} info, {} TODO/FIXME)",
            report.score,
            report.files_scanned,
            report.summary.high,
            report.summary.warn,
            report.summary.info,
            report.summary.todo_markers
        );
        for f in &report.findings {
            println!("  [{:<4}] {:16} {} — {}", f.severity, f.category, f.path, f.detail);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_repo_scores_100() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-hyg-clean-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        let rep = analyze(&root).unwrap();
        assert_eq!(rep.score, 100);
        assert!(rep.findings.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn detects_clutter_debug_and_dead_code_allow() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-hyg-dirty-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        std::fs::write(root.join("empty.txt"), "").unwrap();
        std::fs::write(root.join("notes.bak"), "old").unwrap();
        let mut src = String::from("#![allow(dead_code)]\nfn main() { dbg!(1); }\n");
        src.push_str(&"// line\n".repeat(820));
        std::fs::write(root.join("src/main.rs"), src).unwrap();

        let rep = analyze(&root).unwrap();
        let cats: BTreeSet<&str> = rep.findings.iter().map(|f| f.category).collect();
        assert!(cats.contains("stray-dir"));
        assert!(cats.contains("empty-file"));
        assert!(cats.contains("clutter"));
        assert!(cats.contains("dead-code-allow"));
        assert!(cats.contains("debug-leftover"));
        assert!(cats.contains("monolith"));
        assert!(rep.score < 100);
        let _ = std::fs::remove_dir_all(root);
    }
}
