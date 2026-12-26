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
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A bigger file is not saved, so it is not undone either.
const BIG_FILE: u64 = 10 << 20;
/// More new files than this, or more bytes, and the folder is left alone.
const MOST_FILES: usize = 30_000;
const MOST_BYTES: u64 = 500 << 20;
const BIG: &str = "this folder is too big to save";
const SLOW: Duration = Duration::from_secs(90);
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

    pub(crate) fn run(&self, args: &[&str], input: &[u8]) -> Result<(i32, Vec<u8>, String), String> {
        #[cfg(test)]
        STARTS.lock().unwrap().push(self.dir.clone());
        let mut c = crate::base::sys::hidden("git");
        for v in ["GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_WORK_TREE", "GIT_NAMESPACE"] {
            c.env_remove(v);
        }
        c.env("GIT_DIR", &self.store).env("GIT_INDEX_FILE", &self.index).env("GIT_OPTIONAL_LOCKS", "0");
        if args[0] != "init" {
            c.env("GIT_WORK_TREE", &self.dir);
        }
        for s in [
            "core.autocrlf=false",
            "core.safecrlf=false",
            "core.fsmonitor=false",
            "core.longpaths=true",
            "core.fileMode=false",
            "core.quotePath=false",
            "core.untrackedCache=false",
            "gc.auto=0",
            "core.bare=false",
        ] {
            c.args(["-c", s]);
        }
        // A relative path here would be looked up in the project, and what is there would run.
        c.arg("-c").arg(format!("core.hooksPath={}", self.store.join("no-hooks").display()));
        c.args(args).current_dir(&self.dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("Git could not start: {e}"))?;
        let (mut i, mut o, mut e) =
            (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = i.write_all(&input);
        });
        let out = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = o.read_to_end(&mut b);
            b
        });
        let err = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = e.read_to_end(&mut b);
            b
        });
        let until = Instant::now() + SLOW;
        let code = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(s) => break s.code().unwrap_or(255),
                None if Instant::now() > until => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(BIG.into());
                }
                None => std::thread::sleep(Duration::from_millis(4)),
            }
        };
        Ok((code, out.join().unwrap_or_default(), String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned()))
    }

    pub(crate) fn git(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
        let (code, out, err) = self.run(args, input)?;
        if code == 0 { Ok(out) } else { Err(format!("Git: {}", store::short(&err, 200))) }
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

    /// One file as it was in a saved state.
    pub fn file(&self, state: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        let at = self.git(&["ls-tree", "-z", state, "--", path], b"")?;
        let at = String::from_utf8_lossy(&at);
        let Some(id) = at.split('\t').next().and_then(|h| h.split(' ').nth(2)).filter(|i| !i.is_empty()) else { return Ok(None) };
        self.git(&["cat-file", "blob", id], b"").map(Some)
    }

    /// The same for many files at once: starting Git for each one would take minutes.
    pub(crate) fn files(&self, state: &str, paths: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
        let want: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let all = self.git(&["ls-tree", "-r", "-z", state], b"")?;
        let found: Vec<(String, String)> = String::from_utf8_lossy(&all)
            .split('\0')
            .filter_map(|l| {
                let (head, path) = l.split_once('\t').filter(|x| want.contains(x.1))?;
                Some((path.to_string(), head.split(' ').nth(2)?.to_string()))
            })
            .collect();
        let ids: String = found.iter().map(|f| format!("{}\n", f.1)).collect();
        let text = if ids.is_empty() { Vec::new() } else { self.git(&["cat-file", "--batch"], ids.as_bytes())? };
        let (mut rest, mut out) = (&text[..], HashMap::new());
        for (path, id) in found {
            // `<id> blob <size>`, the bytes, and an end of line.
            let odd = || format!("Git: {path} cannot be read");
            let end = rest.iter().position(|b| *b == b'\n').ok_or_else(odd)?;
            let head = String::from_utf8_lossy(&rest[..end]);
            let size: usize = head.strip_prefix(&format!("{id} blob ")).and_then(|n| n.parse().ok()).ok_or_else(odd)?;
            let bytes = rest.get(end + 1..end + 1 + size).ok_or_else(odd)?.to_vec();
            rest = rest.get(end + 2 + size..).ok_or_else(odd)?;
            out.insert(path, bytes);
        }
        Ok(out)
    }
}

/// Where Git was started.
#[cfg(test)]
static STARTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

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

    #[test]
    fn what_did_not_change_costs_one_look_and_what_did_is_never_missed() {
        let root = std::env::temp_dir().join(format!("trio-look-{}", std::process::id()));
        let (dir, store) = (root.join("work"), root.join("store"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(store.join("info")).unwrap();
        let s = Snap { index: store.join("index-d"), store, dir: dir.clone() };
        s.git(&["init", "-q"], b"").unwrap();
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
}
