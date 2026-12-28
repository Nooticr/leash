//! What is left behind when a `race` has been won, when a loop has the `first
//! N` it was asked for, or when a branch or an item has left the workflow: the places of those that lost; and what an item
//! or a workflow inside the run had begun when it failed, and the run went on without it. A question put
//! there is withdrawn, a wait begun there wakes nobody, a step not played
//! there is not owed. Whoever reads a journal (`status`, the audit, the
//! server that wakes a run) asks here, so that all of them read it alike.

use crate::ast::Step;
use crate::journal::Journal;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// The steps of the lanes of one race, by address: `{addr}.{num}{idx}[` for
/// each step, before the number of the lane.
#[derive(Debug, Clone, Default)]
pub struct Places(Vec<String>);

impl Places {
    /// Of lanes that play `steps`, each at `{idx}[lane]` of `addr`.
    pub fn of<'s>(lanes: impl IntoIterator<Item = &'s [Step]>, addr: &str, idx: &str) -> Places {
        fn nums(steps: &[Step], out: &mut Vec<usize>) {
            for s in steps {
                out.extend(s.num());
                // Where a loop asks for its next item (`and each signal`).
                if let Step::For(f) = s {
                    out.extend(f.more.as_ref().map(|m| m.num));
                }
                s.blocks().into_iter().for_each(|b| nums(b, out));
            }
        }
        let mut all = vec![];
        lanes.into_iter().for_each(|l| nums(l, &mut all));
        all.sort_unstable();
        all.dedup();
        Places(
            all.into_iter()
                .map(|n| format!("{addr}.{n}{idx}["))
                .collect(),
        )
    }

    /// These steps themselves, played at `{idx}` of `addr`, and all that is
    /// under them: `{addr}.{num}{idx}`.
    pub fn under(steps: &[Step], addr: &str, idx: &str) -> Places {
        let mut all = Places::of([steps], addr, idx);
        all.0.iter_mut().for_each(|p| {
            p.pop();
        });
        all
    }

    /// One step, by its own address, and all that is under it.
    pub fn at(addr: &str) -> Places {
        Places(vec![addr.to_string()])
    }

    pub fn has(&self, addr: &str) -> bool {
        self.0.iter().any(|p| is_under(p, addr))
    }

    /// The lane whose step this address is, or is under.
    pub fn lane(&self, addr: &str) -> Option<usize> {
        self.0.iter().find_map(|p| lane_after(p, addr))
    }

    pub fn shown(&self) -> Value {
        json!(self.0)
    }

    /// What the addresses of their steps begin with.
    pub fn begin(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

/// `1.4` and `1.4[2]`, `1.4.1`, `1.4#retry1`; not `1.40`.
fn is_under(place: &str, addr: &str) -> bool {
    let rest = addr.strip_prefix(place);
    rest.is_some_and(|r| r.is_empty() || r.starts_with(['.', '[', '#']))
}

/// `1.4[` and `1.4[2].1[0]`: lane 2.
fn lane_after(place: &str, addr: &str) -> Option<usize> {
    let (n, rest) = addr.strip_prefix(place)?.split_once(']')?;
    (rest.is_empty() || rest.starts_with(['.', '[', '#']))
        .then(|| n.parse().ok())
        .flatten()
}

/// Every place of a run that was left behind: by what the addresses of its
/// steps begin with, and for each time, the lanes that were kept.
#[derive(Debug, Default, Clone)]
pub struct Behind {
    lanes: HashMap<String, Vec<Lanes>>,
    /// The workflows inside the run that failed, where it went on.
    over: HashSet<String>,
}

/// Which lanes of a place were left.
#[derive(Debug, Clone)]
enum Lanes {
    But(HashSet<usize>),
    Only(HashSet<usize>),
}

impl Lanes {
    fn left(&self, lane: usize) -> bool {
        match self {
            Lanes::But(kept) => !kept.contains(&lane),
            Lanes::Only(left) => left.contains(&lane),
        }
    }
}

/// The lines that leave places behind.
const LEAVE: [&str; 7] = [
    "race.won",
    "race.failed",
    "loop.enough",
    "block.left",
    "branch.stopped",
    "item.failed",
    "way.failed",
];

impl Behind {
    pub fn of<'e>(events: impl IntoIterator<Item = &'e Value>) -> Behind {
        let mut all = Behind::default();
        events.into_iter().for_each(|e| all.add(e));
        all
    }

    /// One more line of the run.
    pub fn add(&mut self, e: &Value) {
        let kind = e["kind"].as_str().unwrap_or("");
        let addr = e["addr"].as_str().unwrap_or("");
        // One inside the run: what it was in the middle of is over with it.
        // (With the whole run, everything is.)
        if kind == "workflow.failed" && addr.contains('.') {
            self.over.insert(addr.to_string());
        }
        if !LEAVE.contains(&kind) {
            return;
        }
        let left = &e["data"]["left"];
        let lanes = |k: &str| -> HashSet<usize> {
            let all = left[k].as_array().into_iter().flatten();
            all.filter_map(|n| n.as_u64().map(|n| n as usize)).collect()
        };
        let these = match left["only"].is_array() {
            true => Lanes::Only(lanes("only")),
            false => Lanes::But(lanes("but")),
        };
        let at = left["at"].as_array().into_iter().flatten();
        for p in at.filter_map(Value::as_str) {
            let all = self.lanes.entry(p.to_string()).or_default();
            all.push(these.clone());
        }
    }

    pub fn has(&self, addr: &str) -> bool {
        let in_a_lane = || {
            addr.match_indices('[').any(|(i, _)| {
                let place = &addr[..=i];
                let all = self.lanes.get(place).into_iter().flatten();
                let lane = lane_after(place, addr);
                lane.is_some_and(|l| all.into_iter().any(|these| these.left(l)))
            })
        };
        let within = || {
            let ends = addr.match_indices(['.', '[', '#']);
            ends.into_iter()
                .any(|(i, _)| self.over.contains(&addr[..i]))
        };
        !self.lanes.is_empty() && in_a_lane() || !self.over.is_empty() && within()
    }

    /// The same, of the address an event was written at.
    pub fn holds(&self, event: &Value) -> bool {
        self.has(event["addr"].as_str().unwrap_or(""))
    }
}

/// Whether a call that does something is on its way in a test (`tool pay
/// takes 5m`), sent from one of these places.
pub fn still_out(j: &Journal, of: impl Fn(&str) -> bool) -> bool {
    out_until(j, of).is_some()
}

/// When the last of them is answered.
pub fn out_until(j: &Journal, of: impl Fn(&str) -> bool) -> Option<u64> {
    let answers = |e: &&Value| e["data"]["why"] == "answer";
    let over = |at: &str| {
        let mut its = j.placed(at).map(|(_, e)| e);
        its.any(|e| e["kind"] == "wait.done" && answers(&e))
    };
    j.of_kind("wait.started")
        .filter(answers)
        .filter(|e| e["data"]["call"]["acts"] == true)
        .filter(|e| {
            let at = e["addr"].as_str().unwrap_or("");
            of(at) && !over(at)
        })
        .filter_map(|e| e["data"]["until"].as_u64())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_read_whole() {
        let won =
            json!({"kind": "race.won", "data": {"left": {"at": ["1.4[", "1.5["], "but": [1]}}});
        let b = Behind::of(&[won]);
        for lost in ["1.4[0]", "1.4[0].2", "1.4[0][3]", "1.5[10].1#retry1"] {
            assert!(b.has(lost), "{lost}");
        }
        for kept in [
            "1.4[1]", "1.4[1].2", "1.4", "1.40[0]", "1.6[0]", "2.4[0]", "1.4[x]",
        ] {
            assert!(!b.has(kept), "{kept}");
        }
        assert!(!Behind::default().has("1.4[0]"));
    }
}
