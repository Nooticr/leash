//! The start of a prompt that a provider keeps, and who reads it first.
//!
//! What a provider has read under a mark it can read back for a tenth of the
//! price or less, once it has begun to answer the call that wrote it there.
//! The items of a `parallel` loop leave together: every one of them would
//! find nothing kept, and pay to write what the others are writing. So the
//! first call of a start goes ahead, and the others follow as soon as its
//! answer has begun, or after `AHEAD` at the most.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long the calls that follow wait for the first one's answer to begin.
/// A provider's first words come within a second or two; a first call that
/// takes longer (a busy service, asked again) holds nobody back.
pub const AHEAD: Duration = Duration::from_secs(2);

/// How long a provider keeps a start nobody reads.
const KEPT: Duration = Duration::from_secs(300);

struct Start {
    /// When the first call left.
    left: Instant,
    /// When a call last read it.
    read: Instant,
    /// Whether the first call's answer has begun.
    begun: bool,
}

/// The starts this process has sent, by fingerprint.
#[derive(Default)]
pub struct Starts {
    known: Mutex<HashMap<u64, Start>>,
    news: Condvar,
}

/// The first call of a start. It says when its answer begins; let go before
/// that (the call failed), the next one in line goes first.
pub struct First<'s> {
    starts: &'s Starts,
    key: u64,
    said: std::cell::Cell<bool>,
}

impl First<'_> {
    /// Whether it has said so.
    pub fn has_begun(&self) -> bool {
        self.said.get()
    }

    pub fn begun(&self) {
        if !self.said.replace(true) {
            if let Some(s) = self.starts.hold().get_mut(&self.key) {
                s.begun = true;
            }
            self.starts.news.notify_all();
        }
    }
}

impl Drop for First<'_> {
    fn drop(&mut self) {
        if !self.said.get() {
            self.starts.hold().remove(&self.key);
            self.starts.news.notify_all();
        }
    }
}

impl Starts {
    fn hold(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Start>> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a call with this start has left within the time a provider
    /// keeps it.
    pub fn knows(&self, key: u64) -> bool {
        self.hold()
            .get(&key)
            .is_some_and(|s| s.read.elapsed() < KEPT)
    }

    /// Takes a place among the calls that share a start: the first one gets
    /// it to say when its answer begins, and leaves at once; the others wait
    /// here for that word, `ahead` at the most in all.
    pub fn take(&self, key: u64, ahead: Duration) -> Option<First<'_>> {
        let came = Instant::now();
        let mut known = self.hold();
        loop {
            let now = Instant::now();
            match known.get_mut(&key) {
                Some(s) if s.read.elapsed() < KEPT => {
                    let wait = ahead
                        .saturating_sub(s.left.elapsed())
                        .min(ahead.saturating_sub(came.elapsed()));
                    if s.begun || wait.is_zero() {
                        s.read = now;
                        return None;
                    }
                    known = self
                        .news
                        .wait_timeout(known, wait)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                _ => {
                    known.retain(|_, s| s.read.elapsed() < KEPT);
                    known.insert(
                        key,
                        Start {
                            left: now,
                            read: now,
                            begun: false,
                        },
                    );
                    return Some(First {
                        starts: self,
                        key,
                        said: Default::default(),
                    });
                }
            }
        }
    }
}

/// The shortest start a model's provider keeps, in tokens.
pub fn least(model: &str) -> usize {
    let is = |names: &[&str]| names.iter().any(|n| model.contains(n));
    if is(&["opus-4-5", "opus-4-6", "haiku-4-5"]) {
        4096
    } else if is(&["opus-4-7", "haiku-3-5"]) {
        2048
    } else if is(&["opus-4", "sonnet-4"]) || model.ends_with("sonnet-5") {
        1024
    } else {
        512
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn the_first_call_of_a_start_goes_ahead_and_the_others_follow_its_answer() {
        let starts = Starts::default();
        let first = starts.take(7, AHEAD).expect("nobody before it");
        assert!(starts.knows(7) && !starts.knows(8));
        // Another start waits for nobody.
        assert!(starts.take(8, AHEAD).is_some());
        let (gone, began) = (AtomicUsize::new(0), Instant::now());
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    assert!(starts.take(7, Duration::from_secs(20)).is_none());
                    gone.fetch_add(1, Ordering::SeqCst);
                });
            }
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(gone.load(Ordering::SeqCst), 0, "they wait");
            first.begun();
        });
        assert_eq!(gone.load(Ordering::SeqCst), 3);
        assert!(began.elapsed() < Duration::from_secs(10));
        // From then on the start is kept: nobody waits, nobody is first.
        assert!(starts.take(7, AHEAD).is_none());
    }

    #[test]
    fn a_first_call_that_fails_or_is_slow_holds_nobody_back() {
        let starts = Starts::default();
        // It fails: one of the others becomes the first.
        let first = starts.take(1, AHEAD).unwrap();
        std::thread::scope(|s| {
            let next = s.spawn(|| {
                let f = starts.take(1, Duration::from_secs(20));
                f.as_ref().unwrap().begun();
                f.is_some()
            });
            std::thread::sleep(Duration::from_millis(50));
            drop(first);
            assert!(next.join().unwrap());
        });
        // It is slow: the others leave after the wait, and no later one
        // waits again.
        let _slow = starts.take(2, AHEAD).unwrap();
        let (short, began) = (Duration::from_millis(80), Instant::now());
        assert!(starts.take(2, short).is_none());
        assert!(began.elapsed() >= Duration::from_millis(60));
        let again = Instant::now();
        assert!(starts.take(2, short).is_none());
        assert!(again.elapsed() < Duration::from_millis(60));
    }

    #[test]
    fn the_least_a_provider_keeps_is_the_models() {
        for (model, tokens) in [
            ("claude-opus-5-6", 512),
            ("claude-haiku-5-5", 512),
            ("claude-sonnet-5-6", 512),
            ("claude-fable-5-2", 512),
            ("claude-sonnet-5", 1024),
            ("claude-sonnet-4-6", 1024),
            ("claude-opus-4-8", 1024),
            ("claude-opus-4-7", 2048),
            ("claude-opus-4-6", 4096),
            ("claude-haiku-4-5", 4096),
        ] {
            assert_eq!(least(model), tokens, "{model}");
        }
    }
}
