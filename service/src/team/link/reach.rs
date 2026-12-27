//! Finding the service that runs, or starting it.

use crate::team::link::wire::{Service, build};
use crate::team::store;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The running service, started first when there is none.
pub fn ensure() -> Result<Service, String> {
    service(true)
}

/// With `replace`, an idle service of another build makes way for this one.
fn service(replace: bool) -> Result<Service, String> {
    let _one = crate::base::oslock::hold(&store::home()?.join("start.lock"), Duration::from_secs(20))?;
    if let Some(s) = Service::saved()
        && let Ok(mut c) = s.connect("panel")
    {
        if !replace || s.build == build() {
            return Ok(s);
        }
        // An older build: replace it, unless somebody is working in it.
        let _ = writeln!(c, "{}", json!({ "id": 1, "op": "quit" }));
        let mut l = String::new();
        let _ = c.set_read_timeout(Some(Duration::from_secs(10)));
        let quits = BufReader::new(c).read_line(&mut l).is_ok() && serde_json::from_str::<Value>(&l).is_ok_and(|v| v["ok"] == true);
        if !quits {
            return Ok(s);
        }
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    start(&exe)?;
    let until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < until {
        if let Some(s) = Service::saved().filter(|s| s.build == build())
            && s.connect("panel").is_ok()
        {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Err("Trio's service did not start".into())
}

/// Start the service so that it outlives whoever asked for it: closing one window must not stop
/// a team another one shows.
fn start(exe: &std::path::Path) -> Result<(), String> {
    let command = || {
        let mut c = crate::base::sys::command(exe);
        c.args(["team", "serve"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(h) = crate::base::paths::home() {
            c.current_dir(h);
        }
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        // Windows hands every inheritable handle to a child, our own pipes included. Whoever reads
        // them would wait for the service to end.
        for h in [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
            // SAFETY: changes a flag of this process's own standard handles; a missing one just fails.
            unsafe {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
        const NO_WINDOW: u32 = 0x0800_0000;
        const LEAVE_JOB: u32 = 0x0100_0000;
        // Not every job lets a process leave it; then the service lives as long as that window.
        command()
            .creation_flags(NO_WINDOW | LEAVE_JOB)
            .spawn()
            .or_else(|_| command().creation_flags(NO_WINDOW).spawn())
            .map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command().process_group(0).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `trio acp`: carry an editor's ACP between its pipes and the service.
pub fn pipe_editor() -> Result<(), String> {
    // An editor may still start an older copy of Trio. It joins the service there is.
    let mut s = service(false)?.connect("editor")?;
    let mut up = s.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut up);
        let _ = up.shutdown(Shutdown::Both);
    });
    let (mut out, mut buf) = (std::io::stdout().lock(), [0u8; 16 * 1024]);
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => out.write_all(&buf[..n]).and_then(|()| out.flush()).map_err(|e| e.to_string())?,
        }
    }
}
