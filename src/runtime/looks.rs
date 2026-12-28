//! Those of a `parallel` block, or of a `for ... parallel` loop, that wait
//! (for a person, a signal, a moment) while others of it are at work.
//!
//! What one of them waits for may come long before the others have ended: it
//! is looked at again while they work, and goes on as soon as there is
//! something for it. What the whole waits for once nobody is at work is the
//! run's own matter: it parks, and is taken up when that comes.
//!
//! One that is looked at again is walked from its beginning, meeting what it
//! did, as a run that is taken up is.

use super::*;
use crate::inbox::Moment;
use crate::journal::Walk;
use std::collections::BTreeSet;
use std::sync::Condvar;

/// How long before one that waits is looked at again: for what is written
/// down when it comes (an answer, a signal, a moment), and, the first time
/// and at most, for what is not (a lock let go of, a figure posted).
const EACH: Duration = Duration::from_millis(400);
const LOOK_MS: (u64, u64) = (250, 2_000);
/// The longest a worker sleeps with nothing to do: a word to stop may come.
const MOST: Duration = Duration::from_millis(200);

/// One that waits, or that is about to be played.
pub(super) struct Waits {
    pub lane: usize,
    /// It was played before in this process: what it did then.
    pub again: bool,
    pub walk: Walk,
    /// How far the journal had got when it was last played, what moments of
    /// it were past, and the signals there were for it.
    since: u64,
    due: usize,
    heard: Vec<Moment>,
    /// How much was written of the case's own data by then.
    wrote: u64,
    /// When it parked, when it is looked at next, and after how long again.
    parked: Instant,
    look: Instant,
    pause: u64,
}

impl Waits {
    pub fn new(lane: usize) -> Waits {
        let now = Instant::now();
        Waits {
            lane,
            again: false,
            walk: Walk::default(),
            since: 0,
            due: 0,
            heard: vec![],
            wrote: 0,
            parked: now,
            look: now,
            pause: LOOK_MS.0,
        }
    }
}

/// What the journal and the inbox hold for one that waits.
#[derive(Default, Clone)]
struct Found {
    /// The last answer given to a question of it.
    answer: u64,
    /// Its moments that are past, and in how long the next one is.
    due: usize,
    next: Option<u64>,
    heard: Vec<Moment>,
    /// Whether what it waits for is written down when it comes.
    told: bool,
    /// It waits for a lock too, or for what the program keeps to change.
    lock: bool,
    /// It waits for what the run itself writes.
    case: bool,
}

#[derive(Default)]
struct Table {
    busy: usize,
    waiting: Vec<Waits>,
    /// What was found for each when it was last looked for, when that was,
    /// and until when it is good.
    found: HashMap<usize, Found>,
    asked: Option<(Instant, Instant)>,
    /// In a test, those that wait: they are not looked at again.
    parked: Vec<Waits>,
    /// What had been kept in this process by then (`inbox::rang`).
    rang: u64,
}

pub(super) struct Looks<'s> {
    /// Not in a test: there each of them is played as far as it goes, and the
    /// test says what comes next.
    on: bool,
    stop: &'s AtomicBool,
    table: Mutex<Table>,
    bell: Condvar,
}

impl<'s> Looks<'s> {
    /// `busy`: how many are at work from the start.
    pub fn new(on: bool, busy: usize, stop: &'s AtomicBool) -> Looks<'s> {
        let table = Table {
            busy,
            ..Table::default()
        };
        Looks {
            on,
            stop,
            table: Mutex::new(table),
            bell: Condvar::new(),
        }
    }

    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Somebody takes one that was not begun.
    pub fn begin(&self) {
        self.table().busy += 1;
    }

    /// Somebody is done with one: for good, or because it waits.
    pub fn done(&self, waits: Option<Waits>) {
        let mut t = self.table();
        t.busy = t.busy.saturating_sub(1);
        match waits {
            Some(mut w) if self.on => {
                w.again = true;
                w.parked = Instant::now();
                w.look = w.parked + Duration::from_millis(w.pause);
                t.waiting.push(w);
            }
            Some(w) => t.parked.push(w),
            None => {}
        }
        self.bell.notify_all();
    }

    /// Those that wait when all is over, in their order: what each did.
    pub fn left(&self) -> Vec<(usize, Walk)> {
        let mut t = self.table();
        let t = &mut *t;
        let all = t.waiting.drain(..).chain(t.parked.drain(..));
        let mut all: Vec<_> = all.map(|w| (w.lane, w.walk)).collect();
        all.sort_unstable_by_key(|(l, _)| *l);
        all
    }
}

impl<'a> Runtime<'a, '_> {
    /// The journal, for one that is about to be played: what it did before,
    /// it does again at the same places.
    pub(super) fn walk(&mut self, looks: &Looks, it: &mut Waits) {
        if !looks.on {
            self.journal = self.journal.walking(&it.walk);
            return;
        }
        if it.again {
            self.journal.walk_again(&it.walk);
        }
        it.since = self.journal.with(|j| j.seq());
        it.wrote = self.case.wrote();
        self.journal = self.journal.walking(&it.walk);
    }

    /// One that waits and that has something to go on, if there is one now.
    pub(super) fn ready(
        &self,
        looks: &Looks,
        lane: &dyn Fn(&str) -> Option<usize>,
    ) -> Option<Waits> {
        let mut t = looks.table();
        let now = Instant::now();
        let wrote = self.case.wrote();
        let written = t.waiting.iter().any(|w| w.wrote != wrote);
        // A signal or an answer was kept, for one of these or for another.
        let rang = crate::inbox::rang();
        if rang != t.rang && t.asked.is_none_or(|(_, good)| good <= now) {
            t.rang = rang;
            for w in t.waiting.iter_mut() {
                w.look = w.look.min(now);
            }
        }
        if !written && !t.waiting.iter().any(|w| w.look <= now) {
            return None;
        }
        // One look is for all of them, and takes a tenth of the time at most.
        if written || t.asked.is_none_or(|(_, good)| good <= now) {
            t.found = self.found(lane);
            let took = now.elapsed();
            let good = Instant::now() + (took * 10).max(Duration::from_millis(100));
            t.asked = Some((now, good));
        }
        let asked = t.asked.map_or(now, |(at, _)| at);
        let most = LOOK_MS.1.max(t.waiting.len() as u64 * 20);
        let t = &mut *t;
        for i in 0..t.waiting.len() {
            let w = &mut t.waiting[i];
            if w.parked > asked {
                continue;
            }
            let f = t.found.get(&w.lane).cloned().unwrap_or_default();
            let written = std::mem::replace(&mut w.wrote, wrote) != wrote && f.case;
            if w.look > now && !written {
                continue;
            }
            let news = written
                || f.answer > w.since
                || (f.due > 0 && f.due != w.due)
                || (!f.heard.is_empty() && f.heard != w.heard);
            if !news && f.told && !f.lock {
                let next = f.next.map(|ms| Duration::from_millis(ms + 1));
                w.look = now + next.map_or(EACH, |n| n.min(EACH));
                continue;
            }
            let mut w = t.waiting.swap_remove(i);
            (w.due, w.heard) = (f.due, f.heard);
            w.pause = match news {
                true => LOOK_MS.0,
                false => (w.pause * 2).min(most),
            };
            t.busy += 1;
            return Some(w);
        }
        None
    }

    /// The same for one that has nothing else to do: it stays while another is
    /// at work. None: nobody is, or they were told to stop.
    pub(super) fn look(
        &self,
        looks: &Looks,
        lane: &dyn Fn(&str) -> Option<usize>,
    ) -> Option<Waits> {
        while looks.on && !looks.stop.load(Ordering::SeqCst) && self.halted().is_none() {
            if let Some(w) = self.ready(looks, lane) {
                return Some(w);
            }
            let t = looks.table();
            if t.busy == 0 {
                looks.bell.notify_all();
                drop(t);
                // What the last of them wrote as it ended.
                return self.ready(looks, lane);
            }
            let now = Instant::now();
            let next = t.waiting.iter().map(|w| w.look.max(now) - now).min();
            let nap = next.map_or(MOST, |n| {
                n.clamp(Duration::from_millis(5), crate::inbox::RINGS)
            });
            drop(looks.bell.wait_timeout(t, nap));
        }
        None
    }

    /// The items of a loop that did something, in this process or an earlier.
    pub(super) fn items_begun(&self, f: &For, addr: &str, idx: &str) -> Vec<usize> {
        let steps = crate::race::Places::of([f.steps.as_slice()], addr, idx);
        let of = |e: &Value| steps.lane(e["addr"].as_str()?);
        let all = self.journal.with(|j| {
            let its = j.beginning(steps.begin()).into_iter();
            its.filter_map(|(_, e)| of(e)).collect::<BTreeSet<usize>>()
        });
        all.into_iter().collect()
    }

    /// The items a loop has not come to in this play of the run, and that an
    /// earlier one had begun.
    pub(super) fn not_reached(
        &self,
        f: &For,
        rest: impl Iterator<Item = (usize, Value)>,
        numbers: &Option<(Vec<usize>, usize)>,
        (addr, _, idx): (&str, &str, &str),
    ) -> Vec<(usize, Value, Walk)> {
        if f.parallel.is_none() {
            return vec![];
        }
        let begun = self.items_begun(f, addr, idx);
        let rest = rest.map(|(i, it)| (numbers.as_ref().map_or(i, |(n, _)| n[i]), it));
        rest.filter(|(i, _)| begun.contains(i))
            .map(|(i, it)| (i, it, Walk::default()))
            .collect()
    }

    /// One of them has failed the whole, and these wait: they are told to stop,
    /// as those that were at work have been. Each is walked once more (`play`),
    /// to where it waits: a workflow it is in plays its `undo` and its `on
    /// cancel`, and in a test a call that is out has its answer.
    ///
    /// An `undo` may want a lock that another of them holds: it is played
    /// once that one was wound up. Whether one is left that still waits for
    /// a lock (it is held around all this, or by another run).
    #[inline(never)]
    #[must_use]
    pub(super) fn wind_up<T: Clone>(
        &mut self,
        mut those: Vec<(usize, T, Walk)>,
        mut play: impl FnMut(&mut Self, usize, T) -> bool,
    ) -> bool {
        if those.is_empty() {
            return false;
        }
        let before = self.halt.clone();
        // Unless the run itself is: they waited, and have not heard of it.
        if self.halted().is_none() {
            let over = crate::host::Stopper::new();
            over.stop("parallel", crate::host::FELL);
            self.halt = before.clone().or(over.halt());
        }
        let mut had = usize::MAX;
        while !those.is_empty() && those.len() < had {
            had = those.len();
            those.retain(|(i, it, walk)| {
                // What it did, it does again at the same places.
                self.journal.walk_again(walk);
                let whole = self.journal.clone();
                self.journal = whole.walking(walk);
                let waits = play(self, *i, it.clone());
                self.journal = whole;
                waits
            });
        }
        self.halt = before;
        !those.is_empty()
    }

    /// What the other branches of a block had heard, one of which has failed.
    #[inline(never)]
    pub(super) fn heard_by_branches(
        &mut self,
        list: &[Step],
        failed: &[usize],
        addr: &str,
        idx: &str,
    ) {
        if self.inbox.is_none() || failed.is_empty() {
            return;
        }
        let one = |s: &Step| crate::race::Places::under(std::slice::from_ref(s), addr, idx);
        let each: Vec<_> = list.iter().map(one).collect();
        let all = crate::race::Places::under(list, addr, idx);
        let lane = |a: &str| each.iter().position(|p| p.has(a));
        self.heard_by_others(&all, lane, |l| failed.contains(&l));
    }

    /// The same of the items of a loop.
    #[inline(never)]
    pub(super) fn heard_by_items(&mut self, f: &For, failed: usize, addr: &str, idx: &str) {
        if self.inbox.is_none() || f.parallel.is_none() {
            return;
        }
        let all = crate::race::Places::of([f.steps.as_slice()], addr, idx);
        self.heard_by_others(&all, |a| all.lane(a), |l| l == failed);
    }

    /// The same for items of a loop.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn wind_up_items(
        &mut self,
        f: &'a For,
        those: Vec<(usize, Value, Walk)>,
        with: &[(String, Value)],
        held: &[(String, String)],
        sides: &Option<Arc<notes::Sides>>,
        (addr, path, idx): (&str, &str, &str),
    ) -> bool {
        let depth = self.sides.len();
        let waits = self.wind_up(those, |w, i, item| {
            w.as_side(sides, i, depth);
            w.begin_item(held, i);
            let mut scope = HashMap::from([(f.var.clone(), item)]);
            scope.extend(with.get(i).cloned());
            w.item_again(f, scope, addr, path, &format!("{idx}[{i}]"))
        });
        self.sides.truncate(depth);
        waits
    }

    /// An item is walked once more: what it gives is for nobody. Whether it
    /// still waits.
    pub(super) fn item_again(
        &mut self,
        f: &'a For,
        scope: HashMap<String, Value>,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> bool {
        self.scopes.push(scope);
        let around = self.item_at.replace(self.scopes.len() - 1);
        self.yields.push(vec![]);
        let r = self.item_steps(f, addr, path, idx);
        self.yields.pop();
        self.item_at = around;
        self.scopes.pop();
        matches!(r, Err(Stop::Waiting))
    }

    /// What there is for each of them, looked for once for all.
    fn found(&self, lane: &dyn Fn(&str) -> Option<usize>) -> HashMap<usize, Found> {
        let now = self.clock();
        self.journal.with(|j| {
            j.catch_up();
            let mut all: HashMap<usize, Found> = HashMap::new();
            let addr = |e: &Value| e["addr"].as_str().unwrap_or("").to_string();
            for e in j.of_kind("ask.answered") {
                if let Some(l) = lane(&addr(e)) {
                    let f = all.entry(l).or_default();
                    f.answer = f.answer.max(e["seq"].as_u64().unwrap_or(0));
                }
            }
            let moment = |f: &mut Found, until: u64| match until <= now {
                true => f.due += 1,
                false => f.next = Some(f.next.map_or(until - now, |n| n.min(until - now))),
            };
            for e in j.pending() {
                let Some(l) = lane(&addr(&e)) else { continue };
                let f = all.entry(l).or_default();
                f.told = true;
                if let Some(t) = crate::people::next_change(&e, false) {
                    moment(f, t);
                }
            }
            let waits: &[(&str, &[&str])] = &[
                ("wait.started", &["wait.done"]),
                ("signal.waiting", &["signal.received", "signal.timeout"]),
                ("lock.waiting", &["lock.taken", "lock.timeout"]),
                ("until.waiting", &["until.held", "until.timeout"]),
            ];
            for (kind, over) in waits {
                for e in j.of_kind(kind) {
                    let a = addr(e);
                    let Some(l) = lane(&a) else { continue };
                    let n = e["data"]["round"].as_u64().unwrap_or(0) as u32;
                    if over.iter().any(|k| j.recorded(&a, k, n).is_some())
                        || j.recorded(&a, "follow.done", 0).is_some()
                    {
                        continue;
                    }
                    let f = all.entry(l).or_default();
                    f.case |= e["data"]["reads"]["case"].is_array();
                    match *kind {
                        "lock.waiting" | "until.waiting" => f.lock = true,
                        _ => f.told = true,
                    }
                    if let Some(until) = e["data"]["until"].as_u64() {
                        moment(f, until);
                    }
                }
            }
            if let Some(inbox) = &self.inbox {
                for (a, m) in j.heard_at(&**inbox, now, |a| lane(a).is_some()) {
                    if let Some(l) = lane(&a) {
                        all.entry(l).or_default().heard.push(m);
                    }
                }
            }
            for f in all.values_mut() {
                f.heard.sort_unstable();
                f.heard.dedup();
            }
            all
        })
    }
}
