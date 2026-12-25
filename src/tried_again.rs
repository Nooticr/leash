//! `leash fork --failed`: a run that failed, going on from what failed.
//!
//! The steps that ended keep what they gave, wherever they stand: beside the
//! one that failed in a `parallel`, in another item of a loop, in a workflow
//! it ran. A step that failed is tried again as one more `retry` would try
//! it: it has its attempts anew, and knows what its tools had already done.
//!
//! What the program had dealt with stays as it dealt with it: a step it went
//! on without (`skip`), an item an `isolated` loop set aside, a no a person
//! gave. What it had undone is not there to go on from, and what it had taken
//! from a queue is the queue's again: such a run is refused, with the reason.

use crate::ast::{File, Step};
use crate::race::Places;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

/// The events a run goes on from, which steps are tried again, and under
/// which run's name each asks its tools.
pub struct Again {
    pub events: Vec<Value>,
    /// Address and path of each, in the order they failed.
    pub steps: Vec<(String, String)>,
    pub keys: BTreeMap<String, String>,
}

fn kind(e: &Value) -> &str {
    e["kind"].as_str().unwrap_or("")
}
fn addr(e: &Value) -> &str {
    e["addr"].as_str().unwrap_or("")
}

/// `1.5[2].1` and `1.5[2]` and `1`: the address and those it is part of.
fn up(a: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(a), |a| a.rsplit_once('.').map(|(up, _)| up))
}

/// Whether an address is a step's, and not one a tool or a check of it made.
fn is_step(a: &str) -> bool {
    !a.contains('#')
}

/// The loop or the race of this number in the workflow an event was written by.
fn the_loop<'a>(file: &'a File, e: &Value) -> Option<&'a Step> {
    fn find(steps: &[Step], seq: u64) -> Option<&Step> {
        steps.iter().find_map(|s| match s {
            Step::For(f) if f.seq as u64 == seq => Some(s),
            Step::Race(r) if r.seq as u64 == seq => Some(s),
            Step::Branches(b) if b.seq as u64 == seq => Some(s),
            _ => s.blocks().into_iter().find_map(|b| find(b, seq)),
        })
    }
    let last = e["path"].as_str()?.rsplit('/').next()?;
    let wf = file.workflow(last.split('[').next()?)?;
    find(&wf.body.steps, e["data"]["seq"].as_u64()?)
}

/// The places of the item an event of a loop speaks of, or of all that the
/// loop or the race holds. It stands at `1.5[2]`, or in item 2 of another at
/// `1.5`: both are looked for, and only one is ever there.
fn places(file: &File, e: &Value) -> Vec<Places> {
    let Some(f) = the_loop(file, e) else {
        return vec![];
    };
    let item = match &e["data"]["item"] {
        Value::Null => String::new(),
        n => format!("[{n}]"),
    };
    let (mut base, mut idx) = (addr(e).to_string(), String::new());
    let mut out = vec![];
    loop {
        for b in f.blocks() {
            out.push(Places::under(b, &base, &format!("{idx}{item}")));
        }
        match base.strip_suffix(']').and_then(|b| b.rfind('[')) {
            Some(i) => {
                idx = format!("{}{idx}", &base[i..]);
                base.truncate(i);
            }
            None => return out,
        }
    }
}

/// The run as it goes on from what failed in it. `from` is what it is called.
pub fn events(file: &File, evs: &[Value], from: &str) -> Result<Again, String> {
    let end = evs
        .iter()
        .rev()
        .find(|e| matches!(kind(e), "run.done" | "run.failed" | "run.cancelled"));
    let why = match end.map(|e| (kind(e), &e["data"])) {
        Some(("run.failed", d)) => d["reason"].as_str().unwrap_or("").to_string(),
        Some(("run.done", _)) => {
            return Err(format!("{from} is done: nothing failed in it that it did not deal with"))
        }
        Some(_) => {
            return Err(format!(
                "{from} was stopped by a person, it did not fail: `--before STEP` says where a new run goes on from"
            ))
        }
        None => {
            return Err(format!(
                "{from} has not ended: `leash run` with its journal goes on with it"
            ))
        }
    };
    // Dealt with: what is part of a step that ended well, what a loop set
    // aside before it ended, and the ways of a race another one won.
    let ended: HashSet<&str> = evs
        .iter()
        .filter(|e| {
            matches!(
                kind(e),
                "task.done" | "call.done" | "workflow.done" | "ask.done"
            )
        })
        .map(addr)
        .collect();
    let gave_up: Vec<(&str, &Value)> = (evs.iter())
        .filter(|e| kind(e) == "loop.tripped")
        .map(|e| (addr(e), &e["data"]["seq"]))
        .collect();
    let gave_up = |e: &Value| gave_up.contains(&(addr(e), &e["data"]["seq"]));
    // Several steps that were one piece of work, and failed: the last try is
    // what is begun again, the ones before it stay as they were.
    let mut last_try: HashSet<usize> = HashSet::new();
    for e in evs
        .iter()
        .filter(|e| kind(e) == "tries.spent" && e["data"]["skipped"] == false)
    {
        let its = |f: &Value| {
            kind(f) == "item.failed" && addr(f) == addr(e) && f["data"]["seq"] == e["data"]["seq"]
        };
        last_try.extend(evs.iter().rposition(its));
    }
    let aside: Vec<Places> = (evs.iter().enumerate())
        .filter(|(i, _)| !last_try.contains(i))
        .map(|(_, e)| e)
        .filter(|e| {
            matches!(
                kind(e),
                "item.failed" | "race.won" | "loop.enough" | "block.left"
            )
        })
        // A loop that gave up dealt with none of them.
        .filter(|e| !gave_up(e))
        .flat_map(|e| places(file, e))
        .collect();
    let stopped = crate::race::Behind::of(evs.iter().filter(|e| kind(e) == "branch.stopped"));
    let open = |a: &str| {
        let aside = || stopped.has(a) || aside.iter().any(|p| p.has(a));
        is_step(a) && !up(a).any(|u| ended.contains(u)) && !aside()
    };
    let failed_at: Vec<usize> = (0..evs.len())
        .filter(|&i| {
            matches!(
                kind(&evs[i]),
                "task.failed" | "task.attempt_failed" | "call.failed"
            ) && open(addr(&evs[i]))
        })
        .collect();
    let mut steps: Vec<(String, String)> = vec![];
    for &i in &failed_at {
        let one = (
            addr(&evs[i]).to_string(),
            evs[i]["path"].as_str().unwrap_or("").to_string(),
        );
        if !steps.contains(&one) {
            steps.push(one);
        }
    }
    // Nothing its people or its tools were asked failed: what ended it is the
    // last thing that was waited for in vain.
    if steps.is_empty() {
        let last = (evs.iter().rev()).find(|e| {
            open(addr(e)) && matches!(kind(e), "ask.timeout" | "signal.timeout" | "lock.timeout")
        });
        match last {
            Some(e) => steps.push((addr(e).into(), e["path"].as_str().unwrap_or("").into())),
            None => {
                return Err(format!(
                    "{from} failed for what the program itself says, not for a step that could be tried again: {why}. `--before STEP` goes back to before a step, and `--set NAME=JSON` gives another value"
                ))
            }
        }
    }
    let part = |a: &str| steps.iter().any(|(s, _)| up(s).any(|u| u == a));
    if let Some(e) = evs.iter().find(|e| {
        part(addr(e)) && kind(e) == "undo.begun" || kind(e) == "undo.done" && open(addr(e))
    }) {
        let path = e["path"].as_str().unwrap_or("");
        return Err(format!(
            "what {path} had done was undone when it failed, so there is nothing to go on from: `--before STEP` goes back to before the first step that was undone"
        ));
    }
    let held = evs
        .iter()
        .find(|e| kind(e) == "queue.taken" && open(addr(e)));
    if let Some(e) = held {
        return Err(format!(
            "what it had taken from the queue ({}) went back to it when it failed: another run takes it from there, and this one would do it twice",
            e["path"].as_str().unwrap_or("")
        ));
    }
    let last_end = |a: &str| {
        (0..evs.len()).find(|&i| kind(&evs[i]) == "workflow.failed" && addr(&evs[i]) == a)
    };
    let own = evs[0]["data"]["id"].as_str().unwrap_or("").to_string();
    // A run that was itself such a fork asked under the names it was given.
    let mut keys: BTreeMap<String, String> = BTreeMap::new();
    for e in evs.iter().filter(|e| kind(e) == "run.forked") {
        for (a, id) in e["data"]["keys"].as_object().into_iter().flatten() {
            keys.insert(a.clone(), id.as_str().unwrap_or("").to_string());
        }
    }
    let is = |a: &str| steps.iter().any(|(s, _)| s == a);
    let mut out = vec![];
    for (i, e) in evs.iter().enumerate() {
        let a = addr(e);
        let mut e = e.clone();
        match kind(&evs[i]) {
            "run.failed" => continue,
            "workflow.failed" | "race.failed" | "way.failed" | "loop.tripped" if open(a) => {
                continue
            }
            "tries.spent" if e["data"]["skipped"] == false && open(a) => continue,
            "item.failed" if last_try.contains(&i) => continue,
            // The items of a loop that gave up are begun again.
            "item.failed" if gave_up(&e) => continue,
            "item.ended" if gave_up(&e) => {
                let its = places(file, &e);
                if steps.iter().any(|(s, _)| its.iter().any(|p| p.has(s))) {
                    continue;
                }
            }
            "task.failed" | "task.escalated" | "task.backoff" | "budget.exceeded" if is(a) => {
                continue
            }
            "ask.timeout" | "ask.waiting" | "ask.escalated" | "ask.moved" | "signal.waiting"
            | "signal.timeout" | "until.waiting" | "until.timeout" | "lock.waiting"
            | "lock.timeout"
                if is(a) =>
            {
                continue
            }
            "lock.released" if e["data"]["failed"].is_string() && open(a) => continue,
            // Who was told of the failure is told again if it fails again.
            "notify.sent" | "hook.fired" | "handler.called" | "handler.failed"
                if is(a) || part(a) && last_end(a).is_some_and(|n| i > n) =>
            {
                continue
            }
            "task.attempt_failed" if is(a) => {
                // An attempt that is over and counts for nothing: the next one
                // has a number of its own, and the policy its retries anew.
                let n = e["data"]["attempt"].as_u64().unwrap_or(i as u64);
                e["kind"] = json!("task.attempt_interrupted");
                e["k"] = json!(format!("{a}|task.attempt_interrupted|{n}|again{i}"));
                e["data"]["failed"] = json!(true);
            }
            "call.failed" if is(a) => {
                // Refused for good, it was not done, and is asked anew. Of any
                // other, whether it was done is not known: the same key says
                // that it is the same call.
                let status = e["data"]["status"].as_u64().unwrap_or(0);
                let known = matches!(status, 400..=499) && !matches!(status, 408 | 409 | 425 | 429);
                match known {
                    true => drop(keys.remove(a)),
                    false => drop(keys.entry(a.to_string()).or_insert_with(|| own.clone())),
                }
                e["data"]["again"] = json!(true);
                e["data"].as_object_mut().map(|d| d.remove("ends"));
            }
            _ => {}
        }
        out.push(e);
    }
    // A task, and a call that was cut on its way: what they had asked of a
    // tool may have been done.
    let refused = |a: &str| steps.iter().any(|(s, _)| s == a) && !keys.contains_key(a);
    let more: Vec<&Value> = (evs.iter())
        .filter(|e| match kind(e) {
            "task.started" => open(addr(e)),
            "tool.called" => open(addr(e)) && !refused(addr(e)),
            _ => false,
        })
        .collect();
    for e in more {
        keys.entry(addr(e).to_string())
            .or_insert_with(|| own.clone());
    }
    Ok(Again {
        events: out,
        steps,
        keys,
    })
}

/// Such a run as it would have gone had nothing failed: without the tries that
/// did, and what they asked of their tools. What `leash test --from` writes a
/// test of. None for a run that goes on from no other's failure.
pub fn mended(evs: &[Value]) -> Option<Vec<Value>> {
    if !(evs.iter()).any(|e| kind(e) == "run.forked" && e["data"]["failed"].is_array()) {
        return None;
    }
    // Of each step, the last event of a try that failed; and of a task, the
    // number that try had.
    let mut last: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for (i, e) in evs.iter().enumerate() {
        let over = match kind(e) {
            "call.failed" => e["data"]["again"] == true,
            "task.attempt_interrupted" => crate::journal::fell(e),
            _ => false,
        };
        if over {
            last.insert(addr(e), (i, e["data"]["attempt"].as_u64().unwrap_or(0)));
        }
    }
    let of = |a: &str| (last.get(a)).or_else(|| last.get(a.split('#').next().unwrap_or(a)));
    // A call that a later try made too, and found already answered.
    let made_later = |a: &str, from: usize, tool: &Value, args: &Value| {
        let short = tool.as_str().unwrap_or("").rsplit('.').next();
        (evs[from..].iter())
            .filter(|e| addr(e) == a && kind(e) == "agent.turn")
            .flat_map(|e| e["data"]["reply"]["calls"].as_array().into_iter().flatten())
            .any(|c| c["name"].as_str() == short && c["args"] == *args)
    };
    let mut out: Vec<Value> = vec![];
    let mut kept = HashSet::new();
    // The time between what was done and the day the run was taken up is
    // nobody's wait: what comes after follows on what is left before it.
    let mut idle = 0;
    for (i, e) in evs.iter().enumerate() {
        let (a, k) = (addr(e), kind(e));
        let mut e = e.clone();
        if let Some(ts) = e["ts"].as_u64() {
            if k == "run.forked" {
                let before = out.last().and_then(|e| e["ts"].as_u64()).unwrap_or(ts);
                idle = ts.saturating_sub(before);
            }
            e["ts"] = json!(ts.saturating_sub(idle));
        }
        let Some(&(end, tried)) = of(a) else {
            out.push(e);
            continue;
        };
        if i > end {
            // `addr|kind|attempt|ord`: the first try is the one that is left.
            let key = e["k"]
                .as_str()
                .map(|k| k.rsplitn(3, '|').collect::<Vec<_>>());
            if let Some([ord, n, rest]) = key.as_deref() {
                if let Some(n) = n.parse::<u64>().ok().filter(|n| *n > tried) {
                    e["k"] = json!(format!("{rest}|{}|{ord}", n - tried));
                }
            }
            out.push(e);
            continue;
        }
        let told = match k {
            // What a person said of it is said once.
            _ if k.starts_with("ask.") || k.starts_with("approval.") => true,
            "tool.called" if tried > 0 => {
                let again = made_later(a, end, &e["data"]["tool"], &e["data"]["args"]);
                if again {
                    kept.insert(format!("{a}|{}", e["data"]["tool"]));
                }
                again
            }
            "tool.returned" => kept.contains(&format!("{a}|{}", e["data"]["tool"])),
            _ => false,
        };
        if told {
            out.push(e);
        }
    }
    Some(out)
}
