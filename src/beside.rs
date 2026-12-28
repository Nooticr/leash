//! What was done beside the step a run goes back to: the other branches of a
//! `parallel` around it, and the other items of a `for` whose items are played
//! side by side. None of them reads what the step makes, so what they have
//! done stands: it is not asked of a model, a tool or a person again.
//!
//! Left to be played again: a branch that waits for the one the step is in
//! (`after`), one that another may stop, or a step in it, the ways of a race, the items of a
//! loop that ends early (`first`); what had failed, from the step that did;
//! and all of it where what a branch had done was undone, or where it had
//! taken an item from a queue that is the queue's again.

use crate::ast::{Branches, File, Step};
use crate::race::Places;
use serde_json::Value;
use std::collections::HashSet;

fn kind(e: &Value) -> &str {
    e["kind"].as_str().unwrap_or("")
}
fn addr(e: &Value) -> &str {
    e["addr"].as_str().unwrap_or("")
}

/// The branch the step is in, and one beside it.
struct Lane {
    own: Within,
    other: Within,
}

/// The steps of a branch, or of one item of a loop.
enum Within {
    Steps(Places),
    Item(Places, usize),
    /// Every item but this one.
    Items(Places, usize),
}

impl Within {
    fn has(&self, a: &str) -> bool {
        match self {
            Within::Steps(p) => p.has(a),
            Within::Item(p, i) => p.lane(a) == Some(*i),
            Within::Items(p, i) => p.lane(a).is_some_and(|n| n != *i),
        }
    }
}

/// Whether the step of this number stands in these, however deep.
fn holds(steps: &[Step], num: usize) -> bool {
    let its = |s: &Step| s.num() == Some(num) || s.blocks().into_iter().any(|b| holds(b, num));
    steps.iter().any(its)
}

/// The branches that begin once this one has ended, or once one of those has.
fn after(b: &Branches, lane: usize) -> HashSet<usize> {
    let mut all = HashSet::from([lane]);
    loop {
        let more: Vec<usize> = (b.list.iter().enumerate())
            .filter(|(i, one)| !all.contains(i) && all.iter().any(|w| one.waits_for(*i, *w)))
            .map(|(i, _)| i)
            .collect();
        if more.is_empty() {
            return all;
        }
        all.extend(more);
    }
}

/// The branches beside the step of this number, in the steps of the workflow
/// at `base`, whose round is `rounds` (`[2][0]`).
fn lanes(steps: &[Step], num: usize, base: &str, rounds: &[usize], deep: usize) -> Vec<Lane> {
    let Some(s) = steps.iter().find(|s| holds(std::slice::from_ref(s), num)) else {
        return vec![];
    };
    let idx: String = rounds[..deep.min(rounds.len())]
        .iter()
        .map(|r| format!("[{r}]"))
        .collect();
    let of = |list: &[Step]| Within::Steps(Places::under(list, base, &idx));
    let mut out = vec![];
    match s {
        Step::Parallel(list, _) => {
            let own = |s: &&Step| holds(std::slice::from_ref(*s), num);
            let its: Vec<&Step> = list.iter().filter(own).collect();
            for other in list.iter().filter(|s| !own(s)) {
                out.extend(its.first().map(|its| Lane {
                    own: of(std::slice::from_ref(*its)),
                    other: of(std::slice::from_ref(other)),
                }));
            }
        }
        // One of them ends steps in others: nothing in it stands by itself.
        Step::Branches(b) if b.deep => return vec![],
        Step::For(f) if f.deep => return vec![],
        Step::Branches(b) => {
            let its = b.list.iter().position(|one| holds(&one.steps, num));
            // What stops another, or goes on while it does, ends it at a time
            // that is another one now.
            let free = !b.list.iter().any(|one| one.stopped);
            if let (Some(its), true) = (its, free) {
                let not = after(b, its);
                for (i, one) in b.list.iter().enumerate() {
                    if !not.contains(&i) {
                        out.push(Lane {
                            own: of(&b.list[its].steps),
                            other: of(&one.steps),
                        });
                    }
                }
            }
        }
        Step::For(f) if f.parallel.is_some() => {
            let whole = f.first.is_none() && f.more.is_none() && !f.coming;
            if let (Some(i), true) = (rounds.get(deep), whole) {
                let items = || Places::of([f.steps.as_slice()], base, &idx);
                out.push(Lane {
                    own: Within::Item(items(), *i),
                    other: Within::Items(items(), *i),
                });
            }
        }
        _ => {}
    }
    let deeper = rounds_of(s);
    let Some(inner) = s.blocks().into_iter().find(|b| holds(b, num)) else {
        return out;
    };
    // Which way of a race is played on is for the race to say.
    if !matches!(s, Step::Race(_)) {
        out.extend(lanes(inner, num, base, rounds, deep + deeper));
    }
    out
}

/// How many rounds the addresses of the steps in this one have more than its
/// own: which item it is, which way of a race, which branch with a name.
fn rounds_of(s: &Step) -> usize {
    match s {
        Step::For(_)
        | Step::Repeat(_)
        | Step::Race(_)
        | Step::Branches(_)
        | Step::Follow(_)
        | Step::Watch(_) => 1,
        // Which round it is, and which of its kinds of signal, or its stages.
        Step::Listen(_) | Step::Stages(_) => 2,
        _ => 0,
    }
}

/// The place of a step: its number, and the rounds of the blocks it is in.
type Spot = (usize, Vec<usize>);

/// Whether the first of these two steps of a workflow has the second beside
/// it: another branch, another way, another item played at the same time.
/// `item`: the first is where a loop took in an item, and that is the item.
fn between(steps: &[Step], a: &Spot, b: &Spot, deep: usize, item: Option<usize>) -> bool {
    let here = |s: &Step, num: usize| {
        s.num() == Some(num)
            || matches!(s, Step::For(f) if f.more.as_ref().is_some_and(|m| m.num == num))
    };
    fn within(s: &Step, num: usize, here: &dyn Fn(&Step, usize) -> bool) -> bool {
        here(s, num)
            || s.blocks()
                .into_iter()
                .flatten()
                .any(|s| within(s, num, here))
    }
    let holds = |s: &Step, num: usize| within(s, num, &here);
    let Some(s) = steps.iter().find(|s| holds(s, a.0)) else {
        return false;
    };
    // The other stands after all of this one, or before it.
    if !holds(s, b.0) {
        return false;
    }
    if let (Step::For(f), Some(item)) = (s, item) {
        if f.more.as_ref().is_some_and(|m| m.num == a.0) {
            return b.1.get(deep) != Some(&item);
        }
    }
    let differ = a.1.get(deep) != b.1.get(deep);
    let child = |list: &[Step], num: usize| list.iter().position(|s| holds(s, num));
    let deeper = deep + rounds_of(s);
    match s {
        Step::Parallel(list, _) => {
            if child(list, a.0) != child(list, b.0) {
                return true;
            }
            let own = child(list, a.0).map(|i| &list[i..=i]);
            return own.is_some_and(|own| between(own, a, b, deep, item));
        }
        Step::Branches(br) => {
            let of = |num| (br.list.iter()).position(|one| child(&one.steps, num).is_some());
            if let (Some(i), Some(k)) = (of(a.0), of(b.0)) {
                if i != k {
                    return !after(br, i).contains(&k);
                }
            }
        }
        Step::Race(_) if differ => return true,
        Step::For(f) if differ => return f.parallel.is_some() || f.more.is_some(),
        _ => {}
    }
    if a.1.get(deep..deeper) != b.1.get(deep..deeper) {
        return false;
    }
    let mut blocks = s.blocks().into_iter();
    let both = blocks.find(|b_| child(b_, a.0).is_some() && child(b_, b.0).is_some());
    both.is_some_and(|both| between(both, a, b, deeper, item))
}

/// Whether what `b` tells of was done beside the step `a` tells of, and not
/// after it or in it. `items`: how many items the loop of this place and
/// number began with.
pub(crate) fn apart(
    file: &File,
    a: &Value,
    b: &Value,
    items: &dyn Fn(&str, usize) -> Option<usize>,
) -> bool {
    let (pa, pb): (Vec<&str>, Vec<&str>) =
        (addr(a).split('.').collect(), addr(b).split('.').collect());
    let path: Vec<&str> = a["path"].as_str().unwrap_or("").split('/').collect();
    let Some(i) = (0..pa.len().min(pb.len())).find(|&i| pa[i] != pb[i]) else {
        return false;
    };
    let (Some(mut x), Some(mut y)) = (numbered(pa[i]), numbered(pb[i])) else {
        return false;
    };
    let mut i = i;
    // `1.4[0]` and `1[2]`: a block is told of at the place of its workflow,
    // and by the rounds it stands in.
    if x.0 == y.0 && y.1.starts_with(&x.1) && i + 1 == pb.len() && i + 1 < pa.len() {
        let Some(next) = numbered(pa[i + 1]) else {
            return false;
        };
        y = (next.0, y.1[x.1.len()..].to_vec());
        (x, i) = (next, i + 1);
        let shared = x.1.len().min(y.1.len());
        if x.1[..shared] == y.1[..shared] {
            return false;
        }
    }
    let name = (i.checked_sub(1)).and_then(|i| path.get(i)?.split('[').next());
    let Some(wf) = name.and_then(|n| file.workflow(n)) else {
        return false;
    };
    let steps = &wf.body.steps;
    let item = (a["kind"] == "signal.received").then(|| {
        let f = more_of(steps, x.0)?;
        let rounds: String = x.1.iter().map(|r| format!("[{r}]")).collect();
        let own = format!("{}{rounds}", pa[..i].join("."));
        let first = items(&own, f)?;
        Some(first + a["data"]["round"].as_u64().unwrap_or(0) as usize)
    });
    between(steps, &x, &y, 0, item.flatten())
}

/// The loop that asks for its next item at the step of this number.
fn more_of(steps: &[Step], num: usize) -> Option<usize> {
    steps.iter().find_map(|s| match s {
        Step::For(f) if f.more.as_ref().is_some_and(|m| m.num == num) => Some(f.seq),
        s => s.blocks().into_iter().find_map(|b| more_of(b, num)),
    })
}

/// `5[2][0]`: 5, and 2, 0.
fn numbered(last: &str) -> Option<(usize, Vec<usize>)> {
    let last = last.split('#').next()?;
    let mut all = last.split(['[', ']']).filter(|p| !p.is_empty());
    let num = all.next()?.parse().ok()?;
    let rounds = all.map(|r| r.parse().ok()).collect::<Option<_>>()?;
    Some((num, rounds))
}

/// The branches beside a step, in every workflow it stands in.
fn all_lanes(file: &File, step: &Value) -> Vec<Lane> {
    let parts: Vec<&str> = addr(step).split('.').collect();
    let path: Vec<&str> = step["path"].as_str().unwrap_or("").split('/').collect();
    let mut out = vec![];
    for i in 1..parts.len() {
        let name = path.get(i - 1).and_then(|p| p.split('[').next());
        let Some(wf) = name.and_then(|n| file.workflow(n)) else {
            continue;
        };
        if let Some((num, rounds)) = numbered(parts[i]) {
            let base = parts[..i].join(".");
            out.extend(lanes(&wf.body.steps, num, &base, &rounds, 0));
        }
    }
    out
}

/// Of the events from `cut` on, those that stand though the run goes back to
/// `step`: what was done beside it. `changed` are the steps whose results are
/// other ones now.
pub fn kept(
    file: &File,
    evs: &[Value],
    cut: usize,
    step: &Value,
    changed: &[String],
) -> Vec<Value> {
    // Another branch has ended the block it stands in: were that one kept, it
    // would end it again before the step is played.
    if crate::race::Behind::of(evs).has(addr(step)) {
        return vec![];
    }
    let ended = (evs.iter()).any(|e| matches!(kind(e), "run.failed" | "run.cancelled"));
    let mut stand: HashSet<usize> = HashSet::new();
    for l in all_lanes(file, step) {
        // Something it may have read is another now.
        if changed.iter().any(|a| !l.own.has(a)) {
            continue;
        }
        let its: Vec<usize> = (0..evs.len())
            .filter(|&i| l.other.has(addr(&evs[i])))
            .collect();
        let gone = |e: &Value| match kind(e) {
            "undo.begun" | "undo.done" | "undo.failed" => true,
            "queue.taken" => ended,
            _ => false,
        };
        if its.iter().any(|&i| gone(&evs[i])) {
            continue;
        }
        // Up to the step that failed, which is tried anew.
        let failed = its.iter().find(|&&i| {
            let k = kind(&evs[i]);
            k.ends_with(".failed") || k.ends_with(".timeout")
        });
        let end = failed.and_then(|&i| {
            let a = addr(&evs[i]);
            its.iter().find(|&&j| addr(&evs[j]) == a).copied()
        });
        let whole = its
            .into_iter()
            .filter(|&i| i >= cut && end.is_none_or(|end| i < end));
        stand.extend(whole);
    }
    let mut stand: Vec<usize> = stand.into_iter().collect();
    stand.sort_unstable();
    stand.into_iter().map(|i| evs[i].clone()).collect()
}
