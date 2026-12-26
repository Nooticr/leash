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

use super::race::{Board, Contest, Ended, Of, Place};
use super::*;
use crate::ast::{StopAt, StopStep};
use crate::host::Finish;
use std::sync::MutexGuard;

/// The branches of one `parallel`, as a `stop` inside it reaches them.
pub(super) struct Stops {
    pub seq: usize,
    /// Where the block is played, the places of its steps, and the names of
    /// its branches.
    at: String,
    shown: Value,
    names: Vec<Option<String>>,
    words: Vec<Finish>,
    stands: Mutex<Stands>,
}

#[derive(Default)]
struct Stands {
    /// Those that came to their end by themselves.
    ended: HashSet<usize>,
    told: HashSet<usize>,
}

impl Stops {
    /// Of a block that one of its branches may stop others of.
    pub(super) fn of(b: &Branches, at: String, shown: Value) -> Option<Arc<Stops>> {
        b.list.iter().any(|b| b.stopped).then(|| {
            Arc::new(Stops {
                seq: b.seq,
                at,
                shown,
                names: b.list.iter().map(|b| b.name.clone()).collect(),
                words: b.list.iter().map(|_| Finish::default()).collect(),
                stands: Mutex::default(),
            })
        })
    }

    fn stands(&self) -> MutexGuard<'_, Stands> {
        self.stands.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn told(&self, lane: usize) -> bool {
        self.stands().told.contains(&lane)
    }

    fn tell(&self, s: &mut Stands, lane: usize) {
        s.told.insert(lane);
        self.words[lane].stopped();
    }

    pub(super) fn halt(&self, lane: usize) -> crate::host::Halt {
        self.words[lane].halt()
    }
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// `stop news, size`.
    #[inline(never)]
    pub(super) fn stop_step(
        &mut self,
        s: &'a StopStep,
        addr: &str,
        path: &str,
        idx: &str,
    ) -> R<()> {
        let a = format!("{addr}.{}{idx}", s.num);
        for (name, to) in &s.names {
            let StopAt::Branch { seq, lane } = *to else {
                continue;
            };
            let key = key_of(&[&seq.to_string(), &lane.to_string()]);
            if self.journal.recorded(&a, "branch.stopped", key).is_some() {
                continue;
            }
            self.stop_here()?;
            let Some(of) = self.stops.iter().rev().find(|x| x.seq == seq).cloned() else {
                continue;
            };
            let mut stands = of.stands();
            let over = stands.ended.contains(&lane) || stands.told.contains(&lane);
            let count = of.names.len();
            let mut d = json!({"seq": seq, "def": s.def, "branch": lane, "of": count,
                "name": name, "at": of.at});
            if over {
                d["over"] = json!(true);
            } else {
                let others: Vec<usize> = (0..count).filter(|l| *l != lane).collect();
                d["left"] = json!({"at": of.shown, "but": others});
            }
            self.emit(&a, &format!("{path}/stop{idx}"), "branch.stopped", key, d);
            if !over {
                of.tell(&mut stands, lane);
            }
        }
        Ok(())
    }

    /// Those that an earlier play of the run stopped, and those that had
    /// ended in it: that one waits to be walked back does not make it one that
    /// is still under way.
    pub(super) fn stopped_before(&self, of: &Stops) {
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
    pub(super) fn ends(&mut self, c: &Contest, at: &Place, lane: usize) -> bool {
        let (Some(of), Of::Branches(list, _)) = (&c.stops, &c.of) else {
            return true;
        };
        let mut stands = of.stands();
        if stands.told.contains(&lane) {
            return false;
        }
        let key = key_of(&[&c.seq.to_string(), &lane.to_string()]);
        let own = at.own();
        if list[lane].stopped && self.journal.recorded(&own, "branch.ended", key).is_none() {
            let d = json!({"seq": c.seq, "def": list[lane].def, "branch": lane, "of": list.len(),
                "name": list[lane].name});
            self.emit(&own, at.path, "branch.ended", key, d);
        }
        stands.ended.insert(lane);
        true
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
