//! A lock that a run of this process lets go of, told at once to those of the
//! process that wait for it.
//!
//! The board says who has a lock and who is next (`lock.rs`), and a step that
//! waits asks it again and again, a second apart in the end: that is how it
//! hears of a run of another process. This only wakes it sooner. Nothing is
//! decided here: whoever is woken asks the board, and one that is woken for
//! nothing goes on waiting.

use crate::lock::Want;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// The slots a step waits for, and whether it would share them.
struct Waiter {
    house: String,
    on: Vec<(String, bool)>,
    rung: bool,
    bell: Arc<Condvar>,
}

#[derive(Default)]
struct Line {
    next: u64,
    /// In the order they came.
    waiting: BTreeMap<u64, Waiter>,
    /// Whether runs of this server stand parked on a lock, and whether one
    /// has been let go of since they were looked at.
    parked: bool,
    freed: bool,
}

static LINE: Mutex<Option<Line>> = Mutex::new(None);
static SERVER: Condvar = Condvar::new();

fn line() -> MutexGuard<'static, Option<Line>> {
    let mut l = LINE.lock().unwrap_or_else(|e| e.into_inner());
    l.get_or_insert_with(Line::default);
    l
}

/// The place of a step in the line of this process: left when it is dropped.
pub struct Place(u64, Arc<Condvar>);

impl Place {
    /// `house` is what the locks belong to: two programs may each have a lock
    /// of one name.
    pub fn of(house: &str, on: &[Want]) -> Place {
        let mut l = line();
        let l = l.as_mut().expect("just made");
        let bell = Arc::new(Condvar::new());
        l.next += 1;
        l.waiting.insert(
            l.next,
            Waiter {
                house: house.to_string(),
                on: on.iter().map(|w| (w.slot.clone(), w.shared)).collect(),
                rung: false,
                bell: bell.clone(),
            },
        );
        Place(l.next, bell)
    }

    /// Waits this long, or until it is this step's turn to ask.
    pub fn nap(&self, long: Duration) {
        let rung = |l: &mut Option<Line>| {
            let me = l.as_mut().and_then(|l| l.waiting.get_mut(&self.0));
            me.is_some_and(|w| std::mem::take(&mut w.rung))
        };
        let mut l = line();
        if !rung(&mut l) {
            let waited = self.1.wait_timeout(l, long);
            let (mut l, _) = waited.unwrap_or_else(|e| e.into_inner());
            rung(&mut l);
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(l) = line().as_mut() {
            l.waiting.remove(&self.0);
        }
    }
}

/// These have been let go of: the first in line for one of them is woken,
/// and with one that would share it, those that would share it too.
pub fn let_go(house: &str, on: &[Want]) {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    for w in on {
        let its = |x: &Waiter| x.on.iter().find(|(slot, _)| *slot == w.slot).map(|o| o.1);
        let mut some = false;
        for x in l.waiting.values_mut().filter(|x| x.house == house) {
            let Some(shared) = its(x) else {
                continue;
            };
            if some && !shared {
                break;
            }
            some = true;
            x.rung = true;
            x.bell.notify_one();
            if !shared {
                break;
            }
        }
    }
    if l.parked {
        l.freed = true;
        SERVER.notify_one();
    }
}

/// Whether runs stand parked on a lock, as the server's look at them found.
pub fn parked(some: bool) {
    line().as_mut().expect("just made").parked = some;
}

/// Waits this long, or until a lock is let go of while runs stand parked on
/// one: `true`.
pub fn freed_within(long: Duration) -> bool {
    let l = line();
    let still = |l: &mut Option<Line>| !l.as_ref().is_some_and(|l| l.freed);
    let waited = SERVER.wait_timeout_while(l, long, still);
    let (mut l, _) = waited.unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut l.as_mut().expect("just made").freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn want(slot: &str, shared: bool) -> Want {
        Want {
            slot: slot.into(),
            shared,
            most: None,
            workspace: false,
        }
    }

    #[test]
    fn the_first_in_line_is_woken_and_those_that_share_together() {
        let house = "bell-test";
        let of = |slot: &str, shared| Place::of(house, &[want(slot, shared)]);
        let (a, b) = (of("x", false), of("x", false));
        let (other, away) = (of("y", false), Place::of("elsewhere", &[want("x", false)]));
        let woken = |p: &Place| {
            let began = Instant::now();
            p.nap(Duration::from_millis(60));
            began.elapsed() < Duration::from_millis(50)
        };
        let_go(house, &[want("x", false)]);
        assert!(woken(&a));
        assert!(!woken(&b) && !woken(&other) && !woken(&away));
        drop(a);
        let_go(house, &[want("x", false)]);
        assert!(woken(&b));
        drop(b);
        let (r, s, t) = (of("x", true), of("x", true), of("x", false));
        let_go(house, &[want("x", false)]);
        assert!(woken(&r) && woken(&s) && !woken(&t));
        // One woken from another thread wakes at once.
        std::thread::scope(|go| {
            let slept = go.spawn(|| {
                let began = Instant::now();
                other.nap(Duration::from_secs(20));
                began.elapsed()
            });
            std::thread::sleep(Duration::from_millis(30));
            let_go(house, &[want("y", false)]);
            assert!(slept.join().unwrap() < Duration::from_secs(10));
        });
    }
}
