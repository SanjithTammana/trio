//! Programs on this computer: where they are, and what is different about starting them on each system. All of that is here.

use crate::base::sys::command;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A program on PATH and what comes before its arguments. `npx` itself is a script on Windows, which cannot be given every argument.
pub(crate) fn program(name: &str) -> Option<(PathBuf, Vec<String>)> {
    let bin = which(name)?;
    if cfg!(windows) && bin.file_name().is_some_and(|f| f.eq_ignore_ascii_case("npx.cmd")) {
        let dir = bin.parent()?;
        let (node, cli) = (dir.join("node.exe"), dir.join("node_modules").join("npm").join("bin").join("npx-cli.js"));
        if node.is_file() && cli.is_file() {
            return Some((node, vec![cli.display().to_string()]));
        }
    }
    Some((bin, Vec::new()))
}

/// A program on PATH, trying PATHEXT on Windows (`npx` is `npx.cmd` there).
pub fn which(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 || p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    let exts: Vec<String> = if cfg!(windows) {
        let pe = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        std::iter::once(String::new()).chain(pe.split(';').filter(|e| !e.is_empty()).map(str::to_ascii_lowercase)).collect()
    } else {
        vec![String::new()]
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let c = dir.join(format!("{name}{ext}"));
            // On Windows a bare name with no extension is not runnable.
            if c.is_file() && (!cfg!(windows) || c.extension().is_some()) {
                return Some(c);
            }
        }
    }
    None
}

/// What the person wrote as in a terminal, so a shell reads it.
pub(crate) fn shell(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut c = command(Path::new(&root).join("System32").join("cmd.exe"));
        // As cmd wants it: everything between the outer quotes is the command.
        c.raw_arg("/D /S /C \"").raw_arg(line).raw_arg("\"");
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = command("/bin/sh");
        c.arg("-c").arg(line);
        c
    }
}

/// The project's own script of that name, as one types it there.
pub(crate) fn script(dir: &Path, name: &str) -> Option<String> {
    let (file, typed) = if cfg!(windows) { (format!("{name}.bat"), format!("{name}.bat")) } else { (name.into(), format!("./{name}")) };
    dir.join(file).is_file().then_some(typed)
}

/// The Python a project uses: its own if it has one, which knows what its tests need.
pub(crate) fn python(dir: &Path) -> String {
    let parts = if cfg!(windows) { ["Scripts", "python.exe"] } else { ["bin", "python"] };
    let own = [".venv", "venv"].iter().map(|v| Path::new(v).join(parts[0]).join(parts[1])).find(|p| dir.join(p).is_file());
    own.map_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into(), |p| p.display().to_string())
}

/// Start a program that goes on when this one ends.
pub(crate) fn leave(make: impl Fn() -> Command) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        // Windows hands every inheritable handle to a child, our own pipes included. Whoever reads
        // them would wait for that program to end.
        for h in [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
            // SAFETY: changes a flag of this process's own standard handles; a missing one just fails.
            unsafe {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
        const NO_WINDOW: u32 = 0x0800_0000;
        const LEAVE_JOB: u32 = 0x0100_0000;
        // Not every job lets a process leave it; then it lives as long as that window.
        make().creation_flags(NO_WINDOW | LEAVE_JOB).spawn().or_else(|_| make().creation_flags(NO_WINDOW).spawn())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        make().process_group(0).spawn()?;
    }
    Ok(())
}

/// Unpack a downloaded archive into `dir`.
pub(crate) fn unpack(file: &Path, dir: &Path) -> Command {
    // Linux' tar does not open zip files. Windows' own does, which need not be the one on PATH.
    if cfg!(target_os = "linux") && file.extension().is_some_and(|e| e == "zip") {
        let mut c = crate::base::sys::hidden("unzip");
        c.args(["-q", "-o"]).arg(file).arg("-d").arg(dir);
        return c;
    }
    let own = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("tar.exe")).filter(|p| p.is_file());
    let mut c = crate::base::sys::hidden(own.unwrap_or_else(|| "tar".into()));
    c.arg("-xf").arg(file).arg("-C").arg(dir);
    c
}

/// Set who may do what with a file where the system knows that: `0o700` for only this person, `0o755` for a program.
pub(crate) fn allow(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}
