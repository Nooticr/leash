//! `leash test --orders`: each test played again and again, with what plays
//! side by side (the branches of a `parallel`, the items of a `for …
//! parallel`) in another order each time. What the test expects must hold in
//! all of them.
//!
//! A test plays them one after the other, in the order written. Here they
//! are all begun, and one of them has the word: it goes on for as long as it
//! can, and gives the word to another at one line of the record. One such
//! switch is enough for most of what goes wrong between two that share
//! something, and says where it does: so a test is played with one switch at
//! each line, and then with several, here and there.

use crate::ast::{File, TestDecl};
use crate::testing::TestReport;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Who is given the word where more than one could go on.
enum Plan {
    /// Whoever has it keeps it, but at these places: which of the others.
    At(BTreeMap<usize, usize>),
    /// The last in the order written, each time.
    Last,
    /// The one that comes before the others in an order drawn at random, by
    /// this number; and once in so many lines whoever writes one goes to the
    /// end of it. What it takes a whole order to show, the last first, is
    /// found far sooner than by a switch here and there.
    Drawn(u64),
}

pub(crate) struct Orders {
    plan: Plan,
    state: Mutex<State>,
    bell: Condvar,
}

#[derive(Default)]
struct State {
    lanes: Vec<Lane>,
    next: usize,
    now: Option<usize>,
    /// How many others could have gone on, at each place where one could.
    choices: Vec<usize>,
    /// Where another was given the word, and which.
    took: BTreeMap<usize, usize>,
    /// The line written last; that line, where the word was given to another
    /// that has written none since; and each such switch: a line, and the one
    /// that came next.
    last: String,
    switched: Option<String>,
    switches: Vec<(String, String)>,
    moves: u64,
    seed: u64,
    /// The end of the order drawn: lower each time one goes there.
    end: i64,
    /// The word could not be kept: whoever had it waited for one that waits
    /// for the word. Everyone goes on as they can, from that moment or the
    /// last line since.
    free: Option<Instant>,
    /// A block was played as it is written alone: who comes first decides
    /// something in it.
    kept: bool,
}

/// One of those that play side by side.
struct Lane {
    id: usize,
    /// Its place among all of them, in the order written.
    key: Vec<usize>,
    within: Option<usize>,
    /// How far its clock is: what comes later in the test's time does not go
    /// before what comes sooner.
    clock: u64,
    /// It waits for what another holds, until one of them has gone on.
    stuck: bool,
    /// It waits for those it began itself.
    waits: bool,
    /// It has yet to take what it plays, an item of a list.
    empty: bool,
    /// It begins after others have ended: not yet (`begins`).
    held: bool,
    /// Its place in the order drawn: the highest goes first.
    rank: i64,
}

impl State {
    fn draw(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed >> 16
    }
}

thread_local! {
    static ME: Cell<Option<usize>> = const { Cell::new(None) };
    /// How many gestures this thread is in the middle of, and whether it wrote
    /// a line in one.
    static WITHIN: Cell<usize> = const { Cell::new(0) };
    static WROTE: Cell<bool> = const { Cell::new(false) };
}

/// Who this thread is, for one that goes on in its place while it waits.
pub(crate) fn carried() -> impl FnOnce() + Send {
    let (me, within) = (ME.get(), WITHIN.get());
    move || {
        ME.set(me);
        WITHIN.set(within);
    }
}

/// Something no other may come between: looking whether there is room under a
/// limit, and taking it. The lines written meanwhile give the word to nobody;
/// its end may.
pub(crate) struct Gesture<'t, T> {
    held: Option<MutexGuard<'t, T>>,
    orders: Option<Arc<Orders>>,
}

pub(crate) fn gesture<'t, T>(held: &'t Mutex<T>, orders: &Option<Arc<Orders>>) -> Gesture<'t, T> {
    let held = Some(held.lock().unwrap_or_else(|e| e.into_inner()));
    WITHIN.set(WITHIN.get() + 1);
    let orders = orders.clone();
    Gesture { held, orders }
}

impl<T> Gesture<'_, T> {
    /// What the lock is for.
    pub(crate) fn it(&mut self) -> &mut T {
        self.held.as_mut().expect("held until it is let go of")
    }
}

impl<T> Drop for Gesture<'_, T> {
    fn drop(&mut self) {
        self.held.take();
        made(self.orders.as_deref());
    }
}

/// A gesture has been made: its lines may give the word to another.
fn made(orders: Option<&Orders>) {
    WITHIN.set(WITHIN.get() - 1);
    if WITHIN.get() > 0 || !WROTE.take() || std::thread::panicking() {
        return;
    }
    if let (Some(o), Some(me)) = (orders, ME.get()) {
        o.give(o.state(), me);
    }
}

/// A gesture under a lock of its own kind: let go of that one first.
pub(crate) struct Meanwhile<'o>(Option<&'o Orders>);

pub(crate) fn meanwhile(orders: Option<&Orders>) -> Meanwhile<'_> {
    WITHIN.set(WITHIN.get() + 1);
    Meanwhile(orders)
}

impl Drop for Meanwhile<'_> {
    fn drop(&mut self) {
        made(self.0);
    }
}

/// Those that one step begins side by side: the first, and how many.
#[derive(Clone, Copy)]
pub(crate) struct Group(usize, usize);

/// One of them, at work on this thread until it is let go of.
pub(crate) struct AtWork<'o>(&'o Orders);

impl Drop for AtWork<'_> {
    fn drop(&mut self) {
        self.0.leave();
    }
}

/// How long nobody writes a line before the word is thought lost.
const LOST: Duration = Duration::from_secs(20);

impl Orders {
    fn new(plan: Plan, seed: u64) -> Arc<Orders> {
        let state = State {
            seed,
            ..State::default()
        };
        Arc::new(Orders {
            plan,
            state: Mutex::new(state),
            bell: Condvar::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next to go on: whoever has the word, if they can, or the first in
    /// the order written; or another, where the plan says so.
    fn choose(&self, s: &mut State, me: Option<usize>) -> Option<usize> {
        let able = |l: &&Lane| !l.waits && !l.stuck && !l.empty && !l.held;
        let soonest = s.lanes.iter().filter(able).map(|l| l.clock).min()?;
        let mut able: Vec<&Lane> = (s.lanes.iter().filter(able))
            .filter(|l| l.clock == soonest)
            .collect();
        able.sort_by(|a, b| a.key.cmp(&b.key));
        let mut ids: Vec<usize> = able.iter().map(|l| l.id).collect();
        let own_at = ids.iter().position(|id| Some(*id) == me).unwrap_or(0);
        let own = ids.remove(own_at);
        if ids.is_empty() {
            return Some(own);
        }
        let at = s.choices.len();
        s.choices.push(ids.len());
        let other = match &self.plan {
            Plan::At(switches) => switches.get(&at).copied(),
            Plan::Last => (ids.len() > own_at).then(|| ids.len() - 1),
            Plan::Drawn(lines) => {
                if me == Some(own) && s.draw().is_multiple_of(*lines) {
                    s.end -= 1;
                    let end = s.end;
                    let its = s.lanes.iter_mut().filter(|l| l.id == own);
                    its.for_each(|l| l.rank = end);
                }
                let rank = |id: usize| s.lanes.iter().find(|l| l.id == id).map(|l| l.rank);
                let first = ids.iter().enumerate().max_by_key(|(_, id)| rank(**id));
                first
                    .filter(|(_, id)| rank(**id) > rank(own))
                    .map(|(k, _)| k)
            }
        };
        let Some(k) = other.map(|k| k % ids.len()) else {
            return Some(own);
        };
        s.took.insert(at, k);
        s.switched = Some(s.last.clone());
        Some(ids[k])
    }

    /// Waits for the word.
    fn wait(&self, mut s: MutexGuard<'_, State>, me: usize) {
        while s.now != Some(me) && s.free.is_none() {
            let moves = s.moves;
            let (back, late) = (self.bell.wait_timeout(s, LOST)).unwrap_or_else(|e| e.into_inner());
            s = back;
            if late.timed_out() && s.moves == moves && s.now != Some(me) {
                s.free = Some(Instant::now());
                self.bell.notify_all();
            }
        }
    }

    /// What plays side by side here is played as it is written, and in no
    /// other order.
    pub(crate) fn as_written(&self) {
        self.state().kept = true;
    }

    /// `n` are about to play side by side, their clocks where this one is.
    /// `takes`: each takes items of a list, one after the other (`took`).
    pub(crate) fn open(&self, n: usize, clock: u64, takes: bool) -> Group {
        self.open_but(n, clock, takes, |_| false)
    }

    /// And those that begin later than the others.
    pub(crate) fn open_but(
        &self,
        n: usize,
        clock: u64,
        takes: bool,
        held: impl Fn(usize) -> bool,
    ) -> Group {
        let mut s = self.state();
        let me = ME.get();
        let mut key = vec![];
        if let Some(l) = s.lanes.iter_mut().find(|l| Some(l.id) == me) {
            l.waits = true;
            key.clone_from(&l.key);
        }
        let first = s.next;
        s.next += n;
        for i in 0..n {
            let mut key = key.clone();
            key.push(i);
            let rank = (s.draw() >> 1) as i64;
            s.lanes.push(Lane {
                id: first + i,
                key,
                within: me,
                clock,
                stuck: false,
                waits: false,
                empty: takes,
                held: held(i),
                rank,
            });
        }
        self.next(&mut s, me);
        Group(first, n)
    }

    /// The word goes to one of those within `whom` that has yet to take its
    /// first item, all of them do before any goes on, or to whoever is next.
    fn next(&self, s: &mut State, whom: Option<usize>) {
        let empty = s.lanes.iter().find(|l| l.empty && l.within == whom);
        s.now = match empty.map(|l| l.id) {
            Some(id) => Some(id),
            None => self.choose(s, None),
        };
        self.bell.notify_all();
    }

    /// This one has taken item `i` of the list, and plays it once it has the
    /// word again.
    pub(crate) fn took(&self, i: usize) {
        let Some(me) = ME.get() else { return };
        let mut s = self.state();
        if s.free.is_some() {
            return;
        }
        let mut within = None;
        for l in s.lanes.iter_mut().filter(|l| l.id == me) {
            (l.empty, within) = (false, l.within);
            if let Some(last) = l.key.last_mut() {
                *last = i;
            }
        }
        self.next(&mut s, within);
        self.wait(s, me);
    }

    /// Number `i` of them, held until now, may begin: its clock is there.
    pub(crate) fn begins(&self, g: Group, i: usize, clock: u64) {
        let mut s = self.state();
        let its = |l: &&mut Lane| l.id == g.0 + i && l.held;
        for l in s.lanes.iter_mut().filter(its) {
            (l.held, l.clock) = (false, l.clock.max(clock));
        }
    }

    /// Number `i` of them begins, on this thread, once it has the word.
    pub(crate) fn enter(&self, g: Group, i: usize) -> AtWork<'_> {
        debug_assert!(i < g.1);
        let me = g.0 + i;
        ME.set(Some(me));
        self.wait(self.state(), me);
        AtWork(self)
    }

    fn leave(&self) {
        let Some(me) = ME.take() else { return };
        let mut s = self.state();
        s.moves += 1;
        let Some(at) = s.lanes.iter().position(|l| l.id == me) else {
            return;
        };
        let gone = s.lanes.remove(at);
        let last = !s.lanes.iter().any(|l| l.within == gone.within);
        for l in s.lanes.iter_mut() {
            l.stuck = false;
            if Some(l.id) == gone.within {
                l.clock = l.clock.max(gone.clock);
                l.waits = !last;
            }
        }
        self.next(&mut s, gone.within);
    }

    /// Those it began have all ended: whoever began them goes on, once it has
    /// the word again.
    pub(crate) fn close(&self) {
        if let Some(me) = ME.get() {
            self.wait(self.state(), me);
        }
    }

    /// A line has been written, by a step whose clock is there: another may be
    /// given the word.
    pub(crate) fn wrote(&self, clock: u64, line: impl FnOnce() -> String) {
        let mut s = self.state();
        s.moves += 1;
        let line = line();
        if let Some(after) = s.switched.take() {
            s.switches.push((after, line.clone()));
        }
        s.last = line;
        if let Some(since) = s.free.as_mut() {
            *since = Instant::now();
            return;
        }
        let Some(me) = ME.get() else { return };
        for l in s.lanes.iter_mut() {
            l.stuck = false;
            if l.id == me {
                l.clock = clock;
            }
        }
        match WITHIN.get() {
            0 => self.give(s, me),
            _ => WROTE.set(true),
        }
    }

    /// Gives the word to another, if it is time to, and waits for it.
    fn give(&self, mut s: MutexGuard<'_, State>, me: usize) {
        if s.free.is_some() {
            return;
        }
        let next = self.choose(&mut s, Some(me));
        if next != Some(me) {
            s.now = next;
            self.bell.notify_all();
            self.wait(s, me);
        }
    }

    /// This one waits for what another holds: the others go on first. False:
    /// none of them can.
    pub(crate) fn stuck(&self) -> bool {
        let Some(me) = ME.get() else { return false };
        let mut s = self.state();
        if let Some(since) = s.free {
            drop(s);
            std::thread::sleep(Duration::from_millis(1));
            return since.elapsed() < LOST;
        }
        let set = |s: &mut State, to: bool| {
            for l in s.lanes.iter_mut().filter(|l| l.id == me) {
                l.stuck = to;
            }
        };
        set(&mut s, true);
        let Some(next) = self.choose(&mut s, None) else {
            set(&mut s, false);
            return false;
        };
        s.now = Some(next);
        self.bell.notify_all();
        self.wait(s, me);
        true
    }
}

/// An order in which a test does not hold.
#[derive(Debug)]
pub struct Broken {
    /// Each switch: a line one of them wrote, and the line of another that
    /// came next. None: side by side is enough, each as far as it can go.
    pub switches: Vec<(String, String)>,
    pub failures: Vec<String>,
    /// How many more orders fail in the same way.
    pub more: usize,
}

/// What came of a test played in other orders.
#[derive(Debug, Default)]
pub struct Ordered {
    pub name: String,
    /// In how many orders it was played. None: nothing of it plays side by
    /// side.
    pub played: usize,
    /// How many orders have one switch, and in how many of them it was played.
    pub single: usize,
    pub tried: usize,
    /// How many of those it was played in could not be kept.
    pub lost: usize,
    /// Something of it plays side by side and was left in the order written:
    /// a `race`, a loop with `first`, a `parallel` with a `stop`.
    pub kept: bool,
    pub broken: Vec<Broken>,
}

/// In how many orders with one switch a test is played at the most, and how
/// many lines all of that may come to; in how many with several.
const MOST: usize = 200;
const MOST_WRITTEN: usize = 40_000;
const DRAWN: u64 = 20;
/// How often it is played to find which of several switches matter.
const TRIES: usize = 60;

/// As many as `n` of these, from the first to the last.
fn spread<T: Copy>(all: &[T], n: usize) -> Vec<T> {
    let n = n.min(all.len());
    let at = |k: usize| k * (all.len() - 1) / n.saturating_sub(1).max(1);
    (0..n).map(|k| all[at(k)]).collect()
}

pub fn every_order(file: &File, plan: &str, test: &TestDecl) -> Result<Ordered, Box<TestReport>> {
    let whole = crate::testing::run_test(file, plan, test);
    if !whole.failures.is_empty() {
        return Err(Box::new(whole));
    }
    let mut out = Ordered {
        name: test.name.clone(),
        ..Ordered::default()
    };
    let play = |switches: Plan, seed: u64| {
        let o = Orders::new(switches, seed);
        let r = crate::testing::run_test_in_order(file, plan, test, o.clone());
        let s = std::mem::take(&mut *o.state());
        (r.failures, s)
    };
    // Side by side, and nobody interrupted.
    let (failures, first) = play(Plan::At(BTreeMap::new()), 0);
    out.kept = first.kept;
    let each = first.choices.iter().enumerate();
    let each: Vec<(usize, usize)> = each
        .flat_map(|(at, n)| (0..*n).map(move |k| (at, k)))
        .collect();
    if each.is_empty() && failures.is_empty() {
        return Ok(out);
    }
    out.single = each.len();
    out.told(first.switches, failures, first.free.is_some());
    if out.broken.is_empty() {
        let most = (MOST_WRITTEN / whole.events.max(1)).clamp(10, MOST);
        for switch in spread(&each, most) {
            let (failures, s) = play(Plan::At(BTreeMap::from([switch])), 0);
            out.tried += 1;
            out.told(s.switches, failures, s.free.is_some());
        }
    }
    // What it takes more than one switch to break.
    if out.broken.is_empty() && each.len() > 1 {
        for nth in 0..DRAWN {
            // The last first; each a line in turn; and as it is drawn.
            let order = match nth {
                0 => Plan::Last,
                1 => Plan::Drawn(1),
                _ => Plan::Drawn([4, 32][nth as usize % 2]),
            };
            let seed = (nth + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let (failures, s) = play(order, seed);
            let lost = s.free.is_some();
            let (switches, failures) = match failures.is_empty() || lost {
                true => (s.switches, failures),
                false => fewest(&play, s, failures),
            };
            out.told(switches, failures, lost);
        }
    }
    Ok(out)
}

/// An order that a test does not hold in, with only those of its switches
/// that it takes.
fn fewest(
    play: &dyn Fn(Plan, u64) -> (Vec<String>, State),
    s: State,
    failures: Vec<String>,
) -> (Vec<(String, String)>, Vec<String>) {
    let (mut took, mut said) = (s.took, (s.switches, failures));
    let (mut part, mut tries) = (took.len().div_ceil(2), 0);
    while part > 0 && took.len() > 1 {
        let mut from = 0;
        while from < took.len() && tries < TRIES {
            let kept = took.iter().enumerate();
            let kept = kept.filter(|(i, _)| *i < from || *i >= from + part);
            let fewer: BTreeMap<usize, usize> = kept.map(|(_, (at, k))| (*at, *k)).collect();
            tries += 1;
            let (failures, s) = play(Plan::At(fewer.clone()), 0);
            match failures.is_empty() {
                true => from += part,
                false => (took, said) = (fewer, (s.switches, failures)),
            }
        }
        part /= 2;
    }
    said
}

impl Ordered {
    /// One more order it was played in, and what did not hold.
    fn told(&mut self, switches: Vec<(String, String)>, failures: Vec<String>, lost: bool) {
        self.played += 1;
        self.lost += usize::from(lost);
        if failures.is_empty() {
            return;
        }
        match self.broken.iter_mut().find(|b| b.failures == failures) {
            Some(b) => b.more += 1,
            None => self.broken.push(Broken {
                switches,
                failures,
                more: 0,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three that count to three, each in a word of its own, played under a
    /// plan: what they said, in the order they said it.
    fn played(plan: Plan, clocks: [u64; 3]) -> (Vec<String>, State) {
        let o = Orders::new(plan, 7);
        let said = Mutex::new(vec![]);
        let g = o.open(3, 0, false);
        std::thread::scope(|sc| {
            for (i, clock) in clocks.into_iter().enumerate() {
                let (o, said) = (&o, &said);
                sc.spawn(move || {
                    let _word = o.enter(g, i);
                    for n in 0..3 {
                        said.lock().unwrap().push(format!("{i}{n}"));
                        o.wrote(clock * (n + 1), || format!("{i}{n}"));
                    }
                });
            }
        });
        o.close();
        let s = std::mem::take(&mut *o.state());
        (said.into_inner().unwrap(), s)
    }

    #[test]
    fn one_has_the_word_and_gives_it_where_the_plan_says() {
        let one = |switches: &[(usize, usize)]| {
            played(Plan::At(switches.iter().copied().collect()), [0; 3])
        };
        let (said, s) = one(&[]);
        assert_eq!(said.join(" "), "00 01 02 10 11 12 20 21 22");
        assert_eq!(s.choices, [2, 2, 2, 2, 1, 1, 1, 1]);
        assert!(s.switches.is_empty() && s.free.is_none());
        // Another is first; the one whose word was taken goes on after it.
        assert_eq!(one(&[(0, 1)]).0.join(" "), "20 21 22 00 01 02 10 11 12");
        let (said, s) = one(&[(1, 0)]);
        assert_eq!(said.join(" "), "00 10 11 12 01 02 20 21 22");
        assert_eq!(s.switches, [("00".to_string(), "10".to_string())]);
        // The same number draws the same order.
        let (a, b) = (
            played(Plan::Drawn(2), [0; 3]),
            played(Plan::Drawn(2), [0; 3]),
        );
        assert_eq!(a.0, b.0);
        assert!(!a.1.took.is_empty());
        assert_eq!(played(Plan::At(a.1.took), [0; 3]).0, a.0);
        let last = played(Plan::Last, [0; 3]);
        assert_eq!(last.0.join(" "), "20 21 22 10 11 12 00 01 02");
        assert_eq!(last.1.took.len(), 2);
        let turns = played(Plan::Drawn(1), [0; 3]).0;
        let mut who: Vec<&str> = turns.iter().map(|s| &s[..1]).collect();
        assert_eq!(who[..3], who[3..6]);
        who.dedup();
        assert_eq!(who.len(), 9, "{turns:?}");
    }

    /// Two that take four items: both have one before either goes on, and
    /// they are played in the order of the list, but where the plan says.
    #[test]
    fn each_has_an_item_before_any_goes_on() {
        let one = |switches: &[(usize, usize)]| {
            let o = Orders::new(Plan::At(switches.iter().copied().collect()), 0);
            let (said, next) = (Mutex::new(vec![]), Mutex::new(0));
            let g = o.open(2, 0, true);
            std::thread::scope(|sc| {
                for n in 0..2 {
                    let (o, said, next) = (&o, &said, &next);
                    sc.spawn(move || {
                        let _word = o.enter(g, n);
                        loop {
                            let i = {
                                let mut next = next.lock().unwrap();
                                *next += 1;
                                *next - 1
                            };
                            if i >= 4 {
                                break;
                            }
                            o.took(i);
                            said.lock().unwrap().push(format!("{i}"));
                            o.wrote(0, || format!("{i}"));
                        }
                    });
                }
            });
            assert!(o.state().free.is_none());
            said.into_inner().unwrap().join("")
        };
        assert_eq!(one(&[]), "0123");
        assert_eq!(one(&[(0, 0)]), "1023");
        assert_eq!(one(&[(0, 0), (1, 0)]), "1023");
    }

    #[test]
    fn what_comes_later_does_not_go_first() {
        let (said, s) = played(Plan::At(BTreeMap::new()), [5, 3, 0]);
        assert_eq!(said.join(" "), "00 10 20 21 22 11 01 12 02");
        assert_eq!(s.choices.len(), 2);
    }

    #[test]
    fn a_few_are_taken_of_many() {
        assert_eq!(spread(&[1, 2, 3], 5), [1, 2, 3]);
        assert_eq!(spread(&(0..=100).collect::<Vec<_>>(), 3), [0, 50, 100]);
        assert_eq!(spread(&[4, 5], 1), [4]);
        assert!(spread::<u8>(&[], 3).is_empty());
    }
}
