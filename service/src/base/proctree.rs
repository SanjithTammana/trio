//! Ownership of an agent run's whole process tree, kept until the run is cleaned up.
//!
//! A CLI agent starts helpers (MCP servers, shells) that can outlive it. Killing only the direct
//! child, or forgetting the run once it exits, would leave them running unowned.
//!
//! - Windows: the child is created suspended, joins a Job Object made with KILL_ON_JOB_CLOSE, and
//!   only then runs, so nothing it starts can escape the job. Terminating or dropping the job ends
//!   every process in it, including ones whose parent already exited. If the job cannot be made
//!   or joined, the suspended child is killed and the spawn fails: a run is never started unowned.
//! - Unix: the child leads its own process group (`process_group(0)` at spawn), and the group
//!   outlives its leader, so killpg(pgid, SIGKILL) reaches orphans too. A system call, not the
//!   `kill` program: Ubuntu 22.04's procps 3.3.17 reads `kill -KILL -<pid>` as `-1`, every process
//!   the user owns (it took the CI runner down with the tests).

pub struct Tree {
    #[cfg(unix)]
    pid: Option<u32>,
    #[cfg(windows)]
    job: job::Job,
    done: bool,
}

/// Spawn `cmd` as the root of an owned process tree, with no console window on Windows.
pub fn spawn_std(cmd: &mut std::process::Command) -> std::io::Result<(std::process::Child, Tree)> {
    #[cfg(windows)]
    {
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        let mut child = cmd.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW).spawn()?;
        match job::Job::new().filter(|j| j.assign(child.as_raw_handle()) && job::resume(child.id())) {
            Some(job) => Ok((child, Tree { job, done: false })),
            None => {
                let _ = child.kill();
                Err(std::io::Error::other("could not place the run in a job object; it was not started"))
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let child = cmd.process_group(0).spawn()?;
        let pid = Some(child.id());
        Ok((child, Tree { pid, done: false }))
    }
}

impl Tree {
    /// Kill everything still in the tree. Idempotent.
    pub fn kill(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        #[cfg(windows)]
        self.job.terminate();
        #[cfg(unix)]
        if let Some(pgid) = self.pid.and_then(|p| libc::pid_t::try_from(p).ok()).filter(|p| *p > 1) {
            // SAFETY: killpg only sends a signal; pgid > 1 is the group this spawn created
            // (process_group(0)), never 0 (our own group) or 1 (init / every process).
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(windows)]
mod job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    pub struct Job(HANDLE);

    // The handle is a kernel object reference, usable from any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn new() -> Option<Self> {
            // SAFETY: plain Win32 calls with valid pointers; the handle is closed on every path.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Self(h))
            }
        }

        pub fn assign(&self, process: std::os::windows::io::RawHandle) -> bool {
            // SAFETY: `process` is the live child's handle, owned by its Child.
            unsafe { AssignProcessToJobObject(self.0, process as HANDLE) != 0 }
        }

        pub fn terminate(&self) {
            // SAFETY: self.0 is a valid job handle until drop.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closing our own handle once; KILL_ON_JOB_CLOSE ends what is left.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    /// Resume the threads of a process created suspended (only its main thread exists yet).
    /// True when at least one thread was resumed and none failed.
    pub fn resume(pid: u32) -> bool {
        // SAFETY: a thread snapshot walked with a correctly sized entry; every handle is closed.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut e: THREADENTRY32 = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let (mut resumed, mut failed) = (0, false);
            let mut more = Thread32First(snap, &mut e) != 0;
            while more {
                if e.th32OwnerProcessID == pid {
                    let t = OpenThread(THREAD_SUSPEND_RESUME, 0, e.th32ThreadID);
                    if t.is_null() || ResumeThread(t) == u32::MAX {
                        failed = true;
                    } else {
                        resumed += 1;
                    }
                    if !t.is_null() {
                        CloseHandle(t);
                    }
                }
                more = Thread32Next(snap, &mut e) != 0;
            }
            CloseHandle(snap);
            resumed > 0 && !failed
        }
    }
}
