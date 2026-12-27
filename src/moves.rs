//! Work that people have, moved by the program: `release fine`, `pass fine to
//! "ben"`, `restart fine`, and the same of an item of a queue (`release fixes
//! f "the store called"`). The question is one that is open while the step is
//! played: which ones those are is found here, before the program runs.

use crate::ast::*;
use std::collections::HashMap;

/// One block on the way from the steps of a workflow down to one of them.
#[derive(Clone, Copy, PartialEq)]
struct Node {
    /// The step that holds the block, and which of its blocks it is; of a
    /// `parallel`, which of its steps.
    of: usize,
    lane: usize,
    /// Whether its blocks are played side by side.
    parts: bool,
    /// Whether it is played several times: its steps say in which round.
    rounds: bool,
}

#[derive(Default)]
struct Found<'f> {
    /// The questions: the name, the number of the step, whether it is put as
    /// the workflow begins, and where it stands.
    asks: Vec<(&'f str, usize, bool, Vec<Node>)>,
    moves: Vec<(&'f Keep, &'f str, Vec<Node>)>,
    inner: Vec<&'f Workflow>,
}

fn walk<'f>(steps: &'f [Step], at: &[Node], found: &mut Found<'f>) {
    for s in steps {
        match s {
            Step::Ask(a) => found.asks.push((&a.out_name, a.num, a.early, at.to_vec())),
            Step::Keep(k) => {
                if let KeepOp::Move(m) = &k.op {
                    if let Moved::Ask(name) = &m.of {
                        found.moves.push((k, name, at.to_vec()));
                    }
                }
            }
            Step::Workflow(w) => found.inner.push(w),
            _ => {}
        }
        let of = s as *const Step as usize;
        let rounds = matches!(
            s,
            Step::For(_) | Step::Repeat(_) | Step::Listen(_) | Step::Stages(_) | Step::Follow(_)
        );
        if let Step::Parallel(all, _) = s {
            for (lane, one) in all.iter().enumerate() {
                let mut to = at.to_vec();
                to.push(Node {
                    of,
                    lane,
                    parts: true,
                    rounds: false,
                });
                walk(std::slice::from_ref(one), &to, found);
            }
            continue;
        }
        for (lane, b) in s.blocks().into_iter().enumerate() {
            let mut to = at.to_vec();
            to.push(Node {
                of,
                lane,
                parts: matches!(s, Step::Branches(_) | Step::Race(_)),
                rounds,
            });
            walk(b, &to, found);
        }
    }
}

/// In how many loops both stand, if the two are played side by side.
fn beside(a: &[Node], b: &[Node]) -> Option<usize> {
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (x, y) = (a.get(same)?, b.get(same)?);
    let apart = x.of == y.of && x.parts;
    apart.then(|| a[..same].iter().filter(|n| n.rounds).count())
}

/// Which questions each step of the program moves, by the number of their
/// step and how many loops they share with it; and what is wrong with those
/// that would never find one.
pub fn aim(file: &mut File) -> Vec<String> {
    let mut wrong = vec![];
    let mut aims: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    let mut left: Vec<&Workflow> = file.workflows.iter().collect();
    while let Some(w) = left.pop() {
        let mut found = Found::default();
        walk(&w.body.steps, &[], &mut found);
        left.append(&mut found.inner);
        for (k, name, at) in &found.moves {
            let named = || found.asks.iter().filter(|(n, ..)| n == name);
            let its: Vec<(usize, usize)> = named()
                .filter_map(|(_, num, early, there)| match early {
                    true => Some((*num, 0)),
                    false => beside(there, at).map(|loops| (*num, loops)),
                })
                .collect();
            if its.is_empty() {
                let known = named().next().is_some();
                let asks = found.asks.iter().map(|(n, ..)| *n);
                wrong.push((k.line, never(file, w, name, known, k, asks)));
            }
            aims.insert(*k as *const Keep as usize, its);
        }
    }
    fn put(steps: &mut [Step], aims: &mut HashMap<usize, Vec<(usize, usize)>>) {
        for s in steps {
            if let Step::Keep(k) = s {
                let its = aims.remove(&(&*k as *const Keep as usize));
                if let (KeepOp::Move(m), Some(its)) = (&mut k.op, its) {
                    m.aims = its;
                }
            }
            if let Step::Workflow(w) = s {
                put(&mut w.body.steps, aims);
            }
            for b in s.blocks_mut() {
                put(b, aims);
            }
        }
    }
    for w in &mut file.workflows {
        put(&mut w.body.steps, &mut aims);
    }
    wrong.sort();
    wrong.into_iter().map(|(_, m)| m).collect()
}

fn never<'f>(
    file: &'f File,
    w: &Workflow,
    name: &str,
    known: bool,
    k: &Keep,
    asks: impl Iterator<Item = &'f str>,
) -> String {
    let (line, said) = (k.line, k.label());
    if known {
        return format!(
            "line {line}: `{said}` moves a question that is open while the step is played, and `{name}` is asked before it or after it: it stands beside the question, `race {{ ask ... }} or {{ wait for signal ...  {said} ... }}`, in another branch of a `parallel`, or the question is put as the workflow begins (`early: yes`)"
        );
    }
    if file.locks.iter().any(|l| l.name == name) {
        return format!(
            "line {line}: `{said}`: a lock is let go of where the block of its `hold` ends, whichever way it ends"
        );
    }
    let queues = file.queues.iter().map(|q| q.name.as_str());
    format!(
        "line {line}: `{said}`: `{name}` is no queue, and no question that `{}` asks{}",
        w.name,
        crate::check::near(name, asks.chain(queues))
    )
}
