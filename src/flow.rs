//! Where the agents of a program go.
//!
//! An agent is a value: named where it is made, handed from one workflow to
//! another, kept in a list or a record, chosen by a task. A task that says
//! nothing of failures, in a workflow that says nothing either, rests on
//! the `on fail` of whoever performs it. When that is a value, this pass
//! finds every agent the value may be, through the whole program, and each
//! of them has an `on fail`, or the program is refused.
//!
//! Values are given a name once and never change, and no workflow runs
//! itself, so the question has an exact enough answer without running
//! anything: a name holds what the expression that made it mentions.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

/// A name in a workflow of the file: (workflow, name).
type Node = (String, String);

/// What `return` gives, as a name of its own.
const RETURN: &str = "<return>";

#[derive(Debug, Clone)]
enum Origin {
    /// Another name, whose agents these are too.
    Var(Node),
    /// An agent named outright, on this line.
    Named(String, usize),
    /// Whichever agent a task, a person or a tool chooses.
    Chosen(String, usize),
}

struct Sink {
    node: Node,
    /// As written: `desk.worker`.
    spelled: String,
    task: String,
}

#[derive(Default)]
pub struct Flow {
    /// What the program is refused for.
    pub errs: Vec<String>,
    /// For each workflow, its inputs whose agents must have an `on fail`:
    /// one that comes from outside is looked at before the run begins.
    pub leans: HashMap<String, Vec<String>>,
    /// For each workflow, the names whose agent some task rests on.
    pub rests: HashMap<String, Vec<String>>,
}

/// Whoever performs a task, or is handed it when a task fails.
#[derive(Debug, Clone)]
enum Who {
    Named(String),
    /// A value of the workflow that holds an agent.
    Value(Node),
}

/// A task that is offered tools, and every agent that may perform it: for
/// the policy of the agents to be held against what it is offered.
struct Site {
    /// What the task hands in, and its type.
    out: (String, Type),
    top: String,
    task: String,
    line: usize,
    tools: Vec<String>,
    /// Those of them that an agent brings, and which agents.
    theirs: Vec<(String, Vec<String>)>,
    performers: Vec<Who>,
    ups: Vec<Who>,
    /// It hands work on to other agents, or makes steps.
    hands_on: bool,
}

struct Walk<'f> {
    f: &'f File,
    edges: HashMap<Node, Vec<Origin>>,
    sinks: Vec<Sink>,
    sites: Vec<Site>,
}

/// Where the steps being read stand.
#[derive(Clone)]
struct At<'f> {
    top: &'f str,
    has_fail: bool,
    first: Option<&'f AgentRef>,
    /// The name a `return` gives its value to.
    ret: String,
    /// The name a `yield` gives its value to.
    yields: Option<String>,
    /// Whom the workflows around hand a failed task up to.
    ups: Vec<&'f AgentRef>,
}

impl<'f> Walk<'f> {
    fn give(&mut self, to: Node, from: Vec<Origin>) {
        if !from.is_empty() {
            self.edges.entry(to).or_default().extend(from);
        }
    }

    /// Every agent an expression may hold: those it names, and those of
    /// the names it reads. What an agent is itself given is not it.
    fn mentions(&self, e: &Expr, top: &str, line: usize, out: &mut Vec<Origin>) {
        match e {
            Expr::Lit(_) | Expr::Str(_) => {}
            Expr::Var(n) => out.push(Origin::Var((top.to_string(), n.clone()))),
            // What an `fn` gives may be any agent it names, or one it was
            // given; a shape of an enum holds what it is given.
            Expr::Agent(AgentRef { name, args, .. }) | Expr::Rule(name, args)
                if self.f.func(name).is_some() || self.f.variant(name).is_some() =>
            {
                args.iter().for_each(|x| self.mentions(x, top, line, out));
                self.named_in_fn(name, &mut vec![], out);
            }
            Expr::If(..) | Expr::Match(..) => {
                for (x, _) in e.inner() {
                    self.mentions(x, top, line, out);
                }
            }
            Expr::Agent(r) => out.push(Origin::Named(r.name.clone(), line)),
            // The name of a task: no agent is in what it did.
            // `work(sort).by`: whoever did that task.
            Expr::Rule(name, args) if name == crate::expr::WORK => {
                if let Some(Expr::Var(n)) = args.first() {
                    let did = (top.to_string(), crate::expr::work_key(n));
                    out.push(Origin::Var(did));
                }
            }
            Expr::Rule(name, args) => {
                if self.f.rule(name).is_none() && self.f.agent(name).is_some() {
                    out.push(Origin::Named(name.clone(), line));
                } else {
                    args.iter().for_each(|x| self.mentions(x, top, line, out));
                }
            }
            Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => self.mentions(o, top, line, out),
            Expr::Call(o, _, args) => {
                self.mentions(o, top, line, out);
                for a in args {
                    match a {
                        Arg::Expr(x) | Arg::Lambda(_, x) => self.mentions(x, top, line, out),
                    }
                }
            }
            Expr::Binary(l, _, r) => {
                self.mentions(l, top, line, out);
                self.mentions(r, top, line, out);
            }
            Expr::Struct(_, items) => {
                for it in items {
                    match it {
                        StructItem::Spread(x) | StructItem::Field(_, x) => {
                            self.mentions(x, top, line, out)
                        }
                    }
                }
            }
            Expr::List(items) | Expr::Tuple(items) => {
                items.iter().for_each(|x| self.mentions(x, top, line, out))
            }
            Expr::Check(tool, _) => {
                let answers = self.f.contract(tool).and_then(|c| c.output.as_ref());
                if answers.is_some_and(|t| crate::expr::holds_agent(t, self.f)) {
                    out.push(Origin::Chosen(format!("the tool `{tool}`"), line));
                }
            }
        }
    }

    /// The agents an `fn` names, in itself and in those it calls.
    fn named_in_fn(&self, name: &str, seen: &mut Vec<String>, out: &mut Vec<Origin>) {
        let Some(decl) = self.f.func(name) else {
            return;
        };
        if seen.iter().any(|s| s == name) {
            return;
        }
        seen.push(name.to_string());
        fn walk(w: &Walk, e: &Expr, line: usize, seen: &mut Vec<String>, out: &mut Vec<Origin>) {
            match e {
                Expr::Agent(AgentRef { name, .. }) | Expr::Rule(name, _)
                    if w.f.func(name).is_some() =>
                {
                    w.named_in_fn(name, seen, out)
                }
                Expr::Agent(r) if w.f.agent(&r.name).is_some() => {
                    out.push(Origin::Named(r.name.clone(), line))
                }
                Expr::Rule(name, _) if w.f.rule(name).is_none() && w.f.agent(name).is_some() => {
                    out.push(Origin::Named(name.clone(), line))
                }
                _ => {}
            }
            for (x, _) in e.inner() {
                walk(w, x, line, seen, out);
            }
        }
        for (_, e) in &decl.body.lets {
            walk(self, e, decl.line, seen, out);
        }
        walk(self, &decl.body.value, decl.line, seen, out);
        for d in decl.params.iter().filter_map(|p| p.default.as_ref()) {
            walk(self, d, decl.line, seen, out);
        }
    }

    fn from(&self, e: &Expr, top: &str, line: usize) -> Vec<Origin> {
        let mut out = vec![];
        self.mentions(e, top, line, &mut out);
        out
    }

    /// A task that says nothing of failures, where no workflow around does:
    /// it rests on whoever performs it, when that is a value.
    fn rests_on(&mut self, performer: Option<&AgentRef>, at: &At, task: &str) {
        if let Some(r) = performer.filter(|r| r.handed) {
            self.sinks.push(Sink {
                node: (at.top.to_string(), r.name.clone()),
                spelled: r.spelled(),
                task: task.to_string(),
            });
        }
    }

    /// A task, the tools it is offered and who may perform it.
    fn site(&mut self, t: &'f Task, top: &str, performer: Option<Who>, ups: &[Who]) {
        let Some(who) = performer else { return };
        let quarantine = self.f.agents.iter().any(|a| a.quarantined || a.unrecorded);
        // One agent's model may search by itself where another's cannot.
        let searches = crate::by_provider::block(self.f).is_some();
        let policy = !self.f.agent_policies.is_empty() || crate::egress::said(self.f);
        if !policy && !quarantine && !searches {
            return;
        }
        let mut tools: Vec<String> = vec![];
        for n in t.tools.iter().chain(&t.requires).chain(&t.answer_from) {
            if !tools.contains(n) {
                tools.push(n.clone());
            }
        }
        if tools.is_empty() && !quarantine {
            return;
        }
        self.sites.push(Site {
            out: (t.out_name.clone(), t.out_type.clone()),
            top: top.to_string(),
            task: t.name.clone(),
            line: t.line,
            tools,
            performers: std::iter::once(who).chain(Self::others(t, top)).collect(),
            theirs: t.theirs.clone(),
            ups: ups.to_vec(),
            hands_on: !t.delegates.is_empty() || t.makes.is_some(),
        });
    }

    /// Whoever may have done a task: its agent, those it is handed up to,
    /// and those that they hand it to in their own `on fail`.
    fn did<'w>(&self, of: impl Iterator<Item = &'w Who>, line: usize) -> Vec<Origin> {
        fn ups(a: &AgentDecl) -> impl Iterator<Item = &AgentRef> {
            let acts = a.on_fail.iter().flat_map(|(acts, _)| acts);
            acts.filter_map(|x| match x {
                Action::Escalate(r) => Some(r),
                _ => None,
            })
        }
        let mut out = vec![];
        let mut named: Vec<&str> = vec![];
        for w in of {
            match w {
                Who::Named(n) => named.extend(self.f.agent(n).map(|a| a.name.as_str())),
                Who::Value(node) => {
                    out.push(Origin::Var(node.clone()));
                    let all = self.f.agents.iter().flat_map(ups);
                    named.extend(all.map(|r| r.name.as_str()));
                }
            }
        }
        let mut i = 0;
        while let Some(a) = named.get(i).copied() {
            i += 1;
            for r in self.f.agent(a).into_iter().flat_map(ups) {
                if !named.contains(&r.name.as_str()) {
                    named.push(&r.name);
                }
            }
        }
        let known = named.into_iter().filter(|n| self.f.agent(n).is_some());
        out.extend(known.map(|n| Origin::Named(n.to_string(), line)));
        out
    }

    /// Whom a task may be handed to while it is done.
    fn others<'w>(t: &'w Task, top: &'w str) -> impl Iterator<Item = Who> + 'w {
        let to = t.hands.iter().flat_map(|h| &h.to);
        to.map(move |r| Self::who(r, top))
    }

    fn who(r: &AgentRef, top: &str) -> Who {
        if r.handed {
            Who::Value((top.to_string(), r.name.clone()))
        } else {
            Who::Named(r.name.clone())
        }
    }

    fn body(&mut self, b: &'f Body, mut at: At<'f>) {
        at.has_fail = at.has_fail || b.hooks.iter().any(|h| matches!(h, Hook::OnFail(..)));
        at.first = b.agents.first().or(at.first);
        for h in &b.hooks {
            if let Hook::OnFail(acts, _) = h {
                at.ups.extend(acts.iter().filter_map(|a| match a {
                    Action::Escalate(r) => Some(r),
                    _ => None,
                }));
            }
        }
        self.steps(&b.steps, &at);
        for e in b.hooks.iter().flat_map(Hook::says) {
            self.said(e, at.top);
        }
    }

    /// What a signal sends goes to each workflow it begins.
    fn said(&mut self, em: &'f crate::ast::Emit, top: &str) {
        let from = self.from(&em.value, top, em.line);
        for (listener, how) in self.f.listeners(&em.signal) {
            if let Some(p) = how.input(listener, &em.signal) {
                self.give((listener.name.clone(), p.name.clone()), from.clone());
            }
        }
    }

    fn steps(&mut self, steps: &'f [Step], at: &At<'f>) {
        let top = at.top;
        let node = |name: &str| (top.to_string(), name.to_string());
        for s in steps {
            match s {
                Step::Task(t) => {
                    if t.on_fail.is_none() && !at.has_fail {
                        self.rests_on(t.by.as_ref().or(at.first), at, &t.name);
                    }
                    {
                        let ups: Vec<Who> = match &t.on_fail {
                            Some(acts) => acts
                                .iter()
                                .filter_map(|a| match a {
                                    Action::Escalate(r) => Some(Self::who(r, top)),
                                    _ => None,
                                })
                                .collect(),
                            None => at.ups.iter().map(|r| Self::who(r, top)).collect(),
                        };
                        let performer = t.by.as_ref().or(at.first).map(|r| Self::who(r, top));
                        if self.f.asked.contains(&t.name) {
                            let others: Vec<Who> = Self::others(t, top).collect();
                            let all = performer.iter().chain(&others).chain(&ups);
                            let did = self.did(all, t.line);
                            self.give(node(&crate::expr::work_key(&t.name)), did);
                        }
                        self.site(t, top, performer, &ups);
                    }
                    if crate::expr::holds_agent(&t.out_type, self.f) {
                        let chosen = Origin::Chosen(format!("task `{}`", t.name), t.line);
                        self.give(node(&t.out_name), vec![chosen]);
                    }
                }
                Step::Ask(a) => {
                    if crate::expr::holds_agent(&a.out_type, self.f) {
                        let chosen = Origin::Chosen(
                            format!("the person asked for `{}`", a.out_name),
                            a.line,
                        );
                        self.give(node(&a.out_name), vec![chosen]);
                    }
                }
                Step::Call(c) => {
                    if crate::expr::holds_agent(&c.out_type, self.f) {
                        let chosen = Origin::Chosen(format!("the tool `{}`", c.tool), c.line);
                        self.give(node(&c.out_name), vec![chosen]);
                    }
                }
                Step::Let(name, e, line, _) => {
                    let from = self.from(e, top, *line);
                    self.give(node(name), from);
                }
                Step::Return(e, line) => {
                    let from = self.from(e, top, *line);
                    self.give(node(&at.ret), from);
                }
                Step::Yield(e, line) => {
                    if let Some(to) = &at.yields {
                        let from = self.from(e, top, *line);
                        self.give(node(to), from);
                    }
                }
                Step::Break(_) | Step::Continue(_) | Step::Noted(_) => {}
                Step::Emit(em) => self.said(em, top),
                Step::Keep(k) if k.later_signals().next().is_some() => {
                    for (signal, value) in k.later_signals() {
                        let from = self.from(value, top, k.line);
                        for (listener, how) in self.f.listeners(signal) {
                            if let Some(p) = how.input(listener, signal) {
                                self.give((listener.name.clone(), p.name.clone()), from.clone());
                            }
                        }
                    }
                }
                Step::Run(r) => {
                    let Some(target) = self.f.workflow(&r.target) else {
                        continue;
                    };
                    for (p, value) in target.params.iter().zip(&r.args) {
                        let from = self.from(value, top, r.line);
                        self.give((target.name.clone(), p.name.clone()), from);
                    }
                    if !r.background {
                        self.give(
                            node(&r.out_name),
                            vec![Origin::Var((target.name.clone(), RETURN.to_string()))],
                        );
                    }
                    // A task of its own works under the policy of whoever
                    // runs it, when there is one; else it rests on its
                    // agent: the one it names, or the runner's.
                    if let (true, false, Some(Step::Task(t))) =
                        (target.from_task, at.has_fail, target.body.steps.first())
                    {
                        if t.on_fail.is_none() {
                            match &t.by {
                                Some(by) if by.handed => self.sinks.push(Sink {
                                    node: (target.name.clone(), by.name.clone()),
                                    spelled: by.spelled(),
                                    task: t.name.clone(),
                                }),
                                Some(_) => {}
                                None => self.rests_on(at.first, at, &t.name),
                            }
                        }
                        // A task of its own, run by this one, with no agent
                        // of its own: its performer is the runner's.
                        if t.by.is_none() {
                            let ups: Vec<Who> = at.ups.iter().map(|r| Self::who(r, top)).collect();
                            let performer = at.first.map(|r| Self::who(r, top));
                            self.site(t, top, performer, &ups);
                        }
                    }
                }
                Step::Workflow(w) => {
                    for p in &w.params {
                        if let Some(d) = &p.default {
                            let from = self.from(d, top, w.line);
                            self.give(node(&p.name), from);
                        }
                    }
                    let mut inner = at.clone();
                    inner.yields = None;
                    if let Some(out) = &w.out_name {
                        inner.ret = out.clone();
                    }
                    self.body(&w.body, inner);
                }
                Step::For(f) => {
                    let from = self.from(&f.iter, top, f.line);
                    self.give(node(&f.var), from);
                    let mut inner = at.clone();
                    inner.yields = f.bind.clone();
                    self.steps(&f.steps, &inner);
                }
                Step::If(i) => {
                    let mut inner = at.clone();
                    inner.yields = i.bind.clone().or(at.yields.clone());
                    self.steps(&i.then, &inner);
                    self.steps(&i.els, &inner);
                }
                Step::Repeat(r) => {
                    let mut inner = at.clone();
                    inner.yields = r.bind.clone();
                    self.steps(&r.steps, &inner);
                }
                Step::Stages(g) => {
                    let mut inner = at.clone();
                    inner.yields = g.bind.clone();
                    for s in &g.list {
                        self.steps(&s.steps, &inner);
                    }
                }
                // (No stage is handed an agent.)
                Step::Go(_) => {}
                Step::Listen(l) => {
                    let mut inner = at.clone();
                    inner.yields = l.bind.clone();
                    for ear in &l.ears {
                        self.steps(&ear.steps, &inner);
                    }
                }
                Step::Follow(f) => {
                    self.steps(&f.look, at);
                    self.steps(&f.steps, at);
                }
                Step::Watch(w) => self.steps(&w.look, at),
                Step::Undo(u) => self.steps(&u.steps, at),
                Step::Parallel(list, _) | Step::Seq(list) => self.steps(list, at),
                Step::Branches(b) => {
                    for one in &b.list {
                        self.steps(&one.steps, at);
                    }
                    // What the first items yielded is of what they all do.
                    if let [Branch { steps, .. }, Branch {
                        after:
                            After::Items {
                                name: Some(name), ..
                            },
                        line,
                        ..
                    }] = b.list.as_slice()
                    {
                        let of = crate::ast::counted_loop(steps);
                        if let Some(of) = of.and_then(|(f, _)| f.bind.as_ref()) {
                            let from = self.from(&Expr::Var(of.clone()), top, *line);
                            self.give(node(name), from);
                        }
                    }
                }
                Step::Hold(h) => {
                    let one = h.on.iter().find_map(|o| o.args.get(o.one?));
                    if let (Some(who), Some(list)) = (&h.who, one) {
                        let from = self.from(list, top, h.line);
                        self.give(node(who), from);
                    }
                    let mut inner = at.clone();
                    inner.yields = h.bind.clone().or(at.yields.clone());
                    for b in s.blocks() {
                        self.steps(b, &inner);
                    }
                }
                Step::Race(r) => {
                    let mut inner = at.clone();
                    inner.yields = r.bind.clone().or(at.yields.clone());
                    for b in &r.ways {
                        self.steps(b, &inner);
                    }
                }
                Step::Ensure(..)
                | Step::Say(_)
                | Step::Wait(_)
                | Step::WaitSignal(_)
                | Step::WaitHeld(_)
                | Step::Fail(..)
                | Step::Keep(_)
                | Step::Post(_)
                | Step::Stop(_) => {}
                Step::Made(u) => {
                    if let Some(list) = u.of_list().or(u.some_of()) {
                        let from = self.from(list, top, u.line);
                        self.give(node(&u.name), from);
                    }
                }
            }
        }
    }

    /// Every origin that is not another name, from this name back.
    fn origins(&self, from: &Node) -> (Vec<Origin>, Vec<Node>) {
        let mut seen: HashSet<Node> = HashSet::new();
        let mut todo = vec![from.clone()];
        let mut found = vec![];
        while let Some(n) = todo.pop() {
            if !seen.insert(n.clone()) {
                continue;
            }
            for o in self.edges.get(&n).into_iter().flatten() {
                match o {
                    Origin::Var(next) => todo.push(next.clone()),
                    other => found.push(other.clone()),
                }
            }
        }
        (found, seen.into_iter().collect())
    }
}

pub fn analyze(f: &File) -> Flow {
    let mut w = Walk {
        f,
        edges: HashMap::new(),
        sinks: vec![],
        sites: vec![],
    };
    for wf in &f.workflows {
        let top = wf.name.as_str();
        for p in &wf.params {
            if let Some(d) = &p.default {
                let from = w.from(d, top, wf.line);
                w.give((top.to_string(), p.name.clone()), from);
            }
        }
        for s in &wf.body.schedules {
            for (name, value) in &s.inputs {
                let from = w.from(value, top, s.line);
                w.give((top.to_string(), name.clone()), from);
            }
        }
        if let Some(out) = &wf.out_name {
            w.give(
                (top.to_string(), RETURN.to_string()),
                vec![Origin::Var((top.to_string(), out.clone()))],
            );
        }
        w.body(
            &wf.body,
            At {
                top,
                // A task of its own is looked at where it is run.
                has_fail: wf.from_task,
                first: None,
                ret: RETURN.to_string(),
                yields: None,
                ups: vec![],
            },
        );
    }
    let runs = f.tests.iter().flat_map(|t| t.plays());
    for t in runs.filter(|t| t.which == WhichRun::New) {
        for (name, value) in &t.args {
            let from = w.from(value, &t.workflow, t.line);
            w.give((t.workflow.clone(), name.clone()), from);
        }
    }
    let mut flow = Flow::default();
    let policy = |name: &str| f.agent_policy(name).is_some();
    for sink in &w.sinks {
        let (top, name) = &sink.node;
        let rests = flow.rests.entry(top.clone()).or_default();
        if !rests.contains(name) {
            rests.push(name.clone());
        }
        let rest = format!(
            "task `{}` of `{top}` rests on the `on fail` of its agent (`{}`): neither it nor a workflow around it has one",
            sink.task, sink.spelled
        );
        let (origins, through) = w.origins(&sink.node);
        for o in origins {
            let err = match o {
                Origin::Named(agent, line) if !policy(&agent) => Some(format!(
                    "line {line}: {rest}. That agent may be `{agent}`, named here, which has no `on fail`: give `{agent}` one, or the task, or `{top}`"
                )),
                Origin::Chosen(who, line) => f.agents.iter().find(|a| a.on_fail.is_none()).map(|a| {
                    format!(
                        "line {line}: {rest}. That agent may be whichever {who} chooses, and agent `{}` has no `on fail`: give every agent one, or the task, or `{top}`",
                        a.name
                    )
                }),
                _ => None,
            };
            if let Some(e) = err.filter(|e| !flow.errs.contains(e)) {
                flow.errs.push(e);
            }
        }
        // An agent that comes in from outside is looked at when it does.
        for (wf_name, var) in through {
            let Some(wf) = f.workflow(&wf_name) else {
                continue;
            };
            if wf.params.iter().any(|p| p.name == var) {
                let leans = flow.leans.entry(wf_name).or_default();
                if !leans.contains(&var) {
                    leans.push(var);
                }
            }
        }
    }
    // The policy of each agent a task may reach, held against what the
    // task is offered.
    for site in &w.sites {
        let mut agents: Vec<String> = vec![];
        let add = |name: String, agents: &mut Vec<String>| {
            if !agents.contains(&name) {
                agents.push(name);
            }
        };
        let resolve = |who: &Who, agents: &mut Vec<String>| match who {
            Who::Named(n) => add(n.clone(), agents),
            Who::Value(node) => {
                let (origins, _) = w.origins(node);
                for o in origins {
                    match o {
                        Origin::Named(n, _) => add(n, agents),
                        Origin::Chosen(..) => {
                            for a in &f.agents {
                                add(a.name.clone(), agents);
                            }
                        }
                        Origin::Var(_) => {}
                    }
                }
            }
        };
        for who in site.performers.iter().chain(&site.ups) {
            resolve(who, &mut agents);
        }
        // And whom each of them hands a task up to, as far as that goes.
        let mut at = 0;
        while at < agents.len() {
            if let Some(acts) = f.agent_policy(&agents[at]) {
                for act in acts {
                    if let Action::Escalate(r) = act {
                        if !r.handed {
                            add(r.name.clone(), &mut agents);
                        }
                    }
                }
            }
            at += 1;
        }
        for agent in &agents {
            // Not those that another agent brings.
            let its = |n: &&String| {
                let whose = site.theirs.iter().find(|(x, _)| x == *n);
                whose.is_none_or(|(_, who)| who.contains(agent))
            };
            let offered = || site.tools.iter().filter(its);
            let mut tools = offered().peekable();
            // A quarantined agent is offered no tool, and hands in nothing
            // but the program's own words and fields marked `untrusted`.
            if f.agent(agent).is_some_and(|a| a.quarantined) {
                let mut said = vec![];
                if tools.peek().is_some() {
                    said.push(format!(
                        "it is offered {}: a quarantined agent has no tool",
                        tools
                            .map(|t| format!("`{}`", f.full_tool(t).unwrap_or_else(|| t.clone())))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                if let Some(p) = crate::hardening::result_problem(f, &site.out.1) {
                    said.push(format!(
                        "its result `{}` is a {}: {p}",
                        site.out.0,
                        crate::expr::type_name(&site.out.1)
                    ));
                }
                for m in said {
                    let e = format!(
                        "line {}: task `{}` of `{}` may be performed by `{agent}`, which is `quarantined`, and {m}. A quarantined agent reads untrusted text and answers in the program's words: give the task another agent, or take what the agent cannot have out of it",
                        site.line, site.task, site.top
                    );
                    if !flow.errs.contains(&e) {
                        flow.errs.push(e);
                    }
                }
            }
            // Begun again after a stop, one whose calls are not on record
            // would not know what it did.
            if f.agent(agent).is_some_and(|a| a.unrecorded) {
                if site.hands_on {
                    let e = format!(
                        "line {}: task `{}` of `{}` may be performed by `{agent}`, whose calls are not on record (`record: result`), and hands work on or makes steps of its own: begun again after a stop, it would not know what it had handed on. Give the task another agent",
                        site.line, site.task, site.top
                    );
                    if !flow.errs.contains(&e) {
                        flow.errs.push(e);
                    }
                }
                for short in offered() {
                    let full = f.full_tool(short).unwrap_or_else(|| short.clone());
                    if !crate::unrecorded::acts(f, &full) {
                        continue;
                    }
                    let e = format!(
                        "line {}: task `{}` of `{}` is offered `{full}`, which acts, and may be performed by `{agent}`, whose calls are not on record (`record: result`): begun again after a stop, it would not know what it had done. Do it in a `call` of the program's, after the task, or give the task another agent",
                        site.line, site.task, site.top
                    );
                    if !flow.errs.contains(&e) {
                        flow.errs.push(e);
                    }
                }
            }
            for short in offered() {
                let full = f.full_tool(short).unwrap_or_else(|| short.clone());
                let own = f.agent(agent);
                if let Some(why) = own.and_then(|a| crate::by_provider::refuses(f, a, &full)) {
                    let e = format!(
                        "line {}: task `{}` of `{}` is offered `{full}`: {why}",
                        site.line, site.task, site.top
                    );
                    if !flow.errs.contains(&e) {
                        flow.errs.push(e);
                    }
                }
                if let Some(why) = crate::egress::offered_refusal(f, agent, &full) {
                    let e = format!(
                        "line {}: task `{}` of `{}` is offered `{full}`, and agent `{agent}` may perform it: {why}. Take `{full}` out of the task's tools, give the task another agent (`by:`), or change the `egress` policy",
                        site.line, site.task, site.top
                    );
                    if !flow.errs.contains(&e) {
                        flow.errs.push(e);
                    }
                }
                if let Some(why) = crate::policy_scope::denied(f, agent, &full) {
                    let e = format!(
                        "line {}: {}",
                        site.line,
                        crate::policy_scope::offered_denied(
                            &site.task, &site.top, &full, agent, &why
                        )
                    );
                    if !flow.errs.contains(&e) {
                        flow.errs.push(e);
                    }
                }
            }
        }
    }
    flow.errs.sort_by_key(|e| {
        e.strip_prefix("line ")
            .and_then(|r| r.split(':').next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0)
    });
    flow
}

/// What is said when an agent with no `on fail` comes from outside to a
/// workflow that rests on it.
pub fn unheard(workflow: &str, input: &str, agent: &str) -> String {
    format!(
        "`{workflow}` leaves what happens on a failure to the agent it is handed as `{input}`, and agent `{agent}` has no `on fail`: give `{agent}` one, or `{workflow}`"
    )
}
