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
/// How long between two looks at how many items of a loop have come in.
const COUNTED: Duration = Duration::from_millis(25);
/// A lane that was played: how it ended, what it yielded and what it made.
pub(super) type Played = (Flow, Vec<Value>, HashMap<String, Value>);
/// What a lane writes down that waits, hears and decides, and does nothing.
const IDLE: &[&str] = &[
    "ask.waiting",
    "ask.answered",
    "ask.done",
    "signal.received",
    "signal.waiting",
    "signal.timeout",
    "until.waiting",
    "until.held",
    "until.timeout",
    "wait.started",
    "wait.done",
    "branch.taken",
    "ensure.passed",
    "repeat.round",
    "loop.expanded",
    "loop.enough",
    "loop.grew",
    "loop.closed",
    "loop.broke",
    "block.left",
    "branch.begun",
    "branch.skipped",
    "branch.stopped",
    "branch.settled",
    "branch.ended",
    "stop.said",
    "item.ended",
    "item.skipped",
    "race.won",
    "race.failed",
    "race.settled",
    "way.failed",
    "tries.spent",
    "lock.waiting",
    "lock.taken",
    "lock.timeout",
    "lock.released",
    "lock.kept",
];

/// And what does nothing either, though it is no waiting: what is read or
/// made, and a workflow that begins, or that is wound up.
const QUIET: &[&str] = &[
    "workflow.started",
    "workflow.done",
    "workflow.cancelled",
    "undo.ready",
    "undo.begun",
    "undo.stands",
    "queue.released",
    "undo.done",
    "undo.failed",
    "listen.begun",
    "listen.round",
    "listen.over",
    "ask.timeout",
    "ask.escalated",
    "ask.moved",
    "ask.reached",
    "ask.claimed",
    "ask.begun",
    "ask.passed",
    "ask.released",
    "ask.noted",
    "ask.drafted",
    "ask.shared",
    "ask.suspended",
    "ask.resumed",
    "ask.rejected",
    "memory.read",
    "memory.recalled",
    "clock.read",
    "now.read",
    "uuid.made",
    "events.counted",
    "random.drawn",
    "turn.given",
    "least.given",
    "worked.counted",
    "figures.read",
    "notes.read",
    "run.described",
    "version.read",
    "env.read",
    "present.read",
    "step.marked",
    "mark.checked",
];

/// One of those that race: a way of a `race`, an item of a loop, or a branch
/// of a `parallel`.
pub(super) struct Lane<'a> {
    pub steps: &'a [Step],
    pub scope: HashMap<String, Value>,
    /// Where its clock starts, for one that begins after others.
    pub starts: u64,
}

/// What the lanes are.
pub(super) enum Of<'c, 'a> {
    /// The ways of a `race`.
    Ways,
    /// The items of a loop, with those of them that a queue handed out.
    Items(&'a For, &'c [(String, String)]),
    /// The branches of a `parallel`, and how many each `after N of` or `once
    /// N` waits for.
    Branches(&'a [Branch], &'c [Option<usize>]),
}

/// What is asked of the lanes.
pub(super) struct Contest<'c, 'a> {
    /// (More may come while it goes on: a loop with `and each signal`.)
    pub lanes: Mutex<Vec<Lane<'a>>>,
    /// How many must come in, and how many are played side by side.
    pub need: usize,
    pub width: usize,
    /// A lane that fails is set aside, and the others go on.
    pub isolated: bool,
    pub of: Of<'c, 'a>,
    /// Which of them comes first matters: in a test, one that waits stands
    /// where it waits, and the test says what time passes.
    pub racing: bool,
    pub seq: usize,
    pub def: u32,
    /// Its branches may `stop` one another.
    pub stops: Option<Arc<stops::Stops>>,
    /// `try within 10m`: the last way is the time that the first has.
    pub timed: bool,
}

impl<'a> Contest<'_, 'a> {
    pub(super) fn all(&self) -> MutexGuard<'_, Vec<Lane<'a>>> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn count(&self) -> usize {
        self.all().len()
    }

    /// Items of a loop: one that yields nothing is not counted.
    fn items(&self) -> bool {
        matches!(self.of, Of::Items(..))
    }

    fn ways(&self) -> bool {
        matches!(self.of, Of::Ways)
    }

    /// Whether the first to come in decides anything.
    fn first_counts(&self) -> bool {
        self.need < usize::MAX
    }

    /// Whether it matters which of them came before another: the first to
    /// come in wins, or a branch goes on with the first few.
    fn order_counts(&self) -> bool {
        self.first_counts()
            || self.stops.is_some()
            || match &self.of {
                Of::Ways => true,
                Of::Items(f, _) => f.counted,
                Of::Branches(_, counts) => counts.iter().any(Option::is_some),
            }
    }

    pub(super) fn lane_steps(&self, lane: usize) -> &'a [Step] {
        self.all()[lane].steps
    }

    /// One of them, as something that is over and to be put right.
    fn over<'s>(&self, at: &'s Place, lane: usize, idx: &'s str) -> undo::Over<'s> {
        let what = match &self.of {
            Of::Branches(list, _) => match &list[lane].name {
                Some(name) => format!("a branch, `{name}`,"),
                None => "a branch".into(),
            },
            Of::Items(..) => format!("item {} of a loop", lane + 1),
            Of::Ways => "a way of a `race`".into(),
        };
        undo::Over {
            addr: at.addr,
            path: at.path,
            idx,
            seq: self.seq as u32,
            what: Some(what),
            why: None,
        }
    }

    /// Whether this branch was told to stop.
    pub(super) fn told(&self, lane: usize) -> bool {
        self.stops.as_ref().is_some_and(|s| s.told(lane))
    }

    /// The steps the lanes play: every way of a `race`, and every branch, has
    /// its own; the items of a loop share theirs.
    fn steps(&self) -> Vec<&'a [Step]> {
        match &self.of {
            Of::Items(f, _) => vec![f.steps.as_slice()],
            _ => self.all().iter().map(|l| l.steps).collect(),
        }
    }
}

/// How it ended.
pub(super) struct Came {
    /// What each lane that counts yielded, in the order of the lanes.
    pub yields: Vec<Vec<Value>>,
    /// Those that failed and were set aside.
    pub aside: Vec<(usize, String, Value)>,
    /// Fewer came in than were asked for: every lane has ended.
    pub short: bool,
    /// What each branch made, of those that were played.
    pub made: Vec<(usize, HashMap<String, Value>)>,
    /// What one of them left the workflow with, by a `return`.
    pub left: Option<Value>,
}

/// How a contest stands, as every worker sees it.
#[derive(Default)]
pub(super) struct Board {
    /// Where the failure that ended it began.
    pub began: Option<Box<super::began::Began>>,
    pub ready: VecDeque<usize>,
    /// Branches that have not begun, for what they come after has not ended.
    pub held: Vec<usize>,
    /// Branches that have ended or were left out: what each made.
    pub ended: HashMap<usize, Ended>,
    /// Which of the others each that began after some had had the results of.
    pub there: HashMap<usize, Vec<usize>>,
    /// How many items a loop has been given more, and when it was last asked.
    pub grown: u32,
    pub asked: Option<Instant>,
    /// Which of them it has said that it waits for.
    pub awaits: Option<u32>,
    /// `once early.sum >= 100 as early`: of how many items it was asked, and
    /// whether it held of as many.
    pub such: (usize, bool),
    /// Lanes that wait, when each is looked at again, and after how long.
    pub waiting: Vec<(usize, Instant, u64)>,
    /// What each had to go on when it was last played.
    news: HashMap<usize, News>,
    running: usize,
    /// Looked at in this walk, and begun in this one or an earlier.
    seen: HashSet<usize>,
    pub begun: HashSet<usize>,
    yields: HashMap<usize, Vec<Value>>,
    won: Vec<usize>,
    /// Those being played now.
    pub under_way: HashSet<usize>,
    /// Those that were stopped with a call out that does something (in a
    /// test), which is let finish, or with an `undo` that waits for a lock.
    pub out: HashSet<usize>,
    /// When the last of those that were wound up was, by its own clock.
    wound: u64,
    /// Who left the workflow with a `return`, and with what.
    left: Option<(usize, Value)>,
    /// At their end, and by a signal: when it came. See `in_turn`.
    arrived: HashMap<usize, Moment>,
    heard: Heard,
    aside: Vec<(usize, String, Value)>,
    pub end: Option<End>,
    words: Vec<Word>,
    peeked: Peeked,
}

/// The last look at what there is for the lanes that wait while another one
/// works: what had been kept in this process by then (`inbox::rang`), when it
/// is looked at again whatever was, and before when it is not.
#[derive(Default)]
struct Peeked {
    rang: u64,
    next: Option<Instant>,
    rest: Option<Instant>,
    /// The signal each was played for already.
    of: HashMap<usize, Moment>,
}

/// How long before it is looked again for what another process may have kept.
const EACH: Duration = Duration::from_millis(400);

/// What brought each lane as far as it is, as the journal says up to this
/// line: when the last signal it heard came, or the last answer to a question
/// of its own, and whether it has done anything but hear and wait.
#[derive(Default)]
struct Heard {
    upto: usize,
    by: HashMap<usize, (Option<Moment>, bool)>,
}

impl Heard {
    fn of(&self, lane: usize) -> (Option<&Moment>, bool) {
        let it = self.by.get(&lane);
        it.map_or((None, false), |(m, worked)| (m.as_ref(), *worked))
    }
}

impl Board {
    /// Nobody is at work, and nobody is about to be.
    pub(super) fn at_rest(&self) -> bool {
        self.running == 0 && self.ready.is_empty()
    }
}

/// A branch that has ended, or was left out.
#[derive(Clone)]
pub(super) struct Ended {
    pub played: bool,
    pub made: HashMap<String, Value>,
    /// How far its clock had got, in a test.
    pub clock: u64,
}

/// What a lane that waits has to go on: one with nothing new since it was
/// last played has nowhere further to get to.
#[derive(Clone, PartialEq, Default)]
struct News {
    answers: usize,
    /// Its moments that are past.
    due: usize,
    /// How often a `stop` meant what is inside a branch: perhaps in this one.
    said: usize,
    /// It may also go on for something the journal does not say yet: a
    /// signal, a lock let go of, a page that changed.
    open: bool,
}

#[derive(Clone)]
pub(super) enum End {
    Enough,
    /// One of them returned: the workflow ends there.
    Left,
    Short,
    Failed(String),
    Waiting,
    Cancelled,
}

/// Where a contest is played.
pub(super) struct Place<'c> {
    pub addr: &'c str,
    pub path: &'c str,
    pub idx: &'c str,
    pub(super) steps: Places,
}

impl Place<'_> {
    pub(super) fn own(&self) -> String {
        format!("{}{}", self.addr, self.idx)
    }

    /// What was written in its lanes, and where each line stands, oldest
    /// first.
    fn written<'j>(&self, j: &'j crate::journal::Journal) -> Vec<(usize, &'j Value)> {
        let blocks = format!("{}{}[", self.addr, self.idx);
        j.beginning(self.steps.begin().chain([blocks.as_str()]))
    }
    pub(super) fn shown(&self) -> Value {
        self.steps.shown()
    }

    /// Whether an address is one of `lane`'s.
    pub(super) fn of(&self, lane: usize, addr: &str) -> bool {
        self.lane(addr) == Some(lane)
    }

    /// What the addresses of a lane begin with.
    fn begin(&self, lane: usize) -> impl Iterator<Item = String> + '_ {
        let its = self.steps.begin().map(move |p| format!("{p}{lane}]"));
        its.chain([format!("{}{}[{lane}]", self.addr, self.idx)])
    }

    /// The lane an address is of: a step of it, or a block (an `if`, a
    /// loop), which is written at the place of the lane itself.
    fn lane(&self, addr: &str) -> Option<usize> {
        self.steps.lane(addr).or_else(|| {
            let rest = addr.strip_prefix(self.addr)?.strip_prefix(self.idx)?;
            let (n, rest) = rest.strip_prefix('[')?.split_once(']')?;
            (rest.is_empty() || rest.starts_with('['))
                .then(|| n.parse().ok())
                .flatten()
        })
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// `race { ... } or { ... }`.
    #[inline(never)]
    pub(super) fn race_step(&mut self, r: &'a Race, addr: &str, path: &str, idx: &str) -> R<Flow> {
        let lanes: Vec<Lane> = r
            .ways
            .iter()
            .map(|steps| Lane {
                steps,
                scope: HashMap::new(),
                starts: 0,
            })
            .collect();
        let of = lanes.len();
        let around = self.apart;
        if r.isolated.is_some() {
            self.apart = Some(self.hooks.len());
        }
        let until = self.until;
        if let (Some(_), Some(Step::Wait(w))) = (&r.limit, r.ways.last().and_then(|w| w.first())) {
            let own = self.held_until(w, addr, &format!("{idx}[1]"))?;
            // One within another has no more than is left of it.
            self.until = Some(until.map_or(own, |around| around.min(own)));
        }
        let stops = (r.deep).then(|| {
            let at = format!("{addr}{idx}");
            Arc::new(stops::Stops::around(r.seq, (addr, path), at, false))
        });
        self.stops.extend(stops.clone());
        let came = self.contest(
            &Contest {
                lanes: Mutex::new(lanes),
                need: 1,
                width: of,
                isolated: r.isolated.is_some(),
                of: Of::Ways,
                racing: true,
                seq: r.seq,
                def: r.def,
                stops,
                timed: r.limit.is_some(),
            },
            addr,
            path,
            idx,
        );
        if r.deep {
            self.stops.pop();
        }
        self.apart = around;
        self.until = until;
        let came = came?;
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
        if let Some(v) = came.left {
            return Ok(Flow::Return(v));
        }
        if let Some(name) = &r.isolated {
            let list = set_aside_list(&came.aside, r.isolated_with);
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
        Ok(Flow::Next)
    }

    /// `for ... first N`: the count, worked out as the loop begins.
    pub(super) fn first_of(&mut self, f: &'a For) -> R<Option<usize>> {
        let Some(e) = &f.first else {
            return Ok(None);
        };
        match self.ev(e)?.as_i64() {
            Some(n) if n >= 1 => Ok(Some(n as usize)),
            // Counted from a list that turned out empty: nothing is begun.
            Some(0) if self.over_nothing(f)? => Ok(None),
            _ => Err(nap::not_taken(format!(
                "`for {} in ... first {}`: it is a count of items, 1 or more",
                f.var, f.first_src
            ))),
        }
    }

    /// What a loop trips at, each number worked out as it begins.
    pub(super) fn trips_of(&mut self, f: &'a For, count: usize) -> R<Vec<Trips>> {
        let mut all = vec![];
        for t in &f.trip {
            let (n, said) = match &t.n {
                Width::Fixed(n) => (*n as f64, t.said(n)),
                Width::Of(e, src) => {
                    let got = self.ev(e)?;
                    let n = got.as_f64().unwrap_or(0.0);
                    let takes = match (t.at.is_share(), t.over) {
                        (true, false) if n > 0.0 && n <= 100.0 => None,
                        (true, true) if (0.0..=100.0).contains(&n) => None,
                        (true, false) => {
                            Some("a share of the items, more than 0% and no more than 100%")
                        }
                        (true, true) => Some("a share of the items, from 0% to 100%"),
                        (false, false) if n >= 1.0 || count == 0 => None,
                        (false, true) if n >= 0.0 => None,
                        (false, false) => Some("a count of failures, 1 or more"),
                        (false, true) => Some("a count of failures, 0 or more"),
                    };
                    if let Some(takes) = takes {
                        return Err(nap::not_taken(format!(
                            "`for {} in ... trip {}`: it is {takes}, not {got}",
                            f.var,
                            t.said(src)
                        )));
                    }
                    (n, t.said(&got))
                }
            };
            let (at, over) = (t.at, t.over);
            all.push(Trips { at, over, n, said });
        }
        Ok(all)
    }

    /// Whether the list a loop goes through has nothing in it.
    fn over_nothing(&mut self, f: &'a For) -> R<bool> {
        Ok(match self.ev(&f.iter)? {
            Value::Array(l) => l.is_empty(),
            Value::Object(m) => m.is_empty(),
            _ => false,
        })
    }

    /// How many items of a loop are played side by side: what it says, or
    /// what it works out as it begins.
    pub(super) fn width_of(&mut self, f: &'a For) -> R<Option<i64>> {
        match &f.parallel {
            None => Ok(None),
            Some(Width::Fixed(n)) => Ok(Some(*n)),
            Some(Width::Of(e, src)) => match self.ev(e)?.as_i64() {
                Some(n) if (1..=crate::ast::SIDE_BY_SIDE).contains(&n) => Ok(Some(n)),
                Some(0) if self.over_nothing(f)? => Ok(Some(1)),
                got => Err(nap::not_taken(format!(
                    "`for {} in ... parallel {src}`: it is a count of items, from 1 to 1000, not {}",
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

    /// `for x in xs parallel W first N { ... }`: and one whose items somebody
    /// counts as they come in (`once N`), that is given more of them while it
    /// goes on, or that an item may leave with a `return`.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(super) fn first_items(
        &mut self,
        f: &'a For,
        items: Vec<Value>,
        need: Option<usize>,
        width: i64,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let held = self.in_hand(&f.iter, &items);
        let with = self.came_with(f, &held);
        let lanes: Vec<Lane> = items
            .into_iter()
            .enumerate()
            .map(|(i, item)| Lane {
                steps: &f.steps,
                scope: ([(f.var.clone(), item)].into_iter())
                    .chain(with.get(i).cloned())
                    .collect(),
                starts: 0,
            })
            .collect();
        let around = self.apart;
        if f.isolated.is_some() {
            self.apart = Some(self.hooks.len());
        }
        let stops = (f.deep).then(|| {
            let at = format!("{addr}{idx}");
            Arc::new(stops::Stops::around(f.seq, (addr, path), at, true))
        });
        self.stops.extend(stops.clone());
        let contest = Contest {
            lanes: Mutex::new(lanes),
            need: need.unwrap_or(usize::MAX),
            width: width.max(1) as usize,
            isolated: f.isolated.is_some(),
            of: Of::Items(f, &held),
            racing: true,
            seq: f.seq,
            def: f.def,
            stops,
            timed: false,
        };
        let came = self.contest(&contest, addr, path, idx);
        if f.deep {
            self.stops.pop();
        }
        self.apart = around;
        let mut came = came?;
        let count = contest.count();
        if let Some(v) = came.left {
            return Ok(Flow::Return(v));
        }
        if !came.aside.is_empty() && !held.is_empty() {
            let mut h = self.hands.lock().unwrap_or_else(|e| e.into_inner());
            let failed = came.aside.iter().filter_map(|(i, ..)| held.get(*i));
            h.failed.extend(failed.cloned());
        }
        if let Some(name) = &f.isolated {
            came.aside.sort_by_key(|(i, ..)| *i);
            let at = format!("{addr}{idx}");
            self.set_aside(f, name, (&at, path), count, &came.aside);
        }
        if let Some(b) = &f.bind {
            self.bind(b, Value::Array(came.yields.into_iter().flatten().collect()));
        }
        Ok(Flow::Next)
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
            steps: Places::of(c.steps(), addr, idx),
        };
        let own = at.own();
        self.grown_before(c, &at);
        if let Some(of) = &c.stops {
            self.stopped_before(of);
        }
        // Decided before: it is read back, whoever would come in first now.
        let won = self.decided(c, &own);
        let failed = self.journal.recorded(&own, "race.failed", c.seq as u32);
        let settled = self
            .journal
            .recorded(&own, "race.settled", c.seq as u32)
            .is_some();
        if let Some(e) = &failed {
            self.begun_then(e);
        }
        if let Some(end) = won.as_ref().or(failed.as_ref()) {
            let kept: Vec<usize> = end["data"]["left"]["but"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_u64().map(|n| n as usize))
                .filter(|n| *n < c.count())
                .collect();
            if !settled {
                // Cut short before the others were wound up: they are now.
                let mut begun: Vec<usize> = self.begun_lanes(&at).into_iter().collect();
                begun.sort_unstable();
                begun.retain(|l| !kept.contains(l));
                let over = self.told_to_stop(c, &at);
                for lane in &begun {
                    let _ = self.lane_alone(c, &at, *lane, Some(&over));
                }
                self.wound_up(c, &at, &begun)?;
            }
            if let (None, Some(f)) = (&won, &failed) {
                let why = f["data"]["reason"].as_str().unwrap_or("").to_string();
                self.began_as(&why, &f["data"]["failure"]);
                return Err(Stop::Failed(why));
            }
            let mut came = Came {
                yields: vec![],
                aside: won.as_ref().map(aside_then).unwrap_or_default(),
                short: false,
                made: vec![],
                left: None,
            };
            // Of those that had ended when one of them returned, only what
            // that one read is asked for again.
            let left = won.as_ref().filter(|e| e["kind"] == "block.left");
            let left = left.and_then(|e| e["data"]["lane"].as_u64());
            if let Some(lane) = left {
                let (flow, _, _) = self.walked_back(c, &at, lane as usize)?;
                came.left = Some(match flow {
                    Flow::Return(v) => v,
                    _ => Value::Null,
                });
                return Ok(came);
            }
            for lane in &kept {
                let (flow, out, _) = self.lane_alone(c, &at, *lane, None)?;
                came.yields.push(out);
                if let Flow::Return(v) = flow {
                    came.left = Some(v);
                }
            }
            return Ok(came);
        }
        let board = self.played_out(c, &at);
        if !matches!(board.end, Some(End::Waiting | End::Cancelled)) {
            self.takes_no_more(c, &at);
        }
        self.words.extend(board.words);
        let began = board.began;
        // Branches have clocks of their own in a test, and what follows them
        // begins when the last of them has ended.
        let clocks = board.ended.values().map(|e| e.clock);
        self.skew_ms = clocks.chain([board.wound]).fold(self.skew_ms, u64::max);
        let left = board.left.map(|(_, v)| v);
        let mut made: Vec<(usize, HashMap<String, Value>)> = board
            .ended
            .into_iter()
            .filter(|(_, e)| e.played)
            .map(|(l, e)| (l, e.made))
            .collect();
        made.sort_by_key(|(l, _)| *l);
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
                    made,
                    left,
                })
            }
            Some(End::Left) => {
                self.wound_up(c, &at, &others)?;
                Ok(Came {
                    yields: vec![],
                    aside: board.aside,
                    short: false,
                    made,
                    left,
                })
            }
            Some(End::Failed(why)) => {
                self.wound_up(c, &at, &others)?;
                self.hands_up(began);
                Err(Stop::Failed(why))
            }
            Some(End::Waiting) => Err(Stop::Waiting),
            Some(End::Cancelled) => match self.wind_out(c, &at, &others) {
                true => Err(Stop::Cancelled),
                false => Err(Stop::Waiting),
            },
            Some(End::Short) | None => {
                let mut all: Vec<(usize, Vec<Value>)> = board.yields.into_iter().collect();
                all.sort_by_key(|(l, _)| *l);
                Ok(Came {
                    yields: all.into_iter().map(|(_, y)| y).collect(),
                    aside: board.aside,
                    short: true,
                    made,
                    left,
                })
            }
        }
    }

    /// The line that says who came in, or who left, if there is one.
    fn decided(&self, c: &Contest, own: &str) -> Option<Value> {
        let kind = if c.items() { "loop.enough" } else { "race.won" };
        let first = c.first_counts();
        let won = first.then(|| self.journal.recorded(own, kind, c.seq as u32));
        let left = || self.journal.recorded(own, "block.left", c.seq as u32);
        won.flatten().or_else(left)
    }

    /// An `undo` of one of them may want a lock that another of them held: it
    /// is played now that all were wound up. Whether none is left.
    fn wind_out(&mut self, c: &Contest<'_, 'a>, at: &Place, others: &[usize]) -> bool {
        let mut left = others.to_vec();
        let mut had = usize::MAX;
        loop {
            left.retain(|l| self.undo_waits(|a| at.of(*l, a)));
            if left.is_empty() || left.len() == had {
                return left.is_empty();
            }
            had = left.len();
            let over = self.told_to_stop(c, at);
            for lane in &left {
                self.journal.with(|j| j.rewind_where(|a| at.of(*lane, a)));
                let _ = self.lane_alone(c, at, *lane, Some(&over));
            }
        }
    }

    fn told_to_stop(&self, c: &Contest, at: &Place) -> crate::host::Finish {
        let s = crate::host::Finish::default();
        s.over(&self.why_over(c, at));
        s
    }

    /// What those that are given up on are told (`failure_reason`): what the
    /// record says has ended it.
    fn why_over(&self, c: &Contest, at: &Place) -> String {
        use crate::host::{FELL, RACE_OVER};
        let own = at.own();
        if let Some(e) = self.decided(c, &own) {
            let why = match e["kind"].as_str() {
                Some("loop.enough") => "enough of them have come in",
                Some("block.left") => "the workflow has returned",
                _ => RACE_OVER,
            };
            return why.into();
        }
        let Some(e) = self.journal.recorded(&own, "race.failed", c.seq as u32) else {
            return RACE_OVER.into();
        };
        let time_is_over = c.timed && e["data"]["lane"].as_u64() == Some(c.count() as u64 - 1);
        match e["data"]["reason"].as_str() {
            Some(why) if time_is_over => why.into(),
            _ => FELL.into(),
        }
    }

    fn wound_up(&mut self, c: &Contest<'_, 'a>, at: &Place, others: &[usize]) -> R<()> {
        if !self.wind_out(c, at, others) {
            return Err(Stop::Waiting);
        }
        // In a test, one of them has a call out that does something: it is
        // let finish, and what follows the race begins then, as it would.
        if self.still_out(|a| others.iter().any(|l| at.of(*l, a))) {
            return Err(Stop::Waiting);
        }
        self.others_back(c, at, others)?;
        let mut d = json!({"seq": c.seq, "def": c.def});
        let back = self.unused_signals(c, at);
        if !back.is_empty() {
            d["back"] = json!(back);
        }
        self.emit(&at.own(), at.path, "race.settled", c.seq as u32, d);
        Ok(())
    }

    /// What those had done that are given up on, the workflow going on without
    /// them, is put right. (Where one that failed ended it, the workflow, the
    /// item or the `try` around it does so, for all of them.)
    fn others_back(&mut self, c: &Contest<'_, 'a>, at: &Place, others: &[usize]) -> R<()> {
        let own = at.own();
        let Some(end) = self.decided(c, &own) else {
            return Ok(());
        };
        let aside = |lane: usize| list(&end["data"]["aside"]).any(|a| a[0] == lane);
        let mut all = others.to_vec();
        all.sort_unstable();
        let mut r = Ok(());
        for lane in all {
            let steps = c.lane_steps(lane);
            let idx = format!("{}[{lane}]", at.idx);
            let place = format!("{own}[{lane}]");
            let stands = (self.journal).recorded(&place, "undo.stands", c.seq as u32);
            if aside(lane) || c.told(lane) || stands.is_some() {
                continue;
            }
            let mut of = c.over(at, lane, &idx);
            of.why = Some(self.why_over(c, at));
            // One that wants a lock keeps none of the others from it.
            if let Err(Stop::Waiting) = self.wind_back(steps, &of, Err::<(), _>(Stop::Cancelled)) {
                r = Err(Stop::Waiting);
                continue;
            }
            let why = of.why.clone().unwrap_or_default();
            self.hands_back(steps, &of, hands::Given::Up(&why))?;
        }
        r
    }

    /// The signals the others had heard and done nothing with, by id: the
    /// run's again, for whichever step waits for one next. Two that come at
    /// the same moment are both heard, one a race. One that a way was already
    /// answering (it asked a model, sent a call) is gone with that way: it is
    /// not to be answered twice.
    fn unused_signals(&self, c: &Contest, at: &Place) -> Vec<String> {
        let own = at.own();
        let end = self.decided(c, &own);
        let end = end.or_else(|| self.journal.recorded(&own, "race.failed", c.seq as u32));
        let Some(end) = end else { return vec![] };
        let kept = end["data"]["left"]["but"].as_array().cloned();
        let kept = kept.unwrap_or_default();
        // One whose failure decided it, or was set aside, had its turn.
        let failed = |lane: usize| {
            end["data"]["lane"] == lane || list(&end["data"]["aside"]).any(|a| a[0] == lane)
        };
        let lost = (0..c.count()).filter(|l| !kept.contains(&json!(l)) && !failed(*l));
        self.only_heard(at, lost)
    }

    /// The signals that these lanes had heard, and done nothing with.
    pub(super) fn only_heard(
        &self,
        at: &Place,
        lanes: impl IntoIterator<Item = usize>,
    ) -> Vec<String> {
        let lanes: HashSet<usize> = lanes.into_iter().collect();
        self.journal.with(|j| {
            let all = at.written(j).into_iter().map(|(_, e)| e);
            self.unused(j, all, |a| at.lane(a).filter(|l| lanes.contains(l)))
        })
    }

    /// The same of the branches, or the items, of a block that ends because
    /// one of them has failed: of all the others.
    pub(super) fn heard_by_others(
        &mut self,
        places: &Places,
        lane: impl Fn(&str) -> Option<usize>,
        failed: impl Fn(usize) -> bool,
    ) {
        let back = self.journal.with(|j| {
            let all = j.beginning(places.begin()).into_iter().map(|(_, e)| e);
            self.unused(j, all, |a| lane(a).filter(|l| !failed(*l)))
        });
        self.heard_beside(back);
    }

    /// Of the signals that these lines tell of, those that nothing was done
    /// with: all that came after, in the same line of steps, was to wait, to
    /// read and to decide. What was done beside it was done without it.
    fn unused<'e>(
        &self,
        j: &crate::journal::Journal,
        all: impl Iterator<Item = &'e Value>,
        lane: impl Fn(&str) -> Option<usize>,
    ) -> Vec<String> {
        let mut by: std::collections::BTreeMap<usize, Vec<&Value>> = Default::default();
        for e in all {
            if let Some(l) = lane(e["addr"].as_str().unwrap_or("")) {
                by.entry(l).or_default().push(e);
            }
        }
        let first = |own: &str, seq: usize| {
            let e = j.recorded(own, "loop.expanded", seq as u32)?;
            e["data"]["count"].as_u64().map(|n| n as usize)
        };
        let mut back: Vec<String> = vec![];
        for its in by.into_values() {
            let kind = |e: &Value| e["kind"].as_str().unwrap_or("").to_string();
            if !its.iter().any(|e| e["kind"] == "signal.received") {
                continue;
            }
            // What a workflow does once it is told to stop, and every
            // `undo`, is no use of what it had heard.
            let mut over: Vec<&str> = vec![];
            let mut does: Vec<(usize, &Value)> = vec![];
            for (i, e) in its.iter().enumerate() {
                let (k, a) = (kind(e), e["addr"].as_str().unwrap_or(""));
                if k == "workflow.cancelled" {
                    over.push(a);
                }
                let under = |f: &&str| {
                    let rest = a.strip_prefix(*f);
                    rest.is_some_and(|r| r.is_empty() || r.starts_with(['.', '[']))
                };
                let quiet = IDLE.contains(&k.as_str())
                    || QUIET.contains(&k.as_str())
                    || e["path"].as_str().unwrap_or("").contains("/undo")
                    || over.iter().any(under);
                if !quiet {
                    does.push((i, e));
                }
            }
            for (i, e) in its.iter().enumerate() {
                if e["kind"] == "signal.received" {
                    let from = does.partition_point(|(k, _)| *k <= i);
                    let mut then = does[from..].iter();
                    if then.any(|(_, d)| !crate::beside::apart(self.file, e, d, &first)) {
                        continue;
                    }
                    let with = list(&e["data"]["with"]).filter_map(Value::as_str);
                    back.extend(
                        e["data"]["id"]
                            .as_str()
                            .into_iter()
                            .chain(with)
                            .map(String::from),
                    );
                } else if crate::inbox::GIVE_BACK.contains(&kind(e).as_str()) {
                    // Given back already, by a block inside.
                    let gone = list(&e["data"]["back"]);
                    let gone: Vec<&str> = gone.filter_map(Value::as_str).collect();
                    back.retain(|id| !gone.contains(&id.as_str()));
                }
            }
        }
        back
    }

    /// The lanes that did something, in this process or an earlier one.
    fn begun_lanes(&self, at: &Place) -> HashSet<usize> {
        self.journal.with(|j| {
            at.written(j)
                .into_iter()
                .filter_map(|(_, e)| at.steps.lane(e["addr"].as_str()?))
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
            for (_, e) in at.written(j) {
                let over: &[&str] = match e["kind"].as_str() {
                    Some("wait.started") => &["wait.done"],
                    Some("signal.waiting") => &["signal.received", "signal.timeout"],
                    Some("until.waiting") => &["until.held", "until.timeout"],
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
            let its = |e: &Value| at.steps.lane(e["addr"].as_str().unwrap_or("")) == Some(lane);
            let lines = at.written(j).into_iter().map(|(_, e)| e);
            let asks = j.pending_at(at.steps.begin(), |a| at.steps.lane(a) == Some(lane));
            let late = |e: &&Value| crate::people::next_change(e, false).is_some_and(|t| t <= now);
            News {
                answers: lines
                    .filter(|e| e["kind"] == "ask.answered" && its(e))
                    .count(),
                due: due + asks.iter().filter(late).count(),
                said: j.of_kind("stop.said").count(),
                open: !asks
                    .iter()
                    .any(|e| j.started(e["addr"].as_str().unwrap_or("")) > 0),
            }
        })
    }

    /// Plays one lane by itself, on this run's own host: to read back what it
    /// did, or (`over`) to wind it up.
    pub(super) fn lane_alone(
        &mut self,
        c: &Contest<'_, 'a>,
        at: &Place,
        lane: usize,
        over: Option<&crate::host::Finish>,
    ) -> R<Played> {
        let host = std::mem::replace(&mut self.host, nobody());
        let mut w = self.worker(&mut *host);
        if let Some(o) = over {
            w.halt = w.halt.clone().or(o.halt());
        }
        let (r, out, made, _) = w.lane(c, at, lane);
        let words = std::mem::take(&mut w.words);
        let clock = w.skew_ms;
        drop(w);
        self.host = host;
        if over.is_some() {
            self.skew_ms = self.skew_ms.max(clock);
        }
        self.words.extend(words);
        r.map(|flow| (flow, out, made))
    }

    /// The steps of a lane, in a worker that is nothing but its own: how they
    /// ended, what they yielded, what they made, and whether it was played as
    /// a branch that was stopped (what it had done is put right then).
    fn lane(
        &mut self,
        c: &Contest<'_, 'a>,
        at: &Place,
        lane: usize,
    ) -> (R<Flow>, Vec<Value>, HashMap<String, Value>, bool) {
        self.racing |= c.racing;
        let (steps, scope, starts) = {
            let all = c.all();
            (all[lane].steps, all[lane].scope.clone(), all[lane].starts)
        };
        self.skew_ms = self.skew_ms.max(starts);
        let given: HashSet<String> = match c.of {
            Of::Branches(..) => scope.keys().cloned().collect(),
            _ => HashSet::new(),
        };
        self.scopes.push(scope);
        self.yields.push(vec![]);
        // One step that a `stop` elsewhere names stands in a block of its own:
        // who counts its items is outside of that.
        if let (Of::Branches(list, counts), true) = (&c.of, c.count() > 1) {
            let next = list.get(lane + 1);
            let next = next.filter(|b| matches!(b.after, After::Items { .. }));
            self.counter = next.map(|b| (b, counts[lane + 1].unwrap_or(usize::MAX)));
        }
        let idx = format!("{}[{lane}]", at.idx);
        let mut back = false;
        let r = match c.of {
            Of::Items(f, held) => {
                self.item_at = Some(self.scopes.len() - 1);
                self.begin_item(held, lane);
                self.item_steps(f, at.addr, at.path, &idx)
            }
            Of::Branches(list, _) => {
                // The notes its forerunners wrote are there for it.
                let mut ahead: Vec<usize> = list[lane].sees.iter().map(|(j, _)| *j).collect();
                // And those the items did, for `once` so many came in.
                if let After::Items { .. } = list[lane].after {
                    ahead.extend(lane.checked_sub(1));
                }
                if !ahead.is_empty() {
                    let its: Vec<String> = ahead.iter().flat_map(|j| at.begin(*j)).collect();
                    let its = its.iter().map(String::as_str);
                    self.notes_left(its, |a| ahead.iter().any(|j| at.of(*j, a)));
                }
                self.closed_by(c, at, lane, &idx);
                let r = self.steps(steps, at.addr, at.path, &idx);
                back = c.told(lane);
                match back {
                    true => self.branch_back(steps, &c.over(at, lane, &idx), r),
                    false => r,
                }
            }
            Of::Ways if c.isolated => self.set_apart(steps, &c.over(at, lane, &idx)),
            Of::Ways => self.steps(steps, at.addr, at.path, &idx),
        };
        let mut made = self.scopes.pop().unwrap_or_default();
        made.retain(|name, _| !given.contains(name) && !crate::accounts::is_key(name));
        (r, self.yields.pop().unwrap_or_default(), made, back)
    }

    /// The contest itself: nothing is decided yet.
    fn played_out(&mut self, c: &Contest<'_, 'a>, at: &Place) -> Board {
        // Which of two came first is asked only where it matters.
        let ordered = c.order_counts() || c.steps().iter().any(|s| crate::ast::leaves(s));
        if let (Some(o), false, false) = (self.orders.clone(), ordered, c.racing) {
            if matches!(c.of, Of::Branches(..)) && c.count() > 1 {
                return self.turned_round(c, at, &o);
            }
        }
        if let (Some(o), true) = (&self.orders, c.count() > 1 && !c.timed) {
            o.as_written();
        }
        let host = std::mem::replace(&mut self.host, nobody());
        // Side by side for real where the host can be in several places at
        // once. In a test one after the other, in the order written: the
        // same lane comes in first each time it is played.
        let mut forks: Vec<Box<dyn Host + '_>> = vec![];
        let many = c.count();
        let grows = matches!(&c.of, Of::Items(f, _) if f.more.is_some());
        let width = match grows {
            true => c.width.max(1),
            false => c.width.clamp(1, many.max(1)),
        };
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
        let mut due = match ordered {
            true => self.due(at),
            false => HashMap::new(),
        };
        let mut board = Board {
            begun: self.begun_lanes(at),
            grown: self.taken_in(c, at),
            ..Board::default()
        };
        let waits = |l: &usize| match &c.of {
            Of::Branches(list, _) => list[*l].waits(),
            _ => false,
        };
        board.held = (0..many).filter(waits).collect();
        due.retain(|l, _| !waits(l));
        let free = (0..many).filter(|l| !due.contains_key(l) && !waits(l));
        board.ready.extend(free);
        let mut late: Vec<(u64, u64, usize)> =
            due.into_iter().map(|(l, until)| (until, 0, l)).collect();
        // One after the other, those whose question was answered come in as
        // they were (side by side, `in_turn` sees to it).
        if ordered && forks.is_empty() {
            let answered = |l: &usize| Some((*l, self.answered(at, *l)?));
            for (lane, (ms, nth)) in (0..many).filter_map(|l| answered(&l)) {
                if waits(&lane) {
                    continue;
                }
                board.ready.retain(|l| *l != lane);
                match late.iter_mut().find(|x| x.2 == lane) {
                    Some(x) => *x = (*x).max((ms, nth, lane)),
                    None => late.push((ms, nth, lane)),
                }
            }
        }
        late.sort_unstable();
        for (i, (_, _, lane)) in late.into_iter().enumerate() {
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
            seed.compete(host, c, at, &board, &bell, &over, false, None);
        } else {
            let seeds: Vec<Runtime> = forks.iter().map(|_| self.worker(nobody())).collect();
            std::thread::scope(|sc| {
                for (seed, fork) in seeds.into_iter().zip(forks.iter_mut()) {
                    let (board, bell, over) = (&board, &bell, &over);
                    let played =
                        move || seed.compete(&mut **fork, c, at, board, bell, over, true, None);
                    sc.spawn(|| crate::journal::lane(played));
                }
            });
            self.journal.or_leave();
            drop(forks);
        }
        self.host = host;
        board.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    /// In `--orders`, branches of which it does not matter who is first: side
    /// by side, and one of them at work at a time (`src/orders.rs`).
    fn turned_round(
        &mut self,
        c: &Contest<'_, 'a>,
        at: &Place,
        o: &crate::orders::Orders,
    ) -> Board {
        let host = std::mem::replace(&mut self.host, nobody());
        let mut b = Board {
            begun: self.begun_lanes(at),
            ..Board::default()
        };
        let waits = |l: &usize| matches!(&c.of, Of::Branches(list, _) if list[*l].waits());
        b.held = (0..c.count()).filter(waits).collect();
        b.ready = (0..c.count()).filter(|l| !waits(l)).collect();
        self.let_begin(host, c, at, &mut b);
        let mut forks: Vec<_> = (0..c.count()).map_while(|_| host.fork()).collect();
        let held = |l: usize| b.held.contains(&l) && b.end.is_none();
        let g = o.open_but(forks.len(), self.skew_ms, false, held);
        let (board, bell) = (Mutex::new(b), Condvar::new());
        let over = crate::host::Finish::default();
        let seeds: Vec<Runtime> = forks.iter().map(|_| self.worker(nobody())).collect();
        std::thread::scope(|sc| {
            for (i, (seed, fork)) in seeds.into_iter().zip(forks.iter_mut()).enumerate() {
                let (board, bell, over) = (&board, &bell, &over);
                let played = move || {
                    let _word = o.enter(g, i);
                    let turn = Some((o, g, i));
                    seed.compete(&mut **fork, c, at, board, bell, over, false, turn);
                };
                sc.spawn(|| crate::journal::lane(played));
            }
        });
        self.journal.or_leave();
        o.close();
        drop(forks);
        self.host = host;
        board.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    /// Holds back a lane that a signal or a person's answer brought to its
    /// end, while one of the others may have had one that came before it. Two that came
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
        self.read_on(at, &mut b.heard);
        let (Some(mine), false) = b.heard.of(lane) else {
            return b;
        };
        let mine = mine.clone();
        // A signal that comes while this one is held back came after its own.
        let comes = self.hear_yet(at);
        b.arrived.insert(lane, mine.clone());
        let began = Instant::now();
        let mut asked: HashSet<usize> = HashSet::new();
        while b.end.is_none() && began.elapsed() < IN_TURN {
            self.read_on(at, &mut b.heard);
            // One that has yet to look, or is at it. One that does something
            // else since what it heard is a race like any other.
            let busy = b.under_way.iter().filter(|l| **l != lane);
            let mut hold = busy.into_iter().any(|l| match b.arrived.get(l) {
                Some(its) => *its < mine,
                None => !b.heard.of(*l).1,
            });
            hold |= b.ready.iter().any(|l| *l != lane);
            // One that waits, and has not looked since.
            for i in 0..b.waiting.len() {
                let l = b.waiting[i].0;
                let earlier = |m: Option<&Moment>| m.is_some_and(|m| *m < mine);
                let before = earlier(b.heard.of(l).0) || earlier(comes.get(&l));
                if !before || asked.contains(&l) {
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

    /// When the last question of a lane was answered.
    fn answered(&self, at: &Place, lane: usize) -> Option<(u64, u64)> {
        self.journal.with(|j| {
            let mut all = at.written(j).into_iter().rev();
            all.find_map(|(i, e)| {
                let its =
                    e["kind"] == "ask.answered" && at.of(lane, e["addr"].as_str().unwrap_or(""));
                its.then(|| (e["ts"].as_u64().unwrap_or(0), i as u64))
            })
        })
    }

    /// The lines written since it was last read.
    fn read_on(&self, at: &Place, heard: &mut Heard) {
        self.journal.with(|j| {
            let new = j.events.len() - heard.upto;
            let lines = match new > 64 {
                true => at.written(j),
                false => j.events.iter().enumerate().skip(heard.upto).collect(),
            };
            for (i, e) in lines.into_iter().filter(|(i, _)| *i >= heard.upto) {
                let addr = e["addr"].as_str().unwrap_or("");
                let Some(lane) = at.lane(addr) else {
                    continue;
                };
                let (last, worked) = heard.by.entry(lane).or_default();
                let kind = e["kind"].as_str().unwrap_or("");
                // Answers are written as they are given, in that order.
                if kind == "ask.answered" {
                    *last = Some((e["ts"].as_u64().unwrap_or(0), i as u64, addr.to_string()));
                }
                if kind == "signal.received" {
                    let d = &e["data"];
                    let came = d["id"].as_str().map(|id| {
                        let n = d["n"].as_u64().unwrap_or(0);
                        (d["at"].as_u64().unwrap_or(0), n, id.to_string())
                    });
                    // Of those that came together, the last of them.
                    *last = match d["beside"].is_string() {
                        true => came.max(last.take()),
                        false => came,
                    };
                }
                *worked |= !IDLE.contains(&kind);
            }
            heard.upto = j.events.len();
        })
    }

    /// The first signal the inbox holds for each lane that waits for one, and
    /// has not heard it.
    fn hear_yet(&self, at: &Place) -> HashMap<usize, Moment> {
        let mut first: HashMap<usize, Moment> = HashMap::new();
        let Some(inbox) = &self.inbox else {
            return first;
        };
        let now = self.clock();
        let all = self
            .journal
            .with(|j| j.heard_at(&**inbox, now, |a| at.lane(a).is_some()));
        for (addr, moment) in all {
            let Some(lane) = at.lane(&addr) else {
                continue;
            };
            let had = first.entry(lane).or_insert_with(|| moment.clone());
            if moment < *had {
                *had = moment;
            }
        }
        first
    }

    /// Whether a signal or an answer has come for one of those that wait while
    /// another is at work: that one is looked at now, and not at the end of
    /// its pause. It takes a tenth of the time at most.
    fn peek(&self, at: &Place, b: &mut Board, now: Instant) {
        let rang = crate::inbox::rang();
        let p = &b.peeked;
        let due = p.rang != rang || p.next.is_none_or(|t| t <= now);
        if b.waiting.is_empty() || !due || p.rest.is_some_and(|t| t > now) {
            return;
        }
        self.journal.with(|j| j.catch_up());
        let came = self.hear_yet(at);
        for i in 0..b.waiting.len() {
            let lane = b.waiting[i].0;
            let heard = came
                .get(&lane)
                .filter(|m| b.peeked.of.get(&lane) != Some(m));
            let told = || {
                let had = b.news.get(&lane).map_or(0, |n| n.answers);
                self.news(at, lane).answers > had
            };
            if heard.is_some() || told() {
                if let Some(m) = heard {
                    b.peeked.of.insert(lane, m.clone());
                }
                b.waiting[i].1 = now;
                b.waiting[i].2 = LOOK_MS.0 / 2;
            }
        }
        let took = now.elapsed();
        b.peeked.rang = rang;
        b.peeked.next = Some(Instant::now() + EACH);
        b.peeked.rest = Some(Instant::now() + took * 10);
    }

    /// One worker: takes a lane that may be played, plays it as far as it
    /// goes, and takes the next, until it is decided and wound up. `self` is
    /// how the run stood when the contest began: each look at a lane starts
    /// from there. `turn`: it is there for one branch, and has the word.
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
        turn: Option<(&crate::orders::Orders, crate::orders::Group, usize)>,
    ) {
        // A worker that panics is heard once the others have let go.
        let _unwinding = Panicked(board, bell);
        loop {
            // What is written with the board in hand is one gesture.
            let whole = crate::orders::meanwhile(turn.map(|t| t.0));
            let mut b = board.lock().unwrap_or_else(|e| e.into_inner());
            let (lane, pause) = loop {
                if b.end.is_none() {
                    let had = b.ready.len();
                    self.take_stopped(host, c, at, &mut b);
                    self.let_begin(host, c, at, &mut b);
                    self.take_in(host, c, at, &mut b);
                    if b.end.is_some() {
                        over.over(&self.why_over(c, at));
                    }
                    if b.end.is_some() || b.ready.len() > had {
                        bell.notify_all();
                    }
                }
                if let Some((o, g, own)) = turn {
                    let waits = |l: &usize| b.held.contains(l) && b.end.is_none();
                    let starts: Vec<u64> = c.all().iter().map(|l| l.starts).collect();
                    for (l, starts) in starts.into_iter().enumerate().filter(|(l, _)| !waits(l)) {
                        o.begins(g, l, starts);
                    }
                    // Its own, once. The others have theirs yet to play, or
                    // are at it: the last sees to what comes of them all.
                    let mine = b.ready.iter().position(|l| *l == own);
                    match mine.filter(|_| b.end.is_none()) {
                        Some(i) => {
                            b.ready.remove(i);
                            break (own, 0);
                        }
                        None if b.end.is_none() && !(b.ready.is_empty() && b.running == 0) => {
                            return;
                        }
                        None => {}
                    }
                }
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
                    b.end = Some(if b.waiting.is_empty() && b.held.is_empty() {
                        End::Short
                    } else {
                        End::Waiting
                    });
                    // Those that will not begin have their turn, to leave.
                    if let Some((o, g, _)) = turn {
                        (0..c.count()).for_each(|l| o.begins(g, l, 0));
                    }
                    bell.notify_all();
                    return;
                }
                self.peek(at, &mut b, now);
                if let Some(i) = b.waiting.iter().position(|w| w.1 <= now) {
                    let w = b.waiting.remove(i);
                    break (w.0, w.2);
                }
                if self.halted().is_some() {
                    b.end = Some(End::Cancelled);
                    over.over(&self.why_over(c, at));
                    bell.notify_all();
                    continue;
                }
                // Until the first of those that wait is to be looked at.
                let nap = b.waiting.iter().map(|w| w.1 - now).min();
                let nap = nap.map_or(MOST, |n| {
                    n.clamp(Duration::from_millis(1), crate::inbox::RINGS)
                });
                // The items another block counts ring no bell here.
                let nap = match c.of {
                    Of::Branches(list, _)
                        if (b.held.iter())
                            .any(|l| matches!(list[*l].after, After::Items { .. })) =>
                    {
                        nap.min(COUNTED)
                    }
                    _ => nap,
                };
                b = bell
                    .wait_timeout(b, nap)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            };
            let again = b.seen.contains(&lane);
            let told = c.told(lane);
            let winding_up = b.end.is_some() || told;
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
            drop(whole);

            // It is walked from its beginning, meeting what it did.
            if again {
                self.journal.with(|j| j.rewind_where(|a| at.of(lane, a)));
            }
            let mut w = self.worker(&mut *host);
            w.halt = w.halt.clone().or(over.halt());
            if let Some(of) = &c.stops {
                w.halt = w.halt.clone().or(of.halt(lane));
            }
            let (r, out, made, back) = w.lane(c, at, lane);
            let words = std::mem::take(&mut w.words);
            let spent = c.isolated && matches!(r, Err(Stop::Failed(_))) && w.spent_out();
            // A lane that stands at a moment is looked at when it comes.
            let comes = match r {
                Err(Stop::Waiting) => w.moment_next(at, lane),
                _ => None,
            };

            let _whole = crate::orders::meanwhile(turn.map(|t| t.0));
            let mut b = board.lock().unwrap_or_else(|e| e.into_inner());
            let decides = c.order_counts() || matches!(r, Ok(Flow::Return(_)));
            if r.is_ok() && decides && b.end.is_none() && c.count() > 1 && beside {
                b = w.in_turn(at, lane, b, bell);
            }
            b.running -= 1;
            b.under_way.remove(&lane);
            b.words.extend(words);
            // One that was stopped, whatever it came to since: but a run that
            // is told to stop has all of them stop.
            let waits = matches!(r, Err(Stop::Waiting));
            if let (Some(of), None, None) = (&c.stops, &b.end, self.halted()) {
                // In a test, a call that does something and is still out: it
                // is let finish, as a real one would be.
                let waits = waits || of.told(lane) && w.still_out(|a| at.of(lane, a));
                if waits && of.told(lane) {
                    if !told {
                        b.waiting.push((lane, Instant::now(), LOOK_MS.0));
                    } else if w.still_out(|a| at.of(lane, a)) {
                        b.out.insert(lane);
                        let next = (pause * 2).clamp(LOOK_MS.0, LOOK_MS.1);
                        let soon = Instant::now() + Duration::from_millis(next);
                        b.waiting.push((lane, soon, next));
                    } else {
                        w.settle(c, at, &mut b, lane, w.skew_ms);
                    }
                    bell.notify_all();
                    continue;
                }
                let whole = matches!(r, Ok(Flow::Next));
                if !waits && !(whole && w.ends(c, lane) || !whole && !of.told(lane)) {
                    // Told as it came to its end: once more, to be undone.
                    if !back && undo::any(c.lane_steps(lane)) {
                        b.waiting.push((lane, Instant::now(), LOOK_MS.0));
                    } else {
                        w.settle(c, at, &mut b, lane, w.skew_ms);
                    }
                    bell.notify_all();
                    continue;
                }
            }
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
                // It was wound up, and what its `undo` waited for took a time.
                _ if b.end.is_some() => b.wound = b.wound.max(w.skew_ms),
                // It leaves the workflow: the others are told to stop, and
                // what had ended stands.
                Ok(Flow::Return(v)) if !c.ways() => {
                    let mut kept = match c.of {
                        Of::Branches(..) => {
                            let ended = b.ended.iter().filter(|(_, e)| e.played);
                            ended.map(|(l, _)| *l).collect()
                        }
                        _ => b.won.clone(),
                    };
                    kept.push(lane);
                    kept.sort_unstable();
                    let d = json!({"seq": c.seq, "def": c.def, "of": c.count(), "lane": lane,
                        "aside": b.aside, "left": {"at": at.steps.shown(), "but": kept}});
                    w.emit(&at.own(), at.path, "block.left", c.seq as u32, d);
                    b.left = Some((lane, v));
                    b.won = kept;
                    b.end = Some(End::Left);
                    over.over(&w.why_over(c, at));
                }
                Ok(_) if matches!(c.of, Of::Branches(..)) => {
                    let clock = w.skew_ms;
                    b.ended.insert(
                        lane,
                        Ended {
                            played: true,
                            made,
                            clock,
                        },
                    );
                }
                Ok(flow) => {
                    if let (Of::Items(..), Flow::Continue) = (&c.of, &flow) {
                        w.emit(
                            &at.own(),
                            at.path,
                            "item.skipped",
                            key_of(&[&c.seq.to_string(), &lane.to_string()]),
                            json!({"seq": c.seq, "def": c.def, "item": lane, "of": c.count()}),
                        );
                    }
                    w.came_in(c, at, lane, &out);
                    let counts = !c.items() || !out.is_empty() || !c.first_counts();
                    if let Flow::Return(v) = flow {
                        b.left = Some((lane, v));
                    }
                    b.yields.insert(lane, out);
                    if counts {
                        b.won.push(lane);
                    } else if undo::any(c.lane_steps(lane)) || !w.file.queues.is_empty() {
                        // It handed in nothing, and came to its end: what it
                        // did stands, whoever comes in first.
                        let of = format!("{}[{lane}]", at.own());
                        w.emit(
                            &of,
                            at.path,
                            "undo.stands",
                            c.seq as u32,
                            json!({"item": lane}),
                        );
                    }
                    if b.won.len() >= c.need {
                        let mut won = b.won.clone();
                        won.sort_unstable();
                        let kind = if c.items() { "loop.enough" } else { "race.won" };
                        let mut d = json!({"seq": c.seq, "def": c.def, "of": c.count(),
                            "aside": b.aside, "left": {"at": at.steps.shown(), "but": won}});
                        if c.items() {
                            d["items"] = json!(won);
                        } else {
                            d["won"] = json!(lane);
                        }
                        w.emit(&at.own(), at.path, kind, c.seq as u32, d);
                        b.end = Some(End::Enough);
                        over.over(&w.why_over(c, at));
                    }
                }
                Err(Stop::Failed(why)) if c.isolated && !spent => {
                    let failure = w.failure_of(&why);
                    // What it had asked a person is asked no more.
                    let mut d = json!({"seq": c.seq, "reason": why, "of": c.count(), "kind": failure["kind"],
                        "left": {"at": at.steps.shown(), "only": [lane]}});
                    let said = if c.items() { "item" } else { "way" };
                    d[said] = json!(lane);
                    w.gives_back(&why, &mut d);
                    let key = key_of(&[&c.seq.to_string(), &lane.to_string()]);
                    w.emit(&at.own(), at.path, &format!("{said}.failed"), key, d);
                    b.aside.push((lane, why, failure));
                }
                Err(Stop::Failed(why)) => {
                    let mut d = json!({"seq": c.seq, "def": c.def, "of": c.count(), "lane": lane,
                        "reason": why, "failure": w.failed_with(&why),
                        "left": {"at": at.steps.shown(), "but": []}});
                    w.had_begun(&at.steps, &mut d);
                    w.emit(&at.own(), at.path, "race.failed", c.seq as u32, d);
                    b.end = Some(End::Failed(why));
                    b.began = w.began.take();
                    over.over(&w.why_over(c, at));
                }
                Err(Stop::Cancelled) => {
                    b.end = Some(End::Cancelled);
                    over.over(&w.why_over(c, at));
                }
            }
            bell.notify_all();
        }
    }
}

pub(super) fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// The lanes that had failed and were set aside when it was decided.
fn aside_then(event: &Value) -> Vec<(usize, String, Value)> {
    let all = event["data"]["aside"].as_array().into_iter().flatten();
    all.filter_map(|a| {
        let why = a[1].as_str().unwrap_or("").to_string();
        // One written before all of it was kept says the kind alone.
        let failure = match a[2].is_object() {
            true => a[2].clone(),
            false => json!({"kind": a[2], "reason": why}),
        };
        Some((a[0].as_u64()? as usize, why, failure))
    })
    .collect()
}

/// A host that is nobody, to stand where a worker's own will be put.
/// (It has no size: nothing is kept.)
pub(super) fn nobody<'h>() -> &'h mut (dyn Host + 'h) {
    Box::leak(Box::new(crate::host::NoHost))
}

/// `lost`, as a program reads it: numbered from 1, as `.at(n)` takes it.
pub(super) fn set_aside_list(aside: &[(usize, String, Value)], with: crate::ast::Lost) -> Value {
    use crate::ast::Lost;
    let mut aside = aside.to_vec();
    aside.sort_by_key(|(i, ..)| *i);
    aside
        .iter()
        .map(|(i, why, f)| match with {
            Lost::Why => json!([i + 1, why]),
            Lost::Kind => json!([i + 1, why, f["kind"]]),
            Lost::Failure => json!([i + 1, failure::as_value(f)]),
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
