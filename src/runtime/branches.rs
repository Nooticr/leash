//! `parallel news { ... } and report after news if long { ... }`: branches
//! that begin when others have ended, or that are left out; and loops whose
//! items are counted as they come in (`once 2 as early { ... }`) or that are
//! given more of them while they go on (`and each signal claim`).
//!
//! They are lanes of a contest nobody has to win (`race.rs`): it ends when
//! each of them has, or when one leaves the workflow with a `return`.
//!
//! When a branch began, and what there was for it then, is written down
//! (`branch.begun`): of three it needs two of, another two may have ended by
//! the time the run is played again. So is that one was left out
//! (`branch.skipped`).

use super::race::{Board, Contest, End, Ended, Lane, Of, Place, Played};
use super::*;

/// The items of loops that came in, by the loop.
pub(super) type Counted = HashMap<(String, usize), Tally>;

/// Of one loop: how many had come in, counting those of an earlier play of
/// the run, and those that have come back in this one, each with its place in
/// the order they came, which it is, and what it yielded.
#[derive(Default)]
pub(super) struct Tally {
    so_far: usize,
    came: std::collections::BTreeMap<usize, (usize, Vec<Value>)>,
}

/// How long between two looks at whether there is another item.
const EACH: Duration = Duration::from_millis(250);

/// How a branch stands that has not begun.
enum Begins {
    NotYet,
    Never(String),
    /// With what those of the branches gave, or those of the items.
    With(Vec<usize>, Option<Vec<usize>>),
}

fn numbers(v: &Value) -> Option<Vec<usize>> {
    let all = v.as_array()?.iter();
    all.map(|n| n.as_u64().map(|n| n as usize)).collect()
}

/// The loop whose items a branch counts: the only step of the one before it.
fn counted(list: &[Branch], lane: usize) -> Option<&For> {
    list[lane.checked_sub(1)?]
        .steps
        .iter()
        .find_map(|s| match s {
            Step::For(f) => Some(f),
            _ => None,
        })
}

impl<'a, 'h> Runtime<'a, 'h> {
    #[inline(never)]
    pub(super) fn branches_step(
        &mut self,
        b: &'a Branches,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<Flow> {
        let mut counts = vec![];
        for one in &b.list {
            counts.push(match &one.after {
                After::Some { of, n, src } => {
                    let said = format!("after {src} of ...");
                    Some(self.how_many(n, &said, "branches", Some(of.len()))?)
                }
                // How many that is comes out as they come in.
                After::Items { when: true, .. } => Some(usize::MAX),
                After::Items { n, src, .. } => {
                    Some(self.how_many(n, &format!("once {src}"), "items", None)?)
                }
                _ => None,
            });
        }
        // Only where one of them may end the others, or begin before others
        // have ended, does it matter which was the quicker.
        let stops = {
            let of = b.list.iter().map(|b| b.steps.as_slice());
            let shown = crate::race::Places::of(of, addr, idx).shown();
            stops::Stops::of(b, (addr, path), format!("{addr}{idx}"), shown)
        };
        let racing = counts.iter().any(Option::is_some)
            || stops.is_some()
            || b.list.iter().any(|b| crate::ast::leaves(&b.steps));
        let lanes: Vec<Lane> = (b.list.iter())
            .map(|b| Lane {
                steps: &b.steps,
                scope: HashMap::new(),
                starts: 0,
            })
            .collect();
        let c = Contest {
            width: lanes.len(),
            lanes: Mutex::new(lanes),
            need: usize::MAX,
            isolated: false,
            of: Of::Branches(&b.list, &counts),
            racing,
            seq: b.seq,
            def: b.def,
            stops,
            timed: false,
        };
        let reached = c.stops.clone();
        let reached = reached.filter(|_| b.list.iter().any(|b| b.stopped));
        if let Some(of) = &reached {
            // What it did before is known to it before it hears more.
            self.stopped_before(of);
            self.within_reach(of);
        }
        self.stops.extend(c.stops.clone());
        let came = self.contest(&c, addr, path, idx);
        if c.stops.is_some() {
            self.stops.pop();
        }
        if let Some(of) = &reached {
            self.out_of_reach(of);
        }
        let came = came?;
        if let Some(v) = came.left {
            return Ok(Flow::Return(v));
        }
        let mut made: HashMap<usize, HashMap<String, Value>> = came.made.into_iter().collect();
        for lane in 0..b.list.len() {
            let own = made.remove(&lane);
            let own = own.unwrap_or_else(|| self.never_made(&b.list, lane, addr, idx));
            for (name, v) in own {
                self.bind(&name, v);
            }
        }
        Ok(Flow::Next)
    }

    fn how_many(&mut self, n: &'a Expr, said: &str, what: &str, of: Option<usize>) -> R<usize> {
        let got = self.ev(n)?.as_i64().unwrap_or(0);
        if got >= 1 && of.is_none_or(|of| got as usize <= of) {
            return Ok(got as usize);
        }
        let most = of.map_or("or more".to_string(), |of| format!("to {of}"));
        Err(nap::not_taken(format!(
            "`{said}`: it is a count of {what}, 1 {most}, not {got}"
        )))
    }

    /// The names of a branch that was not played, or that had not ended when
    /// they were read: each is `none`, and its tasks did nothing.
    fn never_made(
        &self,
        list: &[Branch],
        lane: usize,
        addr: &str,
        idx: &str,
    ) -> HashMap<String, Value> {
        let mut names = vec![];
        crate::link::loop_names(&list[lane].steps, &mut names);
        let mut none: HashMap<String, Value> =
            names.into_iter().map(|(n, _)| (n, Value::Null)).collect();
        for one in list[lane].steps.iter().flat_map(crate::work::tasks_of) {
            if self.file.asked.contains(one.name) {
                let at = format!("{addr}.{}{idx}[{lane}]{}", one.num, one.way);
                let did = self.journal.with(|j| match one.asked {
                    true => crate::work::answer(j, &at),
                    false => crate::work::of(j, &at),
                });
                none.insert(expr::work_key(one.name), did);
            }
        }
        none
    }

    /// The branches that wait for others, or for their `if`: those that may
    /// begin now do, and those that never will are left out. Each comes after
    /// branches written above it, so one pass sees them all.
    pub(super) fn let_begin(
        &self,
        host: &mut dyn Host,
        c: &Contest<'_, 'a>,
        at: &Place,
        b: &mut Board,
    ) {
        let Of::Branches(list, counts) = c.of else {
            return;
        };
        let own = at.own();
        for lane in std::mem::take(&mut b.held) {
            if b.end.is_some() {
                b.held.push(lane);
                continue;
            }
            let one = &list[lane];
            let key = key_of(&[&c.seq.to_string(), &lane.to_string()]);
            // As it is written now: one whose head was changed is asked again.
            let same = |e: &Value| e["data"]["def"] == one.def;
            let said = |kind: &str| self.journal.recorded(&own, kind, key).filter(same);
            let left_out = said("branch.skipped").is_some();
            let before = said("branch.begun");
            let count = match &one.after {
                After::Items { when: true, .. } if !left_out => {
                    let mut w = self.worker(&mut *host);
                    match w.such(list, lane, at, b) {
                        Ok(n) => n,
                        Err(Stop::Failed(why)) => {
                            w.fails(c, at, b, lane, why);
                            continue;
                        }
                        Err(_) => {
                            b.held.push(lane);
                            continue;
                        }
                    }
                }
                _ => counts[lane],
            };
            // One that was left out is over in its turn, as when it was: those
            // after it have what it would have had.
            let begins = match (&one.after, left_out) {
                (After::All(of), true) if !of.iter().all(|j| b.ended.contains_key(j)) => {
                    Begins::NotYet
                }
                (_, true) => Begins::Never(String::new()),
                (_, false) => self.begins(list, lane, count, &before, at, b),
            };
            let after = match &begins {
                Begins::NotYet => {
                    b.held.push(lane);
                    continue;
                }
                Begins::With(after, _) => after.clone(),
                Begins::Never(_) => vec![],
            };
            // What there is for it: what those made, and what those had. One
            // that was left out or stopped made nothing, and hands on what it
            // would have had.
            let through = match &one.after {
                After::All(of) => of,
                _ => &after,
            };
            let played = |j: &&usize| b.ended.get(j).is_some_and(|e| e.played);
            let mut there: Vec<usize> = through.iter().filter(played).copied().collect();
            for a in through {
                there.extend(b.there.get(a).into_iter().flatten());
            }
            let mut scope: HashMap<String, Value> = HashMap::new();
            for (j, _) in &one.sees {
                let made = b.ended.get(j).filter(|e| e.played && there.contains(j));
                scope.extend(match made {
                    Some(e) => e.made.clone(),
                    None => self.never_made(list, *j, at.addr, at.idx),
                });
            }
            let clocks = match &one.after {
                After::All(of) => of.clone(),
                _ => after.clone(),
            };
            let clocks = clocks.iter().filter_map(|j| b.ended.get(j));
            let starts = clocks.map(|e| e.clock).max().unwrap_or(0);
            let mut w = self.worker(&mut *host);
            if w.over_unplayed(c, at, lane) {
                b.there.insert(lane, there);
                w.settle(c, at, b, lane, starts);
                continue;
            }
            let mut d = json!({"seq": c.seq, "def": one.def, "branch": lane, "of": list.len(),
                "name": one.name});
            let mut why = match begins {
                Begins::Never(why) => Some(why),
                Begins::With(_, items) => {
                    d["after"] = json!(after);
                    if let Some(items) = items {
                        let name = match &one.after {
                            After::Items { name, .. } => name.clone(),
                            _ => None,
                        };
                        if let Some(name) = name {
                            scope.insert(name, w.gave(list, lane, &items, at));
                        }
                        d["items"] = json!(items);
                    }
                    None
                }
                Begins::NotYet => continue,
            };
            // Asked once: a run played again goes by what was said then.
            if let (None, None, Some((cond, src))) = (&why, &before, &one.cond) {
                w.scopes.push(scope.clone());
                let holds = w.ev(cond);
                w.scopes.pop();
                match holds {
                    Ok(Value::Bool(true)) => {}
                    Ok(Value::Bool(false)) => why = Some(format!("`{src}` does not hold")),
                    Ok(v) => {
                        let why = format!("`if {src}` is {v}, not true or false");
                        w.fails(c, at, b, lane, why);
                        continue;
                    }
                    Err(Stop::Failed(why)) => {
                        w.fails(c, at, b, lane, format!("`if {src}`: {why}"));
                        continue;
                    }
                    Err(_) => {
                        b.held.push(lane);
                        continue;
                    }
                }
            }
            if let Some(why) = why {
                if !left_out {
                    d["why"] = json!(why);
                    w.emit(&own, at.path, "branch.skipped", key, d);
                }
                b.there.insert(lane, there);
                b.ended.insert(
                    lane,
                    Ended {
                        played: false,
                        made: HashMap::new(),
                        clock: starts,
                    },
                );
                continue;
            }
            w.emit(&own, at.path, "branch.begun", key, d);
            b.there.insert(lane, there);
            {
                let mut all = c.all();
                all[lane].scope = scope;
                all[lane].starts = starts;
            }
            b.ready.push_back(lane);
        }
    }

    /// Whether this branch may begin, and with what of the others.
    fn begins(
        &self,
        list: &[Branch],
        lane: usize,
        count: Option<usize>,
        before: &Option<Value>,
        at: &Place,
        b: &Board,
    ) -> Begins {
        let played = |j: &usize| b.ended.get(j).is_some_and(|e| e.played);
        let over = |j: &usize| b.ended.contains_key(j);
        let came: Vec<usize> = match &list[lane].after {
            After::Items { .. } => self.counted_so_far(list, lane, at),
            _ => vec![],
        };
        // It began in an earlier play of the run: with what it had then.
        let all = matches!(list[lane].after, After::All(_));
        if let Some(d) = before.as_ref().filter(|_| !all).map(|e| &e["data"]) {
            let after = numbers(&d["after"]).unwrap_or_default();
            let items = numbers(&d["items"]);
            if after.iter().all(played) && items.iter().flatten().all(|i| came.contains(i)) {
                return Begins::With(after, items);
            }
        }
        let needs = count.unwrap_or(0);
        match &list[lane].after {
            After::Start => Begins::With(vec![], None),
            After::All(of) => match of.iter().all(over) {
                true => Begins::With(of.iter().copied().filter(|j| played(j)).collect(), None),
                false => Begins::NotYet,
            },
            After::Some { of, .. } => {
                let ended: Vec<usize> = of.iter().copied().filter(|j| played(j)).collect();
                if ended.len() >= needs && before.is_none() {
                    return Begins::With(ended, None);
                }
                match of.iter().all(over) {
                    true if ended.len() >= needs => Begins::With(ended, None),
                    true => Begins::Never(format!(
                        "{} of the {needs} it waits for {} played",
                        ended.len(),
                        if ended.len() == 1 { "was" } else { "were" }
                    )),
                    false => Begins::NotYet,
                }
            }
            After::Items { .. } => {
                let ended = lane.checked_sub(1).is_some_and(|j| over(&j));
                let whole = came.len() >= needs && self.none_missing(list, lane, needs, at);
                if came.len() >= needs && (whole && before.is_none() || ended) {
                    return Begins::With(vec![], Some(came[..needs].to_vec()));
                }
                let n = came.len();
                match (ended, &list[lane].after) {
                    (
                        true,
                        After::Items {
                            src, when: true, ..
                        },
                    ) => Begins::Never(format!("`{src}` held of none of what came in ({n})")),
                    (true, _) => {
                        Begins::Never(format!("{n} of the {needs} items it waits for came in"))
                    }
                    (false, _) => Begins::NotYet,
                }
            }
        }
    }

    /// `once early.sum >= 100 as early`: of how many items, taken in the order
    /// they came, this holds. Each time one comes it is asked of one more, and
    /// what it was asked of before is not asked again.
    fn such(
        &mut self,
        list: &'a [Branch],
        lane: usize,
        at: &Place,
        b: &mut Board,
    ) -> R<Option<usize>> {
        let After::Items {
            n,
            src,
            name: Some(name),
            ..
        } = &list[lane].after
        else {
            return Ok(None);
        };
        let came = self.counted_so_far(list, lane, at);
        while !b.such.1 && b.such.0 < came.len() && self.none_missing(list, lane, b.such.0 + 1, at)
        {
            let so_far = self.gave(list, lane, &came[..b.such.0 + 1], at);
            b.such = (b.such.0 + 1, self.once_holds((n, src), name, so_far)?);
        }
        // What it reads besides the items may have come to hold since.
        if !b.such.1 && b.such.0 > 0 && self.reads_live(n, name) {
            let so_far = self.gave(list, lane, &came[..b.such.0], at);
            b.such.1 = self.once_holds((n, src), name, so_far)?;
        }
        Ok(Some(match b.such.1 {
            true => b.such.0,
            false => usize::MAX,
        }))
    }

    /// One of them has failed the block.
    fn fails(&mut self, c: &Contest, at: &Place, b: &mut Board, lane: usize, why: String) {
        let mut d = json!({"seq": c.seq, "def": c.def, "of": c.count(), "lane": lane,
            "reason": why, "failure": self.failed_with(&why),
            "left": {"at": at.shown(), "but": []}});
        self.had_begun(&at.steps, &mut d);
        self.emit(&at.own(), at.path, "race.failed", c.seq as u32, d);
        b.end = Some(End::Failed(why));
        b.began = self.began.take();
    }

    fn tally(&self) -> std::sync::MutexGuard<'_, Counted> {
        self.counted.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What is known of the items of the loop before this branch.
    fn of_loop<T: Default>(
        &self,
        list: &[Branch],
        lane: usize,
        at: &Place,
        read: impl Fn(&Tally) -> T,
    ) -> T {
        let Some(f) = counted(list, lane) else {
            return T::default();
        };
        let key = (format!("{}[{}]", at.own(), lane - 1), f.seq);
        self.tally().get(&key).map(read).unwrap_or_default()
    }

    /// Those that have come in, in the order they came.
    fn counted_so_far(&self, list: &[Branch], lane: usize, at: &Place) -> Vec<usize> {
        self.of_loop(list, lane, at, |t| t.came.values().map(|c| c.0).collect())
    }

    /// Whether the first `n` that came are all back: an item that ended in an
    /// earlier play of the run may not have been played again yet.
    fn none_missing(&self, list: &[Branch], lane: usize, n: usize, at: &Place) -> bool {
        self.of_loop(list, lane, at, |t| t.came.keys().take(n).copied().eq(0..n))
    }

    /// What these of them yielded.
    fn gave(&self, list: &[Branch], lane: usize, items: &[usize], at: &Place) -> Value {
        let all = self.of_loop(list, lane, at, |t| {
            let of = |i: &usize| t.came.values().find(|c| c.0 == *i);
            let of = items.iter().filter_map(of);
            of.flat_map(|c| c.1.iter().cloned()).collect::<Vec<_>>()
        });
        Value::Array(all)
    }

    /// An item of a loop has ended: whoever counts them is told. One that
    /// yields nothing, in a loop with a name, is not one that came in.
    pub(super) fn came_in(&mut self, c: &Contest, at: &Place, lane: usize, out: &[Value]) {
        let Of::Items(f, _) = c.of else { return };
        if !f.counted || (f.bind.is_some() && out.is_empty()) {
            return;
        }
        let own = at.own();
        let seq = c.seq.to_string();
        let key = |lane: usize| key_of(&[&seq, &lane.to_string()]);
        let place = |r: &Self, lane: usize| {
            let e = r.journal.recorded(&own, "item.ended", key(lane))?;
            e["data"]["nth"].as_u64().map(|n| n as usize)
        };
        let shared = self.counted.clone();
        let mut all = crate::orders::gesture(&shared, &self.orders);
        let tally = all.it().entry((own.clone(), c.seq)).or_insert_with(|| {
            let before = (0..c.count()).filter_map(|l| place(self, l)).max();
            Tally {
                so_far: before.map_or(0, |n| n + 1),
                ..Tally::default()
            }
        });
        let nth = place(self, lane).unwrap_or_else(|| {
            let n = tally.so_far;
            tally.so_far += 1;
            let d = json!({"seq": c.seq, "def": c.def, "item": lane, "nth": n, "of": c.count()});
            self.emit(&own, at.path, "item.ended", key(lane), d);
            n
        });
        tally.came.insert(nth, (lane, out.to_vec()));
    }

    /// The branch that returned, played again on what is on record, and first
    /// those that it read.
    pub(super) fn walked_back(
        &mut self,
        c: &Contest<'_, 'a>,
        at: &Place,
        lane: usize,
    ) -> R<Played> {
        if let Of::Branches(list, _) = c.of {
            let mut b = Board::default();
            let mut need = vec![lane];
            need.extend(list[lane].sees.iter().map(|(j, _)| *j));
            if let After::Items { .. } = list[lane].after {
                need.extend(lane.checked_sub(1));
            }
            need.sort_unstable();
            for one in need {
                let told = c.told(one);
                if list[one].waits() {
                    b.held = vec![one];
                    let host = std::mem::replace(&mut self.host, race::nobody());
                    self.let_begin(&mut *host, c, at, &mut b);
                    self.host = host;
                    if told {
                        b.ready.clear();
                    }
                    // Left out, or it had not begun.
                    if b.ready.pop_front().is_none() && one != lane && !told {
                        continue;
                    }
                }
                // What was stopped made nothing, and is not begun again.
                if told {
                    if !b.ended.contains_key(&one) {
                        self.settle(c, at, &mut b, one, self.skew_ms);
                    }
                    continue;
                }
                let played = self.lane_alone(c, at, one, None);
                if one == lane {
                    return played;
                }
                // One that had not ended is none of what it read.
                if let Ok((_, _, made)) = played {
                    let clock = self.skew_ms;
                    let played = true;
                    b.ended.insert(
                        one,
                        Ended {
                            played,
                            made,
                            clock,
                        },
                    );
                }
            }
        }
        self.lane_alone(c, at, lane, None)
    }

    // ---- more items ----

    fn asks_at(&self, f: &For, at: &Place) -> Option<String> {
        let m = f.more.as_ref()?;
        Some(format!("{}.{}{}", at.addr, m.num, at.idx))
    }

    /// Those an earlier play of the run took in: they are items like the
    /// others.
    pub(super) fn grown_before(&mut self, c: &Contest<'_, 'a>, at: &Place) {
        let Of::Items(f, _) = c.of else { return };
        let Some(a) = self.asks_at(f, at) else {
            return;
        };
        let mut n = 0;
        while let Some(e) = self.journal.recorded(&a, "signal.received", n) {
            self.one_more(c, f, at, e["data"]["value"].clone());
            n += 1;
        }
    }

    fn one_more(&mut self, c: &Contest<'_, 'a>, f: &'a For, at: &Place, item: Value) -> usize {
        let count = {
            let mut all = c.all();
            all.push(Lane {
                steps: &f.steps,
                scope: HashMap::from([(f.var.clone(), item)]),
                starts: 0,
            });
            all.len()
        };
        let key = key_of(&[&c.seq.to_string(), &count.to_string()]);
        let d = json!({"seq": c.seq, "def": c.def, "over": f.var, "count": count});
        self.emit(&at.own(), at.path, "loop.grew", key, d);
        count - 1
    }

    /// How many it had been given when this play of it began.
    pub(super) fn taken_in(&self, c: &Contest, at: &Place) -> u32 {
        let Of::Items(f, _) = c.of else { return 0 };
        let Some(a) = self.asks_at(f, at) else {
            return 0;
        };
        let mut n = 0;
        while self.journal.recorded(&a, "signal.received", n).is_some() {
            n += 1;
        }
        n
    }

    /// Asks whether there is another item, while one is under way.
    pub(super) fn take_in(
        &self,
        host: &mut dyn Host,
        c: &Contest<'_, 'a>,
        at: &Place,
        b: &mut Board,
    ) {
        let Of::Items(f, _) = c.of else { return };
        let (Some(m), Some(a)) = (&f.more, self.asks_at(f, at)) else {
            return;
        };
        if c.count() == 0 {
            return;
        }
        // Each time where nothing else would say so: the last of them ends.
        let last = b.at_rest();
        if !last && b.asked.is_some_and(|t| t.elapsed() < EACH) {
            return;
        }
        b.asked = Some(Instant::now());
        match self.worker(&mut *host).closed(c, f, at, b) {
            Ok(false) => {}
            Ok(true) => return self.worker(&mut *host).takes_no_more(c, at),
            Err(Stop::Failed(why)) => {
                let lane = c.count();
                return self.worker(&mut *host).fails(c, at, b, lane, why);
            }
            Err(_) => return,
        }
        let mut w = self.worker(&mut *host);
        let p = format!("{}/{}{}", at.path, f.var, at.idx);
        loop {
            // (Written down once, however often it is looked for.)
            let again = b.awaits.replace(b.grown) == Some(b.grown);
            let wait = SigWait {
                signal: Some(&m.signal),
                bind: &f.var,
                cond: m.cond.as_ref(),
                within_ms: crate::ast::PARKED_MS as u64,
                for_text: crate::inbox::NO_END,
                def: m.def,
                follow: false,
                fresh: false,
                again,
            };
            match w.await_signal(&a, &p, b.grown, &wait) {
                Ok(Some((item, _))) => {
                    b.grown += 1;
                    let lane = w.one_more(c, f, at, item);
                    b.ready.push_back(lane);
                }
                Err(Stop::Failed(why)) => {
                    let lane = c.count();
                    w.fails(c, at, b, lane, why);
                    return;
                }
                _ => return,
            }
        }
    }

    /// Whether the loop takes no more items: `until` said so before, or says
    /// so of how things stand now.
    fn closed(&mut self, c: &Contest, f: &'a For, at: &Place, b: &mut Board) -> R<bool> {
        let Some(until) = f.more.as_ref().and_then(|m| m.until.as_ref()) else {
            return Ok(false);
        };
        let own = at.own();
        let seq = c.seq as u32;
        if self.journal.recorded(&own, "loop.closed", seq).is_some() {
            return Ok(true);
        }
        let (holds, src) = match until {
            MoreUntil::Once => {
                let Some((one, count)) = self.counter else {
                    return Ok(false);
                };
                (
                    self.has_enough(one, count, c, at, b)?,
                    format!("once {}", one.items_src()),
                )
            }
            MoreUntil::Holds(e, src) => {
                let fail = |m: String| Stop::Failed(format!("`until {src}`: {m}"));
                self.refresh_figures();
                for (full, n) in &self.notes_anew().map_err(fail)? {
                    let (set, name) = match full.split_once('.') {
                        Some((set, name)) => (Some(set), name),
                        None => (None, full.as_str()),
                    };
                    self.hold_note(set, name, n["value"].clone());
                }
                (self.ev(e)? == Value::Bool(true), src.clone())
            }
        };
        if holds {
            let d = json!({"seq": c.seq, "def": c.def, "over": f.var, "until": src, "count": c.count()});
            self.emit(&own, at.path, "loop.closed", seq, d);
        }
        Ok(holds)
    }

    /// Whether the condition of a `once` holds of these items, and of the
    /// notes and figures as they stand now.
    fn once_holds(&mut self, (cond, src): (&'a Expr, &str), name: &str, items: Value) -> R<bool> {
        let fail = |why: String| Stop::Failed(format!("`once {src}`: {why}"));
        self.scopes.push(HashMap::from([(name.to_string(), items)]));
        let holds = self.on_live_notes(|now| now.ev(cond));
        self.scopes.pop();
        match holds.map_err(fail)?.0 {
            Ok(v) => Ok(v == Value::Bool(true)),
            Err(Stop::Failed(why)) => Err(fail(why)),
            Err(other) => Err(other),
        }
    }

    /// Whether a condition reads notes or figures, besides the items.
    fn reads_live(&self, e: &Expr, items: &str) -> bool {
        let mut read = vec![];
        crate::expr::reads(e, &mut vec![items.to_string()], &mut read);
        let figure = |n: &String| {
            let team = self.file.team.iter();
            team.flat_map(|t| &t.metrics).any(|m| m.name == *n)
        };
        let seen = self.note_versions.lock().unwrap();
        let note = |n: &String| {
            let set = format!("{n}.");
            seen.keys().any(|k| k == n || k.starts_with(&set))
        };
        read.iter().any(|n| figure(n) || note(n))
    }

    /// Whether what `once` asks of this loop holds, of the items that came in.
    fn has_enough(
        &mut self,
        one: &'a Branch,
        count: usize,
        c: &Contest,
        at: &Place,
        b: &mut Board,
    ) -> R<bool> {
        let After::Items { n, src, name, when } = &one.after else {
            return Ok(false);
        };
        let own = at.own();
        // One that ended in an earlier play of the run counts once it is back.
        let on_record = self.journal.with(|j| {
            let its = |e: &&Value| e["addr"] == own.as_str() && e["data"]["seq"] == c.seq;
            j.of_kind("item.ended").filter(its).count()
        });
        let came: Vec<Vec<Value>> = {
            let all = self.tally();
            let tally = all.get(&(own.clone(), c.seq));
            let came = tally.into_iter().flat_map(|t| t.came.iter());
            let in_order = came.enumerate().take_while(|(i, (nth, _))| i == *nth);
            in_order.map(|(_, (_, (_, out)))| out.clone()).collect()
        };
        if came.len() < on_record && !b.at_rest() {
            return Err(Stop::Waiting);
        }
        if !when {
            return Ok(came.len() >= count);
        }
        let Some(name) = name else { return Ok(false) };
        let first = |n: usize| Value::Array(came[..n].iter().flatten().cloned().collect());
        while !b.such.1 && b.such.0 < came.len() {
            let so_far = first(b.such.0 + 1);
            b.such = (b.such.0 + 1, self.once_holds((n, src), name, so_far)?);
        }
        if !b.such.1 && b.such.0 > 0 && self.reads_live(n, name) {
            b.such.1 = self.once_holds((n, src), name, first(b.such.0))?;
        }
        Ok(b.such.1)
    }

    /// The loop is over: what it waited for is waited for no more.
    pub(super) fn takes_no_more(&mut self, c: &Contest, at: &Place) {
        let Of::Items(f, _) = c.of else { return };
        let (Some(m), Some(a)) = (&f.more, self.asks_at(f, at)) else {
            return;
        };
        let n = self.taken_in(c, at);
        if self.journal.recorded(&a, "signal.waiting", n).is_none() {
            return;
        }
        let p = format!("{}/{}{}", at.path, f.var, at.idx);
        let d = json!({"after": "", "round": n, "def": m.def, "over": true});
        self.emit(&a, &p, "signal.timeout", n, d);
    }
}
