//! Where Trio keeps things, decided once.

use std::path::{Path, PathBuf};

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// Trio's own folder: `TRIO_HOME` when set (tests and hooks use it), else `~/.trio`.
pub fn trio_home() -> Option<PathBuf> {
    std::env::var_os("TRIO_HOME").map(PathBuf::from).or_else(default_trio_home)
}

#[cfg(not(test))]
fn default_trio_home() -> Option<PathBuf> {
    Some(home()?.join(".trio"))
}

/// Under test, never the user's own `~/.trio`: tests make chats, and those must not land in the real list.
/// Where programs keep what they can fetch again.
pub(crate) fn caches() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        home().map(|h| h.join(if cfg!(target_os = "macos") { "Library/Caches" } else { ".cache" }))
    }
}

#[cfg(test)]
fn default_trio_home() -> Option<PathBuf> {
    Some(std::env::temp_dir().join(format!("trio-test-home-{}", std::process::id())))
}

/// Paths without the `\\?\` prefix canonicalize adds on Windows. For text only (UI and messages); filesystem and process calls keep the canonical `PathBuf`.
/// A verbatim UNC path (`\\?\UNC\server\share`) becomes `\\server\share`, still absolute.
pub fn display(p: &Path) -> String {
    let s = p.display().to_string();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
}

/// As `trio_home`, as an error message where one is wanted.
pub fn trio_home_or_err() -> Result<PathBuf, String> {
    trio_home().ok_or_else(|| "no home folder".to_string())
}

#[cfg(test)]
mod home_tests {
    #[test]
    fn tests_never_write_to_the_users_trio_home() {
        if std::env::var_os("TRIO_HOME").is_some() {
            return;
        }
        let real = super::home().map(|h| h.join(".trio"));
        assert_ne!(super::trio_home(), real, "a test run would write to the user's own chats");
        assert!(super::trio_home().unwrap().starts_with(std::env::temp_dir()));
    }
}
