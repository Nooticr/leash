//! The proof that a run played its whole plan. The runtime walks the plan by
//! construction; this reads the journal back against the plan and refuses a
//! `done` that is missing a step, has one out of order, or has one the plan
//! never held. It is what turns "the engine is deterministic" from a property
//! of the code into something a run can show.

use crate::ast::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub struct Audit {
    /// Steps the plan holds for this run, loops unfolded.
    pub planned: usize,
    pub done: usize,
    pub problems: Vec<String>,
    /// Addresses of steps not finished yet, in plan order.
    pub remaining: Vec<String>,
}

struct Walker<'a> {
    file: &'a File,
    /// Within a `together`.
    whole: bool,
    /// (address, kind) -> position of the first such event in the journal.
    at: HashMap<(String, String), usize>,
    /// Keys of the events, for the checks that are told apart by line.
    keys: HashSet<String>,
    loops: HashMap<(String, u64), usize>,
    /// (loop address, block number, item): an item of an `isolated` loop
    /// that failed and was set aside. What it owed is not owed any more.
    set_aside: HashSet<(String, u64, usize)>,
    /// (address, block number) -> the branch an `if` took.
    branches: HashMap<(String, u64), String>,
    /// (address, block number) -> of a race that was decided, or a loop that
    /// had the `first N` it asked for: the lanes that are owed whole.
    decided: HashMap<(String, u64), HashSet<usize>>,
    /// (address, block number) -> for each round played, whether its condition was met.
    rounds: HashMap<(String, u64), Vec<bool>>,
    /// What each round of a `listen` heard, by its place among what it
    /// hears; and those that are over.
    heard: HashMap<(String, u64), Vec<usize>>,
    over: HashSet<(String, u64)>,
    /// The stages a run went through, by their names.
    staged: HashMap<(String, u64), Vec<String>>,
    /// (address, step number) -> for each look a `follow` made, whether its
    /// steps were played after it.
    looks: HashMap<(String, u64), Vec<bool>>,
    expected: HashSet<String>,
    /// The steps the run was forked past, whose result a person gave: nothing
    /// is owed of what is inside, and the result stands where it was written.
    given: HashSet<String>,
    /// (address, block number) -> the branches of a `parallel` that began, or
    /// were left out (false).
    began: HashMap<(String, u64, usize), bool>,
    /// Branches another of their `parallel` stopped.
    stopped: HashSet<(String, u64, usize)>,
    /// What the walk has just passed, on a branch the run took: the rest of
    /// the item, or of the workflow, is not owed.
    left: Option<Left>,
    audit: Audit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Left {
    /// The loop goes on with its next item or round.
    Continue,
    /// No later item is owed either.
    Break,
    /// Nor is what follows in the workflow.
    Return,
    /// The run went on at another stage.
    Go,
}

pub fn audit(file: &File, root: &Workflow, events: &[Value]) -> Audit {
    // A run a queued call was handed to plays no plan: it owes one decision.
    let queued = events
        .first()
        .map(|e| &e["data"]["origin"]["queued"])
        .filter(|q| q.is_object());
    if let Some(q) = queued {
        let decided = events.iter().any(|e| e["kind"] == "approval.decided");
        return Audit {
            planned: 1,
            done: decided as usize,
            problems: vec![],
            remaining: if decided {
                vec![]
            } else {
                vec![format!(
                    "the queued call to {}: not decided yet",
                    q["tool"].as_str().unwrap_or("")
                )]
            },
        };
    }
    let mut w = Walker {
        file,
        whole: false,
        at: HashMap::new(),
        keys: HashSet::new(),
        loops: HashMap::new(),
        set_aside: HashSet::new(),
        branches: HashMap::new(),
        decided: HashMap::new(),
        rounds: HashMap::new(),
        heard: HashMap::new(),
        over: HashSet::new(),
        staged: HashMap::new(),
        looks: HashMap::new(),
        began: HashMap::new(),
        stopped: HashSet::new(),
        expected: HashSet::new(),
        given: HashSet::new(),
        left: None,
        audit: Audit {
            planned: 0,
            done: 0,
            problems: vec![],
            remaining: vec![],
        },
    };
    for (i, ev) in events.iter().enumerate() {
        let addr = ev["addr"].as_str().unwrap_or("").to_string();
        let kind = ev["kind"].as_str().unwrap_or("").to_string();
        if let Some(k) = ev["k"].as_str() {
            w.keys.insert(k.to_string());
            if matches!(kind.as_str(), "loop.expanded" | "loop.grew") {
                // (One that is given more items says how many there are now.)
                let key = (addr.clone(), ev["data"]["seq"].as_u64().unwrap_or(0));
                w.loops
                    .insert(key, ev["data"]["count"].as_u64().unwrap_or(0) as usize);
            }
        }
        let at_line = (addr.clone(), ev["data"]["seq"].as_u64().unwrap_or(0));
        match kind.as_str() {
            "run.forked" => {
                let set = ev["data"]["set"].as_array().into_iter().flatten();
                w.given.extend(
                    set.filter(|s| s["given"] == true)
                        .filter_map(|s| s["run"].as_str().or(s["addr"].as_str()))
                        .map(String::from),
                );
            }
            "item.failed" => {
                w.set_aside.insert((
                    ev["addr"].as_str().unwrap_or("").to_string(),
                    ev["data"]["seq"].as_u64().unwrap_or(0),
                    ev["data"]["item"].as_u64().unwrap_or(0) as usize,
                ));
            }
            "branch.begun" | "branch.skipped" => {
                let branch = ev["data"]["branch"].as_u64().unwrap_or(0) as usize;
                let at = (at_line.0, at_line.1, branch);
                w.began.insert(at, kind == "branch.begun");
            }
            "branch.stopped" if ev["data"]["over"] != true => {
                let branch = ev["data"]["branch"].as_u64().unwrap_or(0) as usize;
                let at = ev["data"]["at"].as_str().unwrap_or("").to_string();
                w.stopped.insert((at, at_line.1, branch));
            }
            "race.won" | "loop.enough" | "block.left" => {
                let kept = ev["data"]["left"]["but"].as_array().into_iter().flatten();
                let kept = kept
                    .filter_map(|n| n.as_u64().map(|n| n as usize))
                    .collect();
                w.decided.insert(at_line, kept);
            }
            "branch.taken" => {
                w.branches.insert(
                    at_line,
                    ev["data"]["taken"].as_str().unwrap_or("").to_string(),
                );
            }
            "follow.looked" => w
                .looks
                .entry(at_line)
                .or_default()
                .push(ev["data"]["body"] == true),
            "repeat.round" => w
                .rounds
                .entry(at_line)
                .or_default()
                .push(ev["data"]["met"] == true),
            "listen.round" => w
                .heard
                .entry(at_line)
                .or_default()
                .push(ev["data"]["way"].as_u64().unwrap_or(0) as usize),
            "stage.begun" => {
                let stage = ev["data"]["stage"].as_str().unwrap_or("").to_string();
                w.staged.entry(at_line).or_default().push(stage);
            }
            "listen.over" | "stages.over" => {
                w.over.insert(at_line);
            }
            _ => {}
        }
        w.at.entry((addr, kind)).or_insert(i);
    }
    w.step("1", &root.name, "workflow.done", 0);
    w.steps(&root.body.steps, "1", "", 0);
    // A workflow an agent started as a tool is played under the call's
    // place: its plan is walked there. One that failed or waits holds
    // what it got to; only one that ended is owed whole.
    let mut walked: HashSet<String> = HashSet::new();
    for ev in events.iter().filter(|e| e["kind"] == "workflow.called") {
        let (Some(child), Some(name)) = (
            ev["data"]["child"].as_str(),
            ev["data"]["workflow"].as_str(),
        ) else {
            continue;
        };
        // One an agent made is compiled again from the source on record.
        let made;
        let wf = match file.workflow(name) {
            Some(wf) => wf,
            None => match crate::made::of_journal(file, &ev["data"]) {
                Some(m) => {
                    made = m;
                    match made.file.workflow(&made.name) {
                        Some(wf) => wf,
                        None => continue,
                    }
                }
                None => continue,
            },
        };
        if !walked.insert(child.to_string()) {
            continue;
        }
        let ended = events.iter().any(|e| {
            e["kind"] == "workflow.returned"
                && e["data"]["child"] == child
                && e["data"]["ok"] == true
        });
        let kept = (w.audit.planned, w.audit.done, w.audit.remaining.len());
        // The workflow walked before it came to its `return`.
        w.left = None;
        w.step(child, &wf.name, "workflow.done", 0);
        w.steps(&wf.body.steps, child, "", 0);
        if !ended {
            w.audit.planned = kept.0;
            w.audit.done = kept.1;
            w.audit.remaining.truncate(kept.2);
        }
    }
    // What the agents read of their skills is what the program holds.
    w.audit.problems.extend(crate::skills::audit(file, events));
    // Nothing may be done that the plan does not hold. (What a way that lost
    // its race did in a round it did not end is on record, and no more.)
    let behind = crate::race::Behind::of(events);
    for ev in events {
        let kind = ev["kind"].as_str().unwrap_or("");
        let addr = ev["addr"].as_str().unwrap_or("");
        if matches!(kind, "task.done" | "ask.done" | "workflow.done")
            && !w.expected.contains(addr)
            && !behind.has(addr)
        {
            w.audit
                .problems
                .push(format!("`{addr}` was done but is not in the plan"));
        }
    }
    // A call that the policy for its agent said `never` to was not made.
    let shut: HashMap<&str, String> = events
        .iter()
        .filter(|e| e["kind"] == "policy.applied" && e["data"]["level"] == "never")
        .filter_map(|e| {
            Some((
                e["data"]["key"].as_str()?,
                format!(
                    "{} was held to `never` ({})",
                    e["data"]["agent"].as_str().unwrap_or("its agent"),
                    e["data"]["rule"].as_str().unwrap_or("")
                ),
            ))
        })
        .collect();
    // A placeholder is swapped for the value it stands for before a call is
    // made: where a run masked what its models read, none reaches a tool.
    if events.iter().any(|e| e["kind"] == "data.masked") {
        for ev in events.iter().filter(|e| e["kind"] == "tool.called") {
            let left = crate::data_policy::placeholders_in(&ev["data"]["args"]);
            if !left.is_empty() {
                w.audit.problems.push(format!(
                    "`{}` was called at `{}` with the placeholder {}, which stands for no value",
                    ev["data"]["tool"].as_str().unwrap_or(""),
                    ev["addr"].as_str().unwrap_or(""),
                    left.join(", ")
                ));
            }
        }
    }
    for ev in events.iter().filter(|e| e["kind"] == "tool.called") {
        if let Some(why) = ev["data"]["key"].as_str().and_then(|k| shut.get(k)) {
            w.audit.problems.push(format!(
                "`{}` was called at `{}`, but {why}",
                ev["data"]["tool"].as_str().unwrap_or(""),
                ev["addr"].as_str().unwrap_or("")
            ));
        }
    }
    w.audit
}

impl Walker<'_> {
    /// Counts a planned step. Returns where it finished, if it did.
    fn step(&mut self, addr: &str, name: &str, kind: &str, after: usize) -> Option<usize> {
        self.audit.planned += 1;
        self.expected.insert(addr.to_string());
        if self.given.contains(addr) {
            self.audit.done += 1;
            return Some(after);
        }
        match self.at.get(&(addr.to_string(), kind.to_string())) {
            Some(&pos) => {
                self.audit.done += 1;
                // A container (`workflow.done`) closes after its content; a
                // step must finish after the one before it.
                if kind != "workflow.done" && pos < after {
                    self.audit.problems.push(format!(
                        "`{name}` ({addr}) finished before the step ahead of it"
                    ));
                }
                Some(pos)
            }
            None => {
                self.audit.remaining.push(format!("{addr} {name}"));
                None
            }
        }
    }

    /// An item of a loop, or a way of a race. One that is not `owed` (it was
    /// set aside, or another came in first) owes nothing more: what it did
    /// stays in the plan (it is on record), what it did not do is not missed.
    fn lane(&mut self, steps: &[Step], addr: &str, idx: &str, after: usize, owed: bool) -> usize {
        let kept = (
            self.audit.planned,
            self.audit.done,
            self.audit.problems.len(),
            self.audit.remaining.len(),
        );
        let left = self.left;
        let end = self.steps(steps, addr, idx, after);
        if !owed {
            self.left = left;
            self.audit.planned = kept.0;
            self.audit.done = kept.1;
            self.audit.problems.truncate(kept.2);
            self.audit.remaining.truncate(kept.3);
        }
        end
    }

    /// Walks steps in plan order. `after` is where the previous step ended.
    fn steps(&mut self, steps: &[Step], addr: &str, idx: &str, mut after: usize) -> usize {
        // Where the step before the one looked at could begin.
        let mut before = after;
        for s in steps {
            let ahead = std::mem::replace(&mut before, after);
            // Left by a `break` or a `continue`, or by a `return`: what
            // follows in the item, or the workflow, was never to be played.
            if self.left.is_some() {
                break;
            }
            match s {
                Step::Task(t) => {
                    let a = format!("{addr}.{}{idx}", t.num);
                    let left = self.at.contains_key(&(a.clone(), "task.done".to_string()))
                        && !t.unless.is_empty();
                    if !left {
                        after = self.steps(&t.needs, addr, idx, after);
                    }
                    after = self.step(&a, &t.name, "task.done", after).unwrap_or(after);
                }
                Step::Ask(k) => {
                    let a = format!("{addr}.{}{idx}", k.num);
                    after = self
                        .step(&a, &k.out_name, "ask.done", after)
                        .unwrap_or(after);
                }
                Step::Workflow(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    let owed = !self.given.contains(&a);
                    let inner = self.lane(&w.body.steps, &a, "", after, owed);
                    // It returned early, and what follows it goes on.
                    self.left = None;
                    after = self
                        .step(&a, &w.name, "workflow.done", after)
                        .unwrap_or(inner);
                }
                Step::Run(r) if r.background => {
                    let a = format!("{addr}.{}{idx}", r.num);
                    if let Some(pos) = self.step(&a, &r.target, "run.spawned", after) {
                        after = pos;
                    }
                    if r.again {
                        self.left = Some(Left::Return);
                    }
                }
                Step::Run(r) => {
                    let a = format!("{addr}.{}{idx}", r.num);
                    let Some(target) = self.file.workflow(&r.target) else {
                        continue;
                    };
                    // One that goes back to itself goes as deep as it went.
                    if r.deeper && !self.at.keys().any(|(at, _)| at.starts_with(&a)) {
                        continue;
                    }
                    let owed = !self.given.contains(&a);
                    let inner = self.lane(&target.body.steps, &a, "", after, owed);
                    self.left = None;
                    after = self
                        .step(&a, &r.target, "workflow.done", after)
                        .unwrap_or(inner);
                }
                Step::Seq(list) => after = self.steps(list, addr, idx, after),
                Step::Hold(h) => {
                    let a = format!("{addr}.{}{idx}", h.num);
                    // Not had in time: its `else` was played instead.
                    let late = self
                        .at
                        .contains_key(&(a.clone(), "lock.timeout".to_string()));
                    let kind = match h.whole {
                        true => "together.kept",
                        false if late => "lock.timeout",
                        false => "lock.taken",
                    };
                    let name = h.called();
                    after = self.step(&a, &name, kind, after).unwrap_or(after);
                    let played = match &h.els {
                        Some(els) if late => els,
                        _ => &h.steps,
                    };
                    let around = std::mem::replace(&mut self.whole, h.whole);
                    after = self.steps(played, addr, idx, after);
                    self.whole = around;
                }
                // Written down is what is owed of it. What it holds is played
                // only where the workflow, or the item, fails.
                Step::Undo(u) => {
                    let a = format!("{addr}.{}{idx}", u.num);
                    after = self.step(&a, "undo", "undo.ready", after).unwrap_or(after);
                    self.lane(&u.steps, addr, idx, after, false);
                    self.left = None;
                }
                Step::Made(u) => {
                    let a = format!("{addr}.{}{idx}", u.num);
                    // In a `together` it is made before any of it is kept.
                    let from = if self.whole { 0 } else { after };
                    let at = self.step(&a, &u.name, u.what.event(), from);
                    after = at.unwrap_or(after).max(after);
                }
                Step::Let(..) | Step::Fail(..) => {}
                // Said beside a step, and no step of the plan: a run begun
                // before it was written misses nothing.
                Step::Noted(x) => {
                    self.expected.insert(x.at(addr, idx));
                }
                Step::Say(say) => {
                    let a = format!("{addr}.{}{idx}", say.num);
                    if let Some(pos) = self.step(&a, say.word(), say.event(), after) {
                        after = pos;
                    }
                }
                Step::Wait(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    if let Some(pos) = self.step(&a, "wait", "wait.done", after) {
                        after = pos;
                    }
                }
                Step::WaitHeld(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    let late = (a.clone(), "until.timeout".to_string());
                    let kind = match self.at.contains_key(&late) {
                        true => "until.timeout",
                        false => "until.held",
                    };
                    if let Some(pos) = self.step(&a, "wait until", kind, after) {
                        after = pos;
                    }
                }
                Step::WaitSignal(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    let kind = if self
                        .at
                        .contains_key(&(a.clone(), "signal.timeout".to_string()))
                    {
                        "signal.timeout"
                    } else {
                        "signal.received"
                    };
                    if let Some(pos) = self.step(&a, "wait for signal", kind, after) {
                        after = pos;
                    }
                }
                Step::Follow(f) => {
                    let a = format!("{addr}.{}{idx}", f.num);
                    let at = format!("{addr}{idx}");
                    let looks = self
                        .looks
                        .get(&(at, f.num as u64))
                        .cloned()
                        .unwrap_or_default();
                    for (i, body) in looks.iter().enumerate() {
                        after = self.steps(&f.look, addr, &format!("{idx}[{i}]"), after);
                        if *body {
                            after = self.steps(&f.steps, addr, &format!("{idx}[{i}]"), after);
                        }
                    }
                    if let Some(pos) = self.step(&a, "follow", "follow.done", after) {
                        after = pos;
                    }
                }
                Step::Watch(w) => {
                    let a = format!("{addr}.{}{idx}", w.num);
                    after = self.steps(&w.look, addr, idx, after);
                    if let Some(pos) = self.step(&a, "watch", "watch.done", after) {
                        after = pos;
                    }
                }
                Step::Call(c) => {
                    let a = format!("{addr}.{}{idx}", c.num);
                    if let Some(pos) = self.step(&a, &c.tool, "call.done", after) {
                        after = pos;
                    }
                }
                Step::Emit(e) => {
                    let a = format!("{addr}.{}{idx}", e.num);
                    if let Some(pos) = self.step(&a, &e.signal, "signal.emitted", after) {
                        after = pos;
                    }
                }
                Step::Keep(k) => {
                    let a = format!("{addr}.{}{idx}", k.num);
                    if let Some(pos) = self.step(&a, &k.label(), k.event(), after) {
                        after = pos;
                    }
                }
                Step::Stop(s) => {
                    let a = format!("{addr}.{}{idx}", s.num);
                    let key_of = crate::journal::key_of;
                    let to = s.names.iter().filter_map(|(_, to)| match to {
                        StopAt::Branch { seq, lane } => Some((
                            "branch.stopped",
                            key_of(&[&seq.to_string(), &lane.to_string()]),
                        )),
                        StopAt::Deep { .. } => Some(("stop.said", 0)),
                        _ => None,
                    });
                    let keys: Vec<String> =
                        to.map(|(kind, n)| format!("{a}|{kind}|{n}|0")).collect();
                    self.audit.planned += 1;
                    match keys.iter().all(|k| self.keys.contains(k)) {
                        true => self.audit.done += 1,
                        false => self.audit.remaining.push(format!("{a} {}", s.said())),
                    }
                }
                Step::Post(po) => {
                    let a = format!("{addr}.{}{idx}", po.num);
                    if let Some(pos) = self.step(&a, &po.metric, "metric.posted", after) {
                        after = pos;
                    }
                }
                Step::Parallel(list, _) => {
                    // Side by side: each starts where the block starts, and
                    // the block ends with the last of them.
                    let mut end = after;
                    for step in list {
                        end = end.max(self.steps(std::slice::from_ref(step), addr, idx, after));
                    }
                    after = end;
                }
                Step::Race(r) => {
                    let won = self
                        .decided
                        .get(&(format!("{addr}{idx}"), r.seq as u64))
                        .cloned();
                    if won.is_none() {
                        self.audit.planned += 1;
                        self.audit
                            .remaining
                            .push(format!("{addr}{idx} race (nobody has come in yet)"));
                    }
                    let mut end = after;
                    let mut left = None;
                    for (k, way) in r.ways.iter().enumerate() {
                        let owed = won.as_ref().is_some_and(|w| w.contains(&k));
                        let last = self.lane(way, addr, &format!("{idx}[{k}]"), after, owed);
                        if owed {
                            end = end.max(last);
                            left = self.left;
                        }
                        self.left = None;
                    }
                    self.left = left;
                    after = end;
                }
                Step::Listen(l) => {
                    let key = (format!("{addr}{idx}"), l.seq as u64);
                    let mut heard = self.heard.get(&key).cloned().unwrap_or_default();
                    // One that is being dealt with is owed as well.
                    let n = heard.len();
                    let under_way = l.ears.iter().position(|e| {
                        let a = |w: &crate::ast::WaitSignal| format!("{addr}.{}{idx}[{n}][", w.num);
                        let k = l.ears.iter().position(|o| std::ptr::eq(o, e));
                        let at = e.wait().zip(k).map(|(w, k)| format!("{}{k}]", a(w)));
                        let came = at.map(|at| (at, "signal.received".to_string()));
                        came.is_some_and(|c| self.at.contains_key(&c))
                    });
                    heard.extend(under_way);
                    let mut left = None;
                    for (i, k) in heard.iter().enumerate() {
                        let Some(ear) = l.ears.get(*k) else { continue };
                        after = self.steps(&ear.steps, addr, &format!("{idx}[{i}][{k}]"), after);
                        left = self.left.take().filter(|l| *l != Left::Continue);
                    }
                    self.left = left.filter(|l| *l == Left::Return);
                    if !self.over.contains(&key) && self.left.is_none() {
                        self.audit.planned += 1;
                        self.audit
                            .remaining
                            .push(format!("{addr}{idx} {} (it goes on)", l.called()));
                    }
                }
                Step::Branches(b) => after = self.branches(b, addr, idx, after),
                Step::If(i) => {
                    let taken = self
                        .branches
                        .get(&(format!("{addr}{idx}"), i.seq as u64))
                        .cloned();
                    match taken.as_deref() {
                        // Only the branch taken is owed: the other is on
                        // record as not taken, which is its whole part.
                        Some("then") => after = self.steps(&i.then, addr, idx, after),
                        Some(_) => after = self.steps(&i.els, addr, idx, after),
                        None => {
                            self.audit.planned += 1;
                            self.audit
                                .remaining
                                .push(format!("{addr}{idx} if {} (not decided yet)", i.src));
                        }
                    }
                }
                Step::Repeat(r) => {
                    let rounds = self
                        .rounds
                        .get(&(format!("{addr}{idx}"), r.seq as u64))
                        .cloned()
                        .unwrap_or_default();
                    let mut left = None;
                    for i in 0..rounds.len() {
                        after = self.steps(&r.steps, addr, &format!("{idx}[{i}]"), after);
                        left = self.left.take().filter(|l| *l != Left::Continue);
                    }
                    self.left = left.filter(|l| *l == Left::Return);
                    if rounds.last() != Some(&true) && left.is_none() {
                        self.audit.planned += 1;
                        self.audit
                            .remaining
                            .push(format!("{addr}{idx} repeat until {} (not met yet)", r.src));
                    }
                }
                Step::For(f) => {
                    let key = (format!("{addr}{idx}"), f.seq as u64);
                    match self.loops.get(&key).copied() {
                        Some(count) => {
                            // Items may run side by side: each starts where
                            // the loop started, and the loop ends with the last.
                            let mut end = after;
                            // `as it comes`: it began beside its task.
                            let start = if f.coming { ahead } else { after };
                            let enough = self.decided.get(&(format!("{addr}{idx}"), f.seq as u64));
                            let enough = enough.cloned();
                            let mut left = None;
                            for i in 0..count {
                                let aside = self.set_aside.contains(&(
                                    format!("{addr}{idx}"),
                                    f.seq as u64,
                                    i,
                                ));
                                // Nor does one that was not among the
                                // `first N`, wherever it had got to.
                                let owed = !aside && enough.as_ref().is_none_or(|e| e.contains(&i));
                                let item = format!("{idx}[{i}]");
                                end = end.max(self.lane(&f.steps, addr, &item, start, owed));
                                // After a `break` no item is begun, nor after
                                // a `return`: side by side, others were.
                                match self.left.take() {
                                    Some(Left::Continue) | None => {}
                                    l => {
                                        left = l;
                                        if enough.is_none() {
                                            break;
                                        }
                                    }
                                }
                            }
                            self.left = left.filter(|l| *l == Left::Return);
                            after = end;
                        }
                        None => {
                            self.audit.planned += 1;
                            self.audit
                                .remaining
                                .push(format!("{addr}{idx} for {} (not unfolded yet)", f.var));
                        }
                    }
                }
                Step::Ensure(en, _, seq, _) => {
                    self.audit.planned += 1;
                    let key = format!("{addr}{idx}|ensure.passed|{seq}|0");
                    if self.keys.contains(&key) {
                        self.audit.done += 1;
                    } else {
                        self.audit
                            .remaining
                            .push(format!("{addr}{idx} ensure {}", en.src()));
                    }
                }
                Step::Yield(..) => {}
                Step::Stages(g) => {
                    let key = (format!("{addr}{idx}"), g.seq as u64);
                    let went = self.staged.get(&key).cloned().unwrap_or_default();
                    let mut left = None;
                    for (i, name) in went.iter().enumerate() {
                        let Some(k) = g.at(name) else { continue };
                        let at = format!("{idx}[{i}][{k}]");
                        after = self.steps(&g.list[k].steps, addr, &at, after);
                        left = self.left.take();
                    }
                    self.left = left.filter(|l| *l == Left::Return);
                    // Between two of them, or before the first.
                    if went.is_empty() || (left == Some(Left::Go) && !self.over.contains(&key)) {
                        self.audit.planned += 1;
                        self.audit
                            .remaining
                            .push(format!("{addr}{idx} {} (it goes on)", g.called()));
                    }
                }
                Step::Go(_) => self.left = Some(Left::Go),
                Step::Return(..) => self.left = Some(Left::Return),
                Step::Break(_) => self.left = Some(Left::Break),
                Step::Continue(_) => self.left = Some(Left::Continue),
            }
        }
        after
    }

    /// `parallel news { ... } and report after news { ... }`: each starts
    /// where those it comes after have ended. One that was left out owes
    /// nothing, nor do those that were told to stop when another returned.
    fn branches(&mut self, b: &Branches, addr: &str, idx: &str, after: usize) -> usize {
        let at = format!("{addr}{idx}");
        let left = self.decided.get(&(at.clone(), b.seq as u64)).cloned();
        let mut ends: Vec<usize> = vec![];
        let mut leaves = None;
        for (k, one) in b.list.iter().enumerate() {
            let began = self.began.get(&(at.clone(), b.seq as u64, k)).copied();
            let stopped = self.stopped.contains(&(at.clone(), b.seq as u64, k));
            let owed =
                began != Some(false) && !stopped && left.as_ref().is_none_or(|l| l.contains(&k));
            let from = match &one.after {
                After::All(of) => of.iter().map(|j| ends[*j]).max(),
                _ => None,
            };
            let from = from.unwrap_or(after);
            // Whether it is to be played at all is not said yet.
            if one.maybe && one.waits() && !stopped && began.is_none() && left.is_none() {
                self.audit.planned += 1;
                let head = one.head(&b.list);
                self.audit
                    .remaining
                    .push(format!("{at} branch `{head}` (not begun yet)"));
                ends.push(from);
                continue;
            }
            let end = self.lane(&one.steps, addr, &format!("{idx}[{k}]"), from, owed);
            ends.push(if owed { end } else { from });
            if let (true, Some(l)) = (owed, self.left.take()) {
                leaves = Some(l);
            }
        }
        // One that returned has ended the others; with none, all of them have
        // still to end, or have.
        self.left = leaves.filter(|_| left.is_some());
        ends.into_iter().max().unwrap_or(after)
    }
}

/// One call of a run to a tool that acts: where it was made, to what, with
/// what, and whether a person said yes to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub addr: String,
    pub tool: String,
    pub args: Value,
    /// What the person who was asked answered, and who: `("approve", "owner")`.
    pub asked: Option<(String, String)>,
    /// The inputs the person who approved it changed, and what they were:
    /// empty and null for a call made as it was asked.
    pub edited: Vec<String>,
    pub was: Value,
}

/// Every call a run made to a tool that changes something outside the
/// program, in the order they were made, read from its journal. A call
/// that was refused (a gate, a limit, a `require`, a person's no) is not
/// here: it did nothing. Each is one line for whoever must answer for the
/// run: what was done, by which step, and who agreed to it.
pub fn actions(file: &File, events: &[Value]) -> Vec<Action> {
    let mut out: Vec<Action> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    for ev in events {
        if ev["kind"] != "tool.called" || !ev["data"]["by"].is_null() {
            continue;
        }
        let tool = ev["data"]["tool"].as_str().unwrap_or("");
        let acts = match file.contract(tool) {
            Some(c) => crate::taint::acts(c),
            None => file.short_contract(tool).is_none_or(|(acts, _)| acts),
        };
        if !acts {
            continue;
        }
        // A call made again after a crash is the same call.
        if let Some(k) = ev["data"]["key"].as_str() {
            if !seen.insert(k.to_string()) {
                continue;
            }
        }
        let addr = ev["addr"].as_str().unwrap_or("").to_string();
        let args = ev["data"]["args"].clone();
        let prefix = format!("{addr}!");
        // Made as its approver changed it: the question was of the call as
        // it was asked.
        let edit = events.iter().find(|e| {
            e["kind"] == "approval.edited"
                && e["data"]["ok"] == true
                && e["data"]["tool"] == tool
                && e["data"]["args"] == args
        });
        let was = edit.map_or(args.clone(), |e| e["data"]["asked"].clone());
        // Every question put of this call (the policy's, an agent's, each
        // seat of a quorum), and who answered: a named person is named, with
        // the role.
        let answers: Vec<(String, String)> = events
            .iter()
            .filter(|e| e["kind"] == "ask.waiting")
            .filter(|e| {
                e["data"]["id"]
                    .as_str()
                    .is_some_and(|i| i.starts_with(&prefix))
                    && e["data"]["context"]["tool"] == tool
                    && e["data"]["context"]["args"] == was
            })
            .filter_map(|e| {
                let id = e["data"]["id"].as_str()?;
                events
                    .iter()
                    .find(|a| a["kind"] == "ask.answered" && a["data"]["id"] == id)
                    .map(|a| {
                        let role = a["data"]["by"].as_str().unwrap_or("");
                        let by = match a["data"]["who"].as_str() {
                            Some(who) if who != role => format!("{who} ({role})"),
                            _ => role.to_string(),
                        };
                        (a["data"]["answer"].as_str().unwrap_or("").to_string(), by)
                    })
            })
            .collect();
        // A no is what the line says; else the yeses, together.
        let asked = answers
            .iter()
            .find(|(answer, _)| answer != "approve")
            .cloned()
            .or_else(|| {
                (!answers.is_empty()).then(|| {
                    ("approve".to_string(), {
                        let mut by: Vec<String> = vec![];
                        for (_, b) in &answers {
                            if !by.contains(b) {
                                by.push(b.clone());
                            }
                        }
                        by.join(", ")
                    })
                })
            });
        out.push(Action {
            addr,
            tool: tool.to_string(),
            args,
            asked,
            edited: edit
                .and_then(|e| e["data"]["changed"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(String::from))
                .collect(),
            was: if edit.is_some() { was } else { Value::Null },
        });
    }
    out
}

/// The lines `leash audit` prints for them.
pub fn actions_said(all: &[Action]) -> Vec<String> {
    if all.is_empty() {
        return vec!["no call to a tool that acts".to_string()];
    }
    let mut out = vec![format!("{} call(s) to tools that act:", all.len())];
    for a in all {
        let args = match &a.args {
            Value::Object(m) => m
                .iter()
                .map(|(k, v)| format!("{k}: {}", crate::expr::short(v, 40)))
                .collect::<Vec<_>>()
                .join(", "),
            other => crate::expr::short(other, 80),
        };
        let said = match &a.asked {
            Some((answer, by)) if answer == "approve" => format!("  approved by {by}"),
            Some((answer, by)) => format!("  {answer} by {by}"),
            None => String::new(),
        };
        let edited = if a.edited.is_empty() {
            String::new()
        } else {
            let was: Vec<String> = a
                .edited
                .iter()
                .map(|n| match a.was.get(n) {
                    Some(v) => format!("{n} (was: {})", crate::expr::short(v, 40)),
                    None => format!("{n} (was not given)"),
                })
                .collect();
            format!(", who changed {}", was.join(", "))
        };
        out.push(format!("  {}  {}({args}){said}{edited}", a.addr, a.tool));
    }
    out
}
