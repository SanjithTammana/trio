//! Saved states of a folder: what a turn changed, and taking a change over onto the files as they
//! are now. Undo is a turn's change taken backwards; bringing a chat's own copy into the project is
//! the copy's change taken forwards. Both change every file or none.
//!
//! The states live in a Git store of Trio's own, one per project under `~/.trio/team/snaps`. The
//! project's own Git (index, stash, refs) is never touched, and a folder without Git works too.
//! Files are kept byte for byte: no line endings are changed and no filters run.

use super::store;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A bigger file is not saved, so it is not undone either.
const BIG_FILE: u64 = 10 << 20;
/// More new files than this, or more bytes, and the folder is left alone.
const MOST_FILES: usize = 30_000;
const MOST_BYTES: u64 = 500 << 20;
const SLOW: Duration = Duration::from_secs(90);
/// Never worth saving, also where nothing says so.
const NEVER: &str = "\nnode_modules/\n.venv/\nvenv/\n__pycache__/\n.gradle/\n.idea/\n.trio/\n.DS_Store\n";

/// One Git command at a time per service: its index has one writer. Holds the folders that cannot be saved, and why.
static OFF: Mutex<Option<Off>> = Mutex::new(None);

/// A store nobody uses goes when it is older than this.
const OLD: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 24 * 3600 });

#[derive(Default)]
struct Off {
    why: HashMap<PathBuf, String>,
    /// States saved lately, by store. A turn may still hold one that its chat does not list yet.
    recent: Vec<(PathBuf, String, Instant)>,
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

fn hash(s: &str) -> String {
    format!("{:016x}", s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)))
}

/// `text` with the line endings `now` has, when `now` has one kind only.
fn like(now: &[u8], text: Vec<u8>) -> Vec<u8> {
    let cut = |l: &'_ [u8]| -> usize { if l.ends_with(b"\r\n") { 2 } else { usize::from(l.ends_with(b"\n")) } };
    let have: Vec<&[u8]> = now.split_inclusive(|c| *c == b'\n').collect();
    let crlf = have.iter().filter(|l| cut(l) == 2).count();
    if now.contains(&0) || text.contains(&0) || !have.iter().any(|l| cut(l) > 0) {
        return text;
    }
    let most: &[u8] = if crlf * 2 > have.len() { b"\r\n" } else { b"\n" };
    let (mut out, mut at) = (Vec::with_capacity(text.len()), 0);
    for l in text.split_inclusive(|c| *c == b'\n') {
        let words = &l[..l.len() - cut(l)];
        // A file may mix both kinds. The same line a little further on keeps its own ending.
        let same = have.iter().skip(at).take(50).position(|h| h[..h.len() - cut(h)] == *words).map(|n| at + n);
        let end = have.get(same.unwrap_or(at)).map(|h| &h[h.len() - cut(h)..]).filter(|e| !e.is_empty()).unwrap_or(most);
        at = same.map_or(at, |n| n + 1);
        out.extend_from_slice(words);
        if cut(l) > 0 {
            out.extend_from_slice(end);
        }
    }
    out
}

fn paths_of(at: &Path, dir: &Path) -> String {
    at.strip_prefix(dir).unwrap_or(at).to_string_lossy().replace('\\', "/")
}

/// The name a folder has here.
pub fn name(dir: &str) -> String {
    hash(&key(dir))
}

/// What must stay of a store: the states chats refer to, and the folders (`name`) still in use.
#[derive(Default)]
pub struct Keep {
    pub states: HashSet<String>,
    pub dirs: HashSet<String>,
}

/// Throw away saved states that no chat refers to. `keep` is by the name of the project.
pub fn clean(all: &Path, keep: &HashMap<String, Keep>) -> Result<(), String> {
    for store in std::fs::read_dir(all).into_iter().flatten().flatten().map(|d| d.path()).filter(|d| d.join("HEAD").is_file()) {
        // Each takes seconds, and no turn begins without a saved state: let those who wait go in between.
        std::thread::sleep(Duration::from_millis(100));
        let mut off = OFF.lock().unwrap_or_else(|e| e.into_inner());
        let off = off.get_or_insert_with(Off::default);
        off.recent.retain(|r| r.2.elapsed() < Duration::from_secs(24 * 3600));
        let recent: Vec<String> = off.recent.iter().filter(|r| r.0 == store).map(|r| r.1.clone()).collect();
        match keep.get(&*store.file_name().unwrap_or_default().to_string_lossy()) {
            Some(k) => Snap { index: store.join("no-index"), dir: store.clone(), store }.shrink(k, recent)?,
            // A new one may be about to get its first state.
            None if recent.is_empty() && std::fs::metadata(store.join("HEAD")).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > OLD) => std::fs::remove_dir_all(&store).map_err(|e| format!("{}: {e}", store.display()))?,
            None => {}
        }
    }
    Ok(())
}

/// The states of `project`, seen from `dir`: the project itself or a copy of it.
pub struct Snap {
    store: PathBuf,
    dir: PathBuf,
    index: PathBuf,
}

impl Snap {
    pub fn of(project: &str, dir: &str) -> Result<Self, String> {
        let store = store::home()?.join("snaps").join(hash(&key(project)));
        let s = Self { index: store.join(format!("index-{}", hash(&key(dir)))), dir: PathBuf::from(dir), store };
        if !s.dir.is_dir() {
            return Err(format!("{dir} is not there any more"));
        }
        if s.dir.parent().is_none() || crate::base::paths::home().is_some_and(|h| key(&h.to_string_lossy()) == key(dir)) {
            return Err("this folder is too big to save".into());
        }
        if !s.store.join("HEAD").is_file() {
            // Two chats can begin in a new project at once.
            let _one = OFF.lock().unwrap_or_else(|e| e.into_inner());
            if !s.store.join("HEAD").is_file() {
                std::fs::create_dir_all(&s.store).map_err(|e| e.to_string())?;
                s.git(&["init", "-q"], b"")?;
            }
        }
        std::fs::create_dir_all(s.store.join("info")).map_err(|e| e.to_string())?;
        // The strongest attributes there are: nothing a project sets can change bytes on the way in or out.
        s.info("attributes", "* -text -filter -ident -working-tree-encoding\n")?;
        let own = crate::git::gitwatch::git_result(&s.dir, &["rev-parse", "--path-format=absolute", "--git-path", "info/exclude"]).ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        s.info("exclude", &(own + NEVER))?;
        Ok(s)
    }

    /// Git may be reading it for another chat right now: it is replaced whole, and only when it differs.
    fn info(&self, name: &str, text: &str) -> Result<(), String> {
        let f = self.store.join("info").join(name);
        if std::fs::read_to_string(&f).is_ok_and(|t| t == text) {
            return Ok(());
        }
        crate::base::sys::write_atomic(&f, text.as_bytes()).map_err(|e| format!("{}: {e}", f.display()))
    }

    fn run(&self, args: &[&str], input: &[u8]) -> Result<(i32, Vec<u8>, String), String> {
        let mut c = crate::base::sys::hidden("git");
        for v in ["GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_WORK_TREE", "GIT_NAMESPACE"] {
            c.env_remove(v);
        }
        c.env("GIT_DIR", &self.store).env("GIT_INDEX_FILE", &self.index).env("GIT_OPTIONAL_LOCKS", "0");
        if args[0] != "init" {
            c.env("GIT_WORK_TREE", &self.dir);
        }
        for s in ["core.autocrlf=false", "core.safecrlf=false", "core.fsmonitor=false", "core.longpaths=true", "core.fileMode=false", "core.quotePath=false", "core.untrackedCache=false", "gc.auto=0", "core.bare=false"] {
            c.args(["-c", s]);
        }
        // A relative path here would be looked up in the project, and what is there would run.
        c.arg("-c").arg(format!("core.hooksPath={}", self.store.join("no-hooks").display()));
        c.args(args).current_dir(&self.dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("Git could not start: {e}"))?;
        let (mut i, mut o, mut e) = (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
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
                    return Err("this folder is too big to save".into());
                }
                None => std::thread::sleep(Duration::from_millis(4)),
            }
        };
        Ok((code, out.join().unwrap_or_default(), String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned()))
    }

    fn git(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
        let (code, out, err) = self.run(args, input)?;
        if code == 0 { Ok(out) } else { Err(format!("Git: {}", store::short(&err, 200))) }
    }

    /// Save the folder as it is now. A folder that cannot be saved is not tried again until Trio starts anew.
    pub fn save(&self) -> Result<String, String> {
        let mut off = OFF.lock().unwrap_or_else(|e| e.into_inner());
        let off = off.get_or_insert_with(Off::default);
        if let Some(why) = off.why.get(&self.dir) {
            return Err(why.clone());
        }
        let state = self.save_now().inspect_err(|e| {
            off.why.insert(self.dir.clone(), e.clone());
        })?;
        off.recent.retain(|r| r.1 != state || r.0 != self.store);
        off.recent.push((self.store.clone(), state.clone(), Instant::now()));
        Ok(state)
    }

    /// Give every state that must stay a name in the store, then let Git drop the rest. If anything
    /// is odd, nothing goes.
    fn shrink(&self, keep: &Keep, recent: Vec<String>) -> Result<(), String> {
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        let mut states: HashSet<String> = keep.states.iter().cloned().chain(recent).collect();
        for f in std::fs::read_dir(&self.store).map_err(|e| e.to_string())?.flatten().map(|f| f.path()) {
            let Some(dir) = f.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("index-")).filter(|n| !n.ends_with(".lock")).map(str::to_string) else { continue };
            if keep.dirs.contains(&dir) {
                // The next save builds on this index, so what it names must stay too.
                let at = Self { store: self.store.clone(), dir: self.dir.clone(), index: f };
                states.insert(text(at.git(&["write-tree"], b"")?).trim().to_string());
            } else {
                std::fs::remove_file(&f).map_err(|e| e.to_string())?;
            }
        }
        let mut all: Vec<&String> = states.iter().collect();
        all.sort();
        let ask: String = all.iter().map(|s| format!("{s}\n")).collect();
        // The same as last time: nothing new can go.
        let (done, sum) = (self.store.join("kept"), hash(&ask));
        if std::fs::read_to_string(&done).is_ok_and(|t| t == sum) {
            return Ok(());
        }
        let there: Vec<String> = text(self.git(&["cat-file", "--batch-check=%(objectname) %(objecttype)"], ask.as_bytes())?).lines().filter_map(|l| l.strip_suffix(" tree").map(str::to_string)).collect();
        let mut refs: String = there.iter().map(|s| format!("update refs/keep/{s} {s}\n")).collect();
        for r in text(self.git(&["for-each-ref", "--format=%(refname)", "refs/keep"], b"")?).lines() {
            if !there.iter().any(|s| r.ends_with(s.as_str())) {
                refs += &format!("delete {r}\n");
            }
        }
        self.git(&["update-ref", "--stdin"], refs.as_bytes())?;
        self.git(&["gc", "--quiet", "--prune=2.hours.ago"], b"")?;
        std::fs::write(&done, sum).map_err(|e| e.to_string())
    }

    fn save_now(&self) -> Result<String, String> {
        // Trio's own index: a lock can only be left from a Trio that was ended in the middle.
        let _ = std::fs::remove_file(self.index.with_extension("lock"));
        let _ = std::fs::remove_file(PathBuf::from(format!("{}.lock", self.index.display())));
        // A file another program holds open is left as it was; the rest is saved.
        self.run(&["add", "-u", "--ignore-errors", "--", "."], b"")?;
        let new = self.git(&["ls-files", "-o", "--exclude-standard", "-z"], b"")?;
        let (mut paths, mut bytes, mut count) = (Vec::new(), 0u64, 0usize);
        // A name that ends in / is a repository of its own inside this one.
        for p in new.split(|b| *b == 0).filter(|p| !p.is_empty() && !p.ends_with(b"/")) {
            let size = std::str::from_utf8(p).ok().and_then(|n| std::fs::symlink_metadata(self.dir.join(n)).ok()).map_or(u64::MAX, |m| m.len());
            if size <= BIG_FILE {
                paths.extend_from_slice(p);
                paths.push(0);
                bytes += size;
                count += 1;
            }
            if count > MOST_FILES || bytes > MOST_BYTES {
                return Err("this folder is too big to save".into());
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
        let text = |args: &[&str]| self.git(args, b"").map(|b| String::from_utf8_lossy(&b).into_owned());
        let mut lines: HashMap<String, (Option<u32>, Option<u32>)> = HashMap::new();
        for l in text(&["diff-tree", "-r", "-z", "--no-renames", "--ignore-cr-at-eol", "--numstat", from, to])?.split('\0') {
            let mut f = l.splitn(3, '\t');
            if let (Some(a), Some(d), Some(p)) = (f.next(), f.next(), f.next()) {
                lines.insert(p.to_string(), (a.parse().ok(), d.parse().ok()));
            }
        }
        let names = text(&["diff-tree", "-r", "-z", "--no-renames", "--name-status", from, to])?;
        let mut parts = names.split('\0').filter(|p| !p.is_empty());
        let mut out = Vec::new();
        while let (Some(how), Some(path)) = (parts.next(), parts.next()) {
            let (add, del) = lines.get(path).copied().unwrap_or_default();
            out.push(File { path: path.into(), how: how[..1].into(), add, del });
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
    fn files(&self, state: &str, paths: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
        let want: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let all = self.git(&["ls-tree", "-r", "-z", state], b"")?;
        let found: Vec<(String, String)> = String::from_utf8_lossy(&all).split('\0').filter_map(|l| {
            let (head, path) = l.split_once('\t').filter(|x| want.contains(x.1))?;
            Some((path.to_string(), head.split(' ').nth(2)?.to_string()))
        }).collect();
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

    /// Where `path` is on disk. Never outside the folder, also not through a link.
    fn place(&self, path: &str) -> Result<PathBuf, String> {
        let p = Path::new(path);
        if !p.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(format!("{path} is not a path in this folder"));
        }
        let (full, root) = (self.dir.join(p), std::fs::canonicalize(&self.dir).map_err(|e| e.to_string())?);
        let near = full.ancestors().skip(1).find(|a| a.exists()).ok_or("no folder")?;
        let linked = std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_symlink());
        if linked || !std::fs::canonicalize(near).map_err(|e| e.to_string())?.starts_with(&root) {
            return Err(format!("{path} is behind a link"));
        }
        Ok(full)
    }

    /// Take what changed from `from` to `to` in `paths` over onto the files as they are now. What was
    /// written elsewhere in a file since then stays. If one file cannot take it, nothing is changed
    /// and the names of those files come back.
    pub fn carry(&self, from: &str, to: &str, paths: &[String]) -> Result<Vec<String>, String> {
        let (mut plan, mut stuck) = (Vec::new(), Vec::new());
        // `Foo` that became `foo` is one file on most Windows and Mac disks: what is there under the
        // new name is still the old one, which goes first.
        let mut going = HashSet::new();
        let (mut was, mut will) = (self.files(from, paths)?, self.files(to, paths)?);
        let (gone, stay): (Vec<_>, Vec<_>) = paths.iter().collect::<std::collections::BTreeSet<_>>().into_iter().map(|p| (p, was.remove(p), will.remove(p))).partition(|x| x.2.is_none());
        for (p, a, b) in gone.into_iter().chain(stay) {
            let at = self.place(p)?;
            let one = cfg!(any(windows, target_os = "macos")).then(|| p.to_lowercase());
            let now = match std::fs::read(&at) {
                Ok(_) if a.is_none() && one.as_ref().is_some_and(|k| going.contains(k)) => None,
                Ok(t) => Some(t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("{p}: {e}")),
            };
            if now == b {
                continue;
            }
            if b.is_none() {
                going.extend(one);
            }
            if now == a {
                plan.push((at, now, b));
                continue;
            }
            // Git can give a copy other line endings than the project has. The file's own ones win.
            let (a, b) = match &now {
                Some(n) => (a.map(|t| like(n, t)), b.map(|t| like(n, t))),
                None => (a, b),
            };
            if now == b {
                continue;
            }
            if now == a {
                plan.push((at, now, b));
                continue;
            }
            match (&a, &b, &now) {
                (Some(a), Some(b), Some(n)) => match self.merged(n, a, b)? {
                    Some(m) => plan.push((at, now, Some(m))),
                    None => stuck.push(p.clone()),
                },
                _ => stuck.push(p.clone()),
            }
        }
        if !stuck.is_empty() {
            return Ok(stuck);
        }
        let put = |at: &Path, what: &Option<Vec<u8>>| match what {
            // A new file in its place: what else the old one was linked to stays as it is.
            Some(t) if at.exists() => crate::base::sys::write_atomic(at, t),
            Some(t) => at.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::File::create_new(at)?.write_all(t)),
            None if at.exists() => std::fs::remove_file(at),
            None => Ok(()),
        };
        let first = plan.iter().position(|x| x.2.is_some()).unwrap_or(plan.len());
        // Folders that only held what is gone now. Before anything new is written: one may come back as `Src` for `src`.
        let bare = || {
            for (at, _, _) in &plan[..first] {
                at.ancestors().skip(1).take_while(|d| *d != self.dir).all(|d| std::fs::remove_dir(d).is_ok());
            }
        };
        for (i, (at, old, new)) in plan.iter().enumerate() {
            if i == first {
                bare();
            }
            // Somebody may have saved it, or put a link there, since it was read.
            let same = self.place(&paths_of(at, &self.dir)).is_ok() && std::fs::read(at).ok() == *old;
            let done = if same { put(at, new) } else { Err(std::io::Error::other("it changed just now")) };
            if let Err(e) = done {
                // Put back what was already done.
                plan[..i].iter().rev().for_each(|(at, old, _)| drop(put(at, old)));
                return Err(format!("{}: {e}. Nothing was changed.", at.display()));
            }
        }
        if first == plan.len() {
            bare();
        }
        Ok(Vec::new())
    }

    /// `now` with the change from `a` to `b`, when it does not touch the same lines.
    fn merged(&self, now: &[u8], a: &[u8], b: &[u8]) -> Result<Option<Vec<u8>>, String> {
        if [now, a, b].iter().any(|t| t.contains(&0)) {
            return Ok(None);
        }
        let base = self.store.join(format!("merge-{}", crate::base::ids::uuid_v4()));
        let files: Vec<String> = ["now", "a", "b"].iter().map(|x| base.with_extension(x).display().to_string()).collect();
        let done = files.iter().zip([now, a, b]).try_for_each(|(f, t)| std::fs::write(f, t)).map_err(|e| e.to_string()).and_then(|()| self.run(&["merge-file", "-p", &files[0], &files[1], &files[2]], b""));
        files.iter().for_each(|f| drop(std::fs::remove_file(f)));
        let (code, out, _) = done?;
        Ok((code == 0).then_some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_its_own_line_endings() {
        let as_in = |now: &[u8], t: &[u8]| String::from_utf8(like(now, t.to_vec())).unwrap();
        assert_eq!(as_in(b"a\nb\n", b"a\r\nX\r\nb\r\n"), "a\nX\nb\n");
        assert_eq!(as_in(b"a\r\nb\r\n", b"a\nb\nX\n"), "a\r\nb\r\nX\r\n");
        assert_eq!(as_in(b"a\nq = 0\n\r\n", b"a\r\nq = 1\r\n\r\n"), "a\nq = 1\n\r\n", "both kinds in one file");
        assert_eq!(as_in(b"a", b"a\r\nb"), "a\r\nb");
    }

    #[test]
    fn cleaning_keeps_what_a_chat_can_still_ask_for() {
        let root = std::env::temp_dir().join(format!("trio-clean-{}", std::process::id()));
        let (dir, all) = (root.join("work"), root.join("snaps"));
        let store = all.join("p");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(store.join("info")).unwrap();
        let s = Snap { index: store.join("index-d"), store: store.clone(), dir: dir.clone() };
        s.git(&["init", "-q"], b"").unwrap();
        // Saved without `save`, so that they do not count as recent; made old, as after a day.
        let state = |t: &str| {
            std::fs::write(dir.join("a.txt"), t).unwrap();
            s.save_now().unwrap()
        };
        let (one, two, three) = (state("one"), state("two"), state("three"));
        fn age(d: &Path) {
            for p in std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()) {
                if p.is_dir() { age(&p) } else {
                    let mut m = std::fs::metadata(&p).unwrap().permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    m.set_readonly(false);
                    std::fs::set_permissions(&p, m).unwrap();
                    std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(9 * 3600)).unwrap();
                }
            }
        }
        age(&store.join("objects"));
        std::fs::write(store.join("index-gone"), "").unwrap();
        let keep = HashMap::from([("p".to_string(), Keep { states: HashSet::from([one.clone(), "0".repeat(40)]), dirs: HashSet::from(["d".into()]) })]);
        clean(&all, &keep).unwrap();
        assert_eq!(s.file(&one, "a.txt").unwrap().unwrap(), b"one");
        assert!(s.file(&two, "a.txt").is_err(), "nobody can ask for it");
        assert_eq!(s.file(&three, "a.txt").unwrap().unwrap(), b"three", "the next save builds on it");
        assert!(!store.join("index-gone").exists());
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        assert_eq!(s.changed(&three, &s.save_now().unwrap()).unwrap().len(), 1, "saving goes on as before");
        clean(&all, &HashMap::new()).unwrap();
        assert!(!store.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_change_is_taken_back_without_losing_what_came_after() {
        let root = std::env::temp_dir().join(format!("trio-snap-{}", std::process::id()));
        let (dir, store) = (root.join("work"), root.join("store"));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(store.join("info")).unwrap();
        std::fs::write(store.join("info/exclude"), NEVER).unwrap();
        std::fs::write(store.join("info/attributes"), "* -text\n").unwrap();
        let s = Snap { index: store.join("index-x"), store, dir: dir.clone() };
        s.git(&["init", "-q"], b"").unwrap();
        let (put, get) = (|n: &str, t: &str| std::fs::write(dir.join(n), t).unwrap(), |n: &str| std::fs::read_to_string(dir.join(n)).ok());
        put("a.txt", "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n");
        put("gone.txt", "keep me\n");
        let one = s.save().unwrap();
        put("a.txt", "1\r\nTWO\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n");
        put("sub/new.txt", "new\n");
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        let two = s.save().unwrap();
        let files = s.changed(&one, &two).unwrap();
        let names: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.how.as_str(), f.add)).collect();
        assert_eq!(names, [("a.txt", "M", Some(1)), ("gone.txt", "D", Some(0)), ("sub/new.txt", "A", Some(1))]);
        let all: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        // A later change in the same file, elsewhere: it stays.
        put("a.txt", "1\r\nTWO\r\n3\r\n4\r\n5\r\n6\r\n7\r\nEIGHT\r\n");
        assert_eq!(s.carry(&two, &one, &all).unwrap(), Vec::<String>::new());
        assert_eq!(get("a.txt").unwrap(), "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\nEIGHT\r\n");
        assert_eq!((get("gone.txt").as_deref(), dir.join("sub").exists()), (Some("keep me\n"), false));
        // And forwards again.
        assert!(s.carry(&one, &two, &all).unwrap().is_empty());
        assert_eq!(get("sub/new.txt").unwrap(), "new\n");
        // The same change onto a file with other line endings.
        put("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
        assert!(s.carry(&one, &two, &["a.txt".into()]).unwrap().is_empty());
        assert_eq!(get("a.txt").unwrap(), "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n");
        // The same line was changed since: nothing at all is touched.
        put("a.txt", "1\r\nMINE\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n");
        assert_eq!(s.carry(&two, &one, &all).unwrap(), ["a.txt"]);
        assert_eq!((get("gone.txt"), get("sub/new.txt").as_deref()), (None, Some("new\n")));
        assert!(s.carry(&two, &one, &["../x".into()]).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
