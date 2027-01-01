//! Which saved states a chat can still ask for. The others go.

use crate::team::saved::clean::older;
use crate::team::saved::snap::{Snap, hash, said, store_at, tree};
use git2::Index;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A store nobody uses goes when it is older than this.
const OLD: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 24 * 3600 });

/// How long a new object is left alone.
const LOOSE: Duration = Duration::from_secs(2 * 3600);

/// They are written so that nobody changes them, and Windows then does not let them go.
fn remove(f: &Path) -> Result<(), String> {
    let mut m = std::fs::metadata(f).map_err(|e| e.to_string())?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    m.set_readonly(false);
    std::fs::set_permissions(f, m).and_then(|()| std::fs::remove_file(f)).map_err(|e| format!("{}: {e}", f.display()))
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
        let known = store_at(&store);
        let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
        known.recent.retain(|r| r.1.elapsed() < Duration::from_secs(24 * 3600));
        let recent: Vec<String> = known.recent.iter().map(|r| r.0.clone()).collect();
        match keep.get(&*store.file_name().unwrap_or_default().to_string_lossy()) {
            Some(k) => Snap { index: store.join("no-index"), dir: store.clone(), store }.shrink(k, recent)?,
            // A new one may be about to get its first state.
            None if recent.is_empty()
                && std::fs::metadata(store.join("HEAD"))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|e| e > OLD) =>
            {
                std::fs::remove_dir_all(&store).map_err(|e| format!("{}: {e}", store.display()))?
            }
            None => {}
        }
    }
    Ok(())
}

impl Snap {
    /// Put every state that must stay in one pack, then drop the rest. If anything
    /// is odd, nothing goes.
    pub(crate) fn shrink(&self, keep: &Keep, recent: Vec<String>) -> Result<(), String> {
        let mut states: HashSet<String> = keep.states.iter().cloned().chain(recent).collect();
        let repo = self.repo()?;
        for f in std::fs::read_dir(&self.store).map_err(|e| e.to_string())?.flatten().map(|f| f.path()) {
            let Some(dir) = f
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("index-"))
                .filter(|n| !n.ends_with(".lock"))
                .map(str::to_string)
            else {
                continue;
            };
            if keep.dirs.contains(&dir) {
                // The next save builds on this index, so what it names must stay too.
                states.insert(Index::open(&f).and_then(|mut i| i.write_tree_to(&repo)).map_err(said)?.to_string());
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
        // All of them in one new pack. Then the older ones have nothing that is still wanted.
        let mut pack = repo.packbuilder().map_err(said)?;
        for t in all.iter().filter_map(|s| tree(&repo, s).ok()) {
            pack.insert_tree(t.id()).map_err(said)?;
        }
        let (objects, mut new) = (self.store.join("objects"), None);
        if pack.object_count() > 0 {
            pack.write(&objects.join("pack"), 0).map_err(said)?;
            new = Some(format!("pack-{}", pack.name().map_err(said)?.unwrap_or_default()));
        }
        drop(pack);
        drop(repo);
        let of = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path());
        for f in of(objects.join("pack")).filter(|f| f.file_stem().map(|s| s.to_string_lossy()) != new.as_deref().map(Into::into)) {
            remove(&f)?;
        }
        // One written just now may belong to a state that is not finished.
        for d in of(objects).filter(|d| d.file_name().is_some_and(|n| n.len() == 2)) {
            of(d).filter(|f| older(f, LOOSE)).try_for_each(|f| remove(&f))?;
        }
        std::fs::write(&done, sum).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_keeps_what_a_chat_can_still_ask_for() {
        let root = std::env::temp_dir().join(format!("trio-clean-{}", std::process::id()));
        let (dir, all) = (root.join("work"), root.join("snaps"));
        let store = all.join("p");
        std::fs::create_dir_all(&dir).unwrap();
        let s = Snap { index: store.join("index-d"), store: store.clone(), dir: dir.clone() };
        s.init().unwrap();
        // Saved without `save`, so that they do not count as recent; made old, as after a day.
        let state = |t: &str| {
            std::fs::write(dir.join("a.txt"), t).unwrap();
            s.save_now(None).unwrap()
        };
        let (one, two, three) = (state("one"), state("two"), state("three"));
        fn age(d: &Path) {
            for p in std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()) {
                if p.is_dir() {
                    age(&p)
                } else {
                    let mut m = std::fs::metadata(&p).unwrap().permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    m.set_readonly(false);
                    std::fs::set_permissions(&p, m).unwrap();
                    std::fs::File::options()
                        .write(true)
                        .open(&p)
                        .unwrap()
                        .set_modified(std::time::SystemTime::now() - Duration::from_secs(9 * 3600))
                        .unwrap();
                }
            }
        }
        age(&store.join("objects"));
        std::fs::write(store.join("index-gone"), "").unwrap();
        let keep = HashMap::from([(
            "p".to_string(),
            Keep { states: HashSet::from([one.clone(), "0".repeat(40)]), dirs: HashSet::from(["d".into()]) },
        )]);
        clean(&all, &keep).unwrap();
        assert_eq!(s.file(&one, "a.txt").unwrap().unwrap(), b"one");
        assert!(s.file(&two, "a.txt").is_err(), "nobody can ask for it");
        assert_eq!(s.file(&three, "a.txt").unwrap().unwrap(), b"three", "the next save builds on it");
        assert!(!store.join("index-gone").exists());
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        assert_eq!(s.changed(&three, &s.save_now(None).unwrap()).unwrap().len(), 1, "saving goes on as before");
        clean(&all, &HashMap::new()).unwrap();
        assert!(!store.exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
