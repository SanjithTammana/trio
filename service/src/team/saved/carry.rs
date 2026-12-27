//! Taking a change from one state to another, in files that went on meanwhile.

use crate::team::saved::snap::{Snap, paths_of};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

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

    /// Take what changed from `from` to `to` in `paths` over onto the files as they are now. What was
    /// written elsewhere in a file since then stays. If one file cannot take it, nothing is changed
    /// and the names of those files come back.
    pub fn carry(&self, from: &str, to: &str, paths: &[String]) -> Result<Vec<String>, String> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let (mut plan, mut stuck) = (Vec::new(), Vec::new());
        // `Foo` that became `foo` is one file on most Windows and Mac disks: what is there under the
        // new name is still the old one, which goes first.
        let mut going = HashSet::new();
        let [mut was, mut will] = <[_; 2]>::try_from(self.files_in(&[from, to], paths)?).map_err(|_| "Git: two states")?;
        let (gone, stay): (Vec<_>, Vec<_>) = paths
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|p| (p, was.remove(p), will.remove(p)))
            .partition(|x| x.2.is_none());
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
        let done = files
            .iter()
            .zip([now, a, b])
            .try_for_each(|(f, t)| std::fs::write(f, t))
            .map_err(|e| e.to_string())
            .and_then(|()| self.run(&["merge-file", "-p", &files[0], &files[1], &files[2]], b""));
        files.iter().for_each(|f| drop(std::fs::remove_file(f)));
        let (code, out, _) = done?;
        Ok((code == 0).then_some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::saved::snap::NEVER;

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
