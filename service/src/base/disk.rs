//! What a file or folder is called. The disk is asked, and not the name of the system: a Windows disk can tell `Foo` from
//! `foo`, most Mac disks do not, and a folder can have several names on each of them (links, short names, mapped drives).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `path` as Trio writes it: with `/`, without one at its end, without the mark Windows puts before long names, and with the
/// letter of a drive large. Drives have no case on any disk.
pub(crate) fn plain(path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.strip_prefix("//?/UNC/").map_or_else(|| p.strip_prefix("//?/").unwrap_or(&p).to_string(), |rest| format!("//{rest}"));
    let mut p = p.trim_end_matches('/').to_string();
    if let [b'a'..=b'z', b':', b'/', ..] = p.as_bytes() {
        p[..1].make_ascii_uppercase();
    }
    p
}

/// The name behind all the others, if it is there.
pub(crate) fn real(path: &str) -> Option<String> {
    std::fs::canonicalize(path).ok()?.to_str().map(plain)
}

/// What a folder is called, the longer name first: on a Mac `/var` is `/private/var`, and an agent can name either.
pub(crate) fn names(dir: &str) -> Vec<String> {
    let mut out: Vec<String> = real(dir).into_iter().chain([plain(dir)]).collect();
    out.dedup();
    out.sort_by_key(|n| std::cmp::Reverse(n.len()));
    out
}

/// Whether `Foo` and `foo` are one file in this folder.
pub(crate) fn one_case(dir: &str) -> bool {
    static KNOWN: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
    let known = |f: &mut dyn FnMut(&mut HashMap<String, bool>)| f(KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default());
    let mut have = None;
    known(&mut |k| have = k.get(dir).copied());
    if let Some(h) = have {
        return h;
    }
    // One that is gone cannot be asked. That is not kept: it may come back.
    let Some(asked) = ask(Path::new(dir)) else { return cfg!(any(windows, target_os = "macos")) };
    known(&mut |k| {
        k.insert(dir.into(), asked);
    });
    asked
}

/// The nearest folder with a letter in its name, written the other way round.
fn ask(dir: &Path) -> Option<bool> {
    let here = std::fs::canonicalize(dir).ok()?;
    let at = here.ancestors().find(|a| a.file_name().is_some_and(|n| n.to_string_lossy().bytes().any(|b| b.is_ascii_alphabetic())))?;
    let turned: String = at
        .file_name()?
        .to_str()?
        .chars()
        .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() })
        .collect();
    Some(std::fs::canonicalize(at.with_file_name(turned)).is_ok_and(|o: PathBuf| o == at))
}

/// Whether two names in the folder `dir` are one file's.
pub(crate) fn same_name(dir: &str, a: &str, b: &str) -> bool {
    a == b || a.eq_ignore_ascii_case(b) && one_case(dir)
}

/// What is left of `path` behind the folder `dir`, "" for the folder itself. None: it is not in there.
pub(crate) fn below<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let (head, rest) = (path.get(..dir.len())?, &path[dir.len()..]);
    ((rest.is_empty() || rest.starts_with('/')) && same_name(dir, head, dir)).then(|| rest.trim_start_matches('/'))
}

/// Whether two folders are the same one, however they are written.
pub(crate) fn same_folder(a: &str, b: &str) -> bool {
    plain(a) == plain(b) || real(a).is_some_and(|a| real(b) == Some(a))
}

/// Whether work in one folder can touch the other: the same one, or one inside the other.
pub(crate) fn overlap(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a.starts_with(&b) || b.starts_with(&a),
        _ => same_name(a, &plain(a), &plain(b)),
    }
}

/// The name something is kept under for this folder. It must stay what it is: with another one, what is kept is not found again.
pub(crate) fn kept_as(dir: &str) -> String {
    let p = plain(dir);
    if cfg!(windows) { p.to_lowercase() } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_known_by_all_its_names() {
        let d = std::env::temp_dir().join(format!("Trio-Names-{}", std::process::id()));
        std::fs::create_dir_all(d.join("In")).unwrap();
        let (dir, other) = (d.to_str().unwrap().to_string(), d.to_str().unwrap().replace("Trio-Names", "tRIO-nAMES"));
        // As the disk has it, whichever this is.
        let one = Path::new(&other).exists();
        assert_eq!((one_case(&dir), same_folder(&dir, &other), overlap(&other, &format!("{dir}/In"))), (one, one, one));
        assert!(
            same_folder(&dir, &format!("{dir}/")) && same_folder(&dir, &real(&dir).unwrap()) && !same_folder(&dir, &format!("{dir}/In"))
        );
        assert!(names(&dir).contains(&plain(&dir)) && names(&dir).contains(&real(&dir).unwrap()));
        let p = plain(&dir);
        assert_eq!(below(&format!("{p}/In/a"), &p), Some("In/a"));
        assert_eq!((below(&p, &p), below(&format!("{p}2/a"), &p), below("é", &p)), (Some(""), None, None));
        std::fs::remove_dir_all(d).unwrap();
        assert!(!same_folder(&dir, &format!("{dir}2")) && same_folder(&dir, &dir));
    }

    #[test]
    fn windows_long_names_are_the_plain_ones() {
        let all = [r"\\?\C:\a\b\", r"\\?\UNC\s\x", "/a/b//", "C:/a", r"c:\a", "c:a", "é:/a", ""];
        assert_eq!(all.map(plain), ["C:/a/b", "//s/x", "/a/b", "C:/a", "C:/a", "c:a", "é:/a", ""]);
    }
}
