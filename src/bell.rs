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
use std::time::{Duration, Instant};

/// How often one that is not the first of its process in line asks the board,
/// in milliseconds: often enough to keep its place there (`lock::LOOKING`).
/// The first asks for all of them, each second in the end.
const BEHIND: u64 = 3000;

/// The slots a step waits for, and whether it would share them.
struct Waiter {
    house: String,
    /// The step, as the board knows it.
    id: String,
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
    freed: u64,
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
    pub fn of(house: &str, id: &str, on: &[Want]) -> Place {
        let mut l = line();
        let l = l.as_mut().expect("just made");
        let bell = Arc::new(Condvar::new());
        l.next += 1;
        l.waiting.insert(
            l.next,
            Waiter {
                house: house.to_string(),
                id: id.to_string(),
                on: on
                    .iter()
                    .flat_map(|w| w.slots().map(|s| (s.to_string(), w.shared)))
                    .collect(),
                rung: false,
                bell: bell.clone(),
            },
        );
        Place(l.next, bell)
    }

    /// Waits this long, or until it is this step's turn to ask. One that
    /// stands behind another of this process waits longer, though never
    /// longer than `most`.
    pub fn nap(&self, long: Duration, most: Duration) {
        let began = Instant::now();
        let mut l = line();
        loop {
            let l_ = l.as_mut().expect("just made");
            let Some(me) = l_.waiting.get_mut(&self.0) else {
                return;
            };
            if std::mem::take(&mut me.rung) {
                return;
            }
            let long = match l_.first(self.0) {
                true => long,
                false => long.max(Duration::from_millis(BEHIND)),
            };
            let left = long.min(most).saturating_sub(began.elapsed());
            if left.is_zero() {
                return;
            }
            l = match self.1.wait_timeout(l, left) {
                Ok((l, _)) => l,
                Err(e) => e.into_inner().0,
            };
        }
    }
}

impl Line {
    /// Whether nobody of this process came before it for a slot it waits for.
    fn first(&self, at: u64) -> bool {
        let me = &self.waiting[&at];
        let its = |x: &Waiter| {
            let same = |o: &(String, bool)| me.on.iter().any(|m| m.0 == o.0);
            x.house == me.house && x.on.iter().any(same)
        };
        !self.waiting.range(..at).any(|(_, x)| its(x))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut l = line();
        let l = l.as_mut().expect("just made");
        let Some(gone) = l.waiting.remove(&self.0) else {
            return;
        };
        // Whoever comes first now asks more often than it did.
        for (slot, _) in &gone.on {
            let its = |x: &&Waiter| x.house == gone.house && x.on.iter().any(|o| o.0 == *slot);
            if let Some(x) = l.waiting.values().find(its) {
                x.bell.notify_one();
            }
        }
    }
}

/// It is the turn of these steps: those of them that wait here ask at once.
pub fn turn_of(house: &str, ids: &[&str]) {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    for x in l.waiting.values_mut() {
        if x.house == house && ids.contains(&x.id.as_str()) {
            x.rung = true;
            x.bell.notify_one();
        }
    }
}

/// These have been let go of. `next` is whose turn it is, as the board says;
/// where it does not (a server of before), the first in line for one of them
/// is woken, and with one that would share it, those that would share it too.
pub fn let_go(house: &str, on: &[Want], next: Option<&[&str]>) {
    if let Some(ids) = next {
        turn_of(house, ids);
    }
    let mut l = line();
    let l = l.as_mut().expect("just made");
    for w in on.iter().filter(|_| next.is_none()) {
        let its = |x: &Waiter| {
            let of = |slot: &String| w.slots().any(|s| s == slot);
            x.on.iter().find(|(slot, _)| of(slot)).map(|o| o.1)
        };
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
        l.freed += 1;
        SERVER.notify_all();
    }
}

/// A note or a queue was written, or a figure posted: a run may stand parked
/// until it is as it says (`until.rs`).
pub fn written() {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    if l.parked {
        l.freed += 1;
        SERVER.notify_all();
    }
}

/// Whether runs stand parked on a lock, as the server's look at them found.
pub fn parked(some: bool) {
    line().as_mut().expect("just made").parked = some;
}

/// Waits this long, or until a lock is let go of while runs stand parked on
/// one: `true`. Each server of the process hears of every one: `heard` is how
/// many it has heard of.
pub fn freed_within(long: Duration, heard: &mut u64) -> bool {
    let l = line();
    let before = *heard;
    let still = |l: &mut Option<Line>| l.as_ref().is_none_or(|l| l.freed == before);
    let waited = SERVER.wait_timeout_while(l, long, still);
    let (l, _) = waited.unwrap_or_else(|e| e.into_inner());
    *heard = l.as_ref().map_or(before, |l| l.freed);
    *heard != before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(slot: &str, shared: bool) -> Want {
        Want {
            slot: slot.into(),
            among: vec![],
            shared,
            most: None,
            workspace: false,
        }
    }

    #[test]
    fn the_first_in_line_is_woken_and_those_that_share_together() {
        let house = "bell-test";
        let let_go = |house: &str, on: &[Want]| let_go(house, on, None);
        let of = |slot: &str, shared| Place::of(house, "s", &[want(slot, shared)]);
        let (a, b) = (of("x", false), of("x", false));
        let (other, away) = (
            of("y", false),
            Place::of("elsewhere", "s", &[want("x", false)]),
        );
        let woken = |p: &Place| {
            let began = Instant::now();
            p.nap(Duration::from_millis(60), Duration::from_millis(60));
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
                other.nap(Duration::from_secs(20), Duration::from_secs(20));
                began.elapsed()
            });
            std::thread::sleep(Duration::from_millis(30));
            let_go(house, &[want("y", false)]);
            assert!(slept.join().unwrap() < Duration::from_secs(10));
        });
    }

    /// The board says who is next, whatever the order they came to this
    /// process in; and one asks for all of them.
    #[test]
    fn whoever_the_board_names_is_woken_and_the_first_asks_most() {
        let house = "bell-test-2";
        let of = |id: &str| Place::of(house, id, &[want("x", false)]);
        let (a, b, c) = (of("a"), of("b"), of("c"));
        let took = |p: &Place, most| {
            let began = Instant::now();
            p.nap(Duration::from_millis(20), Duration::from_millis(most));
            began.elapsed().as_millis()
        };
        let_go(house, &[want("x", false)], Some(&["b"]));
        assert!(took(&b, 5000) < 1000);
        assert!(took(&a, 5000) < 1000, "it is the first, and asks soon");
        assert!(took(&c, 300) >= 300, "it is not, and was not named");
        // The first is gone: the next in line is the one that asks.
        std::thread::scope(|go| {
            let slept = go.spawn(|| took(&b, 5000));
            std::thread::sleep(Duration::from_millis(100));
            drop(a);
            assert!(slept.join().unwrap() < 2000);
        });
    }
}
