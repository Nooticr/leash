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
                    if let Some(acts) = &mut t.on_fail {
                        self.actions(acts);
                    }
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
                Step::Parallel(list, _) | Step::Seq(list) => self.steps(list),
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

/// What is said when an agent with no `on fail` is handed to a workflow
/// that rests on it.
pub fn unheard(workflow: &str, input: &str, agent: &str) -> String {
    format!(
        "`{workflow}` leaves what happens on a failure to the agent it is handed as `{input}`, and agent `{agent}` has no `on fail`: give `{agent}` one, or `{workflow}`"
    )
}

/// Finds the inputs a workflow leans on: agents handed to it whose own
/// `on fail` is all a task has. `direct` are those a task of the workflow
/// itself rests on; `passes` those it hands on to another workflow.
struct Lean<'f> {
    file: &'f File,
    direct: HashSet<(String, String)>,
    passes: Vec<((String, String), (String, String))>,
}

impl<'f> Lean<'f> {
    fn is_input<'r>(r: Option<&'r AgentRef>, inputs: &HashSet<&str>) -> Option<&'r str> {
        r.filter(|r| r.handed && r.path.is_empty() && inputs.contains(r.name.as_str()))
            .map(|r| r.name.as_str())
    }

    fn body(
        &mut self,
        top: &str,
        b: &'f Body,
        inputs: &HashSet<&str>,
        has_fail: bool,
        first: Option<&'f AgentRef>,
    ) {
        let has_fail = has_fail || b.hooks.iter().any(|h| matches!(h, Hook::OnFail(..)));
        let first = b.agents.first().or(first);
        self.steps(top, &b.steps, inputs, has_fail, first);
    }

    fn steps(
        &mut self,
        top: &str,
        steps: &'f [Step],
        inputs: &HashSet<&str>,
        has_fail: bool,
        first: Option<&'f AgentRef>,
    ) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    if t.on_fail.is_none() && !has_fail {
                        if let Some(p) = Self::is_input(t.by.as_ref().or(first), inputs) {
                            self.direct.insert((top.to_string(), p.to_string()));
                        }
                    }
                }
                // What a nested workflow is given under a name is its own:
                // the name no longer says the input.
                Step::Workflow(w) => {
                    let mut inner = inputs.clone();
                    for p in &w.params {
                        inner.remove(p.name.as_str());
                    }
                    self.body(top, &w.body, &inner, has_fail, first);
                }
                Step::Run(r) => {
                    let Some(target) = self.file.workflow(&r.target) else {
                        continue;
                    };
                    // A task of its own works under the policy of whoever
                    // runs it, when there is one.
                    let covered = target.from_task && has_fail;
                    if let (true, false, Some(Step::Task(t))) =
                        (target.from_task, has_fail, target.body.steps.first())
                    {
                        if t.on_fail.is_none() && t.by.is_none() {
                            if let Some(p) = Self::is_input(first, inputs) {
                                self.direct.insert((top.to_string(), p.to_string()));
                            }
                        }
                    }
                    for (param, value) in target.params.iter().zip(&r.args) {
                        if let (Type::Agent, Expr::Var(n), false) = (&param.ty, value, covered) {
                            if inputs.contains(n.as_str()) {
                                self.passes.push((
                                    (top.to_string(), n.clone()),
                                    (target.name.clone(), param.name.clone()),
                                ));
                            }
                        }
                    }
                }
                _ => {
                    for b in s.blocks() {
                        self.steps(top, b, inputs, has_fail, first);
                    }
                }
            }
        }
    }
}

fn leans(file: &File) -> HashSet<(String, String)> {
    let mut l = Lean {
        file,
        direct: HashSet::new(),
        passes: vec![],
    };
    for w in &file.workflows {
        let inputs: HashSet<&str> = w
            .params
            .iter()
            .filter(|p| p.ty == Type::Agent)
            .map(|p| p.name.as_str())
            .collect();
        if !inputs.is_empty() {
            l.body(&w.name, &w.body, &inputs, false, None);
        }
    }
    // Handing an agent on to a workflow that leans on it is leaning on it.
    let mut found = l.direct;
    loop {
        let before = found.len();
        for (from, to) in &l.passes {
            if found.contains(to) {
                found.insert(from.clone());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// Settles what the parser could not, file by file. What it refuses is said
/// as the compiler says it.
pub fn link(file: &mut File) -> Vec<String> {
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
    // Where an `Agent` is wanted outright (the default of an input, what a
    // schedule or a test gives one), an agent's bare name is that agent.
    let bare = |e: &mut Expr, agents: &HashMap<String, Vec<Param>>| {
        if let Expr::Var(n) = e {
            if agents.contains_key(n) {
                *e = Expr::Rule(n.clone(), vec![]);
            }
        }
    };
    for t in &mut file.tests {
        let Some(params) = l.workflows.get(&t.workflow) else {
            continue;
        };
        for (name, value) in &mut t.args {
            if params
                .iter()
                .any(|p| &p.name == name && p.ty == Type::Agent)
            {
                bare(value, &l.agents);
            }
        }
    }
    for w in &mut file.workflows {
        for p in w.params.iter_mut().filter(|p| p.ty == Type::Agent) {
            if let Some(d) = &mut p.default {
                bare(d, &l.agents);
            }
        }
        for s in &mut w.body.schedules {
            for (name, value) in &mut s.inputs {
                if w.params
                    .iter()
                    .any(|p| &p.name == name && p.ty == Type::Agent)
                {
                    bare(value, &l.agents);
                }
            }
        }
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
    let found = leans(file);
    for w in &mut file.workflows {
        w.leans = w
            .params
            .iter()
            .filter(|p| found.contains(&(w.name.clone(), p.name.clone())))
            .map(|p| p.name.clone())
            .collect();
    }
    l.errs
}
