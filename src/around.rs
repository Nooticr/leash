//! `around call when step.name != "clock.now" { ... proceed ... }`: steps
//! that are played before and after each step of a kind, written once.
//!
//! They are written into the workflow before anything of it is checked: past
//! this, no pass and no run knows of an `around`. So what they cost, whose
//! texts they read, how they are played again and what a plan shows of them
//! is what it is for steps written by hand. What is written in has numbers
//! past the last of the workflow: the addresses of the others do not move.

use crate::ast::{ends, Around, Expr, File, Run, Step, StructItem, Workflow};
use crate::expr;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The name its steps read of the one they stand around.
const STEP: &str = "step";

/// What may be named after `around`, beside `step` for any of them.
pub const KINDS: [&str; 19] = [
    "task", "call", "run", "spawn", "ask", "wait", "emit", "say", "notify", "post", "for",
    "repeat", "try", "race", "parallel", "listen", "stages", "follow", "hold",
];

/// What a program tells of its workflows, for the steps that run them.
struct Known {
    /// Whether it is written as a `task`, and its inputs: each name, and
    /// whether it holds an agent.
    flows: HashMap<String, (bool, Vec<(String, bool)>)>,
    /// The full name of each tool a `call` names alone.
    tools: HashMap<String, String>,
}

/// The run that `run review(x) -> r { within: 20m  on fail { ... } }` is
/// played as: it is one step, however it is held.
fn held(s: &Step) -> Option<&Run> {
    let Step::For(f) = s else { return None };
    f.again.as_ref()?;
    let first = match f.steps.first() {
        Some(Step::Race(r)) if r.limit.is_some() => r.ways.first()?.first(),
        other => other,
    };
    match first {
        Some(Step::Run(r)) if r.out_name.starts_with('_') => Some(r),
        _ => None,
    }
}

impl Known {
    /// The kind of a step and its name, as `step.kind` and `step.name` say
    /// them. None for what is no work of its own: a `let`, an `if`, a `return`.
    fn of(&self, s: &Step) -> Option<(String, String)> {
        let run = |r: &Run| {
            let task = self.flows.get(&r.target).is_some_and(|(task, _)| *task);
            let kind = match (r.background, task) {
                (true, _) => "spawn",
                (_, true) => "task",
                _ => "run",
            };
            (kind.to_string(), r.target.clone())
        };
        let named = |kind: &str, name: &Option<String>| {
            let name = name.as_deref().filter(|n| !n.contains('\u{b7}'));
            Some((kind.to_string(), name.unwrap_or(kind).to_string()))
        };
        let said = |kind: &str, name: &str| Some((kind.to_string(), name.to_string()));
        match s {
            Step::Task(t) => said("task", &t.name),
            Step::Workflow(w) => said("run", &w.name),
            Step::Run(r) if r.again => None,
            Step::Run(r) => Some(run(r)),
            Step::Call(c) => said("call", self.tools.get(&c.tool).unwrap_or(&c.tool)),
            Step::Ask(a) => said("ask", &a.out_name),
            Step::Wait(w) if w.limit => None,
            Step::Wait(w) => said("wait", &w.time),
            Step::WaitSignal(w) => said("wait", &w.signals()),
            Step::WaitHeld(w) => said("wait", &w.shown()),
            Step::Emit(e) => said("emit", &e.signal),
            Step::Post(p) => said("post", &p.metric),
            Step::Say(s) => said(s.word(), s.word()),
            Step::Keep(k) => {
                let label = k.label();
                let (kind, name) = label.split_once(' ').unwrap_or((&label, &label));
                said(kind, name)
            }
            Step::For(f) => match (held(s), &f.again) {
                (Some(r), _) => Some(run(r)),
                (None, Some(_)) => named("try", &f.bind),
                (None, None) => named("for", &f.bind),
            },
            Step::Repeat(r) => named("repeat", &r.bind),
            Step::Race(r) if r.limit.is_some() => None,
            Step::Race(r) => named("race", &r.bind),
            Step::Parallel(..) | Step::Branches(_) => said("parallel", "parallel"),
            Step::Listen(l) => named("listen", &l.bind),
            Step::Stages(g) => named("stages", &g.bind),
            Step::Follow(_) => said("follow", "follow"),
            Step::Hold(h) => named("hold", &h.bind),
            _ => None,
        }
    }

    /// What it is given: the inputs of a call or a run under their names, the
    /// value of a signal or a figure.
    fn given(&self, s: &Step) -> Expr {
        let fields = |all: Vec<(String, Expr)>| {
            let all = all.into_iter().map(|(n, e)| StructItem::Field(n, e));
            Expr::Struct(String::new(), all.collect())
        };
        let run = |r: &Run| {
            let takes = self.flows.get(&r.target).map(|(_, p)| p.as_slice());
            let mut all = vec![];
            for (i, value) in r.args.iter().enumerate() {
                let by_name = r.names.get(i).cloned().flatten();
                let at = takes.and_then(|t| match &by_name {
                    Some(n) => t.iter().find(|(name, _)| name == n),
                    None => t.get(i),
                });
                // An agent is no value a record holds.
                if let Some((name, false)) = at {
                    all.push((name.clone(), value.clone()));
                }
            }
            fields(all)
        };
        match (s, held(s)) {
            (Step::Run(r), _) | (_, Some(r)) => run(r),
            (Step::Call(c), _) => fields(c.args.clone()),
            (Step::Emit(e), _) => e.value.clone(),
            (Step::Post(p), _) => p.value.clone(),
            _ => fields(vec![]),
        }
    }
}

/// What it gave, for the steps after it; `none` where it gives nothing.
fn output(s: &Step) -> Expr {
    let name = match s {
        Step::Task(t) => Some(&t.out_name),
        Step::Workflow(w) => w.out_name.as_ref(),
        Step::Run(r) => Some(&r.out_name),
        Step::Call(c) => Some(&c.out_name),
        Step::Ask(a) => Some(&a.out_name),
        Step::WaitHeld(w) => w.out_name.as_ref(),
        Step::For(f) => f.bind.as_ref(),
        Step::Repeat(r) => r.bind.as_ref(),
        Step::Race(r) => r.bind.as_ref(),
        Step::Listen(l) => l.bind.as_ref(),
        Step::Stages(g) => g.bind.as_ref(),
        Step::Hold(h) => h.bind.as_ref(),
        Step::WaitSignal(w) => {
            let each: Vec<_> = w
                .each()
                .map(|(s, n)| (s.to_string(), n.to_string()))
                .collect();
            return match each.as_slice() {
                [(_, one)] => Expr::Var(one.clone()),
                all => {
                    let of = |(s, n): &(String, String)| {
                        StructItem::Field(s.clone(), Expr::Var(n.clone()))
                    };
                    Expr::Struct(String::new(), all.iter().map(of).collect())
                }
            };
        }
        _ => None,
    };
    name.map_or(Expr::Lit(Value::Null), |n| Expr::Var(n.clone()))
}

/// Every expression of some steps, however deep.
fn each(steps: &mut [Step], f: &mut dyn FnMut(&mut Expr)) {
    for s in steps {
        s.exprs_mut().into_iter().for_each(&mut *f);
        for b in s.blocks_mut() {
            each(b, f);
        }
    }
}

/// The names some steps give, however deep.
fn names<'s>(steps: &'s mut [Step], out: &mut Vec<&'s mut String>) {
    for s in steps {
        match s {
            Step::Let(name, ..) => out.push(name),
            Step::Call(c) => out.push(&mut c.out_name),
            Step::Run(r) => out.push(&mut r.out_name),
            Step::Made(m) => out.push(&mut m.name),
            Step::Keep(k) => out.extend(k.name_mut()),
            Step::If(i) => {
                out.extend(i.bind.iter_mut());
                names(&mut i.then, out);
                names(&mut i.els, out);
            }
            Step::For(f) => {
                out.extend(f.bind.iter_mut());
                out.extend(f.again.iter_mut().filter_map(|a| a.work.as_mut()));
                names(&mut f.steps, out);
            }
            Step::Race(r) => r.ways.iter_mut().for_each(|w| names(w, out)),
            _ => {}
        }
    }
}

/// Whether a step may stand in an `around`, and what it is where it may not.
/// Those that are known by their name (a task, a question) can be there once
/// in a workflow, and these are written once for each step they are around.
pub fn stands(s: &Step) -> Result<(), String> {
    match s {
        Step::Let(..)
        | Step::Call(_)
        | Step::Made(_)
        | Step::Say(_)
        | Step::Emit(_)
        | Step::Post(_)
        | Step::Keep(_)
        | Step::Wait(_)
        | Step::Fail(_)
        | Step::Noted(_)
        | Step::Ensure(..) => Ok(()),
        Step::Run(r) if !r.again => Ok(()),
        Step::If(i) => i.then.iter().chain(&i.els).try_for_each(stands),
        Step::For(f) if held(s).is_some() || f.again.is_some() => {
            let inner = f.steps.iter().filter(|s| !matches!(s, Step::Yield(..)));
            inner.cloned().try_for_each(|s| match s {
                Step::Race(r) if r.limit.is_some() => {
                    let first = r.ways.first().into_iter().flatten();
                    first
                        .filter(|s| !matches!(s, Step::Yield(..)))
                        .try_for_each(stands)
                }
                s => stands(&s),
            })
        }
        other => Err(other.label()),
    }
}

/// Where the numbers of a workflow's steps, and of its blocks, stand.
#[derive(Default)]
struct Last {
    num: usize,
    seq: usize,
}

impl Last {
    fn of(steps: &mut [Step]) -> Last {
        let mut last = Last::default();
        last.see(steps);
        last
    }

    fn see(&mut self, steps: &mut [Step]) {
        for s in steps {
            self.num = self.num.max(s.num().unwrap_or(0));
            self.seq = self.seq.max(s.seq_mut().map_or(0, |n| *n));
            for b in s.blocks_mut() {
                self.see(b);
            }
        }
    }

    /// New ones, for steps that are written in.
    fn give(&mut self, steps: &mut [Step]) {
        for s in steps {
            if let Some(n) = s.num_mut() {
                self.num += 1;
                *n = self.num;
            }
            if let Some(n) = s.seq_mut() {
                self.seq += 1;
                *n = self.seq;
            }
            for b in s.blocks_mut() {
                self.give(b);
            }
        }
    }
}

struct Weaver<'a> {
    known: &'a Known,
    /// The nearest to the step first.
    all: &'a [(&'a Around, bool)],
    /// Which of them were around a step.
    met: Vec<bool>,
    last: Last,
    /// How many times one was written in: tells the names apart.
    count: usize,
    /// The names of steps that are asked about with `work(name)`.
    asked: &'a mut std::collections::BTreeSet<String>,
    errs: Vec<String>,
}

impl Weaver<'_> {
    fn err(&mut self, line: usize, what: String) {
        let said = format!("line {line}: {what}");
        if !self.errs.contains(&said) {
            self.errs.push(said);
        }
    }

    fn block(&mut self, steps: &mut Vec<Step>) {
        for s in std::mem::take(steps) {
            self.step(s, steps);
        }
    }

    fn step(&mut self, mut s: Step, out: &mut Vec<Step>) {
        let one = held(&s).is_some();
        match &mut s {
            // One branch each: what is around one is played in it.
            Step::Parallel(list, _) => {
                for one in std::mem::take(list) {
                    let mut its = vec![];
                    match one {
                        Step::Seq(mut steps) => {
                            self.block(&mut steps);
                            its.push(Step::Seq(steps));
                        }
                        one => self.step(one, &mut its),
                    }
                    list.push(match its.len() {
                        1 => its.remove(0),
                        _ => Step::Seq(its),
                    });
                }
            }
            // The wait of each line is the listening itself, not a step.
            Step::Listen(l) => {
                for ear in &mut l.ears {
                    let does = ear.steps.split_off(1.min(ear.steps.len()));
                    for s in does {
                        self.step(s, &mut ear.steps);
                    }
                }
            }
            // What undoes a step, and what a task needs, are no steps of the
            // workflow's own; nor is what holds a `run`.
            Step::Undo(_) | Step::Task(_) => {}
            _ if one => {}
            _ => s.blocks_mut().into_iter().for_each(|b| self.block(b)),
        }
        let Some((kind, name)) = self.known.of(&s) else {
            out.push(s);
            return;
        };
        let (mut before, mut after) = (vec![], vec![]);
        let over = !ends(std::slice::from_ref(&s));
        for (i, (a, _)) in self.all.iter().enumerate() {
            if !a.kinds.iter().any(|k| k == STEP || *k == kind) {
                continue;
            }
            let holds = self.holds(a, &kind, &name);
            // Of one whose condition is wrong, that is said and no more.
            self.met[i] |= holds != Some(false);
            if holds != Some(true) {
                continue;
            }
            let (mut first, mut then) = self.written(a, &s, &kind, &name);
            first.append(&mut before);
            before = first;
            if over {
                after.append(&mut then);
            }
        }
        out.append(&mut before);
        out.push(s);
        out.append(&mut after);
    }

    /// Whether its condition holds for a step: worked out as the program is
    /// read, from what the step is.
    fn holds(&mut self, a: &Around, kind: &str, name: &str) -> Option<bool> {
        let Some((cond, src)) = &a.when else {
            return Some(true);
        };
        let mut cond = cond.clone();
        let mut other = None;
        reads(&mut cond, &[], &mut |e, field| match field {
            Some("kind") => *e = Expr::Lit(kind.into()),
            Some("name") => *e = Expr::Lit(name.into()),
            Some(f) => other = Some(format!("{STEP}.{f}")),
            None => {
                if let Expr::Var(n) = e {
                    other = Some(n.clone());
                }
            }
        });
        let way = format!("`{} when {src}`", a.called());
        if let Some(n) = other {
            self.err(
                a.line,
                format!("{way} says which steps, as the program is read: it reads `step.kind` and `step.name`, and not `{n}`. What a run decides stands between its braces: `if ... {{ ... }}`"),
            );
            return None;
        }
        let env = expr::Env {
            file: &File::default(),
            globals: &HashMap::new(),
            scopes: &[],
            agents: &[],
        };
        match expr::eval(&cond, &env, &[], &mut crate::host::NoHost) {
            Ok(Value::Bool(yes)) => Some(yes),
            Ok(_) => {
                self.err(a.line, format!("{way}: a condition is a yes or a no: `step.name == \"shop.pay\"`, `step.name.starts_with(\"shop.\")`"));
                None
            }
            Err(m) => {
                self.err(a.line, format!("{way}: {m}"));
                None
            }
        }
    }

    /// The steps of one, as they are for this step: with names and numbers
    /// of their own.
    fn written(&mut self, a: &Around, s: &Step, kind: &str, name: &str) -> (Vec<Step>, Vec<Step>) {
        self.count += 1;
        let mut all = a.before.clone();
        all.extend(a.after.iter().cloned());
        self.last.give(&mut all);
        let mut own = vec![];
        names(&mut all, &mut own);
        let mut with = vec![];
        for n in own {
            let new = match n.contains('\u{b7}') {
                true => format!("{n}\u{b7}{}", self.count),
                false => format!("_{n}_{}", self.count),
            };
            let of = |n: &str| Expr::Var(expr::work_key(n));
            with.push((n.clone(), Expr::Var(new.clone())));
            with.push((expr::work_key(n), of(&new)));
            if self.asked.contains(n.as_str()) {
                self.asked.insert(new.clone());
            }
            *n = new;
        }
        each(&mut all, &mut |e| e.substitute(&with));
        let given = self.known.given(s);
        let gave = output(s);
        let mut after = all.split_off(a.before.len());
        let mut wrong = vec![];
        for (steps, past) in [(&mut all, false), (&mut after, true)] {
            each(steps, &mut |e| {
                reads(e, &[], &mut |e, field| {
                    match field {
                    Some("kind") => *e = Expr::Lit(kind.into()),
                    Some("name") => *e = Expr::Lit(name.into()),
                    Some("given") => *e = given.clone(),
                    Some(BY_KEY) => {
                        let text = Expr::Call(Box::new(given.clone()), "to_json".into(), vec![]);
                        *e = Expr::Rule("from_json".into(), vec![Expr::Lit("Json".into()), text]);
                    }
                    Some("output") if past => *e = gave.clone(),
                    Some("output") => wrong.push("`step.output` is there once the step is over: read it after `proceed`".to_string()),
                    Some(f) => wrong.push(format!("`step.{f}`: of the step it stands around it reads `step.kind`, `step.name`, `step.given` and, after `proceed`, `step.output`")),
                    None if matches!(e, Expr::Var(n) if n == STEP) => wrong.push(
                        "`step` is read by its parts: `step.kind`, `step.name`, `step.given` and, after `proceed`, `step.output`".to_string(),
                    ),
                    None => {}
                }
                })
            });
        }
        for w in wrong {
            self.err(a.line, format!("`{}`: {w}", a.called()));
        }
        (all, after)
    }
}

/// `step.given.at("id")`: what it was given, read as a `Json`, for steps that
/// stand around many whose inputs have other names.
const BY_KEY: &str = "given, by a key";

/// Each name an expression reads, and each `step.<part>` of it whole.
fn reads(e: &mut Expr, covered: &[String], f: &mut dyn FnMut(&mut Expr, Option<&str>)) {
    if let Expr::Field(of, part) = e {
        if matches!(of.as_ref(), Expr::Var(n) if n == STEP && !covered.contains(n)) {
            let part = part.clone();
            return f(e, Some(&part));
        }
    }
    if let Expr::Call(of, method, _) = e {
        let its = |x: &Expr| matches!(x, Expr::Var(n) if n == STEP && !covered.contains(n));
        let given = matches!(of.as_ref(), Expr::Field(x, part) if part == "given" && its(x));
        if given && matches!(method.as_str(), "at" | "get" | "without") {
            f(of, Some(BY_KEY));
        }
    }
    if let Expr::Var(n) = e {
        if !covered.contains(n) {
            f(e, None);
        }
        return;
    }
    for (inner, bound) in e.inner_mut() {
        let mut now = covered.to_vec();
        now.extend(bound);
        reads(inner, &now, f);
    }
}

/// The names its steps read that they do not give themselves.
fn wants(a: &Around) -> Vec<String> {
    let mut all = a.before.clone();
    all.extend(a.after.iter().cloned());
    let mut own = vec![];
    names(&mut all, &mut own);
    let own: HashSet<String> = own.into_iter().map(|n| n.clone()).collect();
    let mut out = vec![];
    each(&mut all, &mut |e| {
        reads(e, &[], &mut |e, field| {
            if let (Expr::Var(n), None) = (&*e, field) {
                if !own.contains(n) && !out.contains(n) {
                    out.push(n.clone());
                }
            }
        })
    });
    out
}

/// The workflows some steps run, and those these run.
fn runs(steps: &[Step], flows: &[Workflow], out: &mut HashSet<String>) {
    for s in steps {
        let named: Vec<&String> = match s {
            Step::Run(r) => vec![&r.target],
            Step::Task(t) => t.tools.iter().collect(),
            _ => vec![],
        };
        for n in named {
            if let Some(w) = flows.iter().find(|w| w.name == *n) {
                if out.insert(n.clone()) {
                    runs(&w.body.steps, flows, out);
                }
            }
        }
        if let Step::Workflow(w) = s {
            runs(&w.body.steps, flows, out);
        }
        for b in s.blocks() {
            runs(b, flows, out);
        }
    }
}

/// Writes each `around` into the workflows it is of. Gives back what is wrong
/// with one, a line each.
pub fn settle(file: &mut File) -> Vec<String> {
    let top = std::mem::take(&mut file.arounds);
    let own = |w: &Workflow| !w.body.arounds.is_empty();
    if top.is_empty() && !file.workflows.iter().any(own) {
        return vec![];
    }
    let mut known = Known {
        flows: HashMap::new(),
        tools: HashMap::new(),
    };
    for w in &file.workflows {
        let agent = crate::ast::Type::Agent;
        let takes = w.params.iter().map(|p| (p.name.clone(), p.ty == agent));
        known
            .flows
            .insert(w.name.clone(), (w.from_task, takes.collect()));
    }
    fn tools(steps: &[Step], file: &File, out: &mut HashMap<String, String>) {
        for s in steps {
            if let Step::Call(c) = s {
                if let Some(full) = file.full_tool(&c.tool) {
                    out.insert(c.tool.clone(), full);
                }
            }
            for b in s.blocks() {
                tools(b, file, out);
            }
        }
    }
    for w in &file.workflows {
        tools(&w.body.steps, file, &mut known.tools);
    }
    let mut errs = vec![];
    // One of the whole program does not stand around what it runs itself.
    let apart: Vec<HashSet<String>> = (top.iter())
        .map(|a| {
            let mut met = HashSet::new();
            runs(&a.before, &file.workflows, &mut met);
            runs(&a.after, &file.workflows, &mut met);
            met
        })
        .collect();
    let mut met = vec![false; top.len()];
    for w in &mut file.workflows {
        let mine = std::mem::take(&mut w.body.arounds);
        let mut made = HashSet::new();
        crate::link::bound_names(&w.body.steps, &mut made);
        let takes: HashSet<&String> = w.params.iter().map(|p| &p.name).collect();
        for a in &mine {
            for n in wants(a) {
                if made.contains(&n) && !takes.contains(&n) {
                    errs.push(format!(
                        "line {}: `{}` reads `{n}`, which a step of `{}` makes: at some of the steps it stands around, it is not there yet. It reads the workflow's inputs, `step`, and what its own steps make",
                        a.line, a.called(), w.name
                    ));
                }
            }
        }
        let here = |i: usize| !apart[i].contains(&w.name);
        let all: Vec<(&Around, bool)> = (mine.iter().rev().map(|a| (a, false)))
            .chain(
                (0..top.len())
                    .rev()
                    .filter(|i| here(*i))
                    .map(|i| (&top[i], true)),
            )
            .collect();
        if all.is_empty() {
            continue;
        }
        for (a, _) in all.iter().filter(|(_, top)| *top) {
            for n in wants(a) {
                if made.contains(&n) || takes.contains(&n) {
                    errs.push(format!(
                        "line {}: `{}` stands around the steps of every workflow, and reads `{n}`, which is one of `{}`: it reads `step` and what its own steps make. What a workflow knows is read by an `around` in it",
                        a.line, a.called(), w.name
                    ));
                }
            }
        }
        let mut weaver = Weaver {
            known: &known,
            all: &all,
            met: vec![false; all.len()],
            last: Last::of(&mut w.body.steps),
            count: 0,
            asked: &mut file.asked,
            errs: vec![],
        };
        weaver.block(&mut w.body.steps);
        errs.append(&mut weaver.errs);
        for (i, (a, whole)) in all.iter().enumerate() {
            match whole {
                true => {
                    let at = top.iter().position(|t| std::ptr::eq(t, *a));
                    met[at.expect("one of them")] |= weaver.met[i];
                }
                false if !weaver.met[i] => {
                    errs.push(nothing(a, &format!("no step of `{}`", w.name)))
                }
                false => {}
            }
        }
    }
    for (a, _) in top.iter().zip(&met).filter(|(_, met)| !**met) {
        errs.push(nothing(
            a,
            "no step of any workflow, but of those it runs itself,",
        ));
    }
    let mut seen = HashSet::new();
    errs.retain(|e| seen.insert(e.clone()));
    errs
}

/// One that stands around no step says nothing: a kind there is none of, or a
/// name written wrongly.
fn nothing(a: &Around, whose: &str) -> String {
    let which = match &a.when {
        Some((_, src)) => format!(" for which `{src}` holds"),
        None => String::new(),
    };
    let kinds = match a.kinds.iter().any(|k| k == STEP) {
        true => "one it can stand around".to_string(),
        false => {
            let one = |k: &String| match k.starts_with(['a', 'e']) {
                true => format!("an `{k}`"),
                false => format!("a `{k}`"),
            };
            a.kinds.iter().map(one).collect::<Vec<_>>().join(" or ")
        }
    };
    format!(
        "line {}: `{}` stands around nothing: {whose} is {kinds}{which}",
        a.line,
        a.called()
    )
}
