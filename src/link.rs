//! What is only known once every file of a program is read: which input a
//! value given by name goes to, which names are agents handed to a workflow,
//! and whether the agent a task of its own names has a failure policy.

use crate::ast::*;
use std::collections::HashMap;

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

impl Linker {
    /// The values in the order of the inputs they go to. One given by name
    /// goes to its input; an input passed over takes its default.
    fn in_order(
        &mut self,
        what: &str,
        args: &mut Vec<Expr>,
        names: &mut Vec<Option<String>>,
        params: &[Param],
        line: usize,
    ) {
        if names.is_empty() {
            return;
        }
        let given = std::mem::take(names);
        let values = std::mem::take(args);
        let mut slots: Vec<Option<Expr>> = params.iter().map(|_| None).collect();
        let mut ok = true;
        for (i, (name, value)) in given.into_iter().zip(values).enumerate() {
            let at = match &name {
                None if i < params.len() => i,
                None => {
                    self.errs.push(format!(
                        "line {line}: {what} takes {} input(s): {}",
                        params.len(),
                        takes(params)
                    ));
                    ok = false;
                    continue;
                }
                Some(n) => match params.iter().position(|p| &p.name == n) {
                    Some(at) => at,
                    None => {
                        self.errs.push(format!(
                            "line {line}: {what} has no input `{n}` (it takes: {})",
                            takes(params)
                        ));
                        ok = false;
                        continue;
                    }
                },
            };
            if slots[at].is_some() {
                self.errs.push(format!(
                    "line {line}: {what} is given `{}` twice",
                    params[at].name
                ));
                ok = false;
                continue;
            }
            slots[at] = Some(value);
        }
        while matches!(slots.last(), Some(None)) {
            slots.pop();
        }
        for (slot, p) in slots.iter_mut().zip(params) {
            if slot.is_none() {
                match &p.default {
                    Some(d) => *slot = Some(d.clone()),
                    None if ok => {
                        self.errs.push(format!(
                            "line {line}: {what} is not given `{}`, which has no default",
                            p.name
                        ));
                        ok = false;
                    }
                    None => {}
                }
            }
        }
        *args = slots.into_iter().flatten().collect();
    }

    /// An agent named where it works. `handed` are the inputs of the
    /// workflow around it that are agents.
    fn agent(&mut self, r: &mut AgentRef, handed: &[String]) {
        if handed.contains(&r.name) {
            r.handed = true;
            if !r.args.is_empty() {
                self.errs.push(format!(
                    "line {}: `{}` is an agent handed to this workflow: it comes with what it was given, so it is named alone",
                    r.line, r.name
                ));
            }
            r.names.clear();
            return;
        }
        match self.agents.get(&r.name).cloned() {
            Some(params) => {
                let what = format!("agent `{}`", r.name);
                self.in_order(&what, &mut r.args, &mut r.names, &params, r.line);
            }
            None => r.names.clear(),
        }
    }

    fn actions(&mut self, acts: &mut [Action], handed: &[String]) {
        for a in acts {
            if let Action::Escalate(r) = a {
                self.agent(r, handed);
            }
        }
    }

    fn body(&mut self, b: &mut Body, handed: &[String]) {
        for r in &mut b.agents {
            self.agent(r, handed);
        }
        for h in &mut b.hooks {
            if let Hook::OnFail(acts, _) = h {
                self.actions(acts, handed);
            }
        }
        self.steps(&mut b.steps, handed);
    }

    fn steps(&mut self, steps: &mut [Step], handed: &[String]) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    if let Some(by) = &mut t.by {
                        self.agent(by, handed);
                    }
                    if let Some(acts) = &mut t.on_fail {
                        self.actions(acts, handed);
                    }
                }
                Step::Workflow(w) => self.body(&mut w.body, handed),
                Step::Run(r) => self.run(r, handed),
                Step::For(f) => self.steps(&mut f.steps, handed),
                Step::If(i) => {
                    self.steps(&mut i.then, handed);
                    self.steps(&mut i.els, handed);
                }
                Step::Repeat(r) => self.steps(&mut r.steps, handed),
                Step::Parallel(list, _) | Step::Seq(list) => self.steps(list, handed),
                _ => {}
            }
        }
    }

    fn run(&mut self, r: &mut Run, handed: &[String]) {
        let Some(params) = self.workflows.get(&r.target).cloned() else {
            r.names.clear();
            return;
        };
        let what = format!("`{}`", r.target);
        self.in_order(&what, &mut r.args, &mut r.names, &params, r.line);
        // A value that goes to an `Agent` input names an agent.
        r.agents = r
            .args
            .iter()
            .zip(&params)
            .map(|(value, p)| {
                if p.ty != Type::Agent {
                    return None;
                }
                match value.as_agent(r.line) {
                    Some(mut named) => {
                        self.agent(&mut named, handed);
                        Some(named)
                    }
                    None => {
                        self.errs.push(format!(
                            "line {}: `{}` takes an agent as `{}`: name one, `senior` or `senior(value)`",
                            r.line, r.target, p.name
                        ));
                        None
                    }
                }
            })
            .collect();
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
    for w in &mut file.workflows {
        let handed: Vec<String> = w
            .params
            .iter()
            .filter(|p| p.ty == Type::Agent)
            .map(|p| p.name.clone())
            .collect();
        l.body(&mut w.body, &handed);
        if w.from_task {
            if let Some(Step::Task(t)) = w.body.steps.first() {
                w.by_has_policy =
                    t.by.as_ref()
                        .is_some_and(|b| !b.handed && with_policy.contains(&b.name));
            }
        }
    }
    // An agent's own `on fail` reads the agent's inputs: none is an agent.
    for a in &mut file.agents {
        if let Some((acts, _)) = &mut a.on_fail {
            l.actions(acts, &[]);
        }
    }
    l.errs
}
