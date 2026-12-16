//! Where Trio keeps things. Every path to the user's home, Trio's own home, and a room's
//! `.trio` folder is built here, so a location is decided once.

use std::path::{Path, PathBuf};

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// Trio's own folder: `TRIO_HOME` when set (tests and hooks use it), else `~/.trio`.
pub fn trio_home() -> Option<PathBuf> {
    std::env::var_os("TRIO_HOME").map(PathBuf::from).or_else(|| Some(home()?.join(".trio")))
}

/// As `trio_home`, as an error message where one is wanted.
pub fn trio_home_or_err() -> Result<PathBuf, String> {
    trio_home().ok_or_else(|| "no home folder".to_string())
}

/// A room's `.trio` folder and the files in it.
#[derive(Debug, Clone)]
pub struct RoomDir(PathBuf);

impl RoomDir {
    pub fn of(root: &Path) -> Self {
        Self(root.join(".trio"))
    }
    pub fn dir(&self) -> &Path {
        &self.0
    }
    pub fn toml(&self) -> PathBuf {
        self.0.join("room.toml")
    }
    pub fn ledger(&self) -> PathBuf {
        self.0.join("room.jsonl")
    }
}

/// A stable folder name for a room: its folder name and a hash of its full path.
pub fn room_key(dir: &Path) -> String {
    let canon = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let name = canon.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "room".into());
    // FNV-1a 64: stable across builds and platforms (std's hasher makes no such promise).
    let h = canon.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{name}-{:08x}", h >> 32)
}

/// Where Trio cuts an agent's worktree for a room: under Trio's home, outside the repository,
/// so the main checkout never sees it as untracked files.
pub fn worktree(room: &Path, name: &Path) -> Option<PathBuf> {
    Some(trio_home()?.join("worktrees").join(room_key(room)).join(name))
}
