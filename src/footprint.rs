//! What a server that stays up holds in memory.
//!
//! One process serves every tenant of a program, for weeks. What it holds is
//! the program, once (`Program::file` is shared by every run), and what each
//! run under way has in hand; nothing of a run that waits or has ended. The
//! rest is the allocator's: glibc gives each thread that allocates a region
//! of its own and keeps there what the thread freed, so a server that plays
//! each run on a thread of its own ends up holding gigabytes nobody uses.
//! Here that is held down: few regions, and what is free given back to the
//! machine once runs have ended.

use crate::Program;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A run has walked since the memory was last given back.
static WALKED: AtomicBool = AtomicBool::new(false);

/// A program about to be served, made as small as it goes: without its tests,
/// which a server plays none of, and copied once, since a tree as the parser
/// leaves it is half spare room.
pub fn slim(program: &mut Program) {
    let file = Arc::make_mut(&mut program.file);
    file.tests = vec![];
    program.file = Arc::new(file.clone());
    give_back_now();
}

/// Before the server's threads begin: how many regions the allocator may
/// keep. A machine whose owner set `MALLOC_ARENA_MAX` is left as it is set.
pub fn few_regions() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: sets a number of the allocator; touches no memory of ours.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, 2) };
    }
}

/// A run has gone as far as it goes for now.
pub fn walked() {
    WALKED.store(true, Ordering::Relaxed);
}

/// Lets go of what nothing has asked for in ten minutes, and gives back what
/// runs have freed since the last time, if any has walked.
pub fn give_back() {
    // An earlier version a run still waits on is read again when it goes on.
    crate::versions::let_go(std::time::Duration::from_secs(600));
    if WALKED.swap(false, Ordering::Relaxed) {
        give_back_now();
    }
}

/// Gives what is free back to the machine.
pub fn give_back_now() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: gives back only pages that hold nothing in use.
    unsafe {
        libc::malloc_trim(0);
    }
}
