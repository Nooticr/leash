//! `depth: 4`, in a workflow that runs itself: how many of it may stand
//! inside one another. Work that is cut in parts, each part cut again the
//! same way, is written once: the workflow runs itself on the parts, or
//! offers itself to its own agent as a tool. What it is made of is known
//! before it is played, except how often it goes down, and this bounds it.
//!
//! A run it begins of itself with `spawn` is counted the same: each run is told
//! how many of it stand in the line that began it (`line`). So is one begun by
//! a signal the program says: past the bound it is not begun, and the step
//! that says the signal keeps why. A ring through a workflow that gathers
//! signals stays refused: it is begun by several, of as many lines.
//! A person may stand in one: what is begun, or said, only after an `ask`
//! that waits for as long as it takes goes round as often as people answer.

use crate::ast::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The deepest a workflow may say it goes.
pub const MOST: usize = 32;

/// What one workflow leads to.
#[derive(Default)]
struct Leads {
    /// Played inside it: a `run`, a tool of one of its agents.
    inside: Vec<String>,
    /// Begun by it, as a run of its own, with `spawn`.
    begun: Vec<String>,
    /// Begun by a signal it says.
    told: Vec<String>,
    /// Of those inside: what sums up for the agent of a task.
    sums: Vec<String>,
    /// Begun because it changes what they are told of (`on change`).
    changes: Vec<String>,
    /// Begun by several of the signals it says, gathered.
    gathers: Vec<String>,
}

fn leads(file: &File) -> HashMap<String, Leads> {
    let offered = crate::offered::offered(file);
    let sums = crate::condense::Sums::new(file);
    fn heard(file: &File, signal: &str, out: &mut Leads) {
        for (l, how) in file.listeners(signal) {
            match how.gathers() {
                true => out.gathers.push(l.name.clone()),
                false => out.told.push(l.name.clone()),
            }
        }
    }
    /// What the hooks of a workflow say, whoever answered.
    fn hooks(file: &File, b: &crate::ast::Body, out: &mut Leads) {
        for e in b.hooks.iter().flat_map(crate::ast::Hook::says) {
            heard(file, &e.signal, out);
        }
    }
    /// `answered`: a person has answered on the way here.
    fn steps(
        file: &File,
        (offered, sums): (&[(String, String)], &crate::condense::Sums),
        list: &[Step],
        mut answered: bool,
        out: &mut Leads,
    ) {
        for s in list {
            // What comes after a person's answer is not begun by itself.
            if answered && matches!(s, Step::Emit(_)) {
                continue;
            }
            if !answered {
                let told = crate::when::told_by(file, s);
                out.changes.extend(told.iter().map(|w| w.name.clone()));
            }
            match s {
                Step::Ask(a) if a.timeout.is_none() => answered = true,
                Step::Run(r) if r.background && answered => {}
                // `begin again` ends the run it stands in: it says outright
                // that another goes on in its place.
                Step::Run(r) if r.again => {}
                Step::Run(r) => match r.background {
                    true => out.begun.push(r.target.clone()),
                    false => out.inside.push(r.target.clone()),
                },
                Step::Task(t) => {
                    let mine = t.tools.iter();
                    let full = mine.filter_map(|n| offered.iter().find(|(x, _)| x == n));
                    out.inside.extend(full.map(|(_, f)| f.clone()));
                    let sums = sums.of(t).iter().map(|w| w.name.clone());
                    out.sums.extend(sums.clone());
                    out.inside.extend(sums);
                }
                Step::Emit(e) => heard(file, &e.signal, out),
                Step::Workflow(w) => {
                    hooks(file, &w.body, out);
                    steps(file, (offered, sums), &w.body.steps, answered, out)
                }
                other => {
                    if let Step::Watch(w) = other {
                        heard(file, &w.signal, out);
                    }
                    for b in other.blocks() {
                        steps(file, (offered, sums), b, answered, out);
                    }
                }
            }
        }
    }
    let known = |list: Vec<String>| -> Vec<String> {
        let all = list.iter().filter_map(|n| file.workflow(n));
        all.map(|w| w.name.clone()).collect()
    };
    let one = |w: &Workflow| {
        let mut out = Leads::default();
        hooks(file, &w.body, &mut out);
        steps(file, (&offered, &sums), &w.body.steps, false, &mut out);
        let leads = Leads {
            inside: known(out.inside),
            sums: known(out.sums),
            begun: known(out.begun),
            told: known(out.told),
            changes: known(out.changes),
            gathers: known(out.gathers),
        };
        (w.name.clone(), leads)
    };
    file.workflows.iter().map(one).collect()
}

/// The way from one workflow to another, both ends written, along what
/// `next` says each leads to.
fn way<'g>(next: &dyn Fn(&str) -> Vec<&'g String>, from: &str, to: &str) -> Option<Vec<String>> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack = vec![vec![from.to_string()]];
    while let Some(path) = stack.pop() {
        for n in next(path.last().map(String::as_str).unwrap_or_default()) {
            if n == to {
                let mut whole = path.clone();
                whole.push(n.clone());
                return Some(whole);
            }
            if seen.insert(n) {
                let mut longer = path.clone();
                longer.push(n.clone());
                stack.push(longer);
            }
        }
    }
    None
}

/// Marks each `run` that goes back to a workflow it may stand in: what is
/// drawn of the program stops there, and goes on as the run does.
pub fn mark(file: &mut File) {
    if file.workflows.iter().all(|w| w.body.depth.is_none()) {
        return;
    }
    let graph = leads(file);
    let next =
        |n: &str| -> Vec<&String> { graph.get(n).map_or(vec![], |l| l.inside.iter().collect()) };
    let bounded = file.workflows.iter().filter(|w| w.body.depth.is_some());
    let bounded: HashSet<String> = bounded.map(|w| w.name.clone()).collect();
    fn steps(list: &mut [Step], back: &dyn Fn(&str) -> bool) {
        for s in list {
            match s {
                Step::Run(r) if !r.background => r.deeper = back(&r.target),
                Step::Workflow(w) => steps(&mut w.body.steps, back),
                other => {
                    for b in other.blocks_mut() {
                        steps(b, back);
                    }
                }
            }
        }
    }
    for w in &mut file.workflows {
        let name = w.name.clone();
        let back = |target: &str| {
            bounded.contains(target) && (*target == *name || way(&next, target, &name).is_some())
        };
        steps(&mut w.body.steps, &back);
    }
}

/// The workflows a `run` goes back to.
pub fn again(file: &File) -> impl Iterator<Item = &Workflow> {
    fn steps(list: &[Step], out: &mut HashSet<String>) {
        for s in list {
            match s {
                Step::Run(r) if r.deeper => {
                    out.insert(r.target.clone());
                }
                Step::Workflow(w) => steps(&w.body.steps, out),
                other => other.blocks().iter().for_each(|b| steps(b, out)),
            }
        }
    }
    let mut met = HashSet::new();
    for w in &file.workflows {
        steps(&w.body.steps, &mut met);
    }
    file.workflows.iter().filter(move |w| met.contains(&w.name))
}

/// The rings that nothing ends, and a `depth` that nothing uses.
pub fn rings(file: &File) -> Vec<(usize, String)> {
    let graph = leads(file);
    let bounded = |n: &str| file.workflow(n).is_some_and(|w| w.body.depth.is_some());
    let all = |n: &str| -> Vec<&String> {
        graph.get(n).map_or(vec![], |l| {
            let counted = l.inside.iter().chain(&l.begun).chain(&l.told);
            counted.chain(&l.changes).chain(&l.gathers).collect()
        })
    };
    let counted = |n: &str| -> Vec<&String> {
        graph.get(n).map_or(vec![], |l| {
            let runs = l.inside.iter().chain(&l.begun);
            runs.chain(&l.told).chain(&l.changes).collect()
        })
    };
    // Whether a ring goes from one of these to the next by a signal, or by
    // what it changes.
    let by = |of: &dyn Fn(&Leads) -> &Vec<String>, ring: &[String]| {
        let told = |a: &String, b: &String| {
            let from = graph.get(a);
            from.is_some_and(|l| of(l).contains(b) && !l.inside.contains(b) && !l.begun.contains(b))
        };
        ring.windows(2).any(|p| told(&p[0], &p[1]))
    };
    let by_signal = |ring: &[String]| by(&|l| &l.told, ring);
    let by_change = |ring: &[String]| by(&|l| &l.changes, ring);
    let sums_up = |ring: &[String]| {
        let hands = |p: &[String]| graph.get(&p[0]).is_some_and(|l| l.sums.contains(&p[1]));
        ring.windows(2).any(hands)
    };
    // A ring through one that says how deep it goes has an end.
    let unbounded = |n: &str| -> Vec<&String> {
        match bounded(n) {
            true => vec![],
            false => counted(n),
        }
    };
    let mut out = vec![];
    for w in &file.workflows {
        let gathers = graph.get(&w.name).map_or(&[][..], |l| &l.gathers);
        let ring = gathers.iter().find_map(|n| match *n == w.name {
            true => Some(vec![w.name.clone(), n.clone()]),
            false => way(&all, n, &w.name).map(|rest| {
                let mut whole = vec![w.name.clone()];
                whole.extend(rest);
                whole
            }),
        });
        if let Some(ring) = ring {
            out.push((w.line, format!(
                "workflow `{}` begins itself through signals that are gathered: it would never end ({}). A run that goes on for ever ends with `begin again(input: value)`, and a fresh one goes on in its place; with no `gather`, `depth: 4` says how many may begin one another",
                w.name, ring.join(" -> ")
            )));
        } else if let Some(ring) = way(&unbounded, &w.name, &w.name) {
            out.push((w.line, match by_signal(&ring) {
                _ if by_change(&ring) => format!(
                    "workflow `{}` begins itself by what it changes (`on change`): it would never end ({}). Say among the settings of one of them how many of it may begin one another, `depth: 4`, and with an `if` when nothing is written. What only goes on when something is not as it should be is a condition, `when shop.mugs < 3 as owner`",
                    w.name, ring.join(" -> ")
                ),
                true => format!(
                    "workflow `{}` begins itself through a signal: it would never end ({}). Say among the settings of one of them how many of it may begin one another, `depth: 4`, and with an `if` when the signal is not said. A run that goes on for ever ends with `begin again(input: value)`, and a fresh one goes on in its place",
                    w.name, ring.join(" -> ")
                ),
                false if sums_up(&ring) => format!(
                    "workflow `{}` sums up for an agent that does a task of it: what is long there would be handed to it again, without end ({}). Give the task that sums up an agent of its own, without `long_messages`, `long_answers` or `long_conversation`",
                    w.name, ring.join(" -> ")
                ),
                false => format!(
                    "workflow `{}` runs itself: it would never end ({}). Say among its settings how many of it may stand inside one another, or begin one another, `depth: 4`, and with an `if` that a part small enough is done without. A run that goes on for ever ends with `begin again(input: value)`",
                    w.name, ring.join(" -> ")
                ),
            }));
        }
        if let Some((_, line)) = w.body.depth {
            if way(&counted, &w.name, &w.name).is_none() {
                out.push((line, format!(
                    "`depth` is how many of a workflow may stand inside one another, and `{}` never runs itself (`run {}(...)`, `spawn {}(...)`, among the `tools` of its own agent, by a signal it says, or by what it changes)",
                    w.name, w.name, w.name
                )));
            }
        }
    }
    out
}

/// How many of a workflow a path stands in (`main/solve[1]/solve[2]`).
fn standing(path: &str, name: &str) -> usize {
    let short = crate::offered::short(name);
    path.split('/')
        .map(|part| part.split('[').next().unwrap_or(part))
        .filter(|part| *part == name || *part == short)
        .count()
}

/// The workflow a path ends in, and how the journal spells its place, for
/// each one that went back to itself in a run: what a run is compared with
/// is unfolded as deep as it went.
pub fn went<'f>(file: &'f File, events: &[Value]) -> Vec<(&'f Workflow, String)> {
    let known: Vec<&Workflow> = again(file).collect();
    let begun = events.iter().filter(|e| e["kind"] == "workflow.started");
    let one = |e: &Value| {
        let last = e["path"].as_str()?.rsplit('/').next()?.split('[').next()?;
        let wf = known.iter().find(|w| w.name == last)?;
        Some((*wf, e["addr"].as_str()?.to_string()))
    };
    match known.is_empty() {
        true => vec![],
        false => begun.filter_map(one).collect(),
    }
}

/// The stack given to a workflow that goes down in itself: reserved, and
/// taken only as it is used.
pub const ROOM: usize = 16 << 20;

/// Whether the workflow a path ends in goes on with a stack of its own.
pub fn wants_room(wf: &Workflow, path: &str) -> bool {
    wf.body.depth.is_some() && standing(path, &wf.name).is_multiple_of(2)
}

/// How many of a workflow stand in the line that began a run (`origin.line`).
fn before(line: &Value, name: &str) -> usize {
    line[name].as_u64().unwrap_or(0) as usize
}

/// Whether one more of this workflow may be played, or begun, at a path of a
/// run begun by such a line, and why not.
pub fn may(wf: &Workflow, path: &str, line: &Value) -> Result<(), String> {
    let Some(most) = crate::when::most(wf) else {
        return Ok(());
    };
    let earlier = before(line, &wf.name);
    if earlier + standing(path, &wf.name) < most {
        return Ok(());
    }
    let how = match earlier {
        0 => "stand inside one another",
        _ => "began one another",
    };
    let said = match wf.body.depth {
        Some(_) => format!("`depth: {most}`"),
        None => "`depth` among its settings says another number".into(),
    };
    Err(format!(
        "`{}` is not played once more: {most} of it {how} already, the most it may ({said})",
        wf.name
    ))
}

/// What a run begun at a path is told of the line it stands in: how many there
/// are of each workflow that says its `depth`. None where there is no such.
pub fn line(file: &File, path: &str, line: &Value) -> Option<Value> {
    let mut out = serde_json::Map::new();
    let counted = |w: &&Workflow| crate::when::most(w).is_some();
    for w in file.workflows.iter().filter(counted) {
        let n = before(line, &w.name) + standing(path, &w.name);
        if n > 0 {
            out.insert(w.name.clone(), n.into());
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}
