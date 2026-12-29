//! A lock that a run of this process lets go of, told at once to those of the
//! process that wait for it.
//!
//! The board says who has a lock and who is next (`lock.rs`), and a step that
//! waits asks it again and again, a second apart in the end: that is how it
//! hears of a run of another process. This only wakes it sooner. Nothing is
//! decided here: whoever is woken asks the board, and one that is woken for
//! nothing goes on waiting.
//!
//! Where thousands wait, asking so often would keep the board from those who
//! have a lock to let go of: the more of them there are, the less often each
//! asks (`House::pace`).

use crate::lock::Want;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often one that is not the first of its process in line asks the board,
/// in milliseconds: often enough to keep its place there (`lock::LOOKING`).
/// The first asks for all of them, each second in the end. Any of them looks
/// up from its waiting as often, to hear that its run was stopped.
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

/// Those who wait for the locks of one program or folder, each by the number
/// it was given: they are in the order they came.
#[derive(Default)]
struct House {
    slots: HashMap<String, BTreeSet<u64>>,
    steps: HashMap<String, BTreeSet<u64>>,
}

impl House {
    /// How long one of them goes without asking the board, in milliseconds,
    /// at the least: all of them together ask it some hundreds of times a
    /// second and no more.
    fn pace(&self, first: bool) -> u64 {
        match first {
            true => 2 * self.slots.len() as u64,
            false => BEHIND.max(4 * self.steps.len() as u64),
        }
    }
}

#[derive(Default)]
struct Line {
    next: u64,
    waiting: HashMap<u64, Waiter>,
    houses: HashMap<String, House>,
    /// Whether runs of this server stand parked on a lock, and how much was
    /// said since for whoever looks after them, the last of it by number.
    parked: bool,
    said: u64,
    news: VecDeque<One>,
}

/// What those who look after parked runs are told.
#[derive(Clone)]
enum One {
    /// It is the turn of these steps, says the board.
    Turn(Vec<String>),
    /// These came to stand parked: what was said until then may be of them.
    Parked(Vec<String>),
    /// A lock was let go of, and whose turn it is is not known.
    Freed,
    /// A note or a queue was written, or a figure posted.
    Written,
}

/// How much of it is kept for one who has not listened for a while: who
/// missed some of it looks at everything.
const NEWS: usize = 10_000;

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
        let on: Vec<(String, bool)> = on
            .iter()
            .flat_map(|w| w.slots().map(|s| (s.to_string(), w.shared)))
            .collect();
        let its = l.houses.entry(house.to_string()).or_default();
        for (slot, _) in &on {
            its.slots.entry(slot.clone()).or_default().insert(l.next);
        }
        its.steps.entry(id.to_string()).or_default().insert(l.next);
        l.waiting.insert(
            l.next,
            Waiter {
                house: house.to_string(),
                id: id.to_string(),
                on,
                rung: false,
                bell: bell.clone(),
            },
        );
        Place(l.next, bell)
    }

    /// Waits until it is this step's turn to ask the board, `long` after it
    /// `asked` last or as long as its pace is: `true`. One that stands behind
    /// another of this process waits longer. `false` where it only looks up,
    /// and has nothing to ask. Never longer than `most`, after which it asks.
    pub fn nap(&self, asked: Instant, long: Duration, most: Duration) -> bool {
        let began = Instant::now();
        let mut l = line();
        loop {
            let l_ = l.as_mut().expect("just made");
            let first = l_.first(self.0);
            let Some(me) = l_.waiting.get_mut(&self.0) else {
                return true;
            };
            if std::mem::take(&mut me.rung) {
                return true;
            }
            let pace = l_.houses.get(&me.house).map_or(0, |h| h.pace(first));
            let due = long.max(Duration::from_millis(pace));
            let due = due.saturating_sub(asked.elapsed());
            let due = due.min(most.saturating_sub(began.elapsed()));
            if due.is_zero() {
                return true;
            }
            let up = Duration::from_millis(BEHIND).saturating_sub(began.elapsed());
            if up.is_zero() {
                return false;
            }
            l = match self.1.wait_timeout(l, due.min(up)) {
                Ok((l, _)) => l,
                Err(e) => e.into_inner().0,
            };
        }
    }

    /// For how long its name is to keep its place on the board, in
    /// milliseconds: until it has asked again, and longer.
    pub fn keeps(&self) -> u64 {
        let l = line();
        let l = l.as_ref().expect("just made");
        let house = l.waiting.get(&self.0).and_then(|w| l.houses.get(&w.house));
        house.map_or(0, |h| 3 * h.pace(false))
    }
}

impl Line {
    /// Whether nobody of this process came before it for a slot it waits for.
    fn first(&self, at: u64) -> bool {
        let Some(me) = self.waiting.get(&at) else {
            return true;
        };
        let its = |slot: &String| {
            self.houses
                .get(&me.house)?
                .slots
                .get(slot)?
                .first()
                .copied()
        };
        me.on.iter().all(|(slot, _)| its(slot) == Some(at))
    }

    fn ring(&mut self, at: u64) {
        if let Some(x) = self.waiting.get_mut(&at) {
            x.rung = true;
            x.bell.notify_one();
        }
    }

    fn tell(&mut self, one: One) {
        self.said += 1;
        self.news.push_back(one);
        if self.news.len() > NEWS {
            self.news.pop_front();
        }
        SERVER.notify_all();
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut l = line();
        let l = l.as_mut().expect("just made");
        let Some(gone) = l.waiting.remove(&self.0) else {
            return;
        };
        let Some(house) = l.houses.get_mut(&gone.house) else {
            return;
        };
        let out = |of: &mut HashMap<String, BTreeSet<u64>>, name: &String| {
            let its = of.get_mut(name)?;
            its.remove(&self.0);
            let first = its.first().copied();
            if first.is_none() {
                of.remove(name);
            }
            first
        };
        out(&mut house.steps, &gone.id);
        // Whoever comes first now asks more often than it did.
        for (slot, _) in &gone.on {
            if let Some(x) = out(&mut house.slots, slot).and_then(|at| l.waiting.get(&at)) {
                x.bell.notify_one();
            }
        }
        if house.steps.is_empty() {
            l.houses.remove(&gone.house);
        }
    }
}

/// It is the turn of these steps: those of them that wait here ask at once.
pub fn turn_of(house: &str, ids: &[&str]) {
    line().as_mut().expect("just made").turn_of(house, ids);
}

impl Line {
    fn turn_of(&mut self, house: &str, ids: &[&str]) {
        let Some(house) = self.houses.get(house) else {
            return;
        };
        let its = ids.iter().filter_map(|id| house.steps.get(*id));
        for at in its.flatten().copied().collect::<Vec<_>>() {
            self.ring(at);
        }
    }
}

/// These have been let go of. `next` is whose turn it is, as the board says;
/// where it does not (a server of before), the first in line for one of them
/// is woken, and with one that would share it, those that would share it too.
pub fn let_go(house: &str, on: &[Want], next: Option<&[&str]>) {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    if let Some(ids) = next {
        l.turn_of(house, ids);
        if l.parked && !ids.is_empty() {
            l.tell(One::Turn(ids.iter().map(|id| id.to_string()).collect()));
        }
        return;
    }
    let mut woken = vec![];
    for w in on {
        let Some(house) = l.houses.get(house) else {
            break;
        };
        // Those that wait for one of its slots, in the order they came.
        let its = w.slots().filter_map(|s| house.slots.get(s)).flatten();
        let mut some = false;
        for at in its.copied().collect::<BTreeSet<u64>>() {
            let on = &l.waiting[&at].on;
            let its = on.iter().find(|(slot, _)| w.slots().any(|s| s == slot));
            let shared = its.is_some_and(|o| o.1);
            if some && !shared {
                break;
            }
            some = true;
            woken.push(at);
            if !shared {
                break;
            }
        }
    }
    for at in woken {
        l.ring(at);
    }
    if l.parked {
        l.tell(One::Freed);
    }
}

/// A note or a queue was written, or a figure posted: a run may stand parked
/// until it is as it says (`until.rs`).
pub fn written() {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    if l.parked {
        l.tell(One::Written);
    }
}

/// Runs stand parked.
pub fn parked() {
    line().as_mut().expect("just made").parked = true;
}

/// How much was said until now.
pub fn said() -> u64 {
    line().as_ref().expect("just made").said
}

/// No run stood parked at the server's look at them, which it began when so
/// much was `said`: one that came to park since is not forgotten.
pub fn none_parked(said: u64) {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    if l.said == said {
        l.parked = false;
    }
}

/// These steps came to stand parked on a lock: it may have been let go of
/// since they asked for it, and nobody have known them yet.
pub fn came_to_park(ids: Vec<String>) {
    let mut l = line();
    let l = l.as_mut().expect("just made");
    l.parked = true;
    l.tell(One::Parked(ids));
}

/// What was said to those who look after parked runs, all of it at once.
#[derive(Default)]
pub struct News {
    /// The steps whose turn it is, as the board said.
    pub turns: Vec<String>,
    /// The steps to be looked at: whether it is their turn is not known.
    pub look: Vec<String>,
    /// All those that wait for a lock are to be looked at.
    pub all: bool,
    /// Something that is kept was written.
    pub data: bool,
}

/// Waits this long, or until something is said while runs stand parked: it.
/// Each server of the process hears everything: `heard` is how much of it it
/// has heard.
pub fn news_within(long: Duration, heard: &mut u64) -> Option<News> {
    let l = line();
    let before = *heard;
    let still = |l: &mut Option<Line>| l.as_ref().is_none_or(|l| l.said == before);
    let waited = SERVER.wait_timeout_while(l, long, still);
    let (l, _) = waited.unwrap_or_else(|e| e.into_inner());
    let l = l.as_ref()?;
    *heard = l.said;
    let new = l.said.saturating_sub(before) as usize;
    if new == 0 {
        return None;
    }
    let mut news = News::default();
    // Some of it is not kept any more.
    (news.all, news.data) = (new > l.news.len(), new > l.news.len());
    for one in l.news.iter().rev().take(new).rev() {
        match one {
            One::Turn(ids) => news.turns.extend(ids.iter().cloned()),
            One::Parked(ids) => news.look.extend(ids.iter().cloned()),
            One::Freed => news.all = true,
            One::Written => news.data = true,
        }
    }
    Some(news)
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
            p.nap(began, Duration::from_millis(60), Duration::from_millis(60));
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
                assert!(other.nap(began, Duration::from_secs(20), Duration::from_secs(20)));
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
            p.nap(
                began,
                Duration::from_millis(20),
                Duration::from_millis(most),
            );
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

    /// Of thousands that wait, each asks less often, looks up as often as
    /// before, and keeps its place on the board for as long as it needs to.
    #[test]
    fn many_that_wait_ask_less_often() {
        let house = "bell-test-3";
        let of = |id: &str| Place::of(house, id, &[want("x", false)]);
        let few: Vec<Place> = (0..3).map(|i| of(&format!("s{i}"))).collect();
        let ago = |ms| Instant::now() - Duration::from_millis(ms);
        let (none, long) = (Duration::ZERO, Duration::from_secs(60));
        assert!(
            few[1].nap(ago(3000), none, long),
            "its three seconds are over"
        );
        assert!(few[1].keeps() <= crate::lock::LOOKING);
        let _many: Vec<Place> = (0..2000).map(|i| of(&format!("m{i}"))).collect();
        assert!(
            few[0].nap(ago(20), none, long),
            "the first asks as often as it did"
        );
        assert!(few[1].nap(ago(8100), none, long));
        assert!(few[1].keeps() > 2 * 8000);
        let began = Instant::now();
        assert!(
            !few[1].nap(began, none, long),
            "it looks up, and asks nothing"
        );
        assert!((2900..6000).contains(&(began.elapsed().as_millis() as u64)));
        // Told that it is its turn, it asks; and at the end of its patience.
        turn_of(house, &["s2"]);
        assert!(few[2].nap(Instant::now(), none, long));
        assert!(few[1].nap(Instant::now(), none, Duration::from_millis(30)));
    }

    #[test]
    fn who_looks_after_parked_runs_hears_whose_turn_it_is() {
        // Other tests of this process may say things too.
        let mut heard = 0;
        news_within(Duration::ZERO, &mut heard);
        came_to_park(vec!["bell-test-4:s".into()]);
        let_go("bell-test-4", &[], Some(&["bell-test-4:t"]));
        written();
        let news = news_within(Duration::from_secs(5), &mut heard).unwrap();
        assert!(news.look.contains(&"bell-test-4:s".to_string()));
        assert!(news.turns.contains(&"bell-test-4:t".to_string()));
        assert!(news.data);
        for _ in 0..NEWS + 1 {
            written();
        }
        let news = news_within(Duration::from_secs(5), &mut heard).unwrap();
        assert!(news.all, "what it missed may have been of a lock");
        came_to_park(vec![]);
        none_parked(heard);
        let_go("bell-test-4", &[], Some(&["bell-test-4:u"]));
        let news = news_within(Duration::from_secs(5), &mut heard).unwrap();
        assert_eq!(news.turns, ["bell-test-4:u"], "one came to park since");
        none_parked(said());
    }
}
