//! What is left behind when a `race` has been won, when a loop has the `first
//! N` it was asked for, or when a branch or an item has left the workflow: the places of those that lost. A question put
//! there is withdrawn, a wait begun there wakes nobody, a step not played
//! there is not owed. Whoever reads a journal (`status`, the audit, the
//! server that wakes a run) asks here, so that all of them read it alike.

use crate::ast::Step;
use serde_json::{json, Value};
use std::collections::HashSet;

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

/// Every place of a run that was left behind.
#[derive(Debug, Default)]
pub struct Behind(Vec<(Places, HashSet<usize>)>);

impl Behind {
    pub fn of<'e>(events: impl IntoIterator<Item = &'e Value>) -> Behind {
        Behind(
            events
                .into_iter()
                .filter(|e| {
                    matches!(
                        e["kind"].as_str(),
                        Some(
                            "race.won"
                                | "race.failed"
                                | "loop.enough"
                                | "block.left"
                                | "branch.stopped"
                        )
                    )
                })
                .map(|e| {
                    let left = &e["data"]["left"];
                    let at = left["at"].as_array().into_iter().flatten();
                    let kept = left["but"].as_array().into_iter().flatten();
                    (
                        Places(at.filter_map(|p| p.as_str().map(String::from)).collect()),
                        kept.filter_map(|n| n.as_u64().map(|n| n as usize))
                            .collect(),
                    )
                })
                .collect(),
        )
    }

    pub fn has(&self, addr: &str) -> bool {
        self.0
            .iter()
            .any(|(p, kept)| p.lane(addr).is_some_and(|l| !kept.contains(&l)))
    }

    /// The same, of the address an event was written at.
    pub fn holds(&self, event: &Value) -> bool {
        !self.0.is_empty() && self.has(event["addr"].as_str().unwrap_or(""))
    }
}

/// Whether a call that does something is on its way in a test (`tool pay
/// takes 5m`), sent from one of these places.
pub fn still_out(events: &[Value], of: impl Fn(&str) -> bool) -> bool {
    out_until(events, of).is_some()
}

/// When the last of them is answered.
pub fn out_until(events: &[Value], of: impl Fn(&str) -> bool) -> Option<u64> {
    let answers = |kind: &'static str| {
        let all = events.iter().filter(move |e| e["kind"] == kind);
        all.filter(|e| e["data"]["why"] == "answer")
    };
    let over: HashSet<&str> = answers("wait.done")
        .filter_map(|e| e["addr"].as_str())
        .collect();
    answers("wait.started")
        .filter(|e| e["data"]["call"]["acts"] == true)
        .filter(|e| {
            let at = e["addr"].as_str().unwrap_or("");
            !over.contains(at) && of(at)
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
