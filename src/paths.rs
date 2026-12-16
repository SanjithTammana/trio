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
    /// `.trio/worktrees/<name>`: where Trio cuts agents' worktrees.
    pub fn worktree(&self, name: &str) -> PathBuf {
        self.0.join("worktrees").join(name)
    }
}
