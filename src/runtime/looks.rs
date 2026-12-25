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
        if let Some(mut w) = waits.filter(|_| self.on) {
            w.again = true;
            w.parked = Instant::now();
            w.look = w.parked + Duration::from_millis(w.pause);
            t.waiting.push(w);
        }
        self.bell.notify_all();
    }
}

impl<'a> Runtime<'a, '_> {
    /// The journal, for one that is about to be played: what it did before,
    /// it does again at the same places.
    pub(super) fn walk(&mut self, looks: &Looks, it: &mut Waits) {
        if !looks.on {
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
                for (a, m) in
                    crate::inbox::heard_at(&j.events, &**inbox, now, |a| lane(a).is_some())
                {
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
