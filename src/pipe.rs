//! Writing to a program this engine started.
//!
//! The command line ends quietly when what it prints is no longer read
//! (`leash plan | head`): the system's signal for a closed pipe does that.
//! A program that ended while it was written to closes a pipe too, and that
//! must not end the engine, with every run it is playing: it is an error of
//! that write.

use std::io::Write;

pub(crate) fn write(to: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    let _held = Held::now();
    to.write_all(bytes)?;
    to.flush()
}

/// This thread is not sent the signal while it stands. (It goes to the
/// thread that wrote.)
#[cfg(unix)]
struct Held {
    before: libc::sigset_t,
    was_waiting: bool,
}

#[cfg(unix)]
impl Held {
    fn now() -> Held {
        // SAFETY: the sets are initialised by `sigemptyset` and by the calls
        // that fill them, and are this frame's own.
        unsafe {
            let mut before = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, &only(), &mut before);
            Held {
                before,
                was_waiting: waiting(),
            }
        }
    }
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: as above. One that came is taken here, so that it is not
        // delivered once the mask is back; `sigwait` returns at once.
        unsafe {
            if waiting() && !self.was_waiting {
                let mut which = 0;
                libc::sigwait(&only(), &mut which);
            }
            libc::pthread_sigmask(libc::SIG_SETMASK, &self.before, std::ptr::null_mut());
        }
    }
}

#[cfg(unix)]
unsafe fn only() -> libc::sigset_t {
    let mut set = std::mem::zeroed();
    libc::sigemptyset(&mut set);
    libc::sigaddset(&mut set, libc::SIGPIPE);
    set
}

#[cfg(unix)]
unsafe fn waiting() -> bool {
    let mut set = std::mem::zeroed();
    libc::sigpending(&mut set);
    libc::sigismember(&set, libc::SIGPIPE) == 1
}
