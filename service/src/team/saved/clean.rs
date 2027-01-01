//! What nobody can ask for any more goes: saved states of chats that are gone, and chats removed a
//! month ago. Runs about once a day while nobody works. Only ever inside `~/.trio/team`.

use crate::team::hub::Hub;
use crate::team::saved::keep;
use crate::team::saved::snap;
use crate::team::store;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 3600);
/// A chat you removed can be brought back by hand for this long.
const REMOVED: Duration = Duration::from_secs(30 * 24 * 3600);

pub(crate) fn older(p: &Path, than: Duration) -> bool {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > than)
}

/// Chats in `dir` that were removed longer ago than `keep`. One without a note of when gets it now.
fn removed(dir: &Path, keep: Duration) {
    for d in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|d| d.path()) {
        let when = d.join("removed");
        if !crate::base::sys::is_reparse_or_symlink(&d) && d.join("chat.json").is_file() {
            if !when.exists() {
                let _ = std::fs::write(&when, "");
            } else if older(&when, keep) {
                let _ = std::fs::remove_dir_all(&d);
            }
        }
    }
}

impl Hub {
    pub(crate) fn clean(&self, now: bool) -> Result<(), String> {
        // One at a time: a second one would only do the same again, and make new states wait longer.
        static NOW: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Ok(_now) = NOW.try_lock() else { return Ok(()) };
        let home = store::home()?;
        let mark = home.join("cleaned");
        if !now && (self.busy() || mark.exists() && !older(&mark, DAY)) {
            return Ok(());
        }
        std::fs::write(&mark, "").map_err(|e| e.to_string())?;
        removed(&home.join("removed"), REMOVED);
        let mut keep: HashMap<String, keep::Keep> = HashMap::new();
        // A chat that could not be read stays on the disk to be repaired, and then needs its states.
        let known: std::collections::HashSet<String> = self.list(None).into_iter().map(|c| c.id).collect();
        if std::fs::read_dir(home.join("chats"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|d| d.path().join("chat.json").is_file() && !known.contains(&*d.file_name().to_string_lossy()))
        {
            return Ok(());
        }
        let gone = std::fs::read_dir(home.join("removed"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|d| serde_json::from_str::<store::Chat>(&std::fs::read_to_string(d.path().join("chat.json")).ok()?).ok());
        for c in self.list(None).into_iter().chain(gone) {
            let k = keep.entry(snap::name(&c.cwd)).or_default();
            k.states.extend(c.changes.iter().flat_map(|x| [x.before.clone(), x.after.clone()]));
            k.states.extend(c.copy.iter().chain(c.copies.values()).flat_map(|c| c.states()));
            k.dirs.extend(c.copies.values().map(|c| snap::name(&c.work)));
            k.dirs.extend([snap::name(&c.cwd), snap::name(c.place())]);
        }
        keep::clean(&home.join("snaps"), &keep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_chat_goes_after_its_time_and_not_before() {
        let dir = std::env::temp_dir().join(format!("trio-removed-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("a/chat.json"), "{}").unwrap();
        removed(&dir, Duration::ZERO);
        assert!(dir.join("a").exists(), "its time starts now");
        std::thread::sleep(Duration::from_millis(30));
        removed(&dir, DAY);
        assert!(dir.join("a").exists());
        removed(&dir, Duration::ZERO);
        assert!(!dir.join("a").exists() && dir.join("other").exists(), "what is not a chat stays");
        let _ = std::fs::remove_dir_all(dir);
    }
}
