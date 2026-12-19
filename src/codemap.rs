//! Built-in, zero-dependency, per-repo incremental code map (`.trio/codemap.json`).
//!
//! Replaces slow external full-repo rebuilds with hash-keyed, diff-driven symbol and import
//! extraction for Rust, TypeScript/JavaScript, and Python. Zero LLM tokens, pure Rust.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;

const MAX_FILES: usize = 3_000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_SYMBOLS_PER_FILE: usize = 64;
const MAX_IMPORTS_PER_FILE: usize = 64;
const INDEX_REL: &str = ".trio/codemap.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileNode {
    pub path: String,
    pub lang: String,
    pub hash: String,
    pub symbols: Vec<String>,
    pub imports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CodeMap {
    pub version: u32,
    pub head_sha: String,
    pub files: BTreeMap<String, FileNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HubEntry {
    pub path: String,
    pub in_degree: usize,
    pub out_degree: usize,
    pub symbols: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImpactReport {
    pub target: String,
    pub hop1: Vec<String>,
    pub hop2: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefreshSummary {
    pub head_sha: String,
    pub total_files: usize,
    pub reparsed: usize,
    pub removed: usize,
    pub cached: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub group: String,
    pub lang: String,
    pub degree: usize,
    pub symbols: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphEdge {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CodeMapOverview {
    pub head_sha: String,
    pub total_files: usize,
    pub total_symbols: usize,
    pub hubs: Vec<HubEntry>,
    pub orphans: Vec<String>,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn detect_lang(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".rs") {
        Some("rust")
    } else if lower.ends_with(".ts") || lower.ends_with(".tsx") || lower.ends_with(".js") || lower.ends_with(".jsx") || lower.ends_with(".mjs") {
        Some("ts")
    } else if lower.ends_with(".py") {
        Some("python")
    } else {
        None
    }
}

fn skip_dir_name(name: &str) -> bool {
    matches!(
        name,
        ".git" | ".trio" | "node_modules" | "target" | "_local" | "dist" | "build" | "__pycache__" | ".venv" | "venv"
    )
}

fn normalize_rel(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches("./").to_string()
}

fn git_lines(repo: &Path, args: &[&str]) -> Option<Vec<String>> {
    let git = crate::tools::find_in_path("git")?;
    let out = crate::sys::safe_git_command(&git, repo)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(normalize_rel)
            .collect(),
    )
}

fn git_head(repo: &Path) -> String {
    git_lines(repo, &["rev-parse", "HEAD"])
        .and_then(|v| v.into_iter().next())
        .unwrap_or_default()
}

fn collect_code_files(root: &Path) -> Vec<String> {
    if let Some(tracked) = git_lines(root, &["ls-files"]) {
        let mut set: BTreeSet<String> = tracked
            .into_iter()
            .filter(|p| detect_lang(p).is_some())
            .take(MAX_FILES)
            .collect();
        if let Some(untracked) = git_lines(root, &["ls-files", "--others", "--exclude-standard"]) {
            for p in untracked {
                if set.len() >= MAX_FILES {
                    break;
                }
                if detect_lang(&p).is_some() {
                    set.insert(p);
                }
            }
        }
        return set.into_iter().collect();
    }

    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if out.len() >= MAX_FILES {
                out.sort();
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
                if !skip_dir_name(&name) {
                    stack.push(p);
                }
            } else if meta.is_file()
                && let Ok(rel) = p.strip_prefix(root)
            {
                let rel_s = normalize_rel(&rel.to_string_lossy());
                if detect_lang(&rel_s).is_some() {
                    out.push(rel_s);
                }
            }
        }
    }
    out.sort();
    out
}

fn extract_ident_after(s: &str) -> Option<String> {
    let trimmed = s.trim_start();
    let end = trimmed
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(trimmed.len());
    if end == 0 {
        None
    } else {
        Some(trimmed[..end].to_string())
    }
}

fn extract_rust(content: &str) -> (Vec<String>, Vec<String>) {
    let mut syms = BTreeSet::new();
    let mut imps = BTreeSet::new();
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with("//") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("mod ") {
            if let Some(id) = extract_ident_after(rest) {
                imps.insert(id);
            }
        } else if let Some(rest) = t.strip_prefix("use ") {
            if let Some(path) = rest.split(';').next() {
                let first = path.trim().trim_start_matches("crate::").trim_start_matches("super::").trim_start_matches("self::");
                if let Some(seg) = first.split("::").next() {
                    let clean = seg.trim();
                    if !clean.is_empty() && clean != "*" {
                        imps.insert(clean.to_string());
                    }
                }
            }
        } else {
            for prefix in [
                "pub async fn ",
                "pub fn ",
                "pub(crate) fn ",
                "pub struct ",
                "pub enum ",
                "pub trait ",
                "pub type ",
            ] {
                if let Some(rest) = t.strip_prefix(prefix)
                    && let Some(id) = extract_ident_after(rest)
                {
                    syms.insert(id);
                    break;
                }
            }
        }
    }
    (
        syms.into_iter().take(MAX_SYMBOLS_PER_FILE).collect(),
        imps.into_iter().take(MAX_IMPORTS_PER_FILE).collect(),
    )
}

fn extract_ts(content: &str) -> (Vec<String>, Vec<String>) {
    let mut syms = BTreeSet::new();
    let mut imps = BTreeSet::new();
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with("//") {
            continue;
        }
        if (t.starts_with("import ") || (t.starts_with("export ") && t.contains(" from ")))
            && let Some(idx) = t.find(" from ")
        {
            let spec = t[idx + 6..].trim().trim_end_matches(';').trim_matches(|c| c == '\'' || c == '"');
            if !spec.is_empty() {
                imps.insert(spec.to_string());
            }
        }
        for prefix in [
            "export async function ",
            "export function ",
            "export const ",
            "export class ",
            "export interface ",
            "export type ",
            "export enum ",
        ] {
            if let Some(rest) = t.strip_prefix(prefix)
                && let Some(id) = extract_ident_after(rest)
            {
                syms.insert(id);
                break;
            }
        }
    }
    (
        syms.into_iter().take(MAX_SYMBOLS_PER_FILE).collect(),
        imps.into_iter().take(MAX_IMPORTS_PER_FILE).collect(),
    )
}

fn extract_python(content: &str) -> (Vec<String>, Vec<String>) {
    let mut syms = BTreeSet::new();
    let mut imps = BTreeSet::new();
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('#') {
            continue;
        }
        if let Some(rest) = t.strip_prefix("from ") {
            if let Some(mod_name) = rest.split_whitespace().next() {
                imps.insert(mod_name.trim_start_matches('.').to_string());
            }
        } else if let Some(rest) = t.strip_prefix("import ") {
            if let Some(mod_name) = rest.split(',').next().and_then(|s| s.split_whitespace().next()) {
                imps.insert(mod_name.to_string());
            }
        } else if let Some(rest) = t.strip_prefix("def ").or_else(|| t.strip_prefix("async def ")).or_else(|| t.strip_prefix("class "))
            && let Some(id) = extract_ident_after(rest)
            && !id.starts_with('_')
        {
            syms.insert(id);
        }
    }
    (
        syms.into_iter().take(MAX_SYMBOLS_PER_FILE).collect(),
        imps.into_iter().take(MAX_IMPORTS_PER_FILE).collect(),
    )
}

pub fn load(root: &Path) -> CodeMap {
    let path = root.join(INDEX_REL);
    let Ok(raw) = crate::sys::read_file_bounded(&path, 8 * 1024 * 1024) else {
        return CodeMap { version: 1, ..Default::default() };
    };
    serde_json::from_str(&raw).unwrap_or(CodeMap { version: 1, ..Default::default() })
}

pub fn save(root: &Path, map: &CodeMap) -> Result<(), String> {
    let trio_dir = root.join(".trio");
    if crate::sys::is_reparse_or_symlink(&trio_dir) {
        return Err("refusing to write codemap through linked .trio directory".into());
    }
    let path = root.join(INDEX_REL);
    let bytes = serde_json::to_vec(map).map_err(|e| e.to_string())?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("codemap index exceeds 8 MiB bound".into());
    }
    crate::sys::write_atomic_nofollow(&path, &bytes).map_err(|e| e.to_string())
}

/// Incrementally refresh `.trio/codemap.json`, re-parsing only new or content-changed files.
pub fn refresh(root: &Path) -> Result<(CodeMap, RefreshSummary), String> {
    let mut map = load(root);
    map.version = 1;
    let new_head = git_head(root);
    let all_files = collect_code_files(root);
    let live_set: BTreeSet<String> = all_files.iter().cloned().collect();

    let mut removed = 0usize;
    let stale_keys: Vec<String> = map
        .files
        .keys()
        .filter(|k| !live_set.contains(*k))
        .cloned()
        .collect();
    for k in stale_keys {
        map.files.remove(&k);
        removed += 1;
    }

    let mut reparsed = 0usize;
    let mut cached = 0usize;

    for rel in all_files {
        let Some(lang) = detect_lang(&rel) else {
            continue;
        };
        let full = root.join(&rel);
        let Ok(content) = crate::sys::read_file_bounded(&full, MAX_FILE_BYTES) else {
            if map.files.remove(&rel).is_some() {
                removed += 1;
            }
            continue;
        };
        let hash = fnv1a_hex(content.as_bytes());
        if map.files.get(&rel).is_some_and(|n| n.hash == hash) {
            cached += 1;
            continue;
        }
        let (symbols, imports) = match lang {
            "rust" => extract_rust(&content),
            "ts" => extract_ts(&content),
            "python" => extract_python(&content),
            _ => (vec![], vec![]),
        };
        map.files.insert(
            rel.clone(),
            FileNode {
                path: rel,
                lang: lang.to_string(),
                hash,
                symbols,
                imports,
            },
        );
        reparsed += 1;
    }

    map.head_sha = new_head.clone();
    save(root, &map)?;
    let summary = RefreshSummary {
        head_sha: new_head,
        total_files: map.files.len(),
        reparsed,
        removed,
        cached,
    };
    Ok((map, summary))
}

fn stem_of(rel: &str) -> String {
    Path::new(rel)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rel)
        .to_string()
}

fn build_edges(map: &CodeMap) -> (BTreeMap<String, BTreeSet<String>>, BTreeMap<String, BTreeSet<String>>) {
    // Map bare module stem -> matching paths (skip ambiguous names? Keep all matches for recall).
    let mut by_stem: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in map.files.keys() {
        let st = stem_of(path);
        if st != "mod" && st != "index" && st != "__init__" {
            by_stem.entry(st).or_default().push(path.clone());
        }
    }

    let mut outgoing: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut incoming: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in map.files.keys() {
        outgoing.entry(path.clone()).or_default();
        incoming.entry(path.clone()).or_default();
    }

    for (path, node) in &map.files {
        for imp in &node.imports {
            let imp_stem = imp
                .trim_end_matches(".ts")
                .trim_end_matches(".tsx")
                .trim_end_matches(".js")
                .trim_end_matches(".jsx")
                .rsplit(['/', '.', ':'])
                .next()
                .unwrap_or(imp);
            if let Some(targets) = by_stem.get(imp_stem) {
                for t in targets {
                    if t != path {
                        outgoing.entry(path.clone()).or_default().insert(t.clone());
                        incoming.entry(t.clone()).or_default().insert(path.clone());
                    }
                }
            }
        }
    }
    (outgoing, incoming)
}

pub fn overview(map: &CodeMap, limit: usize) -> CodeMapOverview {
    let (outgoing, incoming) = build_edges(map);
    let mut hubs: Vec<HubEntry> = map
        .files
        .iter()
        .map(|(p, n)| HubEntry {
            path: p.clone(),
            in_degree: incoming.get(p).map_or(0, BTreeSet::len),
            out_degree: outgoing.get(p).map_or(0, BTreeSet::len),
            symbols: n.symbols.len(),
        })
        .collect();
    hubs.sort_by(|a, b| {
        (b.in_degree + b.out_degree)
            .cmp(&(a.in_degree + a.out_degree))
            .then_with(|| a.path.cmp(&b.path))
    });
    hubs.truncate(limit);

    let orphans: Vec<String> = map
        .files
        .keys()
        .filter(|p| {
            let st = stem_of(p);
            !matches!(st.as_str(), "main" | "lib" | "index" | "app" | "App" | "__init__")
                && incoming.get(*p).map_or(0, BTreeSet::len) == 0
        })
        .take(20)
        .cloned()
        .collect();

    let mut all_nodes: Vec<GraphNode> = map
        .files
        .iter()
        .map(|(p, n)| {
            let deg = incoming.get(p).map_or(0, BTreeSet::len)
                + outgoing.get(p).map_or(0, BTreeSet::len);
            let group = p
                .split('/')
                .next()
                .filter(|_| p.contains('/'))
                .unwrap_or("root")
                .to_string();
            let label = p.rsplit('/').next().unwrap_or(p).to_string();
            GraphNode {
                id: p.clone(),
                label,
                group,
                lang: n.lang.clone(),
                degree: deg,
                symbols: n.symbols.len(),
            }
        })
        .collect();
    all_nodes.sort_by(|a, b| b.degree.cmp(&a.degree).then_with(|| a.id.cmp(&b.id)));
    all_nodes.truncate(250);
    let kept: BTreeSet<&str> = all_nodes.iter().map(|n| n.id.as_str()).collect();
    let mut edges: Vec<GraphEdge> = Vec::new();
    for (src, targets) in &outgoing {
        if !kept.contains(src.as_str()) {
            continue;
        }
        for tgt in targets {
            if src != tgt && kept.contains(tgt.as_str()) {
                edges.push(GraphEdge {
                    source: src.clone(),
                    target: tgt.clone(),
                });
                if edges.len() >= 800 {
                    break;
                }
            }
        }
        if edges.len() >= 800 {
            break;
        }
    }

    let total_symbols = map.files.values().map(|n| n.symbols.len()).sum();
    CodeMapOverview {
        head_sha: map.head_sha.clone(),
        total_files: map.files.len(),
        total_symbols,
        hubs,
        orphans,
        nodes: all_nodes,
        edges,
    }
}

pub fn impact(map: &CodeMap, target_query: &str) -> ImpactReport {
    let target_norm = normalize_rel(target_query);
    let target = if map.files.contains_key(&target_norm) {
        target_norm
    } else {
        map.files
            .keys()
            .find(|p| p.ends_with(&target_norm) || stem_of(p) == target_norm)
            .cloned()
            .unwrap_or(target_norm)
    };
    let (_outgoing, incoming) = build_edges(map);
    let mut visited = BTreeSet::new();
    visited.insert(target.clone());

    let mut hop1 = Vec::new();
    let mut queue = VecDeque::new();
    if let Some(deps) = incoming.get(&target) {
        for d in deps {
            if visited.insert(d.clone()) {
                hop1.push(d.clone());
                queue.push_back(d.clone());
            }
        }
    }
    let mut hop2 = Vec::new();
    while let Some(cur) = queue.pop_front() {
        if let Some(deps) = incoming.get(&cur) {
            for d in deps {
                if visited.insert(d.clone()) {
                    hop2.push(d.clone());
                }
            }
        }
    }
    hop1.sort();
    hop2.sort();
    ImpactReport { target, hop1, hop2 }
}

/// CLI entrypoint: `trio codemap [room-dir] [refresh|hubs|orphans|impact <file>] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut positional: Vec<String> = Vec::new();
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => positional.push(s.to_string()),
        }
    }
    let is_subcmd = |s: &str| matches!(s, "refresh" | "hubs" | "orphans" | "impact");
    let (root, rest) = if let Some(first) = positional.first() {
        if is_subcmd(first) {
            (std::env::current_dir().map_err(|e| e.to_string())?, &positional[..])
        } else {
            (PathBuf::from(first), &positional[1..])
        }
    } else {
        (std::env::current_dir().map_err(|e| e.to_string())?, &positional[..])
    };

    let sub = rest.first().map(String::as_str).unwrap_or("hubs");
    match sub {
        "refresh" => {
            let (_map, summary) = refresh(&root)?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "codemap refreshed: {} files ({} reparsed, {} cached, {} removed)",
                    summary.total_files, summary.reparsed, summary.cached, summary.removed
                );
            }
        }
        "hubs" | "orphans" => {
            let (map, _) = refresh(&root)?;
            let ov = overview(&map, 15);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&ov).map_err(|e| e.to_string())?);
            } else if sub == "orphans" {
                println!("orphans ({}):", ov.orphans.len());
                for o in &ov.orphans {
                    println!("  {o}");
                }
            } else {
                println!("codemap: {} files, {} symbols", ov.total_files, ov.total_symbols);
                for h in &ov.hubs {
                    println!("  {:40} in={:<3} out={:<3} syms={}", h.path, h.in_degree, h.out_degree, h.symbols);
                }
            }
        }
        "impact" => {
            let Some(target) = rest.get(1) else {
                return Err("usage: trio codemap [room-dir] impact <file> [--json]".into());
            };
            let (map, _) = refresh(&root)?;
            let rep = impact(&map, target);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?);
            } else {
                println!("impact for {}:", rep.target);
                println!("  hop1 ({}): {}", rep.hop1.len(), rep.hop1.join(", "));
                println!("  hop2 ({}): {}", rep.hop2.len(), rep.hop2.join(", "));
            }
        }
        other => return Err(format!("unknown codemap subcommand: {other}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_refresh_caches_unchanged_and_tracks_impact() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-codemap-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/core.rs"), "pub fn helper() {}\npub struct Core;\n").unwrap();
        std::fs::write(root.join("src/mid.rs"), "use crate::core::helper;\npub fn run() {}\n").unwrap();
        std::fs::write(root.join("src/top.ts"), "import { x } from './mid';\nexport function start() {}\n").unwrap();

        let (m1, s1) = refresh(&root).unwrap();
        assert_eq!(s1.total_files, 3);
        assert_eq!(s1.reparsed, 3);
        assert_eq!(s1.cached, 0);

        let (_m2, s2) = refresh(&root).unwrap();
        assert_eq!(s2.reparsed, 0);
        assert_eq!(s2.cached, 3);

        let imp = impact(&m1, "src/core.rs");
        assert_eq!(imp.hop1, vec!["src/mid.rs".to_string()]);
        assert_eq!(imp.hop2, vec!["src/top.ts".to_string()]);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn python_extraction_skips_private_defs() {
        let (syms, imps) = extract_python("import os\nfrom utils import run\ndef public_fn():\n    pass\ndef _priv():\n    pass\nclass Model:\n    pass\n");
        assert_eq!(syms, vec!["Model".to_string(), "public_fn".to_string()]);
        assert!(imps.contains(&"os".to_string()));
        assert!(imps.contains(&"utils".to_string()));
    }

    #[test]
    fn incremental_refresh_equals_cold_rebuild() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-codemap-eq-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "pub fn one() {}\n").unwrap();
        std::fs::write(root.join("src/b.rs"), "use crate::a;\npub fn two() {}\n").unwrap();
        let _ = refresh(&root).unwrap();

        // Mutate one file, add one file, delete one file.
        std::fs::write(root.join("src/a.rs"), "pub fn one_v2() {}\npub struct S;\n").unwrap();
        std::fs::write(root.join("src/c.py"), "def greet():\n    pass\n").unwrap();
        std::fs::remove_file(root.join("src/b.rs")).unwrap();

        let (inc, stats) = refresh(&root).unwrap();
        assert_eq!(stats.reparsed, 2);
        assert_eq!(stats.removed, 1);

        let _ = std::fs::remove_file(root.join(INDEX_REL));
        let (cold, _) = refresh(&root).unwrap();
        assert_eq!(inc.files, cold.files);
        let _ = std::fs::remove_dir_all(root);
    }
}
