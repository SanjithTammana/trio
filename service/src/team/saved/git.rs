//! How Git is started.

use crate::team::saved::snap::{BIG, Snap};
use crate::team::store;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const SLOW: Duration = Duration::from_secs(90);

/// Git itself. On Windows `git` is mostly a small program that starts the real one, and every start takes long there.
fn git() -> std::process::Command {
    static REAL: std::sync::OnceLock<Option<(PathBuf, std::ffi::OsString)>> = std::sync::OnceLock::new();
    let real = REAL.get_or_init(|| {
        let out = cfg!(windows).then(|| crate::base::sys::hidden("git").arg("--exec-path").output().ok()).flatten()?;
        // <Git>/mingw64/libexec/git-core
        let own = Path::new(std::str::from_utf8(&out.stdout).ok()?.trim()).parent()?.parent()?.to_path_buf();
        let (bin, usr) = (own.join("bin"), own.parent()?.join("usr").join("bin"));
        // What the small program adds, for filters a project uses.
        let path = std::env::join_paths([bin.clone(), usr].into_iter().chain(std::env::split_paths(&std::env::var_os("PATH")?))).ok()?;
        Some((bin.join("git.exe"), path)).filter(|r| r.0.is_file())
    });
    let Some((at, path)) = real else { return crate::base::sys::hidden("git") };
    let mut c = crate::base::sys::hidden(at);
    c.env("PATH", path);
    c
}

impl Snap {
    pub(crate) fn run(&self, args: &[&str], input: &[u8]) -> Result<(i32, Vec<u8>, String), String> {
        #[cfg(test)]
        super::snap::STARTS.lock().unwrap().push(self.dir.clone());
        let mut c = git();
        for v in ["GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_WORK_TREE", "GIT_NAMESPACE"] {
            c.env_remove(v);
        }
        c.env("GIT_DIR", &self.store).env("GIT_INDEX_FILE", &self.index).env("GIT_OPTIONAL_LOCKS", "0");
        if args[0] != "init" {
            c.env("GIT_WORK_TREE", &self.dir);
        }
        for s in [
            "core.autocrlf=false",
            "core.safecrlf=false",
            "core.fsmonitor=false",
            "core.longpaths=true",
            "core.fileMode=false",
            "core.quotePath=false",
            "core.untrackedCache=false",
            "gc.auto=0",
            "core.bare=false",
        ] {
            c.args(["-c", s]);
        }
        // A relative path here would be looked up in the project, and what is there would run.
        c.arg("-c").arg(format!("core.hooksPath={}", self.store.join("no-hooks").display()));
        c.args(args).current_dir(&self.dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("Git could not start: {e}"))?;
        let (mut i, mut o, mut e) =
            (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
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
                    return Err(BIG.into());
                }
                None => std::thread::sleep(Duration::from_millis(4)),
            }
        };
        Ok((code, out.join().unwrap_or_default(), String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned()))
    }

    pub(crate) fn git(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
        let (code, out, err) = self.run(args, input)?;
        if code == 0 { Ok(out) } else { Err(format!("Git: {}", store::short(&err, 200))) }
    }
}
