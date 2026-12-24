//! How much of what a tool gives is read. A model is given the beginning,
//! with a word on what was left out: it reads those words. A step of the
//! program reads none: what it is given is all there is, or the call fails.

use std::cell::Cell;

/// The most a step of the program is given, in bytes.
pub(crate) const STEP: usize = 10 * 1024 * 1024;

thread_local! {
    static WHOLE: Cell<bool> = const { Cell::new(false) };
}

/// While it stands, a tool of the engine gives all it has or fails.
pub(crate) struct Whole(bool);

impl Whole {
    /// `yes` for a step of the program, and not for a model.
    pub(crate) fn when(yes: bool) -> Whole {
        Whole(WHOLE.replace(yes))
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        WHOLE.set(self.0);
    }
}

pub(crate) fn whole() -> bool {
    WHOLE.get()
}

/// `run_python printed`, `the page holds`: past what a step is given.
pub(crate) fn too_much(what: &str, instead: &str) -> String {
    format!("{what} more than 10 MB, the most a step is given: {instead}")
}
