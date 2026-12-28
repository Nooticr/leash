//! Programs of this machine: where they are, how they are started, and how
//! they are stopped with everything they started.
//!
//! Each system has its own ways. On Windows a program is a file with an
//! ending (`npx` is `npx.cmd`), hardly any of them runs without a few of the
//! system's own variables, and what a program started goes on after it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// What a program is given of the engine's environment, whatever it is: what
/// it finds others with, and where it keeps its own things. None of it is a
/// key.
pub(crate) const BASIC: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "TERM",
    "TMPDIR",
    #[cfg(windows)]
    "PATHEXT",
    #[cfg(windows)]
    "SYSTEMROOT",
    #[cfg(windows)]
    "SYSTEMDRIVE",
    #[cfg(windows)]
    "WINDIR",
    #[cfg(windows)]
    "COMSPEC",
    #[cfg(windows)]
    "TEMP",
    #[cfg(windows)]
    "TMP",
    #[cfg(windows)]
    "USERNAME",
    #[cfg(windows)]
    "USERPROFILE",
    #[cfg(windows)]
    "HOMEDRIVE",
    #[cfg(windows)]
    "HOMEPATH",
    #[cfg(windows)]
    "APPDATA",
    #[cfg(windows)]
    "LOCALAPPDATA",
    #[cfg(windows)]
    "PROGRAMDATA",
    #[cfg(windows)]
    "PROGRAMFILES",
    #[cfg(windows)]
    "PROCESSOR_ARCHITECTURE",
];

/// The folder of whoever started the engine: `HOME`, and `USERPROFILE` on
/// Windows, which has no other.
pub(crate) fn home() -> Option<PathBuf> {
    let of = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    of("HOME")
        .or_else(|| of("USERPROFILE").filter(|_| cfg!(windows)))
        .map(PathBuf::from)
}

/// The names of the files a program may be: on Windows, with each ending the
/// system runs, unless it is written with one.
fn files_of(program: &str) -> Vec<String> {
    const RUN: [&str; 4] = ["exe", "com", "cmd", "bat"];
    let end = Path::new(program).extension().and_then(|e| e.to_str());
    if !cfg!(windows) || end.is_some_and(|e| RUN.iter().any(|r| e.eq_ignore_ascii_case(r))) {
        return vec![program.to_string()];
    }
    RUN.iter().map(|e| format!("{program}.{e}")).collect()
}

/// Where a program is, by its name, on the engine's `PATH`.
pub(crate) fn on_path(program: &str) -> Option<PathBuf> {
    let names = files_of(program);
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>())
        .find(|p| p.is_file())
}

/// A program to start, by its name or its path. Windows itself finds only
/// what ends in `.exe`: `npx`, `npm` and `uvx`-like scripts are found here.
pub(crate) fn command(program: &str) -> Command {
    match program.contains(['/', '\\']) || cfg!(not(windows)) {
        true => Command::new(program),
        false => on_path(program).map_or_else(|| Command::new(program), Command::new),
    }
}

/// Starts it at the head of a group of its own: it is stopped with everything
/// it starts (`stop`), and Ctrl-C reaches the engine alone.
pub(crate) fn begin(cmd: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NEW_PROCESS_GROUP);
    }
    let child = cmd.spawn()?;
    #[cfg(windows)]
    jobs::hold(&child);
    Ok(child)
}

/// It ended by itself, and what it may have left is none of ours.
pub(crate) fn over(child: &Child) {
    #[cfg(windows)]
    jobs::let_go(child.id());
    #[cfg(not(windows))]
    let _ = child;
}

/// It and everything it started, stopped at once.
pub(crate) fn stop(child: &mut Child) {
    stop_rest(child);
    let _ = child.kill();
}

/// What it started, stopped: it may have ended by itself.
pub(crate) fn stop_rest(child: &Child) {
    // SAFETY: a signal to the group this child leads.
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    jobs::stop(child.id());
    #[cfg(not(any(unix, windows)))]
    let _ = child;
}

/// On Windows, a job holds a program and all it starts. One is kept for each
/// that runs, and ends with the engine, however that ends.
#[cfg(windows)]
mod jobs {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::Mutex;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            info: *const c_void,
            length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
    }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, of which only the flags of its
    /// first part are said.
    #[repr(C)]
    #[derive(Default)]
    struct Limits {
        per_process_time: i64,
        per_job_time: i64,
        flags: u32,
        smallest_set: usize,
        largest_set: usize,
        processes: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
        io: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process: usize,
        peak_job: usize,
    }

    const EXTENDED_LIMITS: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    static HELD: Mutex<Option<HashMap<u32, OwnedHandle>>> = Mutex::new(None);

    pub fn hold(child: &std::process::Child) {
        let limits = Limits {
            flags: KILL_ON_JOB_CLOSE,
            ..Limits::default()
        };
        // SAFETY: the job is owned by what is made of it, the limits are of
        // the size said, and the child's handle is open while it is borrowed.
        let job = unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return;
            }
            let job = OwnedHandle::from_raw_handle(job);
            SetInformationJobObject(
                job.as_raw_handle(),
                EXTENDED_LIMITS,
                (&raw const limits).cast(),
                size_of::<Limits>() as u32,
            );
            if AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0 {
                return;
            }
            job
        };
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.get_or_insert_default().insert(child.id(), job);
    }

    pub fn let_go(pid: u32) -> Option<OwnedHandle> {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.as_mut()?.remove(&pid)
    }

    pub fn stop(pid: u32) {
        if let Some(job) = let_go(pid) {
            // SAFETY: the job is open, and closed when it is dropped.
            unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_known_by_its_name_with_the_ending_its_system_gives_it() {
        let of = |n| files_of(n).join(" ");
        if cfg!(windows) {
            assert_eq!(of("npx"), "npx.exe npx.com npx.cmd npx.bat");
            assert_eq!(
                of("python3.12"),
                "python3.12.exe python3.12.com python3.12.cmd python3.12.bat"
            );
            assert_eq!(of("npx.CMD"), "npx.CMD");
            assert!(on_path("cmd").is_some_and(|p| p.ends_with("cmd.exe")));
        } else {
            assert_eq!(of("npx"), "npx");
            assert_eq!(of("python3.12"), "python3.12");
            assert!(on_path("sh").is_some());
        }
        assert_eq!(on_path("no-such-program-here"), None);
        let none = command("no-such-program-here").spawn();
        assert_eq!(none.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }

    /// One that starts another and waits for it: both are gone.
    #[test]
    fn what_a_program_started_is_stopped_with_it() {
        let (program, args): (&str, &[&str]) = match cfg!(windows) {
            true => ("cmd", &["/d", "/c", "cmd /d /k rem & rem"]),
            false => ("sh", &["-c", "cat; true"]),
        };
        let mut cmd = command(program);
        cmd.args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = begin(&mut cmd).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut out = child.stdout.take().unwrap();
        let read = std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
        assert!(!read.is_finished(), "it had ended by itself");
        let at = std::time::Instant::now();
        // Its output is closed once all that hold it are gone.
        stop(&mut child);
        let _ = read.join().unwrap();
        assert!(at.elapsed().as_secs() < 10);
        let _ = child.wait();
    }
}
