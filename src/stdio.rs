//! The standard streams of a process that speaks a protocol on them.
//!
//! Whoever started it reads messages on its output and nothing else, and a
//! run prints as it goes: what the engine and the programs it starts print
//! goes to the error output from here on, and only whoever holds what
//! [`messages`] gives writes to the output as it was.

use std::fs::File;
use std::io::{Read, Write};

/// Where messages come from, and where they go.
pub struct Messages {
    pub input: Box<dyn Read + Send>,
    pub output: Box<dyn Write + Send>,
}

/// Takes the two streams for messages. A program started from here on finds
/// nothing on its input, and its output with the errors.
#[cfg(unix)]
pub fn messages() -> Messages {
    use std::os::fd::{AsRawFd, FromRawFd};
    let (input, output) = (kept(0), kept(1));
    // SAFETY: plain descriptor calls on the three standard ones.
    unsafe {
        if output.is_some() {
            libc::dup2(2, 1);
        }
        if input.is_some() {
            if let Ok(none) = File::open("/dev/null") {
                libc::dup2(none.as_raw_fd(), 0);
            }
        }
    }
    /// A copy of a standard stream, which no program started later is given.
    fn kept(fd: i32) -> Option<File> {
        // SAFETY: the new descriptor is owned by the file made of it.
        let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        (copy >= 0).then(|| unsafe { File::from_raw_fd(copy) })
    }
    or_as_they_are(input, output)
}

#[cfg(windows)]
pub fn messages() -> Messages {
    use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle, RawHandle};
    extern "system" {
        fn SetStdHandle(which: u32, handle: RawHandle) -> i32;
    }
    const INPUT: u32 = -10i32 as u32;
    const OUTPUT: u32 = -11i32 as u32;
    let copy = |h: std::io::Result<std::os::windows::io::OwnedHandle>| h.ok().map(File::from);
    let input = copy(std::io::stdin().as_handle().try_clone_to_owned());
    let output = copy(std::io::stdout().as_handle().try_clone_to_owned());
    // SAFETY: the handles set live as long as the process does.
    unsafe {
        if output.is_some() {
            SetStdHandle(OUTPUT, std::io::stderr().as_raw_handle());
        }
        if input.is_some() {
            if let Ok(none) = File::open("NUL") {
                SetStdHandle(INPUT, none.into_raw_handle());
            }
        }
    }
    or_as_they_are(input, output)
}

#[cfg(not(any(unix, windows)))]
pub fn messages() -> Messages {
    or_as_they_are(None, None)
}

fn or_as_they_are(input: Option<File>, output: Option<File>) -> Messages {
    Messages {
        input: input.map_or_else(|| Box::new(std::io::stdin()) as _, |f| Box::new(f) as _),
        output: output.map_or_else(|| Box::new(std::io::stdout()) as _, |f| Box::new(f) as _),
    }
}
