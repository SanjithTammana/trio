//! Named subproject folder groups and context refinement for Trio rooms.
//!
//! Stores `[groups.<name>]` in `.trio/room.toml` under `room.toml.lock`, preserving
//! comments, inline tables, CRLF line endings, and `[agents.*]` blocks verbatim.

use crate::room::{GroupCfg, RoomCfg};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml_edit::{Array, DocumentMut, Item, Table, Value};

const MAX_CFG_BYTES: u64 = 1024 * 1024;
const MAX_GROUPS: usize = 32;
const MAX_FOLDERS_PER_GROUP: usize = 16;
const MAX_CONTEXT_CHARS: usize = 2000;

fn validate_group_name(raw: &str) -> Result<String, String> {
    let name = raw.trim().to_ascii_lowercase();
    if name.is_empty() || name.len() > 48 {
        return Err("group name must be 1..=48 characters".into());
    }
    if !name
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
    {
        return Err(format!("invalid group name `{name}` (use a-z, 0-9, -, _)"));
    }
    Ok(name)
}

/// Platform-independent validation for relative slash-separated folder paths.
/// Rejects leading slashes, drive prefixes (`C:/...`), and `.` / `..` segments on all OSes.
fn validate_folder(raw: &str) -> Result<String, String> {
    let norm = raw.trim().replace('\\', "/");
    if norm.is_empty() || norm.len() > 240 {
        return Err("folder path must be 1..=240 characters".into());
    }
    if norm.starts_with('/') || norm.contains(':') {
        return Err(format!("folder `{norm}` must be a relative path without drive prefix"));
    }
    let mut parts = Vec::new();
    for seg in norm.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return Err(format!("invalid folder path `{norm}`"));
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        return Err(format!("invalid folder path `{norm}`"));
    }
    Ok(parts.join("/"))
}

fn validate_skills(raw: Vec<String>) -> Result<Vec<String>, String> {
    let mut skills = BTreeSet::new();
    for s in raw {
        let sk = s.trim().to_ascii_lowercase();
        if !sk.is_empty() {
            if sk.len() > 64
                || !sk
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
            {
                return Err(format!("invalid skill name `{sk}`"));
            }
            skills.insert(sk);
        }
    }
    Ok(skills.into_iter().collect())
}

fn validate_folders(raw: Vec<String>) -> Result<Vec<String>, String> {
    if raw.len() > MAX_FOLDERS_PER_GROUP {
        return Err(format!("a group can have at most {MAX_FOLDERS_PER_GROUP} folders"));
    }
    let mut folders = BTreeSet::new();
    for f in raw {
        folders.insert(validate_folder(&f)?);
    }
    Ok(folders.into_iter().collect())
}

fn validate_context(raw: Option<String>) -> Result<Option<String>, String> {
    let Some(ctx) = raw else {
        return Ok(None);
    };
    let trimmed = ctx.trim();
    if trimmed.chars().count() > MAX_CONTEXT_CHARS {
        return Err(format!("group context cannot exceed {MAX_CONTEXT_CHARS} characters"));
    }
    Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
}

/// List configured groups in `.trio/room.toml` (redacting TOML parse errors).
pub fn list(room_root: &Path) -> Result<BTreeMap<String, GroupCfg>, String> {
    let cfg = crate::spend::read_room_cfg(room_root)
        .map_err(|_| "could not read or parse room.toml".to_string())?;
    Ok(cfg.groups)
}

fn edit_room_toml<F>(
    room_root: &Path,
    create_if_missing: bool,
    f: F,
) -> Result<BTreeMap<String, GroupCfg>, String>
where
    F: FnOnce(&mut DocumentMut, &RoomCfg) -> Result<(), String>,
{
    let trio_dir = room_root.join(".trio");
    let toml_path = trio_dir.join("room.toml");
    if !create_if_missing && !toml_path.exists() {
        return Ok(BTreeMap::new());
    }
    if create_if_missing {
        std::fs::create_dir_all(&trio_dir).map_err(|e| e.to_string())?;
    }
    let _lock = crate::oslock::hold(&toml_path.with_extension("toml.lock"), Duration::from_secs(5))?;

    let raw = match std::fs::symlink_metadata(&toml_path) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err("room.toml must be a regular non-symlink file".into());
        }
        Ok(_) => {
            let file = File::open(&toml_path).map_err(|e| e.to_string())?;
            let mut s = String::new();
            file.take(MAX_CFG_BYTES + 1)
                .read_to_string(&mut s)
                .map_err(|e| e.to_string())?;
            if s.len() as u64 > MAX_CFG_BYTES {
                return Err("room.toml exceeded 1 MiB limit".into());
            }
            s
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !create_if_missing {
                return Ok(BTreeMap::new());
            }
            String::new()
        }
        Err(e) => return Err(e.to_string()),
    };

    let use_crlf = raw.contains("\r\n");
    let mut doc: DocumentMut = raw
        .parse::<DocumentMut>()
        .map_err(|_| "existing room.toml has invalid TOML syntax".to_string())?;
    let current_cfg: RoomCfg = if raw.trim().is_empty() {
        RoomCfg::default()
    } else {
        toml::from_str(&raw).map_err(|_| "existing room.toml failed schema validation".to_string())?
    };

    f(&mut doc, &current_cfg)?;

    let mut rendered = doc.to_string();
    if use_crlf {
        rendered = rendered.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if rendered.len() as u64 > MAX_CFG_BYTES {
        return Err("updated room.toml would exceed 1 MiB limit".into());
    }
    let parsed: RoomCfg = toml::from_str(&rendered)
        .map_err(|_| "updated room.toml failed schema validation".to_string())?;
    crate::sys::write_atomic(&toml_path, rendered.as_bytes()).map_err(|e| e.to_string())?;
    Ok(parsed.groups)
}

/// Insert or update a named subproject group under `room.toml.lock`.
/// Preserves existing `skills` when `skills_patch` is `None`, and supports inline `[groups]` tables.
pub fn upsert_patch(
    room_root: &Path,
    raw_name: &str,
    folders: Vec<String>,
    context: Option<String>,
    skills_patch: Option<Vec<String>>,
) -> Result<BTreeMap<String, GroupCfg>, String> {
    let name = validate_group_name(raw_name)?;
    let folders = validate_folders(folders)?;
    let context = validate_context(context)?;
    let skills = match skills_patch {
        Some(s) => Some(validate_skills(s)?),
        None => None,
    };

    edit_room_toml(room_root, true, move |doc, current| {
        if current.groups.len() >= MAX_GROUPS && !current.groups.contains_key(&name) {
            return Err(format!("cannot exceed {MAX_GROUPS} groups per room"));
        }
        if doc.get("groups").is_none() {
            doc["groups"] = Item::Table(Table::new());
        }
        let groups_tbl = doc
            .get_mut("groups")
            .and_then(Item::as_table_like_mut)
            .ok_or("`groups` in room.toml is not a table")?;

        if groups_tbl.get(&name).is_none() {
            groups_tbl.insert(&name, Item::Table(Table::new()));
        }
        let entry = groups_tbl
            .get_mut(&name)
            .and_then(Item::as_table_like_mut)
            .ok_or("group entry in room.toml is not a table")?;

        let mut f_arr = Array::new();
        for f in folders {
            f_arr.push(f);
        }
        entry.insert("folders", Item::Value(Value::Array(f_arr)));

        match context {
            Some(ctx) => {
                entry.insert("context", Item::Value(Value::from(ctx)));
            }
            None => {
                entry.remove("context");
            }
        }
        if let Some(sk) = skills {
            if sk.is_empty() {
                entry.remove("skills");
            } else {
                let mut s_arr = Array::new();
                for s in sk {
                    s_arr.push(s);
                }
                entry.insert("skills", Item::Value(Value::Array(s_arr)));
            }
        }
        Ok(())
    })
}

/// Remove a named subproject group under `room.toml.lock` (never creates `room.toml` if missing).
pub fn remove(room_root: &Path, raw_name: &str) -> Result<BTreeMap<String, GroupCfg>, String> {
    let name = validate_group_name(raw_name)?;
    edit_room_toml(room_root, false, move |doc, _| {
        if let Some(groups_tbl) = doc.get_mut("groups").and_then(Item::as_table_like_mut) {
            groups_tbl.remove(&name);
        }
        Ok(())
    })
}

/// CLI entry point for `trio group [room-dir] list | set <name> [--folder <rel>]... [--skill <s>]... [--context "<text>"] | remove <name> [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut json_out = false;
    let mut rest = Vec::new();
    for a in args {
        if a == "--json" {
            json_out = true;
        } else {
            rest.push(a.clone());
        }
    }
    let (root, sub_args) = match rest.first().map(String::as_str) {
        Some("list" | "set" | "remove") => (
            std::env::current_dir().map_err(|e| format!("current_dir: {e}"))?,
            &rest[..],
        ),
        Some(dir) if rest.len() >= 2 => (PathBuf::from(dir), &rest[1..]),
        _ => return Err(usage().into()),
    };
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;

    let groups = match sub_args.first().map(String::as_str) {
        Some("list") => list(&root)?,
        Some("remove") => {
            let name = sub_args.get(1).ok_or(usage())?;
            remove(&root, name)?
        }
        Some("set") => {
            let name = sub_args.get(1).ok_or(usage())?;
            let mut folders = Vec::new();
            let mut skills = Vec::new();
            let mut saw_skill = false;
            let mut context = None;
            let mut i = 2usize;
            while i < sub_args.len() {
                match sub_args[i].as_str() {
                    "--folder" => {
                        i += 1;
                        folders.push(sub_args.get(i).ok_or("--folder requires a path")?.clone());
                    }
                    "--skill" => {
                        i += 1;
                        saw_skill = true;
                        skills.push(sub_args.get(i).ok_or("--skill requires a name")?.clone());
                    }
                    "--context" => {
                        i += 1;
                        context = Some(sub_args.get(i).ok_or("--context requires text")?.clone());
                    }
                    _ => return Err(usage().into()),
                }
                i += 1;
            }
            let skills_patch = saw_skill.then_some(skills);
            upsert_patch(&root, name, folders, context, skills_patch)?
        }
        _ => return Err(usage().into()),
    };

    if json_out {
        println!("{}", serde_json::to_string_pretty(&groups).map_err(|e| e.to_string())?);
    } else if groups.is_empty() {
        println!("no groups configured");
    } else {
        for (name, g) in &groups {
            println!("  {name}: {:?}", g.folders);
            if let Some(ctx) = &g.context {
                println!("    context: {ctx}");
            }
        }
    }
    Ok(())
}

fn usage() -> &'static str {
    "usage: trio group [room-dir] list | set <name> [--folder <rel>]... [--skill <s>]... [--context \"<text>\"] | remove <name> [--json]"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_list_remove_preserves_inline_table_skills_and_blocks_traversal() {
        let dir = std::env::temp_dir().join(format!("trio-groups-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".trio")).expect("mkdir .trio");
        std::fs::write(
            dir.join(".trio").join("room.toml"),
            "# keep comment\nme = \"sanjith\"\ngroups = { docs = { folders = [\"docs\"] } }\n\n[agents.claude]\nenabled = true\nsession = \"s1\"\n",
        )
        .expect("write room.toml");

        upsert_patch(
            &dir,
            "Backend",
            vec!["src\\api".into(), "src/api".into(), "tests".into()],
            Some("Rust axum API surface".into()),
            Some(vec!["audit".into()]),
        )
        .expect("upsert backend");

        // Updating folders without skills_patch must preserve existing skills.
        upsert_patch(
            &dir,
            "backend",
            vec!["src/api".into()],
            Some("Updated note".into()),
            None,
        )
        .expect("update backend");

        let listed = list(&dir).expect("list");
        assert!(listed.contains_key("docs"), "inline table sibling must be preserved");
        assert_eq!(listed["backend"].folders, vec!["src/api"]);
        assert_eq!(listed["backend"].skills, vec!["audit"]);
        assert_eq!(listed["backend"].context.as_deref(), Some("Updated note"));

        // Reject traversal, drive prefixes, and bad names.
        assert!(upsert_patch(&dir, "bad", vec!["../secret".into()], None, None).is_err());
        assert!(upsert_patch(&dir, "bad", vec!["C:/work/src".into()], None, None).is_err());
        assert!(upsert_patch(&dir, "bad;name", vec![], None, None).is_err());

        remove(&dir, "docs").expect("remove inline docs");
        let after_rm = list(&dir).expect("list after remove");
        assert!(!after_rm.contains_key("docs"));
        assert!(after_rm.contains_key("backend"));

        let raw = std::fs::read_to_string(dir.join(".trio").join("room.toml")).expect("read");
        assert!(raw.contains("# keep comment"));
        assert!(raw.contains("[agents.claude]"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_missing_does_not_create_room_toml() {
        let dir = std::env::temp_dir().join(format!("trio-groups-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let res = remove(&dir, "missing").expect("remove missing");
        assert!(res.is_empty());
        assert!(!dir.join(".trio").join("room.toml").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
