//! `stop news, size`: branches of a `parallel` around the step that go no
//! further, while the others go on (`branches.rs`).
//!
//! That a branch is stopped is decided once, by whoever says it first, and
//! written down (`branch.stopped`) before the branch hears of it; one that
//! had ended by then (`branch.ended`) stands as it is. It is
//! then wound up as a way that lost its race is: it does nothing new, a
//! workflow under way in it plays its `on cancel`, the locks it holds are
//! let go of, a question it put to a person is withdrawn, and a call that
//! does something, once sent, is waited for. `branch.settled` says that it
//! has ended. What it would have made is `none`.
//!
//! `and watch while news, size { ... }` is stopped in the same way once all of
//! those have ended.
//!
//! A `stop` may also name a step, or a branch, somewhere inside another
//! branch, inside another way of a `race`, or in the other items of a loop
//! side by side. Each time such a place is played it is a block of its own
//! (`Branches::lone`), which says so to the blocks around it. What was said is
//! written down first (`stop.said`); then every one of them that is under way
//! is told, and writes that it was stopped. One that begins later finds it
//! said, and is over before it began, until the block that holds both has
//! ended.

use super::race::{list, Board, Contest, Ended, Of, Place};
use super::*;
use crate::ast::{Deep, StopAt, StopStep};
use crate::host::Finish;
use std::sync::MutexGuard;

/// The branches of one `parallel`, as a `stop` inside it reaches them; or the
/// ways of a `race`, or the items of a loop, for what is inside them.
pub(super) struct Stops {
    pub seq: usize,
    /// They are the items of a loop: what a `stop` in one of them says is of
    /// all the others.
    items: bool,
    /// Where the block is played, the places of its steps, and the names of
    /// its branches.
    at: String,
    shown: Value,
    names: Vec<Option<String>>,
    words: Vec<Finish>,
    stands: Mutex<Stands>,
    /// The workflow it is played in, by its address, and its own path.
    wf: String,
    path: String,
    /// The fingerprints of the heads of its branches.
    defs: Vec<u32>,
    deep: Mutex<Under>,
    /// Held by whoever says a `stop`, of the block furthest out: they are said
    /// one after the other, and one that was stopped by then says none.
    saying: Mutex<()>,
}

/// Who said it: the item of the loop it stands in, and the step.
type Said = (Option<usize>, String);

/// What the `stop`s in one branch say of what is inside the others.
#[derive(Default)]
struct Under {
    /// The blocks in it now that a `stop` may reach.
    going: Vec<Arc<Stops>>,
    /// Of which block which branch, by which step, and in which item of the
    /// loop that one stands: its own goes on.
    said: HashMap<(usize, usize), Vec<Said>>,
    /// The branches that hold one, to be looked at again.
    look: HashSet<usize>,
    /// The items that said one: all the others hold it, those begun by now.
    from: Vec<usize>,
}

impl Under {
    fn say(&mut self, what: (usize, usize), from: Option<usize>, by: &str) {
        let all = self.said.entry(what).or_default();
        if !all.iter().any(|(_, x)| x == by) {
            all.push((from, by.to_string()));
        }
    }

    /// By which step this branch is meant, in the item it is played in.
    fn means(&self, seq: usize, lane: usize, item: Option<usize>) -> Option<&str> {
        let all = self.said.get(&(seq, lane))?;
        let other = |from: &Option<usize>| from.is_none() || *from != item;
        all.iter()
            .find(|(f, _)| other(f))
            .map(|(_, by)| by.as_str())
    }
}

#[derive(Default)]
struct Stands {
    /// Those that came to their end by themselves.
    ended: HashSet<usize>,
    told: HashSet<usize>,
}

impl Stops {
    /// Of a block that one of its branches may stop others of.
    pub(super) fn of(
        b: &Branches,
        (wf, path): (&str, &str),
        at: String,
        shown: Value,
    ) -> Option<Arc<Stops>> {
        (b.deep || b.list.iter().any(|b| b.stopped)).then(|| {
            Arc::new(Stops {
                shown,
                names: b.list.iter().map(|b| b.name.clone()).collect(),
                words: b.list.iter().map(|_| Finish::default()).collect(),
                defs: b.list.iter().map(|b| b.def).collect(),
                ..Stops::around(b.seq, (wf, path), at, false)
            })
        })
    }

    /// Of a block of which only what is inside is ever stopped: the ways of a
    /// `race`, the items of a loop.
    pub(super) fn around(seq: usize, (wf, path): (&str, &str), at: String, items: bool) -> Stops {
        Stops {
            seq,
            items,
            at,
            shown: Value::Null,
            names: vec![],
            words: vec![],
            stands: Mutex::default(),
            wf: wf.to_string(),
            path: path.to_string(),
            defs: vec![],
            deep: Mutex::default(),
            saying: Mutex::default(),
        }
    }

    /// In which item of this loop something is played.
    fn item_of(&self, at: &str) -> Option<usize> {
        let rest = at.strip_prefix(&self.at).filter(|_| self.items)?;
        rest.strip_prefix('[')?.split(']').next()?.parse().ok()
    }

    fn stands(&self) -> MutexGuard<'_, Stands> {
        self.stands.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn under(&self) -> MutexGuard<'_, Under> {
        self.deep.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The line that says that a branch is stopped.
    fn left(&self, lane: usize, def: u32) -> Value {
        let count = self.names.len();
        let others: Vec<usize> = (0..count).filter(|l| *l != lane).collect();
        json!({"seq": self.seq, "def": def, "branch": lane, "of": count,
            "name": self.names[lane], "at": self.at,
            "left": {"at": self.shown, "but": others}})
    }

    pub(super) fn told(&self, lane: usize) -> bool {
        self.stands().told.contains(&lane)
    }

    fn tell(&self, s: &mut Stands, lane: usize) {
        s.told.insert(lane);
        self.words[lane].stopped();
    }

    pub(super) fn halt(&self, lane: usize) -> crate::host::Halt {
        self.words.get(lane).map(Finish::halt).unwrap_or_default()
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// `stop news, size`: one decision, whatever it names. All of it is written
    /// and told with the blocks in hand, so that none goes on, by the end of
    /// another, to what is meant as well; and what is still to be written is
    /// said on each line (`then`), for a run cut short in between.
    #[inline(never)]
    pub(super) fn stop_step(
        &mut self,
        s: &'a StopStep,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<()> {
        let a = format!("{addr}.{}{idx}", s.num);
        let p = format!("{path}/stop{idx}");
        let here = format!("{addr}{idx}");
        let block = |seq: usize| self.stops.iter().rev().find(|x| x.seq == seq).cloned();
        let mut deep: Vec<(Arc<Stops>, &[Deep])> = vec![];
        let mut near: Vec<(Arc<Stops>, usize)> = vec![];
        for (_, to) in &s.names {
            match to {
                StopAt::Deep { seq, of } => deep.extend(block(*seq).map(|b| (b, of.as_slice()))),
                StopAt::Branch { seq, lane } => {
                    let key = key_of(&[&seq.to_string(), &lane.to_string()]);
                    if self.journal.recorded(&a, "branch.stopped", key).is_none() {
                        near.extend(block(*seq).map(|b| (b, *lane)));
                    }
                }
                _ => {}
            }
        }
        if self.journal.recorded(&a, "stop.said", 0).is_some() {
            deep.clear();
        }
        if deep.is_empty() && near.is_empty() {
            return Ok(());
        }
        self.stop_here()?;
        let orders = self.orders.clone();
        let _whole = crate::orders::meanwhile(orders.as_deref());
        let outer = self.stops.first().cloned();
        let _saying = (outer.as_ref()).map(|o| o.saying.lock().unwrap_or_else(|e| e.into_inner()));
        // Two branches that stop each other: the first that says it goes on.
        self.stop_here()?;
        // Whoever holds more than one has them from the outside in, and what
        // is under a block before how its branches stand.
        let mut blocks: Vec<Arc<Stops>> = deep.iter().map(|(b, _)| b.clone()).collect();
        blocks.sort_by_key(|b| (b.at.len(), b.seq));
        blocks.dedup_by(|a, b| Arc::ptr_eq(a, b));
        let mut unders: Vec<_> = blocks.iter().map(|b| b.under()).collect();
        let mut own: Vec<Arc<Stops>> = near.iter().map(|(b, _)| b.clone()).collect();
        own.sort_by_key(|b| (b.at.len(), b.seq));
        own.dedup_by(|a, b| Arc::ptr_eq(a, b));
        let mut stands: Vec<_> = own.iter().map(|b| b.stands()).collect();
        let place =
            |of: &Arc<Stops>, all: &[Arc<Stops>]| all.iter().position(|b| Arc::ptr_eq(b, of));
        // Those that had ended by then stand as they are.
        let mut then: Vec<(usize, usize)> = vec![];
        let mut over: Vec<(usize, usize)> = vec![];
        for (of, lane) in &near {
            let i = place(of, &own).unwrap_or(0);
            match stands[i].ended.contains(lane) || stands[i].told.contains(lane) {
                true => over.push((i, *lane)),
                false => then.push((i, *lane)),
            }
        }
        let rest = |then: &[(usize, usize)]| -> Value {
            let one = |(i, l): &(usize, usize)| json!([own[*i].at, own[*i].seq, l]);
            then.iter().map(one).collect()
        };
        if !deep.is_empty() {
            let names: Vec<&str> = (s.names.iter())
                .filter(|(_, to)| matches!(to, StopAt::Deep { .. }))
                .map(|(n, _)| n.as_str())
                .collect();
            let places: Vec<Value> = (deep.iter())
                .flat_map(|(b, of)| {
                    // Of a loop, the item it is said in.
                    let from = b.item_of(&here);
                    let one = move |d: &Deep| {
                        let within = from.unwrap_or(d.within);
                        json!([b.at, b.seq, within, d.seq, d.lane])
                    };
                    of.iter().map(one)
                })
                .collect();
            let mut d = json!({"names": names, "def": s.def, "of": places});
            if !then.is_empty() {
                d["then"] = rest(&then);
            }
            self.emit(&a, &p, "stop.said", 0, d);
        }
        for (i, lane) in over {
            let of = &own[i];
            let key = key_of(&[&of.seq.to_string(), &lane.to_string()]);
            let d = json!({"seq": of.seq, "def": s.def, "branch": lane, "of": of.names.len(),
                "name": of.names[lane], "at": of.at, "over": true});
            self.emit(&a, &p, "branch.stopped", key, d);
        }
        for (n, (i, lane)) in then.iter().enumerate() {
            let mut d = own[*i].left(*lane, s.def);
            if n + 1 < then.len() {
                d["then"] = rest(&then[n + 1..]);
            }
            let key = key_of(&[&own[*i].seq.to_string(), &lane.to_string()]);
            self.emit(&a, &p, "branch.stopped", key, d);
        }
        // It is all written: now they are told.
        for (of, places) in &deep {
            let under = &mut unders[place(of, &blocks).unwrap_or(0)];
            let from = of.item_of(&here);
            under.from.extend(from);
            for one in *places {
                if from.is_none() {
                    under.look.insert(one.within);
                }
                under.say((one.seq, one.lane), from, &a);
            }
        }
        for (i, lane) in then {
            own[i].tell(&mut stands[i], lane);
        }
        drop(stands);
        for (under, around) in unders.iter().zip(&blocks) {
            for block in &under.going {
                let item = around.item_of(&block.at);
                for lane in 0..block.names.len() {
                    if under.means(block.seq, lane, item).is_some() {
                        self.tell_deep(block, lane, &a);
                    }
                }
            }
        }
        Ok(())
    }

    /// Tells a branch of a block that a `stop` outside of it means it.
    fn tell_deep(&mut self, of: &Stops, lane: usize, by: &str) {
        let mut stands = of.stands();
        if stands.ended.contains(&lane) || stands.told.contains(&lane) {
            return;
        }
        let key = key_of(&[&of.seq.to_string(), &lane.to_string()]);
        let mut d = of.left(lane, of.defs[lane]);
        d["by"] = json!(by);
        self.emit(&of.at, &of.path, "branch.stopped", key, d);
        of.tell(&mut stands, lane);
    }

    /// A block that a `stop` may reach begins, or is played again: the blocks
    /// around it in its workflow know of it, and it hears what was said.
    pub(super) fn within_reach(&mut self, of: &Arc<Stops>) {
        let orders = self.orders.clone();
        let _whole = crate::orders::meanwhile(orders.as_deref());
        for around in self.stops.clone().iter().filter(|x| x.wf == of.wf) {
            let mut under = around.under();
            under.going.push(of.clone());
            let item = around.item_of(&of.at);
            for lane in 0..of.names.len() {
                if let Some(by) = under.means(of.seq, lane, item) {
                    self.tell_deep(of, lane, by);
                }
            }
        }
    }

    pub(super) fn out_of_reach(&self, of: &Arc<Stops>) {
        for around in self.stops.iter().filter(|x| x.wf == of.wf) {
            around.under().going.retain(|x| !Arc::ptr_eq(x, of));
        }
    }

    /// Those that an earlier play of the run stopped, and those that had
    /// ended in it: that one waits to be walked back does not make it one that
    /// is still under way.
    pub(super) fn stopped_before(&mut self, of: &Stops) {
        self.write_the_rest(of);
        let lanes = |kind: &str, at: &dyn Fn(&Value) -> bool| -> Vec<usize> {
            self.journal.with(|j| {
                j.of_kind(kind)
                    .filter(|e| at(e) && e["data"]["seq"] == of.seq && e["data"]["over"] != true)
                    .filter_map(|e| e["data"]["branch"].as_u64().map(|l| l as usize))
                    .filter(|l| *l < of.names.len())
                    .collect()
            })
        };
        let told = lanes("branch.stopped", &|e| e["data"]["at"] == of.at);
        let mut stands = of.stands();
        (stands.ended).extend(lanes("branch.ended", &|e| e["addr"] == of.at));
        told.into_iter().for_each(|l| of.tell(&mut stands, l));
        drop(stands);
        let mut under = of.under();
        self.journal.with(|j| {
            for e in j.of_kind("stop.said") {
                let by = e["addr"].as_str().unwrap_or("");
                let its = |one: &&Value| one[0] == of.at && one[1] == of.seq;
                for one in list(&e["data"]["of"]).filter(its) {
                    let n = |i: usize| one[i].as_u64().unwrap_or(0) as usize;
                    let from = of.items.then_some(n(2));
                    match from {
                        Some(item) => under.from.push(item),
                        None => _ = under.look.insert(n(2)),
                    }
                    under.say((n(3), n(4)), from, by);
                }
            }
        });
    }

    /// What a `stop` had still to write of this block when the run was cut
    /// short: it was decided with the rest.
    fn write_the_rest(&mut self, of: &Stops) {
        let owed: Vec<(String, String, u32, usize)> = self.journal.with(|j| {
            let mut out = vec![];
            for e in j.of_kind("stop.said").chain(j.of_kind("branch.stopped")) {
                let its = |one: &&Value| one[0] == of.at && one[1] == of.seq;
                for one in list(&e["data"]["then"]).filter(its) {
                    let text = |k: &str| e[k].as_str().unwrap_or("").to_string();
                    let def = e["data"]["def"].as_u64().unwrap_or(0) as u32;
                    let lane = one[2].as_u64().unwrap_or(0) as usize;
                    out.push((text("addr"), text("path"), def, lane));
                }
            }
            out
        });
        for (a, p, def, lane) in owed {
            let key = key_of(&[&of.seq.to_string(), &lane.to_string()]);
            let had = self.journal.recorded(&a, "branch.stopped", key).is_some();
            if lane < of.names.len() && !had {
                self.emit(&a, &p, "branch.stopped", key, of.left(lane, def));
            }
        }
    }

    fn settled(&self, c: &Contest, at: &Place, lane: usize) -> bool {
        let key = key_of(&[&c.seq.to_string(), &lane.to_string()]);
        let kind = "branch.settled";
        self.journal.recorded(&at.own(), kind, key).is_some()
    }

    /// `and watch while news, size { ... }`: all of them have ended, and it
    /// goes no further. One that stopped any of them itself had its reason,
    /// and is let come to its end.
    fn has_nothing_to_watch(&mut self, c: &Contest, at: &Place, b: &Board) {
        let (Some(of), Of::Branches(list, _)) = (&c.stops, &c.of) else {
            return;
        };
        for (lane, one) in list.iter().enumerate() {
            let over = one.during.iter().all(|j| b.ended.contains_key(j));
            if one.during.is_empty() || !over || b.ended.contains_key(&lane) {
                continue;
            }
            let mut stands = of.stands();
            if stands.ended.contains(&lane) || stands.told.contains(&lane) {
                continue;
            }
            let stopped_one = self.journal.with(|j| {
                j.of_kind("branch.stopped").any(|e| {
                    let d = &e["data"];
                    let its = d["at"] == of.at && d["seq"] == of.seq && d["over"] != true;
                    its && one.during.iter().any(|j| d["branch"] == *j)
                        && at.of(lane, e["addr"].as_str().unwrap_or(""))
                })
            });
            if stopped_one {
                continue;
            }
            let others: Vec<usize> = (0..list.len()).filter(|l| *l != lane).collect();
            let key = key_of(&[&of.seq.to_string(), &lane.to_string()]);
            let d = json!({"seq": of.seq, "def": one.def, "branch": lane, "of": list.len(),
                "name": one.name, "at": of.at, "while": one.during,
                "left": {"at": of.shown, "but": others}});
            self.emit(&at.own(), at.path, "branch.stopped", key, d);
            of.tell(&mut stands, lane);
        }
    }

    /// The branches that were stopped: one that waits is played once more, to
    /// be wound up. One whose turn has not come stays where it is
    /// (`let_begin`): those after it wait for what it waited for.
    pub(super) fn take_stopped(
        &self,
        host: &mut dyn Host,
        c: &Contest<'_, 'a>,
        at: &Place,
        b: &mut Board,
    ) {
        let Some(of) = &c.stops else { return };
        self.worker(&mut *host).has_nothing_to_watch(c, at, b);
        // One that waits, and has in it what a `stop` spoke of, is played once
        // more: what was stopped there is wound up, and it goes on after it.
        let mut under = of.under();
        for item in std::mem::take(&mut under.from) {
            let others = b.begun.iter().copied().filter(|l| *l != item);
            under.look.extend(others);
        }
        under.look.retain(|lane| {
            let at = b.waiting.iter().position(|w| w.0 == *lane);
            if let Some(i) = at {
                b.waiting.remove(i);
                b.ready.push_front(*lane);
            }
            at.is_none()
        });
        drop(under);
        let told: Vec<usize> = of.stands().told.iter().copied().collect();
        for lane in told {
            if b.ended.contains_key(&lane) || b.under_way.contains(&lane) || b.out.contains(&lane) {
                continue;
            }
            if b.held.contains(&lane) {
                continue;
            }
            if self.settled(c, at, lane) || !b.begun.contains(&lane) {
                b.ready.retain(|l| *l != lane);
                b.waiting.retain(|w| w.0 != lane);
                self.worker(&mut *host).settle(c, at, b, lane, self.skew_ms);
            } else if let Some(i) = b.waiting.iter().position(|w| w.0 == lane) {
                b.waiting.remove(i);
                b.ready.push_front(lane);
            }
        }
    }

    /// A branch has come to its end. Of one that may be stopped it is written
    /// down, before anybody goes by it: whether it had not been stopped.
    pub(super) fn ends(&mut self, c: &Contest, lane: usize) -> bool {
        let (Some(of), Of::Branches(list, _)) = (&c.stops, &c.of) else {
            return true;
        };
        self.ended(of, lane, list[lane].stopped)
    }

    fn ended(&mut self, of: &Stops, lane: usize, write: bool) -> bool {
        let mut stands = of.stands();
        if stands.told.contains(&lane) {
            return false;
        }
        let key = key_of(&[&of.seq.to_string(), &lane.to_string()]);
        if write && self.journal.recorded(&of.at, "branch.ended", key).is_none() {
            let d = json!({"seq": of.seq, "def": of.defs[lane], "branch": lane,
                "of": of.names.len(), "name": of.names[lane]});
            self.emit(&of.at, &of.path, "branch.ended", key, d);
        }
        stands.ended.insert(lane);
        true
    }

    /// The last step of a branch that may be stopped is a workflow: it ends
    /// with it, or was stopped before and has yet to put right what it did.
    pub(super) fn closed_by(&mut self, c: &Contest<'_, 'a>, at: &Place, lane: usize, idx: &str) {
        let (Some(of), Of::Branches(list, _)) = (&c.stops, &c.of) else {
            return;
        };
        let ends = crate::ast::ends_with(&list[lane].steps);
        if list[lane].stopped && !ends.is_empty() {
            let its = |num| format!("{}.{num}{idx}", at.addr);
            self.closes = Some((ends.into_iter().map(its).collect(), of.clone(), lane));
        }
    }

    /// A workflow has come to its end. Whether it stands: where it is the end
    /// of a branch, that one had not been stopped.
    pub(super) fn closes_branch(&mut self, addr: &str) -> bool {
        match self
            .closes
            .clone()
            .filter(|(its, ..)| its.iter().any(|a| a == addr))
        {
            Some((_, of, lane)) => self.ended(&of, lane, true),
            None => true,
        }
    }

    /// A branch whose turn would come now, had it not been stopped: it is over
    /// before it began. (One that had begun in an earlier play of the run, and
    /// is still to be wound up, is played for that.)
    pub(super) fn over_unplayed(&self, c: &Contest, at: &Place, lane: usize) -> bool {
        let key = key_of(&[&c.seq.to_string(), &lane.to_string()]);
        let begun = || {
            self.journal
                .recorded(&at.own(), "branch.begun", key)
                .is_some()
        };
        c.told(lane) && (self.settled(c, at, lane) || !begun())
    }

    /// A branch that was stopped has ended.
    pub(super) fn settle(
        &mut self,
        c: &Contest,
        at: &Place,
        b: &mut Board,
        lane: usize,
        clock: u64,
    ) {
        if !self.settled(c, at, lane) {
            let Of::Branches(list, _) = c.of else { return };
            let key = key_of(&[&c.seq.to_string(), &lane.to_string()]);
            let mut d = json!({"seq": c.seq, "def": list[lane].def, "branch": lane,
                "of": list.len(), "name": list[lane].name});
            let back = self.only_heard(at, [lane]);
            if !back.is_empty() {
                d["back"] = json!(back);
            }
            self.emit(&at.own(), at.path, "branch.settled", key, d);
        }
        b.out.remove(&lane);
        let ended = Ended {
            played: false,
            made: HashMap::new(),
            clock,
        };
        b.ended.insert(lane, ended);
    }
}
