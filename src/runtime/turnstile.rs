//! `limit turns 60 per 1m else wait`: what does not fit a window waits until
//! it does, where a limit refuses it otherwise (SPEC §8, *Limits over time
//! and by key*). The wait is on the journal as any other: a run killed
//! meanwhile waits what is left, and a long one is parked.

use super::*;

/// What the limits say of a turn, or of a call.
#[derive(Debug)]
pub(super) enum Pass {
    /// It fits, and is counted.
    Go,
    /// It is refused, and why.
    No(String),
    /// It may fit at this moment: the line that has it wait, until when, and
    /// whether that moment was given to it alone.
    At(String, u64, bool),
}

impl Pass {
    /// Of two that hold together: a refusal first, then the longer wait.
    pub(super) fn and(self, other: Pass) -> Pass {
        match (self, other) {
            (Pass::No(why), _) | (_, Pass::No(why)) => Pass::No(why),
            (Pass::At(a, m, x), Pass::At(b, n, y)) => match m >= n {
                true => Pass::At(a, m, x),
                false => Pass::At(b, n, y),
            },
            (Pass::At(a, m, x), Pass::Go) | (Pass::Go, Pass::At(a, m, x)) => Pass::At(a, m, x),
            (Pass::Go, Pass::Go) => Pass::Go,
        }
    }
}

impl Stop {
    /// What stops a run, inside an attempt of a task that took `turns`.
    pub(super) fn in_task(self, turns: i64) -> Fault {
        match self {
            Stop::Waiting => Fault::Waiting,
            Stop::Cancelled => Fault::Cancelled,
            Stop::Failed(why) => Fault::Attempt(why, turns),
        }
    }
}

/// How long a sliding window of money is left alone before it is looked at
/// again: what each turn cost is kept, and no single one makes the room.
pub(super) fn look_again(len: u64) -> u64 {
    (len / 20).clamp(1_000, 600_000)
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// How long a call that waits stands behind those it waits for, beyond
    /// the window itself. (A test's clock is never late.)
    pub(super) fn behind(&self, waits: bool, w: &crate::ast::Window) -> Option<u64> {
        let len = w.sliding().filter(|_| waits)?;
        Some(match self.no_sleep {
            true => 0,
            false => crate::policy_scope::apart(len),
        })
    }

    /// As `queue_up`; and where the run is told to stop meanwhile, the moment
    /// it was given is another's.
    pub(super) fn wait_for_room(
        &mut self,
        a: &str,
        p: &str,
        of: &str,
        agent: Option<&str>,
        (line, until, given): (String, u64, bool),
    ) -> R<()> {
        let out = self.queue_up(a, p, of, &line, until, given);
        if let (true, Err(Stop::Cancelled), Some(b)) = (given, &out, &self.board) {
            let ids = crate::policy_scope::counted_for(self.file, agent)
                .into_iter()
                .map(|c| c.id());
            crate::policy_scope::give_back(&**b, &ids.collect::<Vec<_>>(), of);
        }
        out
    }

    /// The run is held until `until`, when the limit `line` may have room.
    /// `of`: what waits, its key; it is told apart from its other waits by
    /// how many there were. `given`: that moment is its own.
    fn queue_up(
        &mut self,
        a: &str,
        p: &str,
        of: &str,
        line: &str,
        until: u64,
        given: bool,
    ) -> R<()> {
        let mut nth = 0u32;
        let at = loop {
            let at = format!("{a}#limit{}", key_of(&[of, &nth.to_string()]));
            if self.journal.recorded(&at, "wait.done", 0).is_none() {
                break at;
            }
            nth += 1;
        };
        self.stop_here()?;
        // Not all at the same instant: a crowd let in at once asks the board
        // all together, and most of it is turned back.
        let spread = match self.no_sleep || given {
            true => 0,
            false => u64::from(key_of(&[of]) % 400),
        };
        let ms = until.saturating_sub(self.clock()).max(1) + spread;
        let parked = match self.no_sleep {
            // In a test it is slept through, unless the test says itself
            // how time goes by.
            true => self.racing || self.timed,
            false => ms > HOLD_PARKS_PAST_MS || self.leaves(ms),
        } && !self.at_once;
        let begun = self
            .journal
            .recorded(&at, "wait.started", 0)
            .and_then(|e| e["data"]["until"].as_u64());
        self.emit(
            &at,
            p,
            "wait.started",
            0,
            json!({"for": format!("{ms}ms"), "until": self.clock() + ms, "parked": parked,
                "why": "limit", "limit": line, "ms": ms}),
        );
        let left = match begun {
            Some(until) => until.saturating_sub(self.clock()),
            None => ms,
        };
        if parked && left > 0 {
            return Err(Stop::Waiting);
        }
        if self.no_sleep {
            self.skew_ms += left;
        } else {
            let (mut left, mut since_beat) = (left, 0);
            while left > 0 {
                let nap = left.min(500);
                self.rest(nap);
                left -= nap;
                since_beat += nap;
                if since_beat >= 30_000 {
                    since_beat = 0;
                    self.journal.beat();
                }
                self.stop_here()?;
            }
        }
        self.emit(&at, p, "wait.done", 0, json!({"why": "limit"}));
        Ok(())
    }
}
