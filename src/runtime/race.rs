//! `race { ... } or { ... }`, and a loop that is asked for the `first N` of
//! its items: lanes that begin at the same moment, until enough of them have
//! come in.
//!
//! What is decided is decided once, and written down by the lane that came
//! in (`race.won`, `loop.enough`) before anybody else hears of it. The
//! others are then told to stop, as a run is: they do nothing new, a
//! workflow under way in them plays its `on cancel`, the locks they hold are
//! let go of, and a question they put to a person is withdrawn. Once each of
//! them has ended, `race.settled` says so.
//!
//! A run played again goes by what is written: the lane that won is read
//! back, and the others are looked at again only where the process died
//! before they had all been wound up.
//!
//! A lane that waits (for a person, a signal, a moment more than an hour
//! away) does not hold the others back, and while one of them works it is
//! looked at again every second or so: what it waits for may come first.

use super::*;
use crate::inbox::Moment;
use crate::race::Places;
use std::collections::VecDeque;
use std::sync::{Condvar, MutexGuard};

/// How long before a lane that waits is looked at again, the first time and
/// at most.
const LOOK_MS: (u64, u64) = (250, 2_000);
/// The longest a worker sleeps with nothing to do: a word to stop may come.
const MOST: Duration = Duration::from_millis(200);

/// How long one that a signal brought to its end waits for the others to
/// have looked whether theirs came before it.
const IN_TURN: Duration = Duration::from_millis(500);
/// What a lane writes down that waits, hears and decides, and does nothing.
const IDLE: &[&str] = &[
    "signal.received",
    "signal.waiting",
    "signal.timeout",
    "wait.started",
    "wait.done",
    "branch.taken",
    "ensure.passed",
    "repeat.round",
    "loop.expanded",
    "loop.enough",
    "loop.broke",
    "item.ended",
    "item.skipped",
    "race.won",
    "race.failed",
    "race.settled",
    "way.failed",
    "lock.waiting",
    "lock.taken",
    "lock.timeout",
    "lock.released",
];

/// One of those that race: a way of a `race`, or an item of a loop.
pub(super) struct Lane<'a> {
    pub steps: &'a [Step],
    pub scope: HashMap<String, Value>,
}

/// What is asked of the lanes.
pub(super) struct Contest<'c, 'a> {
    pub lanes: &'c [Lane<'a>],
    /// How many must come in, and how many are played side by side.
    pub need: usize,
    pub width: usize,
    /// A lane that fails is set aside, and the others go on.
    pub isolated: bool,
    /// An item of a loop: one that yields nothing is not counted.
    pub items: bool,
    pub seq: usize,
    pub def: u32,
}

/// How it ended.
pub(super) struct Came {
    /// What each lane that counts yielded, in the order of the lanes.
    pub yields: Vec<Vec<Value>>,
    /// Those that failed and were set aside.
    pub aside: Vec<(usize, String, &'static str)>,
    /// Fewer came in than were asked for: every lane has ended.
    pub short: bool,
}

/// How a contest stands, as every worker sees it.
#[derive(Default)]
struct Board {
    ready: VecDeque<usize>,
    /// Lanes that wait, when each is looked at again, and after how long.
    waiting: Vec<(usize, Instant, u64)>,
    /// What each had to go on when it was last played.
    news: HashMap<usize, News>,
    running: usize,
    /// Looked at in this walk, and begun in this one or an earlier.
    seen: HashSet<usize>,
    begun: HashSet<usize>,
    yields: HashMap<usize, Vec<Value>>,
    won: Vec<usize>,
    /// Those being played now.
    under_way: HashSet<usize>,
    /// At their end, and by a signal: when it came. See `in_turn`.
    arrived: HashMap<usize, Moment>,
    aside: Vec<(usize, String, &'static str)>,
    end: Option<End>,
    words: Vec<Word>,
}

/// What a lane that waits has to go on: one with nothing new since it was
/// last played has nowhere further to get to.
#[derive(Clone, PartialEq, Default)]
struct News {
    answers: usize,
    /// Its moments that are past.
    due: usize,
    /// It may also go on for something the journal does not say yet: a
    /// signal, a lock let go of, a page that changed.
    open: bool,
}

#[derive(Clone)]
enum End {
    Enough,
    Short,
    Failed(String),
    Waiting,
    Cancelled,
}

/// Where a contest is played.
struct Place<'c> {
    addr: &'c str,
    path: &'c str,
    idx: &'c str,
    steps: Places,
}

impl Place<'_> {
    fn own(&self) -> String {
        format!("{}{}", self.addr, self.idx)
    }
    /// Whether an address is one of `lane`'s: a step of it, or a block (an
    /// `if`, a loop), which is written at the place of the lane itself.
    fn of(&self, lane: usize, addr: &str) -> bool {
        let own = format!("{}[{lane}]", self.own());
        self.steps.lane(addr) == Some(lane)
            || addr
                .strip_prefix(&own)
                .is_some_and(|r| r.is_empty() || r.starts_with('['))
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// `race { ... } or { ... }`.
    #[inline(never)]
    pub(super) fn race_step(&mut self, r: &'a Race, addr: &str, path: &str, idx: &str) -> R<()> {
        let lanes: Vec<Lane> = r
            .ways
            .iter()
            .map(|steps| Lane {
                steps,
                scope: HashMap::new(),
            })
            .collect();
        let around = self.apart;
        if r.isolated.is_some() {
            self.apart = Some(self.hooks.len());
        }
        let came = self.contest(
            &Contest {
                lanes: &lanes,
                need: 1,
                width: lanes.len(),
                isolated: r.isolated.is_some(),
                items: false,
                seq: r.seq,
                def: r.def,
            },
            addr,
            path,
            idx,
        );
        self.apart = around;
        let came = came?;
        for (k, why, kind) in &came.aside {
            self.emit(
                &format!("{addr}{idx}"),
                path,
                "way.failed",
                key_of(&[&r.seq.to_string(), &k.to_string()]),
                json!({"seq": r.seq, "way": k, "reason": why, "of": lanes.len(), "kind": kind}),
            );
        }
        if came.short {
            let each: Vec<String> = came
                .aside
                .iter()
                .map(|(k, why, _)| format!("way {}: {why}", k + 1))
                .collect();
            return Err(Stop::Failed(format!(
                "every way of this `race` failed ({})",
                each.join("; ")
            )));
        }
        if let Some(name) = &r.isolated {
            let list = set_aside_list(&came.aside, r.isolated_kind);
            self.bind(name, list);
        }
        let out: Vec<Value> = came.yields.into_iter().flatten().collect();
        match &r.bind {
            Some(b) => self.bind(b, out.into_iter().last().unwrap_or(Value::Null)),
            None => {
                if let Some(around) = self.yields.last_mut() {
                    around.extend(out);
                }
            }
        }
        Ok(())
    }

    /// `for ... first N`: the count, worked out as the loop begins.
    pub(super) fn first_of(&mut self, f: &'a For) -> R<Option<usize>> {
        let Some(e) = &f.first else {
            return Ok(None);
        };
        match self.ev(e)?.as_i64() {
            Some(n) if n >= 1 => Ok(Some(n as usize)),
            _ => Err(Stop::Failed(format!(
                "`for {} in ... first {}`: it is a count of items, 1 or more",
                f.var, f.first_src
            ))),
        }
    }

    /// How many items of a loop are played side by side: what it says, or
    /// what it works out as it begins.
    pub(super) fn width_of(&mut self, f: &'a For) -> R<Option<i64>> {
        match &f.parallel {
            None => Ok(None),
            Some(Width::Fixed(n)) => Ok(Some(*n)),
            Some(Width::Of(e, src)) => match self.ev(e)?.as_i64() {
                Some(n) if n >= 1 => Ok(Some(n)),
                got => Err(Stop::Failed(format!(
                    "`for {} in ... parallel {src}`: it is a count of items, 1 or more, not {}",
                    f.var,
                    got.map_or("this".to_string(), |n| n.to_string())
                ))),
            },
        }
    }

    /// A loop whose items are played one after the other has its `first N`:
    /// the items after this one are not begun.
    pub(super) fn enough(
        &mut self,
        f: &'a For,
        last: usize,
        count: usize,
        addr: &str,
        path: &str,
        idx: &str,
    ) {
        let played: Vec<usize> = (0..=last).collect();
        let steps = Places::of([f.steps.as_slice()], addr, idx);
        self.emit(
            &format!("{addr}{idx}"),
            path,
            "loop.enough",
            f.seq as u32,
            json!({"seq": f.seq, "def": f.def, "of": count, "items": played,
                "left": {"at": steps.shown(), "but": played}}),
        );
    }

    /// `for x in xs parallel W first N { ... }`.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(super) fn first_items(
        &mut self,
        f: &'a For,
        items: Vec<Value>,
        need: usize,
        width: i64,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<()> {
        let count = items.len();
        let lanes: Vec<Lane> = items
            .into_iter()
            .map(|item| Lane {
                steps: &f.steps,
                scope: HashMap::from([(f.var.clone(), item)]),
            })
            .collect();
        let around = self.apart;
        if f.isolated.is_some() {
            self.apart = Some(self.hooks.len());
        }
        let came = self.contest(
            &Contest {
                lanes: &lanes,
                need,
                width: width.max(1) as usize,
                isolated: f.isolated.is_some(),
                items: true,
                seq: f.seq,
                def: f.def,
            },
            addr,
            path,
            idx,
        );
        self.apart = around;
        let mut came = came?;
        if let Some(name) = &f.isolated {
            came.aside.sort_by_key(|(i, ..)| *i);
            self.set_aside(f, name, &format!("{addr}{idx}"), path, count, &came.aside);
        }
        if let Some(b) = &f.bind {
            self.bind(b, Value::Array(came.yields.into_iter().flatten().collect()));
        }
        Ok(())
    }

    /// Plays the lanes until enough have come in, or none can any more.
    pub(super) fn contest(
        &mut self,
        c: &Contest<'_, 'a>,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Came> {
        let at = Place {
            addr,
            path,
            idx,
            steps: Places::of(c.lanes.iter().map(|l| l.steps).take(ways(c)), addr, idx),
        };
        let own = at.own();
        // Decided before: it is read back, whoever would come in first now.
        let kind = if c.items { "loop.enough" } else { "race.won" };
        let won = self.journal.recorded(&own, kind, c.seq as u32);
        let failed = self.journal.recorded(&own, "race.failed", c.seq as u32);
        let settled = self
            .journal
            .recorded(&own, "race.settled", c.seq as u32)
            .is_some();
        if let Some(end) = won.as_ref().or(failed.as_ref()) {
            let kept: Vec<usize> = end["data"]["left"]["but"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_u64().map(|n| n as usize))
                .filter(|n| *n < c.lanes.len())
                .collect();
            if !settled {
                // Cut short before the others were wound up: they are now.
                let mut begun: Vec<usize> = self.begun_lanes(&at).into_iter().collect();
                begun.sort_unstable();
                begun.retain(|l| !kept.contains(l));
                let over = told_to_stop();
                for lane in &begun {
                    let _ = self.lane_alone(c, &at, *lane, Some(&over));
                }
                self.wound_up(c, &at, &begun)?;
            }
            if let (None, Some(f)) = (&won, &failed) {
                return Err(Stop::Failed(
                    f["data"]["reason"].as_str().unwrap_or("").to_string(),
                ));
            }
            let mut yields = vec![];
            for lane in &kept {
                yields.push(self.lane_alone(c, &at, *lane, None)?);
            }
            return Ok(Came {
                yields,
                aside: won.map(|e| aside_then(&e)).unwrap_or_default(),
                short: false,
            });
        }
        let board = self.played_out(c, &at);
        self.words.extend(board.words);
        let mut others: Vec<usize> = board.begun.iter().copied().collect();
        others.retain(|l| !board.won.contains(l));
        match board.end {
            Some(End::Enough) => {
                self.wound_up(c, &at, &others)?;
                let mut won = board.won;
                won.sort_unstable();
                let mut yields = board.yields;
                Ok(Came {
                    yields: won
                        .iter()
                        .map(|l| yields.remove(l).unwrap_or_default())
                        .collect(),
                    aside: board.aside,
                    short: false,
                })
            }
            Some(End::Failed(why)) => {
                self.wound_up(c, &at, &others)?;
                Err(Stop::Failed(why))
            }
            Some(End::Waiting) => Err(Stop::Waiting),
            Some(End::Cancelled) => Err(Stop::Cancelled),
            Some(End::Short) | None => {
                let mut all: Vec<(usize, Vec<Value>)> = board.yields.into_iter().collect();
                all.sort_by_key(|(l, _)| *l);
                Ok(Came {
                    yields: all.into_iter().map(|(_, y)| y).collect(),
                    aside: board.aside,
                    short: true,
                })
            }
        }
    }

    fn wound_up(&mut self, c: &Contest, at: &Place, others: &[usize]) -> R<()> {
        // In a test, one of them has a call out that does something: it is
        // let finish, and what follows the race begins then, as it would.
        if self.still_out(|a| others.iter().any(|l| at.of(*l, a))) {
            return Err(Stop::Waiting);
        }
        let mut d = json!({"seq": c.seq, "def": c.def});
        let back = self.unused_signals(c, at);
        if !back.is_empty() {
            d["back"] = json!(back);
        }
        self.emit(&at.own(), at.path, "race.settled", c.seq as u32, d);
        Ok(())
    }

    /// The signals the others had heard and done nothing with, by id: the
    /// run's again, for whichever step waits for one next. Two that come at
    /// the same moment are both heard, one a race. One that a way was already
    /// answering (it asked a model, sent a call) is gone with that way: it is
    /// not to be answered twice.
    fn unused_signals(&self, c: &Contest, at: &Place) -> Vec<String> {
        let kind = if c.items { "loop.enough" } else { "race.won" };
        let own = at.own();
        let end = self.journal.recorded(&own, kind, c.seq as u32);
        let end = end.or_else(|| self.journal.recorded(&own, "race.failed", c.seq as u32));
        let Some(end) = end else { return vec![] };
        let kept = end["data"]["left"]["but"].as_array().cloned();
        let kept = kept.unwrap_or_default();
        // One whose failure decided it, or was set aside, had its turn.
        let failed = |lane: usize| {
            end["data"]["lane"] == lane || list(&end["data"]["aside"]).any(|a| a[0] == lane)
        };
        self.journal.with(|j| {
            let mut back: Vec<String> = vec![];
            for lane in (0..c.lanes.len()).filter(|l| !kept.contains(&json!(l)) && !failed(*l)) {
                let mut heard: Vec<String> = vec![];
                for e in &j.events {
                    if !at.of(lane, e["addr"].as_str().unwrap_or("")) {
                        continue;
                    }
                    match e["kind"].as_str().unwrap_or("") {
                        "signal.received" => {
                            heard.extend(e["data"]["id"].as_str().map(String::from))
                        }
                        // Given back by a race inside this way already.
                        "race.settled" => {
                            let gone = list(&e["data"]["back"]);
                            let gone: Vec<&str> = gone.filter_map(Value::as_str).collect();
                            heard.retain(|id| !gone.contains(&id.as_str()));
                        }
                        k if IDLE.contains(&k) => {}
                        _ => heard.clear(),
                    }
                }
                back.extend(heard);
            }
            back
        })
    }

    /// The lanes that did something, in this process or an earlier one.
    fn begun_lanes(&self, at: &Place) -> HashSet<usize> {
        self.journal.with(|j| {
            j.events
                .iter()
                .filter_map(|e| at.steps.lane(e["addr"].as_str()?))
                .collect()
        })
    }

    /// The moments lanes wait for that are past, each with its lane.
    fn moments_past(&self, at: &Place) -> Vec<(usize, u64)> {
        let now = self.clock();
        let mut past = self.moments(at);
        past.retain(|(_, until)| *until <= now);
        past
    }

    /// In how long this lane goes on by itself at the latest, if it stands
    /// at a moment to come.
    fn moment_next(&self, at: &Place, lane: usize) -> Option<u64> {
        let now = self.clock();
        let all = self.moments(at).into_iter();
        let its = all.filter(|(l, until)| *l == lane && *until > now);
        its.map(|(_, until)| until - now).min()
    }

    /// The moments the lanes wait for, past or to come.
    fn moments(&self, at: &Place) -> Vec<(usize, u64)> {
        self.journal.with(|j| {
            let mut open = vec![];
            for e in &j.events {
                let over: &[&str] = match e["kind"].as_str() {
                    Some("wait.started") => &["wait.done"],
                    Some("signal.waiting") => &["signal.received", "signal.timeout"],
                    _ => continue,
                };
                let a = e["addr"].as_str().unwrap_or("");
                let (Some(lane), Some(until)) = (at.steps.lane(a), e["data"]["until"].as_u64())
                else {
                    continue;
                };
                let n = e["data"]["round"].as_u64().unwrap_or(0) as u32;
                if !over.iter().any(|k| j.recorded(a, k, n).is_some())
                    && j.recorded(a, "follow.done", 0).is_none()
                {
                    open.push((lane, until));
                }
            }
            open
        })
    }

    /// When what a lane waits for came by itself, the first of it. A run
    /// picked up late does not find two lanes at their end and no way to
    /// tell which came to it first.
    fn due(&self, at: &Place) -> HashMap<usize, u64> {
        let mut due: HashMap<usize, u64> = HashMap::new();
        for (lane, until) in self.moments_past(at) {
            let first = due.entry(lane).or_insert(until);
            *first = until.min(*first);
        }
        due
    }

    /// What a lane that waits has to go on. Only one that stands in the
    /// middle of a task (a call of it needs a person's yes) is held back
    /// while there is nothing new: to pick the task up is written down, and
    /// would be every second.
    fn news(&self, at: &Place, lane: usize) -> News {
        let due = self
            .moments_past(at)
            .iter()
            .filter(|(l, _)| *l == lane)
            .count();
        let now = self.clock();
        self.journal.with(|j| {
            let its = |e: &&Value| at.steps.lane(e["addr"].as_str().unwrap_or("")) == Some(lane);
            let answers = |e: &&Value| e["kind"] == "ask.answered";
            let asks: Vec<Value> = j.pending();
            let asks: Vec<&Value> = asks.iter().filter(its).collect();
            let late = |e: &&&Value| {
                let limit = e["data"]["timeout"].as_str().and_then(expr::duration_ms);
                let since = j.waiting_since(e["data"]["id"].as_str().unwrap_or(""));
                matches!((limit, since), (Some(l), Some(s)) if s.saturating_add(l.max(0) as u64) <= now)
            };
            News {
                answers: j.events.iter().filter(answers).filter(its).count(),
                due: due + asks.iter().filter(late).count(),
                open: !asks
                    .iter()
                    .any(|e| j.started(e["addr"].as_str().unwrap_or("")) > 0),
            }
        })
    }

    /// Plays one lane by itself, on this run's own host: to read back what it
    /// did, or (`over`) to wind it up.
    fn lane_alone(
        &mut self,
        c: &Contest<'_, 'a>,
        at: &Place,
        lane: usize,
        over: Option<&crate::host::Finish>,
    ) -> R<Vec<Value>> {
        let host = std::mem::replace(&mut self.host, nobody());
        let mut w = self.worker(&mut *host);
        if let Some(o) = over {
            w.halt = w.halt.clone().or(o.halt());
        }
        let (r, out) = w.lane(c, at, lane);
        let words = std::mem::take(&mut w.words);
        drop(w);
        self.host = host;
        self.words.extend(words);
        r.map(|_| out)
    }

    /// The steps of a lane, in a worker that is nothing but its own.
    fn lane(&mut self, c: &Contest<'_, 'a>, at: &Place, lane: usize) -> (R<Flow>, Vec<Value>) {
        self.racing = true;
        self.scopes.push(c.lanes[lane].scope.clone());
        if c.items {
            self.item_at = Some(self.scopes.len() - 1);
        }
        self.yields.push(vec![]);
        let r = self.steps(
            c.lanes[lane].steps,
            at.addr,
            at.path,
            &format!("{}[{lane}]", at.idx),
        );
        (r, self.yields.pop().unwrap_or_default())
    }

    /// The contest itself: nothing is decided yet.
    fn played_out(&mut self, c: &Contest<'_, 'a>, at: &Place) -> Board {
        let host = std::mem::replace(&mut self.host, nobody());
        // Side by side for real where the host can be in several places at
        // once. In a test one after the other, in the order written: the
        // same lane comes in first each time it is played.
        let mut forks: Vec<Box<dyn Host + '_>> = vec![];
        let width = c.width.clamp(1, c.lanes.len().max(1));
        if width > 1 && !self.no_sleep {
            for _ in 0..width {
                match host.fork() {
                    Some(h) => forks.push(h),
                    None => {
                        forks.clear();
                        break;
                    }
                }
            }
        }
        let due = self.due(at);
        let mut board = Board {
            begun: self.begun_lanes(at),
            ..Board::default()
        };
        board
            .ready
            .extend((0..c.lanes.len()).filter(|l| !due.contains_key(l)));
        let mut late: Vec<(u64, usize)> = due.into_iter().map(|(l, until)| (until, l)).collect();
        late.sort_unstable();
        for (i, (_, lane)) in late.into_iter().enumerate() {
            if forks.is_empty() {
                board.ready.push_back(lane);
            } else {
                let look = Instant::now() + Duration::from_millis(150 * (i as u64 + 1));
                board.waiting.push((lane, look, LOOK_MS.0));
            }
        }
        let board = Mutex::new(board);
        let bell = Condvar::new();
        let over = crate::host::Finish::default();
        if forks.is_empty() {
            drop(forks);
            let seed = self.worker(nobody());
            seed.compete(host, c, at, &board, &bell, &over, false);
        } else {
            let seeds: Vec<Runtime> = forks.iter().map(|_| self.worker(nobody())).collect();
            std::thread::scope(|sc| {
                for (seed, fork) in seeds.into_iter().zip(forks.iter_mut()) {
                    let (board, bell, over) = (&board, &bell, &over);
                    sc.spawn(move || seed.compete(&mut **fork, c, at, board, bell, over, true));
                }
            });
            drop(forks);
        }
        self.host = host;
        board.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    /// Holds back a lane that a signal brought to its end, while one of the
    /// others may have heard a signal that came before it. Two that came
    /// while the run was away are both there when it is played again, and
    /// each lane hears its own: which was the quicker to do so says nothing
    /// of which came first.
    fn in_turn<'b>(
        &self,
        at: &Place,
        lane: usize,
        mut b: MutexGuard<'b, Board>,
        bell: &Condvar,
    ) -> MutexGuard<'b, Board> {
        let (Some(mine), false) = self.what_it_heard(at, lane) else {
            return b;
        };
        b.arrived.insert(lane, mine.clone());
        let began = Instant::now();
        let mut asked: HashSet<usize> = HashSet::new();
        while b.end.is_none() && began.elapsed() < IN_TURN {
            // One that has yet to look, or is at it. One that does something
            // else since what it heard is a race like any other.
            let busy = b.under_way.iter().filter(|l| **l != lane);
            let mut hold = busy.into_iter().any(|l| match b.arrived.get(l) {
                Some(its) => *its < mine,
                None => !self.what_it_heard(at, *l).1,
            });
            hold |= b.ready.iter().any(|l| *l != lane);
            // One that waits, and has not looked since.
            for i in 0..b.waiting.len() {
                let l = b.waiting[i].0;
                if asked.contains(&l) || !self.hears_before(at, l, &mine) {
                    continue;
                }
                asked.insert(l);
                b.waiting[i].1 = Instant::now();
                hold = true;
            }
            if !hold {
                break;
            }
            bell.notify_all();
            b = bell
                .wait_timeout(b, Duration::from_millis(5))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        b
    }

    /// When the last signal a lane heard came, and whether it has done
    /// anything but hear and wait.
    fn what_it_heard(&self, at: &Place, lane: usize) -> (Option<Moment>, bool) {
        self.journal.with(|j| {
            let (mut last, mut worked) = (None, false);
            for e in &j.events {
                if !at.of(lane, e["addr"].as_str().unwrap_or("")) {
                    continue;
                }
                let kind = e["kind"].as_str().unwrap_or("");
                if kind == "signal.received" {
                    let d = &e["data"];
                    last = d["id"].as_str().map(|id| {
                        let n = d["n"].as_u64().unwrap_or(0);
                        (d["at"].as_u64().unwrap_or(0), n, id.to_string())
                    });
                }
                worked |= !IDLE.contains(&kind);
            }
            (last, worked)
        })
    }

    /// Whether the inbox holds a signal that this lane waits for, and that
    /// came before this moment.
    fn hears_before(&self, at: &Place, lane: usize, moment: &Moment) -> bool {
        let Some(inbox) = &self.inbox else {
            return false;
        };
        let heard = self
            .journal
            .with(|j| crate::inbox::heard_by(&j.events, &**inbox, |a| at.of(lane, a)));
        heard.iter().any(|m| m < moment)
    }

    /// One worker: takes a lane that may be played, plays it as far as it
    /// goes, and takes the next, until it is decided and wound up. `self` is
    /// how the run stood when the contest began: each look at a lane starts
    /// from there.
    #[allow(clippy::too_many_arguments)]
    fn compete(
        self,
        host: &mut dyn Host,
        c: &Contest<'_, 'a>,
        at: &Place,
        board: &Mutex<Board>,
        bell: &Condvar,
        over: &crate::host::Finish,
        beside: bool,
    ) {
        // A worker that panics is heard once the others have let go.
        let _unwinding = Panicked(board, bell);
        loop {
            let mut b = board.lock().unwrap_or_else(|e| e.into_inner());
            let (lane, pause) = loop {
                let now = Instant::now();
                match &b.end {
                    // Nothing left that can go on by itself: the run parks,
                    // and every lane stays as it is.
                    Some(End::Waiting | End::Short) => return,
                    // Decided: those under way are wound up, those that
                    // never began are not begun.
                    Some(_) => {
                        let next = b.waiting.pop().map(|w| w.0);
                        let next = next.or_else(|| loop {
                            match b.ready.pop_front() {
                                Some(l) if !b.begun.contains(&l) => {}
                                other => break other,
                            }
                        });
                        match next {
                            Some(l) => break (l, 0),
                            None => return,
                        }
                    }
                    None => {}
                }
                if let Some(l) = b.ready.pop_front() {
                    break (l, 0);
                }
                if b.running == 0 {
                    // A lane put off for a moment has not been looked at.
                    if let Some(i) = b.waiting.iter().position(|w| !b.seen.contains(&w.0)) {
                        break (b.waiting.remove(i).0, 0);
                    }
                    b.end = Some(if b.waiting.is_empty() {
                        End::Short
                    } else {
                        End::Waiting
                    });
                    bell.notify_all();
                    return;
                }
                if let Some(i) = b.waiting.iter().position(|w| w.1 <= now) {
                    let w = b.waiting.remove(i);
                    break (w.0, w.2);
                }
                if self.halted().is_some() {
                    b.end = Some(End::Cancelled);
                    over.over();
                    bell.notify_all();
                    continue;
                }
                // Until the first of those that wait is to be looked at.
                let nap = b.waiting.iter().map(|w| w.1 - now).min();
                let nap = nap.map_or(MOST, |n| n.clamp(Duration::from_millis(1), MOST));
                b = bell
                    .wait_timeout(b, nap)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            };
            let again = b.seen.contains(&lane);
            let winding_up = b.end.is_some();
            // What somebody said meanwhile, in another process, is read.
            if again {
                self.journal.with(|j| j.catch_up());
            }
            let news = self.news(at, lane);
            if again && !winding_up && !news.open && b.news.get(&lane) == Some(&news) {
                let next = (pause * 2).clamp(LOOK_MS.0, LOOK_MS.1);
                let soon = self
                    .moment_next(at, lane)
                    .map_or(next, |ms| next.min(ms + 1));
                let look = Instant::now() + Duration::from_millis(soon);
                b.waiting.push((lane, look, next));
                continue;
            }
            b.running += 1;
            b.under_way.insert(lane);
            b.begun.insert(lane);
            b.seen.insert(lane);
            b.news.insert(lane, news);
            drop(b);

            // It is walked from its beginning, meeting what it did.
            if again {
                self.journal.with(|j| j.rewind_where(|a| at.of(lane, a)));
            }
            let mut w = self.worker(&mut *host);
            w.halt = w.halt.clone().or(over.halt());
            let (r, out) = w.lane(c, at, lane);
            let words = std::mem::take(&mut w.words);
            let spent = c.isolated && matches!(r, Err(Stop::Failed(_))) && w.spent_out();
            // A lane that stands at a moment is looked at when it comes.
            let comes = match r {
                Err(Stop::Waiting) => w.moment_next(at, lane),
                _ => None,
            };

            let mut b = board.lock().unwrap_or_else(|e| e.into_inner());
            if r.is_ok() && b.end.is_none() && c.lanes.len() > 1 && beside {
                b = w.in_turn(at, lane, b, bell);
            }
            b.running -= 1;
            b.under_way.remove(&lane);
            b.words.extend(words);
            match r {
                // It waits: looked at again in a moment, or, if it was told
                // to stop while it got here, once more to be wound up.
                Err(Stop::Waiting) => {
                    if !winding_up {
                        let next = pause.max(LOOK_MS.0 / 2) * 2;
                        let next = next.min(LOOK_MS.1);
                        let soon = comes.map_or(next, |ms| next.min(ms + 1));
                        b.waiting
                            .push((lane, Instant::now() + Duration::from_millis(soon), next));
                    }
                }
                _ if b.end.is_some() => {}
                Ok(_) => {
                    let counts = !c.items || !out.is_empty();
                    b.yields.insert(lane, out);
                    if counts {
                        b.won.push(lane);
                    }
                    if b.won.len() >= c.need {
                        let mut won = b.won.clone();
                        won.sort_unstable();
                        let kind = if c.items { "loop.enough" } else { "race.won" };
                        let mut d = json!({"seq": c.seq, "def": c.def, "of": c.lanes.len(),
                            "aside": b.aside, "left": {"at": at.steps.shown(), "but": won}});
                        if c.items {
                            d["items"] = json!(won);
                        } else {
                            d["won"] = json!(lane);
                        }
                        w.emit(&at.own(), at.path, kind, c.seq as u32, d);
                        b.end = Some(End::Enough);
                        over.over();
                    }
                }
                Err(Stop::Failed(why)) if c.isolated && !spent => {
                    let kind = w.kind_of_failure(&why);
                    b.aside.push((lane, why, kind));
                }
                Err(Stop::Failed(why)) => {
                    let d = json!({"seq": c.seq, "def": c.def, "of": c.lanes.len(), "lane": lane,
                        "reason": why, "left": {"at": at.steps.shown(), "but": []}});
                    w.emit(&at.own(), at.path, "race.failed", c.seq as u32, d);
                    b.end = Some(End::Failed(why));
                    over.over();
                }
                Err(Stop::Cancelled) => {
                    b.end = Some(End::Cancelled);
                    over.over();
                }
            }
            bell.notify_all();
        }
    }
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// The lanes that had failed and were set aside when it was decided.
fn aside_then(event: &Value) -> Vec<(usize, String, &'static str)> {
    let all = event["data"]["aside"].as_array().into_iter().flatten();
    all.filter_map(|a| {
        let kind = a[2].as_str().and_then(FailKind::parse);
        Some((
            a[0].as_u64()? as usize,
            a[1].as_str().unwrap_or("").to_string(),
            kind.unwrap_or(FailKind::Other).name(),
        ))
    })
    .collect()
}

/// The lanes whose steps are to be read: every way of a `race` has its own,
/// the items of a loop share theirs.
fn ways(c: &Contest) -> usize {
    if c.items {
        1
    } else {
        c.lanes.len()
    }
}

fn told_to_stop() -> crate::host::Finish {
    let s = crate::host::Finish::default();
    s.over();
    s
}

/// A host that is nobody, to stand where a worker's own will be put.
/// (It has no size: nothing is kept.)
pub(super) fn nobody<'h>() -> &'h mut (dyn Host + 'h) {
    Box::leak(Box::new(crate::host::NoHost))
}

/// `lost`, as a program reads it: numbered from 1, as `.at(n)` takes it.
pub(super) fn set_aside_list(aside: &[(usize, String, &'static str)], kind: bool) -> Value {
    let mut aside = aside.to_vec();
    aside.sort_by_key(|(i, ..)| *i);
    aside
        .iter()
        .map(|(i, why, k)| {
            if kind {
                json!([i + 1, why, k])
            } else {
                json!([i + 1, why])
            }
        })
        .collect()
}

/// Lets the others go when a worker panics: they would wait for its lane.
struct Panicked<'b>(&'b Mutex<Board>, &'b Condvar);

impl Drop for Panicked<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let mut b = self.0.lock().unwrap_or_else(|e| e.into_inner());
            b.end = Some(End::Short);
            self.1.notify_all();
        }
    }
}
