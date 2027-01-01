//! What is different between two saved states: which files, how many lines, and as a diff to read.

use crate::team::saved::snap::{File, Snap, paths_of, said, tree};
use git2::{Delta, DiffLineType, DiffOptions, Oid, Patch, Repository};
use std::collections::HashSet;

/// One file that is different, with its text before and after. None: it was not there, or is not now.
struct Pair {
    path: String,
    how: &'static str,
    old: Option<Vec<u8>>,
    new: Option<Vec<u8>>,
}

/// Line endings are no difference to read about.
fn plain(t: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(t.len());
    for (i, b) in t.iter().enumerate() {
        if *b != b'\r' || t.get(i + 1) != Some(&b'\n') {
            out.push(*b);
        }
    }
    out
}

impl Pair {
    fn text(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let of = |t: &Option<Vec<u8>>| t.as_deref().map(plain).unwrap_or_default();
        (![&self.old, &self.new].iter().any(|t| t.as_ref().is_some_and(|t| t.contains(&0)))).then(|| (of(&self.old), of(&self.new)))
    }
}

/// How two texts differ, line by line.
fn lines(old: &[u8], new: &[u8]) -> Result<(u32, u32, String), String> {
    let mut how = DiffOptions::new();
    how.context_lines(3).force_text(true);
    let patch = Patch::from_buffers(old, None, new, None, Some(&mut how)).map_err(said)?;
    let (mut add, mut del, mut text) = (0, 0, String::new());
    for h in 0..patch.num_hunks() {
        let (hunk, n) = patch.hunk(h).map_err(said)?;
        text += &String::from_utf8_lossy(hunk.header());
        for l in 0..n {
            let line = patch.line_in_hunk(h, l).map_err(said)?;
            match line.origin_value() {
                DiffLineType::Addition => {
                    add += 1;
                    text.push('+');
                }
                DiffLineType::Deletion => {
                    del += 1;
                    text.push('-');
                }
                DiffLineType::Context => text.push(' '),
                _ => {}
            }
            text += &String::from_utf8_lossy(line.content());
        }
    }
    Ok((add, del, text))
}

impl Snap {
    /// The files that differ, `only` these when given, each handed on by itself: all at once could be the whole project.
    fn pairs(&self, from: &str, to: &str, only: Option<&[String]>, mut each: impl FnMut(Pair) -> Result<(), String>) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let repo = self.repo()?;
        let only: Option<HashSet<&str>> = only.map(|o| o.iter().map(String::as_str).collect());
        let diff = repo.diff_tree_to_tree(Some(&tree(&repo, from)?), Some(&tree(&repo, to)?), None).map_err(said)?;
        for d in diff.deltas() {
            let Some(path) = d.new_file().path().or(d.old_file().path()).map(|p| paths_of(p, "".as_ref())) else { continue };
            if only.as_ref().is_some_and(|o| !o.contains(path.as_str())) {
                continue;
            }
            let how = match d.status() {
                Delta::Added => "A",
                Delta::Deleted => "D",
                _ => "M",
            };
            let old = if how == "A" { None } else { Some(blob(&repo, d.old_file().id())?) };
            let new = if how == "D" { None } else { Some(blob(&repo, d.new_file().id())?) };
            each(Pair { path, how, old, new })?;
        }
        Ok(())
    }

    /// The names of the files that differ.
    pub(crate) fn names(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let repo = self.repo()?;
        let diff = repo.diff_tree_to_tree(Some(&tree(&repo, from)?), Some(&tree(&repo, to)?), None).map_err(said)?;
        Ok(diff.deltas().filter_map(|d| d.new_file().path().or(d.old_file().path()).map(|p| paths_of(p, "".as_ref()))).collect())
    }

    /// What is different between two saved states.
    pub fn changed(&self, from: &str, to: &str) -> Result<Vec<File>, String> {
        let mut out = Vec::new();
        self.pairs(from, to, None, |p| {
            let n = p.text().map(|(a, b)| lines(&a, &b)).transpose()?;
            out.push(File { path: p.path, how: p.how.into(), add: n.as_ref().map(|n| n.0), del: n.as_ref().map(|n| n.1) });
            Ok(())
        })?;
        Ok(out)
    }

    /// The change of these files between two states, as a diff.
    pub(crate) fn diff(&self, from: &str, to: &str, paths: &[String]) -> Result<String, String> {
        let mut out = String::new();
        self.pairs(from, to, Some(paths), |p| {
            let f = &p.path;
            out += &format!("diff --git a/{f} b/{f}\n");
            out += match p.how {
                "A" => "new file\n",
                "D" => "deleted file\n",
                _ => "",
            };
            let Some((a, b)) = p.text() else {
                out += &format!("Binary files a/{f} and b/{f} differ\n");
                return Ok(());
            };
            let text = lines(&a, &b)?.2;
            if !text.is_empty() {
                let (old, new) = (if p.how == "A" { "/dev/null".into() } else { format!("a/{f}") }, format!("b/{f}"));
                out += &format!("--- {old}\n+++ {}\n{text}", if p.how == "D" { "/dev/null" } else { &new });
            }
            Ok(())
        })?;
        Ok(out)
    }
}

fn blob(repo: &Repository, id: Oid) -> Result<Vec<u8>, String> {
    Ok(repo.find_blob(id).map_err(said)?.content().to_vec())
}

#[cfg(test)]
mod tests {
    use crate::team::saved::snap::tests::pretend;

    #[test]
    fn a_diff_reads_as_git_writes_it() {
        let (root, dir, s) = pretend("diff");
        let put = |f: &str, t: &[u8]| std::fs::write(dir.join(f), t).unwrap();
        put("a b.txt", b"1\r\n2\r\n3");
        put("ends.txt", b"x\r\ny\r\n");
        put("gone", b"g\n");
        let one = s.save().unwrap();
        put("a b.txt", b"1\n2\nthree");
        put("ends.txt", b"x\ny\n");
        put("new", b"n\n");
        put("bin", &[1, 0, 2]);
        std::fs::remove_file(dir.join("gone")).unwrap();
        let two = s.save().unwrap();
        let all = ["a b.txt", "bin", "ends.txt", "gone", "new"].map(String::from);
        let want = "diff --git a/a b.txt b/a b.txt\n--- a/a b.txt\n+++ b/a b.txt\n@@ -1,3 +1,3 @@\n 1\n 2\n-3\n\\ No newline at end of file\n+three\n\\ No newline at end of file\n\
            diff --git a/bin b/bin\nnew file\nBinary files a/bin and b/bin differ\n\
            diff --git a/ends.txt b/ends.txt\n\
            diff --git a/gone b/gone\ndeleted file\n--- a/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n-g\n\
            diff --git a/new b/new\nnew file\n--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+n\n";
        assert_eq!(s.diff(&one, &two, &all).unwrap(), want);
        assert_eq!(s.diff(&one, &two, &all[4..]).unwrap().lines().count(), 6);
        assert_eq!(s.changed(&one, &two).unwrap().iter().map(|f| f.add).collect::<Vec<_>>(), [Some(1), None, Some(0), Some(0), Some(1)]);
        let _ = std::fs::remove_dir_all(root);
    }
}
