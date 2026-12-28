//! Whether a process of this machine is still there, and is the same one.
//!
//! Two processes must never play one run: whoever has it in hand says so
//! beside the journal, and the next comer asks here whether that process
//! lives. Numbers are given again (soon on Windows, and in a container that
//! starts anew nearly always), so a process is known by when it began too.

/// When the process `pid` began, in its system's own count: empty where the
/// system does not say. `None`: there is no such process any more.
pub(crate) fn since(pid: u32) -> Option<String> {
    imp::since(pid)
}

/// Whether the process `pid` that began then is still there. One that is said
/// to have begun at no known time is any process of that number.
pub(crate) fn is(pid: u32, began: &str) -> bool {
    since(pid).is_some_and(|now| began.is_empty() || now.is_empty() || now == began)
}

/// What this machine calls itself. Nothing, where nobody says.
pub fn machine() -> String {
    let of = |name| std::env::var(name).ok();
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| of("HOSTNAME"))
        .or_else(|| of("COMPUTERNAME"))
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .or_else(imp::machine)
        .unwrap_or_default()
}

#[cfg(unix)]
mod imp {
    /// A Mac has no file that says it, and a shell keeps `HOSTNAME` to itself.
    pub fn machine() -> Option<String> {
        let mut name = [0u8; 256];
        // SAFETY: it writes at most as many bytes as it is told there are.
        let done = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
        let end = name.iter().position(|b| *b == 0)?;
        (done == 0 && end > 0).then(|| String::from_utf8_lossy(&name[..end]).into_owned())
    }

    pub fn since(pid: u32) -> Option<String> {
        let proc = std::path::Path::new("/proc");
        if proc.join("self").exists() {
            let stat = std::fs::read(proc.join(pid.to_string()).join("stat")).ok()?;
            return read(&String::from_utf8_lossy(&stat));
        }
        // Another user's, which this one may not stop, is there too.
        let there = i32::try_from(pid).is_ok_and(|pid| {
            // SAFETY: a plain call: no signal is sent, it says whether one could.
            let said = unsafe { libc::kill(pid, 0) };
            said == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
        });
        there.then(String::new)
    }

    /// `123 (name) S 1 ...`: the state follows the name's closing bracket, and
    /// when it began is the 22nd of all. A process that was killed stays
    /// listed until its parent has collected it: there, but dead. Found on a
    /// real run, killed and started again at once, which was refused for its
    /// own corpse.
    pub fn read(stat: &str) -> Option<String> {
        let (_, rest) = stat.rsplit_once(')')?;
        let mut rest = rest.split_whitespace();
        if matches!(rest.next()?, "Z" | "X" | "x") {
            return None;
        }
        Some(rest.nth(18).unwrap_or("").to_string())
    }
}

#[cfg(windows)]
mod imp {
    pub fn machine() -> Option<String> {
        None
    }

    use std::ffi::c_void;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
        fn GetProcessTimes(
            handle: Handle,
            began: *mut u64,
            ended: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    const QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const ACCESS_DENIED: i32 = 5;
    const ENDED: u32 = 0;

    pub fn since(pid: u32) -> Option<String> {
        // SAFETY: a plain call; what it gives back is checked.
        let h = unsafe { OpenProcess(QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        if h.is_null() {
            // Another user's, which this one may not ask: it is there.
            let why = std::io::Error::last_os_error().raw_os_error();
            return (why == Some(ACCESS_DENIED)).then(String::new);
        }
        let (mut began, mut a, mut b, mut c) = (0u64, 0u64, 0u64, 0u64);
        // SAFETY: the handle is open until the last of these calls, and each
        // time (two halves of 32 bits, the low one first) has its own place.
        let (ended, told) = unsafe {
            let ended = WaitForSingleObject(h, 0) == ENDED;
            let told = GetProcessTimes(h, &mut began, &mut a, &mut b, &mut c) != 0;
            CloseHandle(h);
            (ended, told)
        };
        (!ended).then(|| match told {
            true => began.to_string(),
            false => String::new(),
        })
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub fn machine() -> Option<String> {
        None
    }

    /// Nothing to ask here: what another has in hand is left to it until its
    /// mark is old.
    pub fn since(_: u32) -> Option<String> {
        Some(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_there_until_it_ends_and_no_other_is_taken_for_it() {
        let me = std::process::id();
        let began = since(me).expect("this very process is there");
        assert!(is(me, &began) && is(me, ""));
        if cfg!(any(target_os = "linux", windows)) {
            assert!(!began.is_empty());
            // The one that had this number before.
            assert!(!is(me, "1"));
        }
        // One that waits for what it reads, until it is stopped.
        let (program, args): (&str, &[&str]) = match cfg!(windows) {
            true => ("cmd", &["/d", "/k", "rem"]),
            false => ("cat", &[]),
        };
        let mut child = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let at = since(child.id()).expect("it was just begun");
        assert!(is(child.id(), &at));
        child.kill().unwrap();
        // Dead, and gone, though nobody has collected it yet.
        let began = std::time::Instant::now();
        while is(child.id(), &at) {
            assert!(
                began.elapsed().as_secs() < 10,
                "it is still taken for alive"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        child.wait().unwrap();
        assert!(!is(child.id(), &at));
    }

    #[cfg(unix)]
    #[test]
    fn a_line_of_proc_is_read_whatever_the_program_is_called() {
        let line = |name: &str, state: &str| {
            let rest: Vec<String> = (4..=52).map(|n| n.to_string()).collect();
            format!("77 ({name}) {state} {}", rest.join(" "))
        };
        assert_eq!(imp::read(&line("leash", "S")).as_deref(), Some("22"));
        assert_eq!(imp::read(&line("a) Z (b", "R")).as_deref(), Some("22"));
        assert_eq!(imp::read(&line("leash", "Z")), None);
        assert_eq!(imp::read(""), None);
    }
}
