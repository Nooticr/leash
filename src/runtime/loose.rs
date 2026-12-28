//! What follows a line of the record: the hooks on it, what a task does once
//! its result is written, the runs that begin because something changed. The
//! process of a run may end between the two, so a run that goes on does it for
//! the last line of each of its branches. What was done already is not done
//! twice: each has a place of its own on the record.

use super::*;

/// Written by the hooks on a line, right after it.
fn of_a_hook(e: &Value) -> bool {
    match e["kind"].as_str().unwrap_or("") {
        "hook.fired" | "handler.called" | "handler.failed" | "notify.sent" => true,
        "signal.emitted" => at(e).contains('@'),
        "tool.denied" => {
            let of = e["data"]["tool"].as_str();
            of.is_some_and(|t| t.starts_with("handler "))
        }
        _ => false,
    }
}

/// Written after the result of a task, before all that follows it is done.
fn of_a_result(e: &Value) -> bool {
    matches!(e["kind"].as_str(), Some("memory.written" | "when.began"))
}

/// Written at any moment, by others than the steps of the run.
const BESIDE: [&str; 5] = [
    "ask.answered",
    "run.paused",
    "run.resumed",
    "task.paused",
    "task.told",
];

/// The lines by which a run changes what begins others.
const CHANGES: [&str; 9] = [
    "note.written",
    "metric.posted",
    "queue.put",
    "queue.taken",
    "queue.closed",
    "queue.marked",
    "queue.handed",
    "queue.refused",
    "queue.released",
];

fn at(e: &Value) -> &str {
    e["addr"].as_str().unwrap_or("")
}

#[derive(Debug, Default)]
pub(super) struct Loose {
    /// The oldest first.
    lines: Vec<Value>,
    /// The tasks whose result is one of them.
    ended: HashSet<String>,
    /// How many people of a role the hooks on them told, at a step.
    said: HashMap<(String, String), usize>,
}

/// One of the places, side by side with others, that a step stands in.
#[derive(Debug, Clone)]
enum Way {
    /// A branch: the line of the block, and which it is.
    Branch(usize, usize),
    /// An item of the loop that is the `seq`th.
    Item(usize),
}

/// The steps of a workflow that stand in branches, by their numbers.
fn ways(steps: &[Step], around: &[Way], out: &mut HashMap<usize, Vec<Way>>) {
    for s in steps {
        if let (Some(n), false) = (s.num(), around.is_empty()) {
            out.insert(n, around.to_vec());
        }
        let within = |way: Way| around.iter().cloned().chain([way]).collect::<Vec<_>>();
        match s {
            Step::Parallel(list, line) => {
                for (i, one) in list.iter().enumerate() {
                    let one = std::slice::from_ref(one);
                    ways(one, &within(Way::Branch(*line, i)), out);
                }
            }
            Step::Branches(_) | Step::Race(_) => {
                for (i, b) in s.blocks().into_iter().enumerate() {
                    ways(b, &within(Way::Branch(s.line(), i)), out);
                }
            }
            Step::For(f) if f.parallel.is_some() => ways(&f.steps, &within(Way::Item(f.seq)), out),
            s => s.blocks().into_iter().for_each(|b| ways(b, around, out)),
        }
    }
}

fn numbered(steps: &[Step], num: usize) -> Option<&Step> {
    steps.iter().find_map(|s| match s.num() == Some(num) {
        true => Some(s),
        false => s.blocks().into_iter().find_map(|b| numbered(b, num)),
    })
}

/// The number in a part of an address, and the rounds of the loops around it.
fn parts(part: &str) -> (Option<usize>, Vec<&str>) {
    let end = part.find(|c: char| !c.is_ascii_digit());
    let (num, mut rest) = part.split_at(end.unwrap_or(part.len()));
    let mut rounds = vec![];
    while let Some((i, r)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        rounds.push(i);
        rest = r;
    }
    (num.parse().ok(), rounds)
}

/// A workflow, and those of its steps that stand in branches.
type Branched<'f> = (&'f Workflow, HashMap<usize, Vec<Way>>);

/// Tells the branch of a run that an address is in.
struct Lanes<'f> {
    file: &'f File,
    top: &'f Workflow,
    /// The workflow at an address, and its steps that stand in branches.
    of: HashMap<String, Option<Branched<'f>>>,
    /// Which of the rounds in an address are those of a loop: by the workflow
    /// it is in, and which of its loops.
    depth: HashMap<(String, usize), usize>,
}

impl<'f> Lanes<'f> {
    fn new(file: &'f File, top: &'f Workflow, j: &Journal) -> Lanes<'f> {
        let mut depth = HashMap::new();
        for e in j.of_kind("loop.expanded") {
            let seq = e["data"]["seq"].as_u64().unwrap_or(0) as usize;
            // It stands at its workflow, in the rounds around it: `1.4[2][0]`
            // is of `1.4[2]` if that is one, and else of `1.4`.
            let (mut frame, mut rounds) = (at(e), 0);
            loop {
                depth.insert((frame.to_string(), seq), rounds);
                match frame.strip_suffix(']').and_then(|f| f.rfind('[')) {
                    Some(i) => (frame, rounds) = (&frame[..i], rounds + 1),
                    None => break,
                }
            }
        }
        Lanes {
            file,
            top,
            of: HashMap::new(),
            depth,
        }
    }

    fn workflow(&mut self, frame: &str) -> Option<&Branched<'f>> {
        if !self.of.contains_key(frame) {
            let its = match frame.rsplit_once('.') {
                None => Some(self.top),
                Some((around, last)) => {
                    let file = self.file;
                    let step = parts(last).0.and_then(|n| {
                        let w: &'f Workflow = self.workflow(around)?.0;
                        numbered(&w.body.steps, n)
                    });
                    match step {
                        Some(Step::Run(r)) => file.workflow(&r.target),
                        Some(Step::Workflow(w)) => Some(w),
                        _ => None,
                    }
                }
            };
            let its = its.map(|w| {
                let mut out = HashMap::new();
                ways(&w.body.steps, &[], &mut out);
                (w, out)
            });
            self.of.insert(frame.to_string(), its);
        }
        self.of.get(frame).and_then(Option::as_ref)
    }

    /// The branches an address is in, the outermost first.
    fn lane(&mut self, addr: &str) -> Vec<String> {
        let addr = addr.split(['#', '@']).next().unwrap_or(addr);
        let mut out = vec![];
        for (dot, _) in addr.match_indices('.') {
            let frame = &addr[..dot];
            let part = addr[dot + 1..].split('.').next().unwrap_or("");
            let (Some(num), rounds) = parts(part) else {
                break;
            };
            let Some((_, all)) = self.workflow(frame) else {
                break;
            };
            for way in all.get(&num).cloned().unwrap_or_default() {
                match way {
                    Way::Branch(line, i) => out.push(format!("{frame}:{line}.{i}")),
                    Way::Item(n) => {
                        let nth = self.depth.get(&(frame.to_string(), n));
                        let nth = nth.and_then(|d| rounds.get(*d));
                        out.push(format!("{frame}:{n}[{}]", nth.unwrap_or(&"")));
                    }
                }
            }
        }
        out
    }
}

/// The last lines of each branch, back to the first that no hook wrote.
fn last_lines(file: &File, top: &Workflow, j: &Journal) -> Loose {
    let mut out = Loose::default();
    let mut lanes = Lanes::new(file, top, j);
    // The branches something was found in; whether more is to be found at the
    // step it was at; and those around them.
    let mut found: HashMap<Vec<String>, Option<String>> = HashMap::new();
    let mut around: HashSet<Vec<String>> = HashSet::new();
    for e in j.events.iter().rev() {
        let kind = e["kind"].as_str().unwrap_or("");
        if BESIDE.contains(&kind) {
            continue;
        }
        let step = at(e).split('@').next().unwrap_or("").to_string();
        let lane = lanes.lane(at(e));
        let within = (0..=lane.len()).find(|n| found.contains_key(&lane[..*n]));
        let goes_on = match within {
            Some(n) if n == lane.len() => found.get_mut(&lane).expect("just found"),
            Some(n) => {
                found.insert(lane[..n].to_vec(), None);
                continue;
            }
            None if !around.contains(&lane) => {
                (0..lane.len()).for_each(|n| {
                    around.insert(lane[..n].to_vec());
                });
                found
                    .entry(lane.clone())
                    .or_insert_with(|| Some(step.clone()))
            }
            _ => continue,
        };
        if goes_on.as_ref() != Some(&step) {
            *goes_on = None;
        } else {
            if !of_a_hook(e) && !of_a_result(e) {
                *goes_on = None;
            }
            if kind == "notify.sent" {
                let to = e["data"]["to"].as_str().unwrap_or("").to_string();
                *out.said.entry((step.clone(), to)).or_default() += 1;
            }
            if kind == "task.done" {
                out.ended.insert(step);
            }
            out.lines.push(e.clone());
        }
        // Whatever came before is before something the whole run did since.
        if found.get(&[] as &[String]) == Some(&None) {
            break;
        }
    }
    out.lines.reverse();
    out
}

impl<'a, 'h> Runtime<'a, 'h> {
    /// A run that goes on: what it may have left undone.
    pub(super) fn left_undone(&mut self, wf: &Workflow) {
        let file = self.file;
        let all = self.journal.with(|j| last_lines(file, wf, j));
        self.loose = (!all.lines.is_empty()).then(|| Arc::new(Mutex::new(all)));
    }

    /// What no step of it comes by again: a rest that began with what it
    /// asked, and the runs that begin because of what it changed.
    pub(super) fn tells_of_it(&mut self) {
        self.rests_said();
        if crate::when::lines(self.file).next().is_none() {
            return;
        }
        let last = self.journal.with(|j| {
            let mut all = j.events.iter().rev();
            let e = all.find(|e| CHANGES.contains(&e["kind"].as_str().unwrap_or("")))?;
            Some((at(e).to_string(), e["path"].as_str()?.to_string()))
        });
        if let Some((a, p)) = last {
            // Not told: a server looks at it too.
            let _ = self.wrote(&a, &p, crate::when::Wrote::Any);
        }
    }

    fn rests_said(&mut self) {
        let agents = self.file.agents.iter().filter(|x| x.rest.is_some());
        let sets = self.file.tools.iter().filter(|x| x.rest.is_some());
        let all: Vec<(&str, &str, String)> = agents
            .map(|x| ("agent", x.name.as_str(), x.name.clone()))
            .chain(sets.map(|x| ("service", x.name.as_str(), crate::rest::of_set(&x.name))))
            .collect();
        for (what, name, agent) in all {
            let Ok(kept) = self.keeps_rest("", crate::rest::Rop::Look { agent }) else {
                continue;
            };
            let by = kept["by"].as_str().unwrap_or("");
            let Some(rest) = by
                .strip_prefix(&self.run_id)
                .and_then(|r| r.strip_prefix(':'))
            else {
                continue;
            };
            let a = rest.split(':').next().unwrap_or(rest).to_string();
            let kind = format!("{what}.rests");
            let (said, path, tries) = self.journal.with(|j| {
                let its =
                    |e: &Value| e["data"][what] == name && e["data"]["until"] == kept["until"];
                let path = j.at(&a).next_back().and_then(|e| e["path"].as_str());
                let path = path.unwrap_or("").to_string();
                (j.of_kind(&kind).any(its), path, j.started(&a))
            });
            if !said {
                self.rests(&a, &path, what, name, tries, &kept);
            }
        }
    }

    /// `agent.rests`, `service.rests`: what is left alone, by what the board
    /// says of it.
    pub(super) fn rests(
        &mut self,
        a: &str,
        p: &str,
        what: &str,
        name: &str,
        attempt: u32,
        kept: &Value,
    ) {
        let n = match what {
            "agent" => attempt,
            _ => crate::journal::key_of(&[name, &kept["until"].to_string()]),
        };
        let data = json!({what: name, "failures": kept["n"], "until": kept["until"], "reason": kept["why"]});
        self.emit(a, p, &format!("{what}.rests"), n, data);
    }

    /// The step is come by again: the hooks on the last lines it wrote.
    pub(super) fn hooks_again(&mut self, s: &Step, addr: &str, idx: &str) {
        let (Some(loose), Some(num)) = (self.loose.clone(), s.num()) else {
            return;
        };
        let step = format!("{addr}.{num}{idx}");
        let its = |e: &Value| {
            let rest = at(e).strip_prefix(&step);
            // What a workflow says of itself has its own hooks around it.
            let of_flow = e["kind"]
                .as_str()
                .is_some_and(|k| k.starts_with("workflow."));
            !of_flow
                && rest.is_some_and(|r| {
                    r.is_empty() || (r.starts_with(['#', '@']) && !r.contains('.'))
                })
        };
        let lines: Vec<Value> = {
            let mut l = loose.lock().unwrap_or_else(|e| e.into_inner());
            let (its, others) = std::mem::take(&mut l.lines).into_iter().partition(its);
            l.lines = others;
            its
        };
        for (i, e) in lines.iter().enumerate() {
            // Its own notice, or its own signal: not one of a hook's.
            let own = i == 0
                && match (s, e["kind"].as_str()) {
                    (Step::Say(_), Some("notify.sent")) => true,
                    (Step::Emit(_), Some("signal.emitted")) => !at(e).contains('@'),
                    _ => false,
                };
            if own {
                self.said_already(at(e), e["data"]["to"].as_str().unwrap_or(""));
            }
            if own || !of_a_hook(e) {
                self.once_more(|me| me.hooks_on(e));
            }
        }
    }

    /// A line this run holds already is come by again.
    pub(super) fn line_again(&mut self, addr: &str, kind: &str, n: u32) {
        let Some(loose) = self.loose.clone() else {
            return;
        };
        let base = format!("{addr}|{kind}|{n}|");
        let line = {
            let mut l = loose.lock().unwrap_or_else(|e| e.into_inner());
            let its = |e: &Value| e["k"].as_str().is_some_and(|k| k.starts_with(&base));
            let i = l.lines.iter().position(|e| its(e) && !of_a_hook(e));
            i.map(|i| l.lines.remove(i))
        };
        if let Some(e) = line {
            self.once_more(|me| me.hooks_on(&e));
        }
    }

    /// The task is done, by the record: whether what it does after may not be.
    pub(super) fn ended_there(&self, a: &str) -> bool {
        self.loose.as_ref().is_some_and(|l| {
            let mut l = l.lock().unwrap_or_else(|e| e.into_inner());
            l.ended.remove(a)
        })
    }

    /// Whom these told already is not told again, whatever the words now are.
    pub(super) fn once_more(&mut self, f: impl FnOnce(&mut Self)) {
        let was = std::mem::replace(&mut self.again, true);
        f(self);
        self.again = was;
    }

    /// One of the notices that stand there is this one.
    pub(super) fn said_already(&self, addr: &str, to: &str) -> bool {
        let Some(loose) = &self.loose else {
            return false;
        };
        let mut l = loose.lock().unwrap_or_else(|e| e.into_inner());
        match l.said.get_mut(&(addr.to_string(), to.to_string())) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    }
}
