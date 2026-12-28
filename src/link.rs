//! What is only known once every file of a program is read: which input a
//! value given by name goes to, which names are agents of the program and
//! which are values that hold one, and whether the agent a task of its own
//! names has a failure policy; and which workflows rest on the `on fail` of
//! an agent they are handed.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

struct Linker {
    workflows: HashMap<String, Vec<Param>>,
    agents: HashMap<String, Vec<Param>>,
    errs: Vec<String>,
}

fn takes(params: &[Param]) -> String {
    if params.is_empty() {
        return "nothing".to_string();
    }
    let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    names.join(", ")
}

/// The values in the order of the inputs they go to. One given by name
/// goes to its input; an input passed over takes its default. Given in
/// order already, they are answered as they are.
pub fn in_order(
    what: &str,
    args: &[Expr],
    names: &[Option<String>],
    params: &[Param],
) -> Result<Vec<Expr>, Vec<String>> {
    if names.is_empty() {
        return Ok(args.to_vec());
    }
    let mut errs = vec![];
    let mut slots: Vec<Option<Expr>> = params.iter().map(|_| None).collect();
    for (i, (name, value)) in names.iter().zip(args).enumerate() {
        let at = match name {
            None if i < params.len() => i,
            None => {
                errs.push(format!(
                    "{what} takes {} input(s): {}",
                    params.len(),
                    takes(params)
                ));
                continue;
            }
            Some(n) => match params.iter().position(|p| &p.name == n) {
                Some(at) => at,
                None => {
                    errs.push(format!(
                        "{what} has no input `{n}` (it takes: {})",
                        takes(params)
                    ));
                    continue;
                }
            },
        };
        if slots[at].is_some() {
            errs.push(format!("{what} is given `{}` twice", params[at].name));
            continue;
        }
        slots[at] = Some(value.clone());
    }
    while matches!(slots.last(), Some(None)) {
        slots.pop();
    }
    for (slot, p) in slots.iter_mut().zip(params) {
        if slot.is_none() {
            match &p.default {
                Some(d) => *slot = Some(d.clone()),
                None if errs.is_empty() => errs.push(format!(
                    "{what} is not given `{}`, which has no default",
                    p.name
                )),
                None => {}
            }
        }
    }
    if errs.is_empty() {
        Ok(slots.into_iter().flatten().collect())
    } else {
        Err(errs)
    }
}

impl Linker {
    fn in_order(
        &mut self,
        what: &str,
        args: &mut Vec<Expr>,
        names: &mut Vec<Option<String>>,
        params: &[Param],
        line: usize,
    ) {
        let given = std::mem::take(names);
        match in_order(what, args, &given, params) {
            Ok(ordered) => *args = ordered,
            Err(errs) => self
                .errs
                .extend(errs.into_iter().map(|e| format!("line {line}: {e}"))),
        }
    }

    /// An agent named where it works. A name that is no agent of the
    /// program is a value that holds one: whether such a value exists is
    /// looked at where its scope is known.
    fn agent(&mut self, r: &mut AgentRef) {
        match self.agents.get(&r.name).cloned() {
            Some(params) if r.path.is_empty() => {
                let what = format!("agent `{}`", r.name);
                self.in_order(&what, &mut r.args, &mut r.names, &params, r.line);
            }
            _ => {
                r.handed = true;
                r.names.clear();
            }
        }
    }

    fn actions(&mut self, acts: &mut [Action]) {
        for a in acts {
            if let Action::Escalate(r) = a {
                self.agent(r);
            }
        }
    }

    fn judges(&mut self, t: &mut Task) {
        for en in &mut t.ensures {
            if let Ensure::Judge(_, _, Some(by), _) = en {
                for r in &mut by.agents {
                    self.agent(r);
                }
            }
        }
    }

    fn body(&mut self, b: &mut Body) {
        for r in &mut b.agents {
            self.agent(r);
        }
        for h in &mut b.hooks {
            if let Hook::OnFail(acts, _) = h {
                self.actions(acts);
            }
        }
        self.steps(&mut b.steps);
    }

    fn steps(&mut self, steps: &mut [Step]) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    if let Some(by) = &mut t.by {
                        self.agent(by);
                    }
                    if let Some(h) = &mut t.hands {
                        let from = h.links.iter_mut().filter_map(|l| l.from.as_mut());
                        from.chain(&mut h.to).for_each(|r| self.agent(r));
                    }
                    if let Some(acts) = &mut t.on_fail {
                        self.actions(acts);
                    }
                    self.judges(t);
                }
                Step::Workflow(w) => {
                    for p in w.params.iter_mut().filter(|p| p.ty == Type::Agent) {
                        if let Some(Expr::Var(n)) = &p.default {
                            if self.agents.contains_key(n) {
                                p.default = Some(Expr::Rule(n.clone(), vec![]));
                            }
                        }
                    }
                    self.body(&mut w.body)
                }
                Step::Run(r) => self.run(r),
                Step::For(f) => self.steps(&mut f.steps),
                Step::If(i) => {
                    self.steps(&mut i.then);
                    self.steps(&mut i.els);
                }
                Step::Repeat(r) => self.steps(&mut r.steps),
                Step::Follow(f) => self.steps(&mut f.steps),
                Step::Parallel(list, _) | Step::Seq(list) => self.steps(list),
                Step::Hold(_)
                | Step::Race(_)
                | Step::Listen(_)
                | Step::Stages(_)
                | Step::Branches(_)
                | Step::Undo(_) => {
                    for b in s.blocks_mut() {
                        self.steps(b);
                    }
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, r: &mut Run) {
        let Some(params) = self.workflows.get(&r.target).cloned() else {
            r.names.clear();
            return;
        };
        let what = format!("`{}`", r.target);
        self.in_order(&what, &mut r.args, &mut r.names, &params, r.line);
        // A value that goes to an `Agent` input may name an agent outright;
        // anything else is a value like another, and must hold one.
        r.agents = r
            .args
            .iter()
            .zip(&params)
            .map(|(value, p)| {
                if p.ty != Type::Agent {
                    return None;
                }
                let mut named = value.as_agent(r.line)?;
                if !self.agents.contains_key(&named.name) {
                    return None;
                }
                self.agent(&mut named);
                Some(named)
            })
            .collect();
    }
}

/// The names a loop's own steps give a value to, each with its type where
/// the step says it: what is left of a round or an item when it ends, and
/// what the next one reads with `previous(name)`. A name given a value
/// inside an `if`, a `for` or a `repeat` of its own is gone by then.
pub fn loop_names(steps: &[Step], out: &mut Vec<(String, Option<Type>)>) {
    for s in steps {
        match s {
            Step::Task(t) => out.push((t.out_name.clone(), Some(t.out_type.clone()))),
            Step::Ask(a) => out.push((a.out_name.clone(), Some(a.out_type.clone()))),
            Step::Call(c) => out.push((c.out_name.clone(), Some(c.out_type.clone()))),
            Step::Let(name, _, _, ty) => out.push((name.clone(), ty.clone())),
            Step::Run(r) => out.push((r.out_name.clone(), None)),
            Step::Workflow(w) => out.extend(w.out_name.clone().map(|n| (n, None))),
            Step::For(f) => {
                out.extend(f.bind.clone().map(|n| (n, None)));
                out.extend(f.isolated.clone().map(|n| (n, None)));
                let work = f.again.as_ref().and_then(|a| a.work.clone());
                out.extend(work.map(|n| (n, None)));
            }
            Step::If(i) => out.extend(i.bind.clone().map(|n| (n, None))),
            Step::Race(r) => {
                out.extend(r.bind.clone().map(|n| (n, None)));
                out.extend(r.isolated.clone().map(|n| (n, None)));
            }
            Step::Repeat(r) => out.extend(r.bind.clone().map(|n| (n, None))),
            Step::Listen(l) => out.extend(l.bind.clone().map(|n| (n, None))),
            Step::Stages(g) => out.extend(g.bind.clone().map(|n| (n, None))),
            Step::WaitSignal(w) => out.extend(w.each().map(|(_, n)| (n.to_string(), None))),
            Step::WaitHeld(w) => out.extend(w.out_name.clone().map(|n| (n, None))),
            Step::Follow(f) => loop_names(&f.look, out),
            Step::Parallel(steps, _) | Step::Seq(steps) => loop_names(steps, out),
            // What one that may be left out makes may be `none`: its type is
            // not the one the step says.
            Step::Branches(b) => {
                for one in &b.list {
                    let from = out.len();
                    loop_names(&one.steps, out);
                    if one.maybe {
                        out[from..].iter_mut().for_each(|(_, ty)| *ty = None);
                    }
                }
            }
            // With an `else`, what either side makes is gone by then.
            Step::Hold(h) => {
                out.extend(h.bind.clone().map(|n| (n, None)));
                if h.els.is_none() {
                    out.extend(h.who.clone().map(|n| (n, None)));
                    loop_names(&h.steps, out);
                }
            }
            Step::Made(u) => out.push((u.name.clone(), u.ty())),
            _ => {}
        }
    }
}

/// Every name the steps of a workflow give a value to, however deep.
pub fn bound_names(steps: &[Step], out: &mut HashSet<String>) {
    for s in steps {
        match s {
            Step::Task(t) => {
                out.insert(t.out_name.clone());
            }
            Step::Workflow(w) => {
                out.extend(w.out_name.clone());
                out.extend(w.params.iter().map(|p| p.name.clone()));
                bound_names(&w.body.steps, out);
            }
            Step::Run(r) => {
                out.insert(r.out_name.clone());
            }
            Step::Ask(a) => {
                out.insert(a.out_name.clone());
            }
            Step::Call(c) => {
                out.insert(c.out_name.clone());
            }
            Step::Let(name, ..) => {
                out.insert(name.clone());
            }
            Step::Made(u) => {
                out.insert(u.name.clone());
            }
            Step::For(f) => {
                out.insert(f.var.clone());
                if crate::attributes::of_a_queue(&f.iter) {
                    out.insert(crate::attributes::key(&f.var));
                }
                out.extend(f.bind.clone());
                out.extend(f.isolated.clone());
                out.extend(f.again.as_ref().and_then(|a| a.work.clone()));
            }
            Step::If(i) => out.extend(i.bind.clone()),
            Step::Branches(b) => {
                out.extend(b.list.iter().filter_map(|b| match &b.after {
                    After::Items { name, .. } => name.clone(),
                    _ => None,
                }));
            }
            Step::Race(r) => {
                out.extend(r.bind.clone());
                out.extend(r.isolated.clone());
            }
            Step::Repeat(r) => out.extend(r.bind.clone()),
            Step::Listen(l) => out.extend(l.bind.clone()),
            Step::Stages(g) => {
                out.extend(g.bind.clone());
                let inputs = g.list.iter().flat_map(|s| &s.params);
                out.extend(inputs.map(|p| p.name.clone()));
            }
            Step::Hold(h) => {
                out.extend(h.bind.clone());
                out.extend(h.who.clone());
            }
            Step::WaitSignal(w) => {
                for (_, name) in w.each() {
                    out.insert(name.to_string());
                    out.insert(crate::attributes::key(name));
                }
            }
            Step::WaitHeld(w) => out.extend(w.out_name.clone()),
            Step::Watch(w) => {
                out.insert(w.item.clone());
                out.insert("sent".to_string());
            }
            _ => {}
        }
        for b in s.blocks() {
            bound_names(b, out);
        }
    }
}

/// `senior`, where nothing of that name holds a value, is the agent.
fn bare(e: &mut Expr, agents: &HashSet<String>, bound: &HashSet<String>, locals: &mut Vec<String>) {
    if let Expr::Var(n) = e {
        if agents.contains(n) && !bound.contains(n) && !locals.contains(n) {
            // One called like a function of the language, `max`, is the agent
            // here all the same: a function is called, `max(a, b)`.
            *e = match crate::expr::is_built_in(n) {
                true => Expr::Agent(AgentRef {
                    name: n.clone(),
                    args: vec![],
                    names: vec![],
                    handed: false,
                    path: vec![],
                    line: 0,
                }),
                false => Expr::Rule(n.clone(), vec![]),
            };
        }
        return;
    }
    for (inner, names) in e.inner_mut() {
        let before = locals.len();
        locals.extend(names);
        bare(inner, agents, bound, locals);
        locals.truncate(before);
    }
}

fn bare_body(b: &mut Body, agents: &HashSet<String>, bound: &HashSet<String>) {
    for e in b.exprs_mut() {
        bare(e, agents, bound, &mut vec![]);
    }
    bare_steps(&mut b.steps, agents, bound);
}

fn bare_steps(steps: &mut [Step], agents: &HashSet<String>, bound: &HashSet<String>) {
    for s in steps {
        for e in s.exprs_mut() {
            bare(e, agents, bound, &mut vec![]);
        }
        if let Step::Workflow(w) = s {
            bare_body(&mut w.body, agents, bound);
        }
        for b in s.blocks_mut() {
            bare_steps(b, agents, bound);
        }
    }
}

/// A program with one agent, which takes nothing: a workflow that names no
/// agent and holds a task with none of its own is done by that one.
fn sole_agent(file: &mut File) {
    let [only] = file.agents.as_slice() else {
        return;
    };
    if only.params.iter().any(|p| p.default.is_none()) {
        return;
    }
    // A task written once and run by name takes its agent from the
    // workflow that runs it.
    let lent: std::collections::HashSet<String> = file
        .workflows
        .iter()
        .filter(|w| {
            w.from_task && matches!(w.body.steps.first(), Some(Step::Task(t)) if t.by.is_none())
        })
        .map(|w| w.name.clone())
        .collect();
    fn unassigned(steps: &[Step], lent: &std::collections::HashSet<String>) -> bool {
        steps.iter().any(|s| match s {
            Step::Task(t) => t.by.is_none(),
            Step::Run(r) => lent.contains(&r.target),
            // One written inside is given its agent by the workflow around.
            Step::Workflow(w) => w.body.agents.is_empty() && unassigned(&w.body.steps, lent),
            _ => s.blocks().iter().any(|b| unassigned(b, lent)),
        })
    }
    let (name, line) = (only.name.clone(), only.line);
    for w in &mut file.workflows {
        if !w.from_task && w.body.agents.is_empty() && unassigned(&w.body.steps, &lent) {
            w.body.agent_unsaid = true;
            w.body.agents.push(AgentRef {
                name: name.clone(),
                args: vec![],
                names: vec![],
                handed: false,
                path: vec![],
                line,
            });
        }
    }
}

/// Settles what the parser could not, file by file. What it refuses is said
/// as the compiler says it.
pub fn link(file: &mut File) -> Vec<String> {
    sole_agent(file);
    crate::whole::spell_out(file);
    // The workflows tasks are offered as tools: tools from here on.
    let offered = crate::offered::link(file);
    if !offered.is_empty() {
        return offered;
    }
    crate::deep::mark(file);
    let with_policy: Vec<String> = file
        .agents
        .iter()
        .filter(|a| a.on_fail.is_some())
        .map(|a| a.name.clone())
        .collect();
    let mut l = Linker {
        workflows: file
            .workflows
            .iter()
            .map(|w| (w.name.clone(), w.params.clone()))
            .collect(),
        agents: file
            .agents
            .iter()
            .map(|a| (a.name.clone(), a.params.clone()))
            .collect(),
        errs: vec![],
    };
    // An agent's bare name is that agent, wherever no value bears the name:
    // `let who = senior`, `[checker, senior]`, `who == senior`.
    let agents: HashSet<String> = file.agents.iter().map(|a| a.name.clone()).collect();
    let nothing = HashSet::new();
    // In a test, as in a workflow: `expect result == senior`. A name a run
    // gives a value to (a step's, an input's, `result`) is that value.
    let mut run_names: HashSet<String> = ["result".to_string()].into();
    for w in &file.workflows {
        run_names.extend(w.params.iter().map(|p| p.name.clone()));
        run_names.extend(w.out_name.clone());
        bound_names(&w.body.steps, &mut run_names);
    }
    for t in &mut file.tests {
        t.plays_mut(&mut |t| {
            for (_, value) in &mut t.args {
                bare(value, &agents, &nothing, &mut vec![]);
            }
            let told = t.said.iter_mut().chain(&mut t.also);
            for e in told.flat_map(|s| s.exprs_mut()) {
                bare(e, &agents, &nothing, &mut vec![]);
            }
            if let Some(body) = t.hook.as_mut().and_then(|h| h.said_mut()) {
                bare(body, &agents, &nothing, &mut vec![]);
            }
            for s in &mut t.steps {
                let each = |e: &mut Expr| bare(e, &agents, &run_names, &mut vec![]);
                match s {
                    TestStep::Expect(Expectation::Expr(e, _), _)
                    | TestStep::Expect(Expectation::Rows { are: e, .. }, _)
                    | TestStep::Expect(Expectation::Snapshot { of: e, .. }, _)
                    | TestStep::Given(_, e)
                    | TestStep::Answer(_, _, Some(e), ..) => each(e),
                    TestStep::Signal(s) => s.exprs_mut().for_each(each),
                    TestStep::Webhook(call) => call.said_mut().into_iter().for_each(each),
                    TestStep::ItemHand(h) => h.exprs_mut().for_each(each),
                    TestStep::Fork(fork) => fork.set.iter_mut().for_each(|(_, e)| each(e)),
                    TestStep::Expect(other, _) => {
                        for (_, e) in other.seen_mut().iter_mut().flat_map(|c| &mut c.args) {
                            each(e);
                        }
                    }
                    TestStep::Task(_, attempts, _) => {
                        for a in attempts {
                            a.values_mut().for_each(&each);
                        }
                    }
                    _ => {}
                }
            }
        });
    }
    for a in &mut file.agents {
        let own: HashSet<String> = a.params.iter().map(|p| p.name.clone()).collect();
        for d in a.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            bare(d, &agents, &nothing, &mut vec![]);
        }
        if let Some((acts, _)) = &mut a.on_fail {
            let mut all = vec![];
            actions_mut(acts, &mut all);
            for e in all {
                bare(e, &agents, &own, &mut vec![]);
            }
        }
    }
    for r in &mut file.rules {
        let own: HashSet<String> = r.params.iter().map(|p| p.name.clone()).collect();
        bare(&mut r.body, &agents, &own, &mut vec![]);
    }
    for d in &mut file.fns {
        let mut own: HashSet<String> = HashSet::new();
        for p in &mut d.params {
            if let Some(x) = &mut p.default {
                bare(x, &agents, &own, &mut vec![]);
            }
            own.insert(p.name.clone());
        }
        let mut locals = vec![];
        for (name, e) in &mut d.body.lets {
            bare(e, &agents, &own, &mut locals);
            locals.push(name.clone());
        }
        bare(&mut d.body.value, &agents, &own, &mut locals);
    }
    for w in &mut file.workflows {
        for d in w.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            bare(d, &agents, &nothing, &mut vec![]);
        }
        for s in &mut w.body.schedules {
            for (_, value) in &mut s.inputs {
                bare(value, &agents, &nothing, &mut vec![]);
            }
        }
        // Every name the workflow gives a value to, however deep: a name
        // that is a value somewhere in it is never read as the agent.
        let mut names: HashSet<String> = w.params.iter().map(|p| p.name.clone()).collect();
        names.extend(w.out_name.clone());
        bound_names(&w.body.steps, &mut names);
        bare_body(&mut w.body, &agents, &names);
        l.body(&mut w.body);
        if w.from_task {
            if let Some(Step::Task(t)) = w.body.steps.first() {
                w.by_has_policy =
                    t.by.as_ref()
                        .is_some_and(|b| !b.handed && with_policy.contains(&b.name));
            }
        }
    }
    for a in &mut file.agents {
        if let Some((acts, _)) = &mut a.on_fail {
            l.actions(acts);
        }
    }
    lean(file);
    l.errs
}

/// Where the agents go, once every name is settled: which inputs a
/// workflow rests on, and which of its names.
pub fn lean(file: &mut File) {
    let flow = crate::flow::analyze(file);
    for w in &mut file.workflows {
        w.leans = flow.leans.get(&w.name).cloned().unwrap_or_default();
        w.rests = flow.rests.get(&w.name).cloned().unwrap_or_default();
    }
}
