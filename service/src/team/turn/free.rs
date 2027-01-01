//! In "Edit freely" some agents still ask before each edit. Trio says yes for the person, but only to an edit whose
//! files are all known and all in the project.

use crate::team::room::Room;
use crate::team::turn::steps::raw_command;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// What is in here decides what other programs run or allow, so somebody has to look.
const OTHERS: &[&str] = &[".git", ".trio", ".claude", ".codex", ".agents", ".gemini", ".opencode", ".idea", ".vscode"];

/// Every file a step names, wherever its agent writes that.
pub(crate) fn files_of(call: &Value) -> BTreeSet<String> {
    let raw = &call["rawInput"];
    let listed =
        |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| x["path"].as_str().map(String::from)).collect() };
    let mut all: BTreeSet<String> = listed(&call["locations"]).into_iter().chain(listed(&call["content"])).collect();
    all.extend(
        ["filePath", "file_path", "path", "AbsolutePath", "TargetFile", "notebook_path"]
            .iter()
            .filter_map(|k| raw[*k].as_str().map(String::from)),
    );
    all.extend(raw["changes"].as_object().into_iter().flat_map(|c| c.keys().cloned()));
    all
}

/// Whether writing to `path` stays in `place`, also where a folder on the way is a link to somewhere else.
fn stays(place: &str, path: &str) -> bool {
    let Ok(home) = std::fs::canonicalize(place) else { return false };
    let full = Path::new(place).join(path);
    let named = |c: Component| matches!(c, Component::Normal(n) if OTHERS.contains(&n.to_string_lossy().to_lowercase().trim_end_matches(['.', ' '])));
    if full.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    // The file may be new, and folders on the way to it.
    let mut there: PathBuf = full.clone();
    let mut rest = Vec::new();
    while std::fs::symlink_metadata(&there).is_err() {
        let Some(n) = there.file_name().map(|n| n.to_os_string()) else { return false };
        rest.push(n);
        there.pop();
    }
    // A link to nothing is not followed: who knows where it would be made.
    let Ok(real) = std::fs::canonicalize(&there) else { return false };
    let real = rest.iter().rev().fold(real, |r, n| r.join(n));
    // Windows: `a.txt:hidden` is a second file in the first.
    let plain = |c: Component| matches!(c, Component::Normal(n) if !n.to_string_lossy().contains(':'));
    real.strip_prefix(&home).is_ok_and(|p| p.components().next().is_some() && p.components().all(|c| plain(c) && !named(c)))
}

impl Room {
    /// Whether the person already said yes to this by choosing the mode. An agent can still have a stricter one: it gets
    /// the new one with its next turn.
    pub(crate) fn free_to_edit(&self, seat: &str, call: &Value, kind: Option<&str>) -> bool {
        let d = &self.desks[seat];
        let id = call["toolCallId"].as_str().unwrap_or("");
        let mut files = files_of(call);
        files.extend(d.files.get(id).into_iter().flatten().cloned());
        self.chat.seat(seat).is_some_and(|s| [crate::team::modes::EDIT, crate::team::modes::AUTO].contains(&s.mode.as_str()))
            && kind == Some("edit")
            && !d.stopping
            && raw_command(call).is_none()
            && !d.full.get(id).is_some_and(|f| f.0)
            && !files.is_empty()
            && files.iter().all(|f| stays(self.spot(seat), f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_in_the_project() {
        let d = std::env::temp_dir().join(format!("trio-free-{}", std::process::id()));
        std::fs::create_dir_all(d.join("work/src")).unwrap();
        std::fs::create_dir_all(d.join("work2")).unwrap();
        let place = d.join("work").display().to_string();
        let inside = |p: &str| stays(&place, p);
        for p in ["a.txt", "src/new/deep/b.rs", "src", ".gitignore", ".github/x.yml", &d.join("work/src/c.rs").display().to_string()] {
            assert!(inside(p), "{p}");
        }
        let other = d.join("work2/a.txt").display().to_string();
        for p in [
            "../a.txt",
            "src/../../a",
            "",
            ".",
            ".git/hooks/pre-commit",
            ".GIT/config",
            "src/.claude/settings.json",
            "/etc/hosts",
            &other,
            &place,
        ] {
            assert!(!inside(p), "{p}");
        }
        #[cfg(windows)]
        for p in ["C:/Windows/x", "a.txt:b", ".git./config", r"\\server\x\y"] {
            assert!(!inside(p), "{p}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.join("work2"), d.join("work/out")).unwrap();
            std::os::unix::fs::symlink(d.join("nowhere"), d.join("work/loose")).unwrap();
            assert!(!inside("out/a.txt") && !inside("loose"));
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn every_way_to_name_a_file() {
        let call = serde_json::json!({ "locations": [{ "path": "a" }], "content": [{ "type": "diff", "path": "b" }], "rawInput": { "file_path": "c", "changes": { "d": {}, "e": {} } } });
        assert_eq!(files_of(&call).into_iter().collect::<String>(), "abcde");
    }
}
