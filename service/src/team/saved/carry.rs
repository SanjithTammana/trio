//! Taking a change from one state to another over onto files that went on meanwhile, in two parts that stay apart:
//!
//!   `merged`  what the folder should become. Only a calculation: it touches no file, and tells where it does not fit.
//!   `lay`     the folder becomes exactly that. Each file is what it was before, or what it should be, and nothing else counts.
//!
//! So `lay` can be done again after it was cut off at any point. Merging again could not: a line that was added once would be
//! added twice (`proofs.md`, claim 2).

use crate::team::saved::snap::{Snap, paths_of, said, store_at, tree};
use git2::{FileMode, MergeFileInput, build::TreeUpdateBuilder};
use std::path::{Component, Path, PathBuf};

/// How a folder took a new state.
pub(crate) enum Laid {
    /// It is there. Not these files: they are neither as before nor as they should be, so somebody else wrote them.
    Done(Vec<String>),
    /// Something was in the way, and all is as before.
    Back(String),
    /// Something was in the way, also of putting it back. To be done again.
    Broken(String),
}

/// How a change went onto the files.
pub enum Carried {
    /// The folder was in the first state and is in the second now.
    To(String, String),
    /// The same lines of these files were changed. Nothing was touched.
    Stuck(Vec<String>),
}

type Text = Option<Vec<u8>>;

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

/// `now` with the change from `a` to `b`. None: the same lines were changed, or it is not text.
pub(super) fn merge(now: &Text, a: &Text, b: &Text) -> Result<Option<Text>, String> {
    if now == b || a == b {
        return Ok(Some(now.clone()));
    }
    if now == a {
        return Ok(Some(b.clone()));
    }
    // Git can give a copy other line endings than the project has. The file's own ones win.
    let fit = |t: &Text| if let (Some(n), Some(t)) = (now, t) { Some(like(n, t.clone())) } else { t.clone() };
    let (a, b) = (fit(a), fit(b));
    if *now == b || a == b {
        return Ok(Some(now.clone()));
    }
    if *now == a {
        return Ok(Some(b));
    }
    let (Some(now), Some(a), Some(b)) = (now, a, b) else { return Ok(None) };
    if [now, &a, &b].iter().any(|t| t.contains(&0)) {
        return Ok(None);
    }
    let [mut x, mut y, mut z] = [(); 3].map(|()| MergeFileInput::new());
    let done = git2::merge_file(x.content(&a), y.content(now), z.content(&b), None).map_err(said)?;
    Ok(done.is_automergeable().then(|| Some(done.content().to_vec())))
}

impl Snap {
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

    /// What is in the file of exactly this name. On most Windows and Mac disks `Foo` also opens `foo`; the disk says which it has.
    fn there(&self, path: &str) -> Result<Text, String> {
        let at = self.place(path)?;
        let text = match std::fs::read(&at) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            // A folder of that name is no file.
            Err(_) if at.is_dir() => return Ok(None),
            Err(e) => return Err(format!("{path}: {e}")),
        };
        let real = |p: &Path| std::fs::canonicalize(p).map_err(|e| format!("{path}: {e}"));
        let name = paths_of(&real(&at)?, &real(&self.dir)?);
        Ok((name == path || name.to_lowercase() != path.to_lowercase()).then_some(text))
    }

    /// The state `now` with what changed from `from` to `to` in `paths`. In the files that come back with it the same lines were
    /// changed: those are as in `now`.
    pub(crate) fn merged(&self, now: &str, from: &str, to: &str, paths: &[String]) -> Result<(String, Vec<String>), String> {
        let [mut is, mut was, mut will] = <[_; 3]>::try_from(self.files_in(&[now, from, to], paths)?).map_err(|_| "three states")?;
        // No cleaning (`keep`) between writing the new state and making it known.
        let known = store_at(&self.store);
        let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
        let repo = self.repo()?;
        let (tree, wanted) = (tree(&repo, now)?, tree(&repo, to)?);
        let (mut new, mut stuck) = (TreeUpdateBuilder::new(), Vec::new());
        for p in paths.iter().collect::<std::collections::BTreeSet<_>>() {
            let is = is.remove(p);
            match merge(&is, &was.remove(p), &will.remove(p))? {
                None => stuck.push(p.clone()),
                Some(t) if t == is => {}
                Some(None) => drop(new.remove(p.as_str())),
                Some(Some(t)) => {
                    let kind = |t: &git2::Tree| t.get_path(Path::new(p)).ok().map(|e| e.filemode());
                    let mode = if kind(&wanted).or(kind(&tree)) == Some(0o100755) { FileMode::BlobExecutable } else { FileMode::Blob };
                    drop(new.upsert(p.as_str(), repo.blob(&t).map_err(said)?, mode));
                }
            }
        }
        let state = new.create_updated(&repo, &tree).map_err(said)?.to_string();
        known.now(&state);
        Ok((state, stuck))
    }

    /// The folder, which was `from`, becomes `to`. At first (`again` false) either all of it or nothing. After it was cut off,
    /// what is missing is done, and files somebody else has written since are left alone.
    pub(crate) fn lay(&self, from: &str, to: &str, again: bool) -> Result<Laid, String> {
        let names = self.names(from, to)?;
        let [mut was, mut will] = <[_; 2]>::try_from(self.files_in(&[from, to], &names)?).map_err(|_| "two states")?;
        let mut plan: Vec<(String, Text, Text)> =
            names.into_iter().map(|p| (was.remove(&p), will.remove(&p), p)).map(|(a, b, p)| (p, a, b)).collect();
        // What goes, goes first: `Foo` can come back as `foo`, and a folder as a file.
        plan.sort_by_key(|x| x.2.is_some());
        let first = plan.iter().position(|x| x.2.is_some()).unwrap_or(plan.len());
        // What was written here. A file somebody else already gave the new text is theirs, also when the rest has to go back.
        let (mut wrote, mut others) = (Vec::new(), Vec::new());
        let mut wrong = None;
        for (i, (p, old, new)) in plan.iter().enumerate() {
            if i == first {
                self.bare(&plan[..first]);
            }
            if again {
                crate::base::sys::clear_left(&self.dir.join(p));
            }
            let put = self.there(p).and_then(|t| match t {
                t if t == *new => Ok(()),
                t if t == *old => self.put(p, new).map(|()| wrote.push(i)),
                _ if again => {
                    others.push(p.clone());
                    Ok(())
                }
                _ => Err(format!("{p}: it changed just now")),
            });
            if let Err(e) = put {
                wrong = Some(e);
                break;
            }
        }
        let Some(e) = wrong else {
            if first == plan.len() {
                self.bare(&plan);
            }
            return Ok(Laid::Done(others));
        };
        if again {
            return Ok(Laid::Broken(e));
        }
        // New files first, so that there is room for the old ones.
        wrote.sort_by_key(|i| plan[*i].1.is_some());
        let all = wrote.iter().map(|i| &plan[*i]).all(|(p, old, new)| self.there(p).is_ok_and(|t| t == *new && self.put(p, old).is_ok()));
        Ok(if all { Laid::Back(e) } else { Laid::Broken(e) })
    }

    fn put(&self, path: &str, text: &Text) -> Result<(), String> {
        #[cfg(test)]
        super::tests::step()?;
        let at = self.place(path)?;
        match text {
            // A new file in its place, whole or not at all. What else the old one was linked to stays as it is.
            Some(t) => crate::base::sys::write_atomic_open(&at, t),
            None => std::fs::remove_file(&at),
        }
        .map_err(|e| format!("{path}: {e}"))
    }

    /// Folders that only held what is gone now.
    fn bare(&self, gone: &[(String, Text, Text)]) {
        for (p, _, _) in gone {
            self.dir.join(p).ancestors().skip(1).take_while(|d| *d != self.dir).all(|d| std::fs::remove_dir(d).is_ok());
        }
    }

    /// Take what changed from `from` to `to` in `paths` over onto the files as they are now. What was written elsewhere in a file
    /// since then stays. Every file, or none.
    pub fn carry(&self, from: &str, to: &str, paths: &[String]) -> Result<Carried, String> {
        for p in paths {
            self.place(p)?;
        }
        let now = self.save()?;
        let (new, stuck) = self.merged(&now, from, to, paths)?;
        if !stuck.is_empty() {
            return Ok(Carried::Stuck(stuck));
        }
        match self.lay(&now, &new, false)? {
            Laid::Done(_) => Ok(Carried::To(now, new)),
            Laid::Back(e) => Err(format!("{e}. Nothing was changed.")),
            Laid::Broken(e) => Err(format!("{e}. Some files are changed already, and could not be put back.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::saved::snap::tests::pretend;

    /// The files that do not fit.
    fn stuck(c: Result<Carried, String>) -> Vec<String> {
        match c.unwrap() {
            Carried::To(..) => Vec::new(),
            Carried::Stuck(s) => s,
        }
    }

    #[test]
    fn a_file_keeps_its_own_line_endings() {
        let as_in = |now: &[u8], t: &[u8]| String::from_utf8(like(now, t.to_vec())).unwrap();
        assert_eq!(as_in(b"a\nb\n", b"a\r\nX\r\nb\r\n"), "a\nX\nb\n");
        assert_eq!(as_in(b"a\r\nb\r\n", b"a\nb\nX\n"), "a\r\nb\r\nX\r\n");
        assert_eq!(as_in(b"a\nq = 0\n\r\n", b"a\r\nq = 1\r\n\r\n"), "a\nq = 1\n\r\n", "both kinds in one file");
        assert_eq!(as_in(b"a", b"a\r\nb"), "a\r\nb");
    }

    #[test]
    fn a_change_is_taken_back_without_losing_what_came_after() {
        let (root, dir, s) = pretend("snap");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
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
        assert_eq!(stuck(s.carry(&two, &one, &all)), Vec::<String>::new());
        assert_eq!(get("a.txt").unwrap(), "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\nEIGHT\r\n");
        assert_eq!((get("gone.txt").as_deref(), dir.join("sub").exists()), (Some("keep me\n"), false));
        // And forwards again.
        assert!(stuck(s.carry(&one, &two, &all)).is_empty());
        assert_eq!(get("sub/new.txt").unwrap(), "new\n");
        // The same change onto a file with other line endings.
        put("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
        assert!(stuck(s.carry(&one, &two, &["a.txt".into()])).is_empty());
        assert_eq!(get("a.txt").unwrap(), "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n");
        // The same line was changed since: nothing at all is touched.
        put("a.txt", "1\r\nMINE\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n");
        assert_eq!(stuck(s.carry(&two, &one, &all)), ["a.txt"]);
        assert_eq!((get("gone.txt"), get("sub/new.txt").as_deref()), (None, Some("new\n")));
        assert!(s.carry(&two, &one, &["../x".into()]).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
