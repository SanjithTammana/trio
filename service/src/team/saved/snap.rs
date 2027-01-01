//! Saved states of a folder: what a turn changed, and taking a change over onto the files as they
//! are now. Undo is a turn's change taken backwards; bringing a chat's own copy into the project is
//! the copy's change taken forwards. Both change every file or none.
//!
//! The states live in a Git store of Trio's own, one per project under `~/.trio/team/snaps`. The
//! project's own Git (index, stash, refs) is never touched, and a folder without Git works too.
//! Files are kept byte for byte: no line endings are changed and no filters run.
//!
//! The store is read and written in here, with Git's own library. No program is started: that takes long on Windows, depends on
//! which Git is installed, and does nothing the library does not.

use crate::base::disk::kept_as;
use crate::team::store;
use git2::{Delta, DiffOptions, Index, ObjectType, Oid, Repository};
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

impl Store {
    /// Somebody has this state in hand.
    pub(crate) fn now(&mut self, state: &str) {
        self.recent.retain(|r| r.0 != state);
        self.recent.push((state.into(), Instant::now()));
    }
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

pub(crate) fn said(e: git2::Error) -> String {
    format!("Trio's saved states: {}", store::short(e.message(), 200))
}

/// What is different in the folder. Git gives up on all of it when one file gets shorter while it is read (a build, a log),
/// so Trio looks again. Each time is a new look at everything, never a part of an old one.
fn differs<'a>(repo: &'a Repository, index: &Index, how: &mut DiffOptions) -> Result<git2::Diff<'a>, String> {
    let mut look = || repo.diff_index_to_workdir(Some(index), Some(how));
    for wait in [0, 5, 10, 20, 40, 80, 160, 320] {
        match look() {
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(wait)),
            ok => return ok.map_err(said),
        }
    }
    look().map_err(said)
}

pub(crate) fn tree<'a>(repo: &'a Repository, state: &str) -> Result<git2::Tree<'a>, String> {
    Oid::from_str(state).and_then(|o| repo.find_tree(o)).map_err(|_| "That state is not there any more".into())
}

pub(crate) fn hash(s: &str) -> String {
    format!("{:016x}", s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)))
}

pub(crate) fn paths_of(at: &Path, dir: &Path) -> String {
    at.strip_prefix(dir).unwrap_or(at).to_string_lossy().replace('\\', "/")
}

/// The name a folder has here.
pub fn name(dir: &str) -> String {
    hash(&kept_as(dir))
}

/// The states of `project`, seen from `dir`: the project itself or a copy of it.
pub struct Snap {
    pub(crate) store: PathBuf,
    pub(crate) dir: PathBuf,
    pub(crate) index: PathBuf,
}

impl Snap {
    pub fn of(project: &str, dir: &str) -> Result<Self, String> {
        let store = store::home()?.join("snaps").join(hash(&kept_as(project)));
        let s = Self { index: store.join(format!("index-{}", hash(&kept_as(dir)))), dir: PathBuf::from(dir), store };
        if !s.dir.is_dir() {
            return Err(format!("{dir} is not there any more"));
        }
        if s.dir.parent().is_none() || crate::base::paths::home().is_some_and(|h| kept_as(&h.to_string_lossy()) == kept_as(dir)) {
            return Err(BIG.into());
        }
        if !s.store.join("HEAD").is_file() {
            // Two chats can begin in a new project at once.
            let one = store_at(&s.store);
            let _one = one.lock().unwrap_or_else(|e| e.into_inner());
            if !s.store.join("HEAD").is_file() {
                std::fs::create_dir_all(&s.store).map_err(|e| e.to_string())?;
                s.init()?;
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
        let store = store_at(&self.store);
        if let Some(p) = store.lock().unwrap_or_else(|e| e.into_inner()).exclude.get(&self.dir) {
            return Some(p.clone());
        }
        let p = Repository::discover(&self.dir).ok()?.commondir().join("info").join("exclude");
        store.lock().unwrap_or_else(|e| e.into_inner()).exclude.insert(self.dir.clone(), p.clone());
        Some(p)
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
        store.now(&state);
        Ok(state)
    }

    /// A store with nothing in it. It is only ever read and written in here, so it says itself how, whatever is set on this computer.
    pub(crate) fn init(&self) -> Result<(), String> {
        let r = Repository::init_opts(&self.store, git2::RepositoryInitOptions::new().bare(true).external_template(false)).map_err(said)?;
        let mut c = r.config().and_then(|c| c.open_level(git2::ConfigLevel::Local)).map_err(said)?;
        let set =
            [("core.bare", false), ("core.autocrlf", false), ("core.safecrlf", false), ("core.fileMode", false), ("core.longpaths", true)];
        set.iter().try_for_each(|(k, v)| c.set_bool(k, *v)).map_err(said)
    }

    /// The store, seen from this folder.
    pub(crate) fn repo(&self) -> Result<Repository, String> {
        crate::base::slow::begins("Git");
        // It keeps up to 256 MB of what it read, for a next time that is mostly another file.
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: a setting of the library, made once, before it opens anything.
        ONCE.call_once(|| unsafe { git2::opts::enable_caching(false) });
        let mut r = Repository::open(&self.store).map_err(said)?;
        r.set_workdir(&self.dir, false).map_err(said)?;
        Ok(r)
    }

    /// [last] is the state the index holds, if it is known.
    pub(crate) fn save_now(&self, last: Option<String>) -> Result<String, String> {
        // Trio's own index: a lock can only be left from a Trio that was ended in the middle.
        let _ = std::fs::remove_file(PathBuf::from(format!("{}.lock", self.index.display())));
        let repo = self.repo()?;
        let mut index = Index::open(&self.index).map_err(said)?;
        repo.set_index(&mut index).map_err(said)?;
        let (mut new, mut old) = (Vec::new(), Vec::new());
        {
            let mut how = DiffOptions::new();
            how.include_untracked(true).recurse_untracked_dirs(true).include_typechange(true).skip_binary_check(true).ignore_filemode(true);
            for d in differs(&repo, &index, &mut how)?.deltas() {
                let Some(p) = d.new_file().path().or(d.old_file().path()) else { continue };
                match d.status() {
                    // A name that ends in / is a repository of its own inside this one.
                    Delta::Untracked if d.new_file().path_bytes().is_some_and(|p| p.ends_with(b"/")) => {}
                    Delta::Untracked => new.push(p.to_path_buf()),
                    Delta::Deleted => old.push((p.to_path_buf(), true)),
                    _ => old.push((p.to_path_buf(), false)),
                }
            }
        }
        if let (true, Some(last)) = (new.is_empty() && old.is_empty(), last) {
            return Ok(last);
        }
        let mut bytes = 0u64;
        new.retain(|p| {
            std::fs::symlink_metadata(self.dir.join(p)).is_ok_and(|m| {
                m.len() <= BIG_FILE && {
                    bytes += m.len();
                    true
                }
            })
        });
        if new.len() > MOST_FILES || bytes > MOST_BYTES {
            return Err(BIG.into());
        }
        for (p, gone) in &old {
            // A file another program holds open is left as it was; the rest is saved.
            // A folder in its place is not that file: what is in it comes by itself.
            let _ = if *gone || self.dir.join(p).is_dir() { index.remove_path(p) } else { index.add_path(p) };
        }
        for p in &new {
            let _ = index.add_path(p);
        }
        index.write().map_err(said)?;
        Ok(index.write_tree_to(&repo).map_err(said)?.to_string())
    }

    /// Files that a saved state leaves out: ignored by Git, or too big. Not what tools can make again.
    pub fn left_out(&self) -> Result<Vec<String>, String> {
        let repo = self.repo()?;
        let mut index = Index::open(&self.index).map_err(said)?;
        repo.set_index(&mut index).map_err(said)?;
        let mut how = DiffOptions::new();
        how.include_untracked(true).recurse_untracked_dirs(true).include_ignored(true).recurse_ignored_dirs(true).skip_binary_check(true);
        let never: Vec<&str> = NEVER.lines().filter(|l| !l.is_empty()).map(|l| l.trim_end_matches('/')).collect();
        let all = differs(&repo, &index, &mut how)?;
        let out = all.deltas().filter(|d| matches!(d.status(), Delta::Ignored | Delta::Untracked));
        let names = out.filter_map(|d| Some(paths_of(d.new_file().path()?, Path::new(""))));
        Ok(names.filter(|p| !p.split('/').any(|part| never.contains(&part))).collect())
    }

    /// One file as it was in a saved state.
    pub fn file(&self, state: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.files(state, &[path.to_string()])?.remove(path))
    }

    /// The same for many files at once.
    pub(crate) fn files(&self, state: &str, paths: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
        Ok(self.files_in(&[state], paths)?.remove(0))
    }

    /// The same in several states. One that was cleaned away is an error.
    pub(crate) fn files_in(&self, states: &[&str], paths: &[String]) -> Result<Vec<HashMap<String, Vec<u8>>>, String> {
        let mut out = vec![HashMap::new(); states.len()];
        if paths.is_empty() {
            return Ok(out);
        }
        let repo = self.repo()?;
        for (state, out) in states.iter().zip(&mut out) {
            let tree = tree(&repo, state)?;
            for p in paths {
                match tree.get_path(Path::new(p)) {
                    // The name of a folder, or of a repository inside this one, is no file.
                    Ok(e) if e.kind() != Some(ObjectType::Blob) => {}
                    Ok(e) => drop(out.insert(p.clone(), repo.find_blob(e.id()).map_err(said)?.content().to_vec())),
                    Err(e) if e.code() == git2::ErrorCode::NotFound => {}
                    // Never as if it had not been there: then an undo would delete it.
                    Err(e) => return Err(format!("{p}: {}", said(e))),
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A folder and a store of its own.
    pub(in crate::team::saved) fn pretend(name: &str) -> (PathBuf, PathBuf, Snap) {
        let root = std::env::temp_dir().join(format!("trio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (dir, store) = (root.join("work"), root.join("store"));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Snap { index: store.join("index-d"), store, dir: dir.clone() };
        s.init().unwrap();
        std::fs::create_dir_all(s.store.join("info")).unwrap();
        std::fs::write(s.store.join("info/attributes"), "* -text -filter -ident -working-tree-encoding\n").unwrap();
        std::fs::write(s.store.join("info/exclude"), NEVER).unwrap();
        (root, dir, s)
    }

    #[test]
    fn what_changed_is_never_missed() {
        let (root, dir, s) = pretend("look");
        let put = |f: &str, t: &str| std::fs::write(dir.join(f), t).unwrap();
        put("a.txt", "one");
        put("b.txt", "two");
        let first = s.save().unwrap();
        assert_eq!(s.save().unwrap(), first, "nothing changed");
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
        let after = s.save().unwrap();
        let files = s.changed(&before, &after).unwrap();
        let seen: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.how.as_str(), f.add, f.del)).collect();
        assert_eq!(seen, [("b.txt", "D", Some(0), Some(1)), ("c.bin", "A", None, None), ("new one.txt", "A", Some(2), Some(0))]);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A build or a log writes while Trio looks. That must not end anybody's turn.
    #[test]
    fn a_file_that_is_being_written_stops_nothing() {
        let (root, dir, s) = pretend("busy");
        let (f, done) = (dir.join("log.txt"), std::sync::atomic::AtomicBool::new(false));
        std::fs::write(&f, "x".repeat(50_000)).unwrap();
        std::fs::write(dir.join("a.txt"), "0").unwrap();
        s.save().unwrap();
        let (mut failed, rounds) = (Vec::new(), 300);
        std::thread::scope(|t| {
            t.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    // Emptied first, then as long as before.
                    let _ = std::fs::write(&f, "y".repeat(50_000));
                }
            });
            for i in 1..=rounds {
                std::fs::write(dir.join("a.txt"), i.to_string()).unwrap();
                match s.save() {
                    Ok(state) => assert_eq!(s.file(&state, "a.txt").unwrap().unwrap(), i.to_string().as_bytes()),
                    Err(e) => failed.push(e),
                }
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(failed.is_empty(), "{} of {rounds}: {}", failed.len(), failed[0]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn what_nobody_wants_saved_is_left_out_and_said() {
        let (root, dir, s) = pretend("ignored");
        for d in ["node_modules/x", "logs"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        // Somebody else's repository in this one.
        Repository::init(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/in.txt"), "in").unwrap();
        for (f, t) in [(".gitignore", "*.log\nlogs/\n"), ("a.log", "l"), ("logs/b", "l"), ("node_modules/x/i.js", "l"), ("a.txt", "a")] {
            std::fs::write(dir.join(f), t).unwrap();
        }
        let state = s.save().unwrap();
        let there = s.files(&state, &[".gitignore", "a.log", "logs/b", "node_modules/x/i.js", "a.txt"].map(String::from)).unwrap();
        let mut names: Vec<_> = there.into_keys().collect();
        names.sort();
        assert_eq!(names, [".gitignore", "a.txt"]);
        let mut out = s.left_out().unwrap();
        out.sort();
        assert_eq!(out, ["a.log", "logs/b", "sub"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_is_no_file_and_bytes_stay_as_they_are() {
        let (root, dir, s) = pretend("read");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let put = |n: &str, t: &[u8]| std::fs::write(dir.join(n), t).unwrap();
        put("sub/a b.txt", b"one\r\n");
        put("bytes", &[0, 10, 255, 10]);
        let one = s.save().unwrap();
        put("sub/a b.txt", b"");
        put("\u{e9}.txt", b"new");
        let two = s.save().unwrap();
        let ask = ["sub/a b.txt", "bytes", "\u{e9}.txt", "sub", "none"].map(String::from);
        let got = s.files_in(&[&one, &two], &ask).unwrap();
        assert_eq!((got[0].len(), &got[0]["sub/a b.txt"][..], &got[0]["bytes"][..]), (2, &b"one\r\n"[..], &[0u8, 10, 255, 10][..]));
        assert_eq!((got[1].len(), &got[1]["sub/a b.txt"][..], &got[1]["\u{e9}.txt"][..]), (3, &b""[..], &b"new"[..]));
        assert!(s.files("0123456789012345678901234567890123456789", &ask).is_err(), "not a state without files");
        let _ = std::fs::remove_dir_all(root);
    }
}
