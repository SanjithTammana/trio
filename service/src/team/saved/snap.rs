//! Saved states of a folder: what a turn changed, and taking a change over onto the files as they
//! are now. Undo is a turn's change taken backwards; bringing a chat's own copy into the project is
//! the copy's change taken forwards. Both change every file or none.
//!
//! The states live in a Git store of Trio's own, one per project under `~/.trio/team/snaps`. The
//! project's own Git (index, stash, refs) is never touched, and a folder without Git works too.
//! Files are kept byte for byte: no line endings are changed and no filters run.
//!
//! Every turn is saved before and after, and starting Git takes longer than what it does here (150 ms on Windows, one at a time for
//! all programs). So it is asked once whether anything is different, and for more only then.

use crate::team::store;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A bigger file is not saved, so it is not undone either.
const BIG_FILE: u64 = 10 << 20;
/// More new files than this, or more bytes, and the folder is left alone.
const MOST_FILES: usize = 30_000;
const MOST_BYTES: u64 = 500 << 20;
pub(super) const BIG: &str = "this folder is too big to save";
/// Never worth saving, also where nothing says so.
pub(crate) const NEVER: &str = "\nnode_modules/\n.venv/\nvenv/\n__pycache__/\n.gradle/\n.idea/\n.trio/\n.DS_Store\n";

/// What is known about one project's store. Who writes there has it locked: an index has one writer. Each project has its own, so that
/// saving a big one holds up no chat in another.
#[derive(Default)]
pub(crate) struct Store {
    /// The folders that cannot be saved, and why.
    why: HashMap<PathBuf, String>,
    /// States saved lately. A turn may still hold one that its chat does not list yet.
    pub(crate) recent: Vec<(String, Instant)>,
    /// The last state of each folder: what its index holds.
    last: HashMap<PathBuf, String>,
    /// Where the project's own Git says what to leave out.
    exclude: HashMap<PathBuf, PathBuf>,
}

pub(crate) fn store_at(path: &Path) -> Arc<Mutex<Store>> {
    static ALL: Mutex<Option<HashMap<PathBuf, Arc<Mutex<Store>>>>> = Mutex::new(None);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_default().entry(path.into()).or_default().clone()
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// A(dded), M(odified) or D(eleted).
    pub how: String,
    /// Lines added and taken away; None for a file that is not text.
    pub add: Option<u32>,
    pub del: Option<u32>,
}

fn key(s: &str) -> String {
    let s = s.trim_start_matches(r"\\?\").replace('\\', "/").trim_end_matches('/').to_string();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

pub(crate) fn hash(s: &str) -> String {
    format!("{:016x}", s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)))
}

pub(crate) fn paths_of(at: &Path, dir: &Path) -> String {
    at.strip_prefix(dir).unwrap_or(at).to_string_lossy().replace('\\', "/")
}

/// The name a folder has here.
pub fn name(dir: &str) -> String {
    hash(&key(dir))
}

/// The states of `project`, seen from `dir`: the project itself or a copy of it.
pub struct Snap {
    pub(crate) store: PathBuf,
    pub(crate) dir: PathBuf,
    pub(crate) index: PathBuf,
}

impl Snap {
    pub fn of(project: &str, dir: &str) -> Result<Self, String> {
        let store = store::home()?.join("snaps").join(hash(&key(project)));
        let s = Self { index: store.join(format!("index-{}", hash(&key(dir)))), dir: PathBuf::from(dir), store };
        if !s.dir.is_dir() {
            return Err(format!("{dir} is not there any more"));
        }
        if s.dir.parent().is_none() || crate::base::paths::home().is_some_and(|h| key(&h.to_string_lossy()) == key(dir)) {
            return Err(BIG.into());
        }
        if !s.store.join("HEAD").is_file() {
            // Two chats can begin in a new project at once.
            let one = store_at(&s.store);
            let _one = one.lock().unwrap_or_else(|e| e.into_inner());
            if !s.store.join("HEAD").is_file() {
                std::fs::create_dir_all(&s.store).map_err(|e| e.to_string())?;
                s.git(&["init", "-q"], b"")?;
            }
        }
        std::fs::create_dir_all(s.store.join("info")).map_err(|e| e.to_string())?;
        // The strongest attributes there are: nothing a project sets can change bytes on the way in or out.
        s.info("attributes", "* -text -filter -ident -working-tree-encoding\n")?;
        let own = s.exclude().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        s.info("exclude", &(own + NEVER))?;
        Ok(s)
    }

    fn exclude(&self) -> Option<PathBuf> {
        // Asked only where there is a Git, and once.
        self.dir.ancestors().find(|d| d.join(".git").exists())?;
        let store = store_at(&self.store);
        if let Some(p) = store.lock().unwrap_or_else(|e| e.into_inner()).exclude.get(&self.dir) {
            return Some(p.clone());
        }
        let p = crate::git::gitwatch::git_result(&self.dir, &["rev-parse", "--path-format=absolute", "--git-path", "info/exclude"]).ok()?;
        store.lock().unwrap_or_else(|e| e.into_inner()).exclude.insert(self.dir.clone(), PathBuf::from(&p));
        Some(p.into())
    }

    /// Git may be reading it for another chat right now: it is replaced whole, and only when it differs.
    fn info(&self, name: &str, text: &str) -> Result<(), String> {
        let f = self.store.join("info").join(name);
        if std::fs::read_to_string(&f).is_ok_and(|t| t == text) {
            return Ok(());
        }
        crate::base::sys::write_atomic(&f, text.as_bytes()).map_err(|e| format!("{}: {e}", f.display()))
    }

    /// Save the folder as it is now. One that is too big is not tried again until Trio starts anew: finding out takes long.
    pub fn save(&self) -> Result<String, String> {
        let store = store_at(&self.store);
        let mut store = store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(why) = store.why.get(&self.dir) {
            return Err(why.clone());
        }
        // Unknown until it is saved: it can break off in the middle.
        let last = store.last.remove(&self.dir).filter(|_| self.index.is_file());
        let state = self.save_now(last).inspect_err(|e| {
            if e == BIG {
                store.why.insert(self.dir.clone(), e.clone());
            }
        })?;
        store.last.insert(self.dir.clone(), state.clone());
        store.recent.retain(|r| r.0 != state);
        store.recent.push((state.clone(), Instant::now()));
        Ok(state)
    }

    /// [last] is the state the index holds, if it is known.
    pub(crate) fn save_now(&self, last: Option<String>) -> Result<String, String> {
        // Trio's own index: a lock can only be left from a Trio that was ended in the middle.
        let _ = std::fs::remove_file(self.index.with_extension("lock"));
        let _ = std::fs::remove_file(PathBuf::from(format!("{}.lock", self.index.display())));
        let different = self.git(&["ls-files", "-m", "-o", "-t", "--exclude-standard", "-z"], b"")?;
        let (new, old): (Vec<_>, Vec<_>) = different.split(|b| *b == 0).filter(|l| l.len() > 2).partition(|l| l.starts_with(b"? "));
        if let (true, Some(last)) = (new.is_empty() && old.is_empty(), last) {
            return Ok(last);
        }
        // A file another program holds open is left as it was; the rest is saved.
        if !old.is_empty() {
            self.run(&["add", "-u", "--ignore-errors", "--", "."], b"")?;
        }
        let (mut paths, mut bytes, mut count) = (Vec::new(), 0u64, 0usize);
        // A name that ends in / is a repository of its own inside this one.
        for p in new.iter().map(|l| &l[2..]).filter(|p| !p.ends_with(b"/")) {
            let size =
                std::str::from_utf8(p).ok().and_then(|n| std::fs::symlink_metadata(self.dir.join(n)).ok()).map_or(u64::MAX, |m| m.len());
            if size <= BIG_FILE {
                paths.extend_from_slice(p);
                paths.push(0);
                bytes += size;
                count += 1;
            }
            if count > MOST_FILES || bytes > MOST_BYTES {
                return Err(BIG.into());
            }
        }
        if count > 0 {
            self.run(&["update-index", "--add", "-z", "--stdin"], &paths)?;
        }
        Ok(String::from_utf8_lossy(&self.git(&["write-tree"], b"")?).trim().to_string())
    }

    /// Files that a saved state leaves out: ignored by Git, or too big. Not what tools can make again.
    pub fn left_out(&self) -> Result<Vec<String>, String> {
        let mut args = vec!["ls-files".to_string(), "-o".into(), "-z".into()];
        args.extend(NEVER.lines().filter(|l| !l.is_empty()).map(|l| format!("--exclude={l}")));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        Ok(String::from_utf8_lossy(&self.git(&args, b"")?).split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
    }

    /// What is different between two saved states.
    pub fn changed(&self, from: &str, to: &str) -> Result<Vec<File>, String> {
        if from == to {
            return Ok(Vec::new());
        }
        // First every file with how it changed (`:… M`, then its path), then the lines of each that is text.
        let said = self.git(&["diff-tree", "-r", "-z", "--no-renames", "--ignore-cr-at-eol", "--raw", "--numstat", from, to], b"")?;
        let said = String::from_utf8_lossy(&said);
        let mut parts = said.split('\0');
        let (mut out, mut lines) = (Vec::new(), HashMap::new());
        while let Some(p) = parts.next() {
            if p.starts_with(':') {
                let how = p.rsplit(' ').next().and_then(|h| h.get(..1)).unwrap_or("M");
                out.push(File { path: parts.next().unwrap_or_default().into(), how: how.into(), add: None, del: None });
            } else if let [a, d, path] = p.splitn(3, '\t').collect::<Vec<_>>()[..] {
                lines.insert(path, (a.parse().ok(), d.parse().ok()));
            }
        }
        for f in &mut out {
            (f.add, f.del) = lines.get(f.path.as_str()).copied().unwrap_or_default();
        }
        Ok(out)
    }

    /// The change of these files between two states, as a diff.
    pub(crate) fn text_of(&self, from: &str, to: &str, paths: &[String]) -> Result<String, String> {
        let mut args =
            vec!["diff-tree", "-r", "-p", "--no-renames", "--no-ext-diff", "--no-textconv", "--ignore-cr-at-eol", from, to, "--"];
        args.extend(paths.iter().map(String::as_str));
        Ok(String::from_utf8_lossy(&self.git(&args, b"")?).into_owned())
    }

    /// One file as it was in a saved state.
    pub fn file(&self, state: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.files(state, &[path.to_string()])?.remove(path))
    }

    /// The same for many files at once: starting Git for each one would take minutes.
    pub(crate) fn files(&self, state: &str, paths: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
        Ok(self.files_in(&[state], paths)?.remove(0))
    }

    /// The same in several states, still with one start of Git.
    pub(crate) fn files_in(&self, states: &[&str], paths: &[String]) -> Result<Vec<HashMap<String, Vec<u8>>>, String> {
        let mut out = vec![HashMap::new(); states.len()];
        if paths.is_empty() {
            return Ok(out);
        }
        // One question a line. No answer must never look like "that file was not there": then an undo would delete it.
        if let Some(p) = paths.iter().find(|p| p.contains('\n')) {
            return Err(format!("{p:?}: Trio cannot read a file with such a name"));
        }
        // First the state itself, as the empty path: one that was cleaned away is an error.
        let asked: Vec<(usize, &str)> =
            (0..states.len()).flat_map(|i| std::iter::once("").chain(paths.iter().map(String::as_str)).map(move |p| (i, p))).collect();
        let ids: String = asked.iter().map(|(i, p)| format!("{}:{p}\n", states[*i])).collect();
        let text = self.git(&["cat-file", "--batch"], ids.as_bytes())?;
        let mut rest = &text[..];
        for (i, path) in asked {
            // `<id> <kind> <size>`, the bytes, and an end of line; or `<what was asked> missing`.
            let odd = || format!("Git: {path:?} cannot be read");
            let end = rest.iter().position(|b| *b == b'\n').ok_or_else(odd)?;
            let head = String::from_utf8_lossy(&rest[..end]).into_owned();
            rest = &rest[end + 1..];
            // Not there, or a repository inside this one: there is nothing of it here.
            if head.ends_with(" submodule") || head.ends_with(" missing") {
                if path.is_empty() {
                    return Err("Git: that state is not there any more".into());
                }
                continue;
            }
            let [_, kind, size] = head.split(' ').collect::<Vec<_>>()[..] else { return Err(odd()) };
            let size: usize = size.parse().map_err(|_| odd())?;
            let bytes = rest.get(..size).ok_or_else(odd)?.to_vec();
            rest = rest.get(size + 1..).ok_or_else(odd)?;
            // The name of a folder is no file.
            if kind == "blob" {
                out[i].insert(path.to_string(), bytes);
            }
        }
        Ok(out)
    }
}

/// Where Git was started.
#[cfg(test)]
pub(super) static STARTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder and a store of its own, and how often Git was started for `f`.
    fn starts<T>(s: &Snap, f: impl FnOnce(&Snap) -> T) -> (T, usize) {
        let count = || STARTS.lock().unwrap().iter().filter(|d| **d == s.dir).count();
        let before = count();
        let out = f(s);
        (out, count() - before)
    }

    fn pretend(name: &str) -> (PathBuf, PathBuf, Snap) {
        let root = std::env::temp_dir().join(format!("trio-{name}-{}", std::process::id()));
        let (dir, store) = (root.join("work"), root.join("store"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(store.join("info")).unwrap();
        let s = Snap { index: store.join("index-d"), store, dir: dir.clone() };
        s.git(&["init", "-q"], b"").unwrap();
        (root, dir, s)
    }

    #[test]
    fn what_did_not_change_costs_one_look_and_what_did_is_never_missed() {
        let (root, dir, s) = pretend("look");
        let put = |f: &str, t: &str| std::fs::write(dir.join(f), t).unwrap();
        put("a.txt", "one");
        put("b.txt", "two");
        let first = s.save().unwrap();
        assert_eq!(starts(&s, |s| s.save().unwrap()), (first.clone(), 1), "nothing changed");
        // As long as before and in the same moment.
        for t in ["two", "six", "ten"] {
            let before = s.save().unwrap();
            put("a.txt", t);
            let after = s.save().unwrap();
            assert_ne!(before, after, "{t}");
            assert_eq!(s.file(&after, "a.txt").unwrap().unwrap(), t.as_bytes());
        }
        // Something was wrong for a moment: the next turn can be undone again.
        crate::base::sys::replace(&s.store.join("HEAD"), &s.store.join("away")).unwrap();
        assert!(s.save().is_err());
        crate::base::sys::replace(&s.store.join("away"), &s.store.join("HEAD")).unwrap();
        let before = s.save().unwrap();
        std::fs::remove_file(dir.join("b.txt")).unwrap();
        put("new one.txt", "x\ny\n");
        std::fs::write(dir.join("c.bin"), [0, 1, 2]).unwrap();
        let (after, n) = starts(&s, |s| s.save().unwrap());
        assert!(n <= 4, "{n}");
        let (files, n) = starts(&s, |s| s.changed(&before, &after).unwrap());
        assert_eq!(n, 1);
        let seen: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.how.as_str(), f.add, f.del)).collect();
        assert_eq!(seen, [("b.txt", "D", Some(0), Some(1)), ("c.bin", "A", None, None), ("new one.txt", "A", Some(2), Some(0))]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn files_of_two_states_come_with_one_start_and_a_folder_is_no_file() {
        let (root, dir, s) = pretend("read");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let put = |n: &str, t: &[u8]| std::fs::write(dir.join(n), t).unwrap();
        put("sub/a b.txt", b"one\n");
        put("bytes", &[0, 10, 255, 10]);
        let one = s.save().unwrap();
        put("sub/a b.txt", b"");
        put("\u{e9}.txt", b"new");
        let two = s.save().unwrap();
        let ask = ["sub/a b.txt", "bytes", "\u{e9}.txt", "sub", "none"].map(String::from);
        let (got, n) = starts(&s, |s| s.files_in(&[&one, &two], &ask).unwrap());
        assert_eq!(n, 1);
        assert_eq!((got[0].len(), &got[0]["sub/a b.txt"][..], &got[0]["bytes"][..]), (2, &b"one\n"[..], &[0u8, 10, 255, 10][..]));
        assert_eq!((got[1].len(), &got[1]["sub/a b.txt"][..], &got[1]["\u{e9}.txt"][..]), (3, &b""[..], &b"new"[..]));
        assert!(s.files("0123456789012345678901234567890123456789", &ask).is_err(), "not a state without files");
        assert!(s.files(&one, &["a\nb".to_string()]).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
