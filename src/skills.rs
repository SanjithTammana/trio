//! Portable `SKILL.md` discovery and porting across `.trio/skills`, `.agents/skills`,
//! `.claude/skills`, `.cursor/skills`, and `~/.trio/skills`.
//!
//! Only lightweight `(name, description, path)` metadata is loaded into a wake's stable prefix
//! (progressive disclosure); agents read the full `SKILL.md` on demand when a task matches.

use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const SKILLS_CAP: usize = 32;
const IMPORT_FILES_CAP: usize = 64;
const IMPORT_BYTES_CAP: u64 = 2 * 1024 * 1024;
const SKILL_MD_CAP: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// Parse `(name, description)` from leading YAML frontmatter (`---` ... `---`).
fn parse_frontmatter(text: &str, fallback_name: &str) -> Option<(String, String)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut name: Option<String> = None;
    let mut desc: Option<String> = None;
    let mut closed = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            closed = true;
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            let v = v.trim().trim_matches('"').trim_matches('\'').trim();
            if k == "name" && !v.is_empty() {
                name = Some(v.to_ascii_lowercase());
            } else if k == "description" && !v.is_empty() {
                desc = Some(v.to_string());
            }
        }
    }
    if !closed {
        return None;
    }
    let final_name = name.unwrap_or_else(|| fallback_name.to_ascii_lowercase());
    if !valid_name(&final_name) {
        return None;
    }
    let desc = crate::model::clip(&desc?, 200);
    (!desc.is_empty()).then_some((final_name, desc))
}

fn read_skill_dir(root_canon: &Path, dir: &Path) -> Option<Skill> {
    let meta = std::fs::symlink_metadata(dir).ok()?;
    if meta.file_type().is_symlink() {
        let target = std::fs::canonicalize(dir).ok()?;
        if !target.starts_with(root_canon) {
            return None;
        }
    } else if !meta.is_dir() {
        return None;
    }
    let md = dir.join("SKILL.md");
    let md_meta = std::fs::symlink_metadata(&md).ok()?;
    if md_meta.file_type().is_symlink() || !md_meta.is_file() || md_meta.len() > SKILL_MD_CAP {
        return None;
    }
    let text = std::fs::read_to_string(&md).ok()?;
    let fallback = dir.file_name()?.to_str()?;
    let (name, description) = parse_frontmatter(&text, fallback)?;
    Some(Skill { name, description, path: md })
}

/// Discover portable `SKILL.md` skills in precedence order, deduplicated by lowercase `name` and
/// sorted by `name` for byte-stable prompt prefixes.
pub fn discover(root: &Path, extra_dirs: &[PathBuf]) -> Vec<Skill> {
    let mut roots: Vec<PathBuf> = vec![
        root.join(".trio").join("skills"),
        root.join(".agents").join("skills"),
        root.join(".claude").join("skills"),
        root.join(".cursor").join("skills"),
    ];
    for d in extra_dirs {
        roots.push(if d.is_absolute() { d.clone() } else { root.join(d) });
    }
    if let Some(home) = crate::paths::trio_home() {
        roots.push(home.join("skills"));
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for base in roots {
        let Ok(base_canon) = std::fs::canonicalize(&base) else { continue };
        let Ok(entries) = std::fs::read_dir(&base) else { continue };
        for entry in entries.flatten() {
            if let Some(skill) = read_skill_dir(&base_canon, &entry.path())
                && seen.insert(skill.name.clone())
            {
                out.push(skill);
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.truncate(SKILLS_CAP);
    out
}

/// Port a skill folder (`SKILL.md` plus optional regular files) into `room_root/.trio/skills/<name>/`.
/// Symlinks are skipped and total size/count are bounded.
pub fn import_skill(room_root: &Path, src_dir: &Path) -> Result<Skill, String> {
    let src_canon = std::fs::canonicalize(src_dir).map_err(|e| format!("{}: {e}", src_dir.display()))?;
    if !src_canon.is_dir() {
        return Err(format!("{} is not a directory", src_dir.display()));
    }
    let skill = read_skill_dir(&src_canon, &src_canon).ok_or_else(|| format!("{} has no valid SKILL.md (needs --- frontmatter with name and description)", src_dir.display()))?;
    if skill.name.contains("..") || skill.name.contains('/') || skill.name.contains('\\') {
        return Err(format!("invalid skill name: {}", skill.name));
    }

    let skills_dir = room_root.join(".trio").join("skills");
    if let Ok(meta) = std::fs::symlink_metadata(&skills_dir)
        && meta.file_type().is_symlink()
    {
        return Err(format!("{} is a symlink", skills_dir.display()));
    }
    let dest_root = skills_dir.join(&skill.name);
    if std::fs::symlink_metadata(&dest_root).is_ok() {
        return Err(format!("skill {} already exists at {}; remove it first", skill.name, dest_root.display()));
    }
    let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut total_bytes: u64 = 0;
    collect_files(&src_canon, &src_canon, &dest_root, 0, &mut files, &mut total_bytes)?;

    let staging = crate::sys::temp_beside(&dest_root);
    std::fs::create_dir_all(&skills_dir).map_err(|e| format!("{}: {e}", skills_dir.display()))?;
    let res = (|| -> Result<(), String> {
        for (src_file, dst_file) in &files {
            let rel = dst_file.strip_prefix(&dest_root).map_err(|e| e.to_string())?;
            let staged_file = staging.join(rel);
            use std::io::Read;
            let mut bytes = Vec::new();
            std::fs::File::open(src_file)
                .map_err(|e| format!("{}: {e}", src_file.display()))?
                .take(IMPORT_BYTES_CAP + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("{}: {e}", src_file.display()))?;
            if bytes.len() as u64 > IMPORT_BYTES_CAP {
                return Err("skill exceeds 2 MB limit".into());
            }
            crate::sys::write_atomic(&staged_file, &bytes).map_err(|e| format!("{}: {e}", staged_file.display()))?;
        }
        if files.is_empty() {
            std::fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
        }
        crate::sys::replace(&staging, &dest_root).map_err(|e| format!("{}: {e}", dest_root.display()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    res?;
    Ok(Skill { name: skill.name, description: skill.description, path: dest_root.join("SKILL.md") })
}

fn collect_files(root: &Path, dir: &Path, dest: &Path, depth: usize, out: &mut Vec<(PathBuf, PathBuf)>, total_bytes: &mut u64) -> Result<(), String> {
    if depth > 4 {
        return Err("skill directory nesting exceeds 4 levels".into());
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries.take(256).flatten() {
        let p = entry.path();
        let meta = std::fs::symlink_metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let rel_name = name.to_string_lossy();
        if rel_name == ".git" || rel_name == ".." {
            continue;
        }
        let dst = dest.join(&name);
        if meta.is_dir() {
            collect_files(root, &p, &dst, depth + 1, out, total_bytes)?;
        } else if meta.is_file() {
            if out.len() >= IMPORT_FILES_CAP {
                return Err(format!("skill exceeds {IMPORT_FILES_CAP} files"));
            }
            *total_bytes = total_bytes.saturating_add(meta.len());
            if *total_bytes > IMPORT_BYTES_CAP {
                return Err("skill exceeds 2 MB limit".into());
            }
            if p.starts_with(root) {
                out.push((p, dst));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let d = std::env::temp_dir().join(format!("trio-skills-{tag}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_skill(dir: &Path, name: &str, desc: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {desc}\n---\n\n# {name}\n")).unwrap();
    }

    #[test]
    fn discover_respects_precedence_dedups_and_sorts() {
        let tmp = TempDir::new("disc");
        write_skill(&tmp.0.join(".claude/skills/alpha"), "alpha", "from claude");
        write_skill(&tmp.0.join(".trio/skills/alpha"), "alpha", "from trio");
        write_skill(&tmp.0.join(".agents/skills/zeta"), "zeta", "from agents");
        write_skill(&tmp.0.join(".cursor/skills/beta"), "beta", "from cursor");

        let found = discover(&tmp.0, &[]);
        let summary: Vec<(&str, &str)> = found.iter().map(|s| (s.name.as_str(), s.description.as_str())).collect();
        assert_eq!(summary, vec![("alpha", "from trio"), ("beta", "from cursor"), ("zeta", "from agents")]);
    }

    #[test]
    fn import_skill_copies_files_and_rejects_invalid_skill() {
        let tmp = TempDir::new("imp");
        let room = tmp.0.join("room");
        std::fs::create_dir_all(&room).unwrap();
        let src = tmp.0.join("src-skill");
        write_skill(&src, "my-skill", "Does useful checks");
        std::fs::create_dir_all(src.join("scripts")).unwrap();
        std::fs::write(src.join("scripts/run.txt"), "ok").unwrap();

        let imported = import_skill(&room, &src).unwrap();
        assert_eq!(imported.name, "my-skill");
        assert!(room.join(".trio/skills/my-skill/SKILL.md").is_file());
        assert!(room.join(".trio/skills/my-skill/scripts/run.txt").is_file());

        let bad = tmp.0.join("bad-skill");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("SKILL.md"), "no frontmatter").unwrap();
        assert!(import_skill(&room, &bad).is_err());
    }
}
