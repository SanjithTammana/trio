//! Just-in-time flat trait context router for Trio rooms.
//!
//! Adapts ClaudeOS's interface-inheritance model (thin skill core + addressable sibling
//! trait blocks) into deterministic, budget-bounded routing so only matching cores and
//! matching trait blocks enter the prompt.

use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_SKILL_BYTES: u64 = 256 * 1024;
const MAX_BLOCK_BYTES: u64 = 64 * 1024;
const MAX_BLOCKS_PER_SKILL: usize = 16;
const MAX_BLOCKS_SCAN: usize = 64;
const MAX_QUERY_BYTES: usize = 1024;
const MAX_QUERY_TERMS: usize = 32;
const DEFAULT_BUDGET_TOKENS: usize = 4000;

#[derive(Debug, Clone, Serialize)]
pub struct ContextItem {
    pub skill: String,
    pub block: Option<String>,
    pub path: String,
    pub score: usize,
    pub est_tokens: usize,
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkippedItem {
    pub skill: String,
    pub block: Option<String>,
    pub reason: &'static str,
    pub est_tokens: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContextSlice {
    pub room: String,
    pub query: String,
    pub budget_tokens: usize,
    pub est_tokens: usize,
    pub total_available_tokens: usize,
    pub tokens_saved: usize,
    pub included: Vec<ContextItem>,
    pub skipped: Vec<SkippedItem>,
}

#[derive(Default)]
struct FrontmatterMeta {
    triggers: Vec<String>,
    blocks: Vec<String>,
    body: String,
}

fn parse_list(raw: &str) -> Vec<String> {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_meta_and_body(text: &str) -> FrontmatterMeta {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut iter = text.split_inclusive('\n');
    let Some(first) = iter.next() else {
        return FrontmatterMeta::default();
    };
    if first.trim() != "---" {
        return FrontmatterMeta { body: text.to_string(), ..Default::default() };
    }
    let mut meta = FrontmatterMeta::default();
    let mut closed = false;
    let mut consumed = first.len();
    for line in iter {
        consumed += line.len();
        if line.trim() == "---" {
            closed = true;
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            match k.trim() {
                "triggers" => meta.triggers = parse_list(v),
                "blocks" => meta.blocks = parse_list(v),
                _ => {}
            }
        }
    }
    if !closed {
        return FrontmatterMeta { body: text.to_string(), ..Default::default() };
    }
    meta.body = text.get(consumed..).unwrap_or("").trim().to_string();
    meta
}

/// Open `path` only if every component under `auth_root` is a non-symlink and the opened
/// handle itself is a regular file within `auth_root` and `<= cap` bytes.
fn read_regular_capped(auth_root: &Path, path: &Path, cap: u64) -> Option<String> {
    let root_canon = std::fs::canonicalize(auth_root).ok()?;
    let rel = path.strip_prefix(auth_root).ok()?;
    let mut cur = auth_root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(p) => cur.push(p),
            _ => return None,
        }
        let meta = std::fs::symlink_metadata(&cur).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
    }
    let path_canon = std::fs::canonicalize(&cur).ok()?;
    if !path_canon.starts_with(&root_canon) {
        return None;
    }
    let f = File::open(&path_canon).ok()?;
    let fmeta = f.metadata().ok()?;
    if !fmeta.is_file() || fmeta.len() > cap {
        return None;
    }
    let mut out = String::new();
    f.take(cap + 1).read_to_string(&mut out).ok()?;
    (out.len() as u64 <= cap).then_some(out)
}

fn normalize_safe_block_rel(raw: &str) -> Option<String> {
    let norm = raw.trim().replace('\\', "/");
    let p = Path::new(&norm);
    if p.is_absolute() || !norm.ends_with(".md") {
        return None;
    }
    let mut parts = Vec::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str()?.to_string()),
            _ => return None,
        }
    }
    if !(1..=2).contains(&parts.len()) {
        return None;
    }
    Some(parts.join("/"))
}

fn discover_blocks(skill_dir: &Path, declared: &[String]) -> Vec<(String, PathBuf)> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for b in declared {
        if let Some(norm) = normalize_safe_block_rel(b) {
            names.insert(norm);
        }
    }
    let blocks_dir = skill_dir.join("blocks");
    if let Ok(meta) = std::fs::symlink_metadata(&blocks_dir)
        && !meta.file_type().is_symlink()
        && meta.is_dir()
        && let Ok(entries) = std::fs::read_dir(&blocks_dir)
    {
        for entry in entries.take(MAX_BLOCKS_SCAN).flatten() {
            if let Some(name) = entry.file_name().to_str()
                && let Some(norm) = normalize_safe_block_rel(&format!("blocks/{name}"))
            {
                names.insert(norm);
            }
        }
    }
    names
        .into_iter()
        .map(|rel| {
            let p = skill_dir.join(&rel);
            (rel, p)
        })
        .collect()
}

fn tokenize_set(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect()
}

fn score_terms(query_terms: &HashSet<String>, triggers: &[String], name: &str, desc: &str) -> usize {
    if query_terms.is_empty() {
        return 0;
    }
    let trigger_terms: HashSet<String> = triggers.iter().flat_map(|t| tokenize_set(t)).collect();
    let name_terms = tokenize_set(name);
    let desc_terms = tokenize_set(desc);

    let mut score = 0usize;
    for q in query_terms {
        if trigger_terms.contains(q) {
            score += 3;
        }
        if name_terms.contains(q) {
            score += 2;
        }
        if desc_terms.contains(q) {
            score += 1;
        }
    }
    score
}

fn est_tokens(body: &str) -> usize {
    body.chars().count().div_ceil(4).max(1)
}

/// Resolve only the skill cores and sibling trait blocks needed for `query` within `budget_tokens`.
pub fn resolve(room_root: &Path, query: &str, budget_tokens: usize) -> Result<ContextSlice, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("context query must not be empty".into());
    }
    if query.len() > MAX_QUERY_BYTES {
        return Err(format!("context query exceeded {MAX_QUERY_BYTES} bytes"));
    }
    let budget = budget_tokens.clamp(256, 32_000);
    let cfg = crate::spend::read_room_cfg(room_root)?;
    let skills = crate::skills::discover(room_root, &cfg.skills);
    let q_terms: HashSet<String> = tokenize_set(query).into_iter().take(MAX_QUERY_TERMS).collect();

    struct SkillBundle {
        skill: String,
        path: String,
        score: usize,
        est_tokens: usize,
        body: String,
        blocks: Vec<ContextItem>,
    }

    let mut bundles = Vec::new();
    let mut skipped = Vec::new();
    let mut total_available = 0usize;

    for sk in skills {
        let skill_dir = sk.path.parent().unwrap_or(room_root);
        let Some(raw) = read_regular_capped(skill_dir, &sk.path, MAX_SKILL_BYTES) else {
            continue;
        };
        let meta = parse_meta_and_body(&raw);
        let core_toks = est_tokens(&meta.body);
        total_available += core_toks;
        let core_score = score_terms(&q_terms, &meta.triggers, &sk.name, &sk.description);

        // Do not read or score sibling trait blocks when the parent core does not match.
        if core_score == 0 {
            skipped.push(SkippedItem {
                skill: sk.name.clone(),
                block: None,
                reason: "unmatched",
                est_tokens: core_toks,
            });
            continue;
        }

        let mut matched_blocks = Vec::new();
        let mut valid_blocks = 0usize;
        for (rel, bpath) in discover_blocks(skill_dir, &meta.blocks) {
            if valid_blocks >= MAX_BLOCKS_PER_SKILL {
                break;
            }
            let Some(braw) = read_regular_capped(skill_dir, &bpath, MAX_BLOCK_BYTES) else {
                continue;
            };
            valid_blocks += 1;
            let bmeta = parse_meta_and_body(&braw);
            let btoks = est_tokens(&bmeta.body);
            total_available += btoks;
            let bscore = score_terms(&q_terms, &bmeta.triggers, &rel, &bmeta.body);
            if bscore > 0 {
                matched_blocks.push(ContextItem {
                    skill: sk.name.clone(),
                    block: Some(rel),
                    path: bpath.display().to_string(),
                    score: bscore,
                    est_tokens: btoks,
                    body: bmeta.body,
                });
            } else {
                skipped.push(SkippedItem {
                    skill: sk.name.clone(),
                    block: Some(rel),
                    reason: "unused_trait_block",
                    est_tokens: btoks,
                });
            }
        }
        matched_blocks.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.block.cmp(&b.block)));

        bundles.push(SkillBundle {
            skill: sk.name,
            path: sk.path.display().to_string(),
            score: core_score,
            est_tokens: core_toks,
            body: meta.body,
            blocks: matched_blocks,
        });
    }

    bundles.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.skill.cmp(&b.skill)));

    let mut used = 0usize;
    let mut included = Vec::new();
    for bundle in bundles {
        if used + bundle.est_tokens > budget {
            skipped.push(SkippedItem {
                skill: bundle.skill.clone(),
                block: None,
                reason: "over_budget",
                est_tokens: bundle.est_tokens,
            });
            // Never return a trait block without its parent core.
            for b in bundle.blocks {
                skipped.push(SkippedItem {
                    skill: b.skill,
                    block: b.block,
                    reason: "over_budget",
                    est_tokens: b.est_tokens,
                });
            }
            continue;
        }
        used += bundle.est_tokens;
        included.push(ContextItem {
            skill: bundle.skill,
            block: None,
            path: bundle.path,
            score: bundle.score,
            est_tokens: bundle.est_tokens,
            body: bundle.body,
        });
        for b in bundle.blocks {
            if used + b.est_tokens <= budget {
                used += b.est_tokens;
                included.push(b);
            } else {
                skipped.push(SkippedItem {
                    skill: b.skill,
                    block: b.block,
                    reason: "over_budget",
                    est_tokens: b.est_tokens,
                });
            }
        }
    }

    let tokens_saved = total_available.saturating_sub(used);
    Ok(ContextSlice {
        room: room_root.display().to_string(),
        query: query.to_string(),
        budget_tokens: budget,
        est_tokens: used,
        total_available_tokens: total_available,
        tokens_saved,
        included,
        skipped,
    })
}

/// CLI entry point for `trio context [room-dir] "<query>" [--budget N] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut positionals: Vec<String> = Vec::new();
    let mut budget = DEFAULT_BUDGET_TOKENS;
    let mut json_out = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_out = true,
            "--budget" => {
                i += 1;
                let raw = args.get(i).ok_or("--budget requires an integer")?;
                budget = raw.parse::<usize>().map_err(|_| format!("invalid --budget: {raw}"))?;
            }
            s if s.starts_with('-') => return Err(usage().into()),
            _ => positionals.push(args[i].clone()),
        }
        i += 1;
    }

    let (root, query) = match positionals.as_slice() {
        [q] => (std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?, q.clone()),
        [dir, q] => (PathBuf::from(dir), q.clone()),
        _ => return Err(usage().into()),
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let slice = resolve(&root, &query, budget)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&slice).map_err(|e| e.to_string())?);
    } else {
        println!(
            "context: {} included ({} / {} tok, saved {} tok)",
            slice.included.len(),
            slice.est_tokens,
            slice.budget_tokens,
            slice.tokens_saved
        );
        for item in &slice.included {
            let label = match &item.block {
                Some(b) => format!("{}:{}", item.skill, b),
                None => item.skill.clone(),
            };
            println!("  [score={}] {} (~{} tok)", item.score, label, item.est_tokens);
        }
    }
    Ok(())
}

fn usage() -> &'static str {
    "usage: trio context [room-dir] \"<query>\" [--budget N] [--json]"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_matching_core_and_trait_block_with_crlf_and_traversal_blocked() {
        let dir = std::env::temp_dir().join(format!("trio-context-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let audit_dir = dir.join(".trio").join("skills").join("audit");
        let ui_dir = dir.join(".trio").join("skills").join("ui");
        std::fs::create_dir_all(audit_dir.join("blocks")).expect("mkdir audit blocks");
        std::fs::create_dir_all(&ui_dir).expect("mkdir ui");

        // Create a real matching out-of-tree secret.md file to prove traversal is blocked.
        std::fs::write(
            dir.join(".trio").join("skills").join("secret.md"),
            "---\ntriggers: [security, gitleaks]\n---\nTOP_SECRET_LEAK\n",
        )
        .expect("write secret.md");

        std::fs::write(
            audit_dir.join("SKILL.md"),
            "---\r\nname: audit\r\ndescription: Security and code audit\r\ntriggers: [security, audit]\r\nblocks: [blocks\\sec.md, blocks/sec.md, ../secret.md]\r\n---\r\nCore audit steps.\r\n",
        )
        .expect("write audit skill");
        std::fs::write(
            audit_dir.join("blocks").join("sec.md"),
            "---\r\ntriggers: [gitleaks, security]\r\n---\r\nRun gitleaks and osv-scanner.\r\n",
        )
        .expect("write sec block");
        std::fs::write(
            audit_dir.join("blocks").join("perf.md"),
            "---\r\ntriggers: [benchmark, hyperfine]\r\n---\r\nRun hyperfine scaling.\r\n",
        )
        .expect("write perf block");
        std::fs::write(
            ui_dir.join("SKILL.md"),
            "---\r\nname: ui\r\ndescription: Frontend CSS layout\r\n---\r\nCSS rules.\r\n",
        )
        .expect("write ui skill");

        let slice = resolve(&dir, "security audit with gitleaks", 4000).expect("resolve");
        let sec_items: Vec<&ContextItem> = slice
            .included
            .iter()
            .filter(|i| i.block.as_deref() == Some("blocks/sec.md"))
            .collect();
        // Normalized backslash + slash declaration must not duplicate the block.
        assert_eq!(sec_items.len(), 1);
        assert_eq!(sec_items[0].body, "Run gitleaks and osv-scanner.");
        assert!(slice.included.iter().any(|i| i.skill == "audit" && i.block.is_none() && i.body == "Core audit steps."));
        assert!(!slice.included.iter().any(|i| i.body.contains("TOP_SECRET_LEAK")));
        assert!(!slice.included.iter().any(|i| i.block.as_deref() == Some("blocks/perf.md")));
        assert!(!slice.included.iter().any(|i| i.skill == "ui"));
        assert!(slice.tokens_saved > 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn budget_cap_never_returns_trait_without_parent_core() {
        let dir = std::env::temp_dir().join(format!("trio-context-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sk_dir = dir.join(".trio").join("skills").join("big");
        std::fs::create_dir_all(sk_dir.join("blocks")).expect("mkdir big");
        let big_body = "word ".repeat(600); // ~750 tokens > 256 budget
        std::fs::write(
            sk_dir.join("SKILL.md"),
            format!("---\nname: big\ndescription: big skill\ntriggers: [big]\n---\n{big_body}\n"),
        )
        .expect("write big skill");
        std::fs::write(
            sk_dir.join("blocks").join("tiny.md"),
            "---\ntriggers: [big]\n---\nTiny trait.\n",
        )
        .expect("write tiny block");

        let slice = resolve(&dir, "big", 256).expect("resolve");
        assert!(slice.est_tokens <= slice.budget_tokens);
        assert!(slice.included.is_empty(), "trait must not be included when parent core is over_budget");
        assert!(slice.skipped.iter().any(|s| s.reason == "over_budget"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
