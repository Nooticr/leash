//! What of the plan the tests played. `leash test --coverage yes` reads the
//! journal of each test run back against the plan, as `leash audit` does
//! for one run, and says for each workflow which steps no test reached and
//! which branches no test took: an `if` never true or never false, an arm
//! of a `match` never matched, a loop never entered, a `break` never hit,
//! an `on fail` never played, a question never answered no. It is coverage
//! of the plan, not of lines: a step is what the engine does, and a branch
//! is a way the run can go.

use crate::ast::*;
use crate::testing::TestReport;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// A place of the plan, by the node of the program it is and what of it.
type Key = (usize, u8);

const STEP: u8 = 0;
const THEN: u8 = 1;
const ELSE: u8 = 2;
const BODY: u8 = 3;
const FAILED: u8 = 4;
const REFUSED: u8 = 5;
const TIMEOUT: u8 = 6;
const RECEIVED: u8 = 7;
const ON_ERROR: u8 = 8;
const ON_CANCEL: u8 = 9;
const HANDED: u8 = 10;

fn key<T>(node: &T, what: u8) -> Key {
    (node as *const T as usize, what)
}

/// One step or one branch of a workflow, and whether a test played it.
#[derive(Debug, Clone)]
pub struct Point {
    /// A step (`task draft`) or a branch (`else` of `if x > 3`).
    pub branch: bool,
    /// What it is, as a person reads it.
    pub what: String,
    /// The line as the program numbers it (the file in the high digits).
    pub line: usize,
    pub covered: bool,
}

/// What the tests played of one workflow.
#[derive(Debug, Clone)]
pub struct WorkflowCoverage {
    pub name: String,
    pub line: usize,
    /// At least one test ran it, or ran a step of it.
    pub played: bool,
    pub points: Vec<Point>,
}

impl WorkflowCoverage {
    pub fn steps(&self) -> (usize, usize) {
        count(self.points.iter().filter(|p| !p.branch))
    }
    pub fn branches(&self) -> (usize, usize) {
        count(self.points.iter().filter(|p| p.branch))
    }
}

fn count<'a>(points: impl Iterator<Item = &'a Point>) -> (usize, usize) {
    points.fold((0, 0), |(c, t), p| (c + p.covered as usize, t + 1))
}

/// What the tests played of a whole program.
#[derive(Debug, Clone)]
pub struct Coverage {
    pub workflows: Vec<WorkflowCoverage>,
    /// The files of the program, the entry first: a line is placed in them.
    pub files: Vec<String>,
}

impl Coverage {
    /// Steps played and in the plan, over every workflow.
    pub fn steps(&self) -> (usize, usize) {
        sum(self.workflows.iter().map(|w| w.steps()))
    }
    pub fn branches(&self) -> (usize, usize) {
        sum(self.workflows.iter().map(|w| w.branches()))
    }
    /// Steps and branches together: what the total percentage is of.
    pub fn total(&self) -> (usize, usize) {
        let (s, b) = (self.steps(), self.branches());
        (s.0 + b.0, s.1 + b.1)
    }
    /// The file and line of a line as the program numbers it.
    pub fn place(&self, line: usize) -> String {
        let file = self
            .files
            .get(line / crate::FILE_SPAN)
            .or(self.files.first())
            .map(String::as_str)
            .unwrap_or("");
        format!("{file}:{}", line % crate::FILE_SPAN)
    }
}

fn sum(all: impl Iterator<Item = (usize, usize)>) -> (usize, usize) {
    all.fold((0, 0), |(c, t), (a, b)| (c + a, t + b))
}

/// The share played, `83.3`: a plan with nothing in it is played whole.
pub fn percent((covered, total): (usize, usize)) -> f64 {
    if total == 0 {
        return 100.0;
    }
    (covered * 1000 / total) as f64 / 10.0
}

/// Whether `covered` of `total` is at least `min` percent, counted exactly.
pub fn at_least((covered, total): (usize, usize), min: u32) -> bool {
    total == 0 || covered * 100 >= min as usize * total
}

/// What the tests whose reports are given played of the program.
pub fn of(file: &File, files: &[String], reports: &[TestReport]) -> Coverage {
    let mut covered: HashSet<Key> = HashSet::new();
    let mut ran: HashSet<String> = HashSet::new();
    for run in reports.iter().flat_map(|r| runs(&r.journal)) {
        let ix = Index::of(run);
        let mut m = Marker {
            file,
            ix: &ix,
            covered: &mut covered,
            ran: &mut ran,
        };
        m.roots(run);
    }
    let workflows = file
        .workflows
        .iter()
        .map(|w| {
            let mut points = vec![];
            let mut l = Lister {
                file,
                points: &mut points,
            };
            l.workflow(w, &Policy::default());
            for p in points.iter_mut() {
                p.1.covered = covered.contains(&p.0);
            }
            WorkflowCoverage {
                name: w.name.clone(),
                line: w.line,
                played: ran.contains(&w.name),
                points: points.into_iter().map(|(_, p)| p).collect(),
            }
        })
        .collect();
    // A file of a module is read from where the program is: it is said
    // from where the command was given, as the entry is.
    let here = std::env::current_dir().ok();
    let files = files
        .iter()
        .map(|f| {
            here.as_ref()
                .and_then(|h| std::path::Path::new(f).strip_prefix(h).ok())
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| f.clone())
        })
        .collect();
    Coverage { workflows, files }
}

/// The journals of a test's runs, one after the other: each begins with its
/// `run.started`, and its addresses are those of its own workflow.
fn runs(events: &[Value]) -> impl Iterator<Item = &[Value]> {
    events
        .chunk_by(|_, next| next["kind"] != "run.started")
        .filter(|run| !run.is_empty())
}

/// An address with the items of loops taken out: `1.3[2].1` is `1.3.1`.
/// Every item of a loop plays the same steps of the plan.
fn strip(addr: &str) -> String {
    let mut out = String::with_capacity(addr.len());
    let mut depth = 0;
    for c in addr.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// One run's journal, as coverage reads it: by address, items of loops
/// put together.
#[derive(Default)]
struct Index {
    /// Addresses at which anything happened.
    at: HashSet<String>,
    /// (address, kind) of every event.
    kinds: HashSet<(String, String)>,
    /// (address, block) -> the branches an `if` took.
    taken: HashMap<(String, u64), HashSet<String>>,
    /// (address, block) of a `for` that had an item, or a `repeat` that
    /// played a round.
    entered: HashSet<(String, u64)>,
    /// (address, block) of a loop left by a `break`.
    broke: HashSet<(String, u64)>,
    /// (address, block) of a loop with an item or a round left by a `continue`.
    skipped: HashSet<(String, u64)>,
    /// (address, block) of a workflow's `ensure` that was made.
    ensured: HashSet<(String, u64)>,
}

impl Index {
    fn of(events: &[Value]) -> Index {
        let mut ix = Index::default();
        for ev in events {
            let addr = strip(ev["addr"].as_str().unwrap_or(""));
            let kind = ev["kind"].as_str().unwrap_or("").to_string();
            let seq = ev["data"]["seq"].as_u64().unwrap_or(0);
            let at = (addr.clone(), seq);
            match kind.as_str() {
                "race.won" => {
                    let k = ev["data"]["won"].to_string();
                    ix.taken.entry(at).or_default().insert(k);
                }
                "branch.begun" => {
                    let k = ev["data"]["branch"].to_string();
                    ix.taken.entry(at).or_default().insert(k);
                }
                "branch.taken" => {
                    let t = ev["data"]["taken"].as_str().unwrap_or("").to_string();
                    ix.taken.entry(at).or_default().insert(t);
                }
                "loop.expanded" if ev["data"]["count"].as_u64().unwrap_or(0) > 0 => {
                    ix.entered.insert(at);
                }
                "stage.begun" => {
                    let stage = ev["data"]["stage"].as_str().unwrap_or("").to_string();
                    ix.taken.entry(at).or_default().insert(stage);
                }
                "repeat.round" | "listen.round" => {
                    ix.entered.insert(at);
                }
                "loop.broke" => {
                    ix.broke.insert(at);
                }
                "item.skipped" => {
                    ix.skipped.insert(at);
                }
                "ensure.passed" | "ensure.failed" if ev["data"]["seq"].is_u64() => {
                    ix.ensured.insert(at);
                }
                _ => {}
            }
            ix.at.insert(addr.clone());
            ix.kinds.insert((addr, kind));
        }
        ix
    }

    fn has(&self, addr: &str, kind: &str) -> bool {
        self.kinds.contains(&(addr.to_string(), kind.to_string()))
    }

    /// Something happened at this address, or under it.
    fn under(&self, addr: &str) -> bool {
        let below = format!("{addr}.");
        self.at.contains(addr) || self.at.iter().any(|a| a.starts_with(&below))
    }
}

/// Walks the plan of each run against its journal and marks what was played.
struct Marker<'a> {
    file: &'a File,
    ix: &'a Index,
    covered: &'a mut HashSet<Key>,
    ran: &'a mut HashSet<String>,
}

impl<'a> Marker<'a> {
    /// The workflow the test ran, and those agents started as tools.
    fn roots(&mut self, events: &[Value]) {
        let first = events.iter().find(|e| e["kind"] == "run.started");
        if let Some(wf) = first
            .and_then(|e| e["data"]["workflow"].as_str())
            .and_then(|n| self.file.workflow(n))
        {
            self.workflow(wf, "1");
        }
        let mut walked: HashSet<String> = HashSet::new();
        for ev in events.iter().filter(|e| e["kind"] == "workflow.called") {
            let (Some(child), Some(name)) = (
                ev["data"]["child"].as_str(),
                ev["data"]["workflow"].as_str(),
            ) else {
                continue;
            };
            let child = strip(child);
            if let Some(wf) = self.file.workflow(name) {
                if walked.insert(format!("{name}@{child}")) {
                    self.workflow(wf, &child);
                }
            }
        }
    }

    fn workflow(&mut self, wf: &'a Workflow, addr: &str) {
        if !self.ix.under(addr) {
            return;
        }
        self.ran.insert(wf.name.clone());
        self.hooks(&wf.body, addr);
        self.steps(&wf.body.steps, addr, true, None);
    }

    fn hooks(&mut self, body: &'a Body, addr: &str) {
        for h in &body.hooks {
            match h {
                Hook::OnError(_) if self.ix.has(addr, "workflow.failed") => {
                    self.covered.insert(key(h, ON_ERROR));
                }
                Hook::OnCancel(_) if self.ix.has(addr, "workflow.cancelled") => {
                    self.covered.insert(key(h, ON_CANCEL));
                }
                _ => {}
            }
        }
    }

    fn mark(&mut self, k: Key, yes: bool) {
        if yes {
            self.covered.insert(k);
        }
    }

    /// `entered`: the run got into this list of steps (its branch was
    /// taken, its loop had an item). `looped`: the innermost loop around,
    /// for a `break` or a `continue`.
    fn steps(&mut self, list: &'a [Step], addr: &str, entered: bool, looped: Option<(u64, bool)>) {
        for s in list {
            let num = |n: usize| format!("{addr}.{n}");
            match s {
                Step::Task(t) => {
                    let a = num(t.num);
                    self.mark(key(t, STEP), self.ix.at.contains(&a));
                    self.steps(&t.needs, addr, entered, looped);
                    let failed = ["task.attempt_failed", "task.failed", "task.escalated"]
                        .iter()
                        .any(|k| self.ix.has(&a, k));
                    self.mark(key(t, FAILED), failed);
                    self.mark(key(t, HANDED), self.ix.has(&a, "task.handed"));
                }
                Step::Ask(k) => {
                    let a = num(k.num);
                    self.mark(key(k, STEP), self.ix.at.contains(&a));
                    self.mark(key(k, REFUSED), self.ix.has(&a, "ask.rejected"));
                    self.mark(key(k, TIMEOUT), self.ix.has(&a, "ask.timeout"));
                }
                Step::Workflow(w) => {
                    let a = num(w.num);
                    self.mark(key(w, STEP), self.ix.at.contains(&a));
                    self.hooks(&w.body, &a);
                    self.steps(&w.body.steps, &a, entered, None);
                }
                Step::Run(r) => {
                    let a = num(r.num);
                    self.mark(key(r, STEP), self.ix.at.contains(&a));
                    if !r.background {
                        if let Some(target) = self.file.workflow(&r.target) {
                            self.workflow(target, &a);
                        }
                    }
                }
                Step::Call(c) => {
                    let a = num(c.num);
                    self.mark(key(c, STEP), self.ix.at.contains(&a));
                }
                Step::Say(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::Wait(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::Emit(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::Post(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::Stop(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::Keep(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::WaitHeld(w) => {
                    let a = num(w.num);
                    self.mark(key(&**w, STEP), self.ix.at.contains(&a));
                    self.mark(key(&**w, RECEIVED), self.ix.has(&a, "until.held"));
                    self.mark(key(&**w, TIMEOUT), self.ix.has(&a, "until.timeout"));
                }
                Step::WaitSignal(w) => {
                    let a = num(w.num);
                    self.mark(key(w, STEP), self.ix.at.contains(&a));
                    self.mark(key(w, RECEIVED), self.ix.has(&a, "signal.received"));
                    self.mark(key(w, TIMEOUT), self.ix.has(&a, "signal.timeout"));
                }
                Step::Follow(f) => {
                    let a = num(f.num);
                    let here = self.ix.at.contains(&a);
                    self.mark(key(f, STEP), here);
                    self.steps(&f.look, addr, entered && here, looped);
                    self.steps(&f.steps, addr, entered && here, looped);
                }
                Step::Watch(w) => {
                    let a = num(w.num);
                    let here = self.ix.at.contains(&a);
                    self.mark(key(w, STEP), here);
                    self.steps(&w.look, addr, entered && here, looped);
                }
                Step::Seq(list) => self.steps(list, addr, entered, looped),
                Step::Undo(u) => {
                    let a = num(u.num);
                    self.mark(key(u, STEP), self.ix.at.contains(&a));
                    let played = self.ix.has(&a, "undo.done") || self.ix.has(&a, "undo.failed");
                    self.steps(&u.steps, addr, entered && played, looped);
                }
                Step::Hold(h) => {
                    let a = num(h.num);
                    let (had, late) = (
                        self.ix.has(&a, "lock.taken") || self.ix.has(&a, "together.kept"),
                        self.ix.has(&a, "lock.timeout"),
                    );
                    self.mark(key(h, STEP), had);
                    self.mark(key(h, TIMEOUT), late);
                    self.steps(&h.steps, addr, entered && had, looped);
                    if let Some(els) = &h.els {
                        self.steps(els, addr, entered && late, looped);
                    }
                }
                Step::Made(x) => self.mark(key(x, STEP), self.ix.at.contains(&num(x.num))),
                Step::Parallel(list, _) => self.steps(list, addr, entered, looped),
                Step::Branches(b) => {
                    let begun = self.ix.taken.get(&(addr.to_string(), b.seq as u64));
                    for (k, one) in b.list.iter().enumerate() {
                        let begun = begun.is_some_and(|w| w.contains(&k.to_string()));
                        let maybe = one.maybe && one.waits();
                        if maybe {
                            self.mark(key(&one.steps, THEN), begun);
                        }
                        let inside = entered && (begun || !maybe);
                        self.steps(&one.steps, addr, inside, looped);
                    }
                }
                Step::Race(r) => {
                    let won = self.ix.taken.get(&(addr.to_string(), r.seq as u64));
                    for (k, way) in r.ways.iter().enumerate() {
                        let won = won.is_some_and(|w| w.contains(&k.to_string()));
                        self.mark(key(way, THEN), won);
                        self.steps(way, addr, entered, looped);
                    }
                }
                Step::Listen(l) => {
                    for ear in &l.ears {
                        let came = |w: &crate::ast::WaitSignal| {
                            let a = format!("{addr}.{}", w.num);
                            self.ix.has(&a, "signal.received")
                        };
                        let came = ear.wait().is_some_and(came);
                        let looped = Some((l.seq as u64, false));
                        self.steps(&ear.steps, addr, entered && came, looped);
                    }
                }
                Step::If(i) => {
                    let taken = self.ix.taken.get(&(addr.to_string(), i.seq as u64));
                    let then = taken.is_some_and(|t| t.contains("then"));
                    let els = taken.is_some_and(|t| t.contains("else"));
                    self.mark(key(i, THEN), then);
                    self.mark(key(i, ELSE), els);
                    self.steps(&i.then, addr, entered && then, looped);
                    self.steps(&i.els, addr, entered && els, looped);
                }
                Step::For(f) => {
                    let inside = self.ix.entered.contains(&(addr.to_string(), f.seq as u64));
                    self.mark(key(f, BODY), inside);
                    self.steps(
                        &f.steps,
                        addr,
                        entered && inside,
                        Some((f.seq as u64, true)),
                    );
                }
                Step::Repeat(r) => {
                    let inside = self.ix.entered.contains(&(addr.to_string(), r.seq as u64));
                    self.steps(
                        &r.steps,
                        addr,
                        entered && inside,
                        Some((r.seq as u64, false)),
                    );
                }
                Step::Ensure(_, _, seq, _) => {
                    let made = self.ix.ensured.contains(&(addr.to_string(), *seq as u64));
                    self.mark(key(s, STEP), made);
                }
                Step::Break(_) | Step::Continue(_) => {
                    let Some((seq, _)) = looped else { continue };
                    let at = (addr.to_string(), seq);
                    let hit = match s {
                        Step::Break(_) => self.ix.broke.contains(&at),
                        _ => self.ix.skipped.contains(&at),
                    };
                    self.mark(key(s, STEP), entered && hit);
                }
                Step::Stages(g) => {
                    let went = self.ix.taken.get(&(addr.to_string(), g.seq as u64));
                    for s in &g.list {
                        let begun = went.is_some_and(|w| w.contains(&s.name));
                        self.mark(key(&s.steps, THEN), begun);
                        self.steps(&s.steps, addr, entered && begun, None);
                    }
                }
                Step::Go(_)
                | Step::Noted(_)
                | Step::Let(..)
                | Step::Fail(..)
                | Step::Return(..)
                | Step::Yield(..) => {}
            }
        }
    }
}

/// Whether an `on fail` stands behind a task, as far as the program says
/// where it is written: the task's own, its workflow's, or its agent's.
#[derive(Default, Clone)]
struct Policy {
    on_fail: bool,
    /// The agent the workflow names first.
    agent: Option<String>,
}

/// Lists every step and branch of a workflow, in the order of the plan.
struct Lister<'a, 'p> {
    file: &'a File,
    points: &'p mut Vec<(Key, Point)>,
}

impl<'a> Lister<'a, '_> {
    fn push(&mut self, k: Key, branch: bool, what: String, line: usize) {
        self.points.push((
            k,
            Point {
                branch,
                what,
                line,
                covered: false,
            },
        ));
    }

    fn agent_has_policy(&self, name: &str) -> bool {
        self.file
            .agents
            .iter()
            .any(|a| a.name == name && a.on_fail.is_some())
    }

    fn workflow(&mut self, wf: &'a Workflow, around: &Policy) {
        let policy = self.policy(&wf.body, around);
        self.steps(&wf.body.steps, &policy, false);
        self.hooks(&wf.body, &wf.name, wf.line);
    }

    fn policy(&self, body: &Body, around: &Policy) -> Policy {
        Policy {
            on_fail: around.on_fail || body.hooks.iter().any(|h| matches!(h, Hook::OnFail(..))),
            agent: body
                .agents
                .first()
                .filter(|a| !a.handed)
                .map(|a| a.name.clone())
                .or_else(|| around.agent.clone()),
        }
    }

    fn hooks(&mut self, body: &Body, name: &str, line: usize) {
        for h in &body.hooks {
            match h {
                Hook::OnError(_) => self.push(
                    key(h, ON_ERROR),
                    true,
                    format!("`on error` of `{name}`: the workflow never failed"),
                    line,
                ),
                Hook::OnCancel(_) => self.push(
                    key(h, ON_CANCEL),
                    true,
                    format!("`on cancel` of `{name}`: the workflow was never stopped"),
                    line,
                ),
                _ => {}
            }
        }
    }

    /// `in_loop`: a `break` or a `continue` here leaves a loop.
    fn steps(&mut self, list: &'a [Step], policy: &Policy, in_loop: bool) {
        for s in list {
            match s {
                Step::Task(t) => {
                    self.steps(&t.needs, policy, in_loop);
                    self.push(key(t, STEP), false, format!("task `{}`", t.name), t.line);
                    let agent = match &t.by {
                        Some(r) if !r.handed => Some(r.name.clone()),
                        Some(_) => None,
                        None => policy.agent.clone(),
                    };
                    let handled = t.on_fail.is_some()
                        || policy.on_fail
                        || agent.is_some_and(|a| self.agent_has_policy(&a));
                    if t.hands.is_some() {
                        self.push(
                            key(t, HANDED),
                            true,
                            format!("task `{}` going to another agent", t.name),
                            t.line,
                        );
                    }
                    if handled {
                        self.push(
                            key(t, FAILED),
                            true,
                            format!(
                                "`on fail` of task `{}`: no attempt was refused or failed",
                                t.name
                            ),
                            t.line,
                        );
                    }
                }
                Step::Ask(k) => {
                    self.push(
                        key(k, STEP),
                        false,
                        format!("ask {} -> `{}`", k.role, k.out_name),
                        k.line,
                    );
                    if k.out_type == Type::Approval {
                        self.push(
                            key(k, REFUSED),
                            true,
                            format!("ask `{}`: never answered no", k.out_name),
                            k.line,
                        );
                    }
                    if k.timeout.is_some() {
                        self.push(
                            key(k, TIMEOUT),
                            true,
                            format!("ask `{}`: its `timeout` never came", k.out_name),
                            k.line,
                        );
                    }
                }
                Step::Workflow(w) => {
                    self.push(
                        key(w, STEP),
                        false,
                        format!("workflow `{}`", w.name),
                        w.line,
                    );
                    let inner = self.policy(&w.body, policy);
                    self.steps(&w.body.steps, &inner, false);
                    self.hooks(&w.body, &w.name, w.line);
                }
                Step::Run(r) => {
                    let what = if r.background { "spawn" } else { "run" };
                    self.push(
                        key(r, STEP),
                        false,
                        format!("{what} `{}`", r.target),
                        r.line,
                    );
                }
                Step::Call(c) => {
                    self.push(key(c, STEP), false, format!("call `{}`", c.tool), c.line)
                }
                Step::Say(x) => self.push(key(x, STEP), false, x.word().into(), x.line),
                Step::Wait(x) => self.push(key(x, STEP), false, format!("wait {}", x.time), x.line),
                Step::Emit(x) => {
                    self.push(key(x, STEP), false, format!("emit `{}`", x.signal), x.line)
                }
                Step::Post(x) => {
                    self.push(key(x, STEP), false, format!("post `{}`", x.metric), x.line)
                }
                Step::Keep(x) => self.push(key(x, STEP), false, x.label(), x.line),
                Step::Stop(x) => self.push(key(x, STEP), false, format!("`{}`", x.said()), x.line),
                Step::WaitHeld(w) => {
                    let of = match w.connect {
                        Some(_) => format!("`{}`", w.cond_src),
                        None => format!("wait until `{}`", w.cond_src),
                    };
                    self.push(key(&**w, STEP), false, of.clone(), w.line);
                    let held = format!("{of}: it never held");
                    self.push(key(&**w, RECEIVED), true, held, w.line);
                    if !w.open {
                        let late = format!("{of}: its timeout {} never came", w.timeout);
                        self.push(key(&**w, TIMEOUT), true, late, w.line);
                    }
                }
                Step::WaitSignal(w) => {
                    self.push(
                        key(w, STEP),
                        false,
                        format!("wait for signal `{}`", w.signals()),
                        w.line,
                    );
                    self.push(
                        key(w, RECEIVED),
                        true,
                        format!("wait for signal `{}`: no signal ever came", w.signal),
                        w.line,
                    );
                    if w.open {
                        continue;
                    }
                    self.push(
                        key(w, TIMEOUT),
                        true,
                        format!(
                            "wait for signal `{}`: its timeout {} never came",
                            w.signal, w.timeout
                        ),
                        w.line,
                    );
                }
                Step::Follow(f) => {
                    self.push(key(f, STEP), false, "follow".into(), f.line);
                    self.steps(&f.look, policy, in_loop);
                    self.steps(&f.steps, policy, in_loop);
                }
                Step::Watch(w) => {
                    self.push(key(w, STEP), false, format!("watch `{}`", w.name), w.line);
                    self.steps(&w.look, policy, in_loop);
                }
                Step::Seq(list) | Step::Parallel(list, _) => self.steps(list, policy, in_loop),
                Step::Branches(b) => {
                    for one in &b.list {
                        if one.maybe && one.waits() {
                            let head = one.head(&b.list);
                            self.push(
                                key(&one.steps, THEN),
                                true,
                                format!("the branch `{head}` of this `parallel`: it was always left out"),
                                one.line,
                            );
                        }
                        self.steps(&one.steps, policy, in_loop);
                    }
                }
                Step::Race(r) => {
                    for (k, way) in r.ways.iter().enumerate() {
                        let what = match (&r.limit, k) {
                            (Some(_), 0) => "its steps, done within their time".to_string(),
                            (Some(t), _) => format!("`within {t}`: its time never ran out"),
                            _ => format!("way {} of this `race`: it never came in first", k + 1),
                        };
                        self.push(key(way, THEN), true, what, r.lines[k]);
                        self.steps(way, policy, in_loop);
                    }
                }
                Step::Undo(u) => {
                    self.push(key(u, STEP), false, "undo".to_string(), u.line);
                    self.steps(&u.steps, policy, in_loop);
                }
                Step::Hold(h) => {
                    let what = match h.whole {
                        true => h.called(),
                        false => format!("hold `{}`", h.names()),
                    };
                    self.push(key(h, STEP), false, what.clone(), h.line);
                    self.steps(&h.steps, policy, in_loop);
                    if let Some(els) = &h.els {
                        self.push(
                            key(h, TIMEOUT),
                            true,
                            format!("the `else` of {what}: it was always had in time"),
                            h.else_line,
                        );
                        self.steps(els, policy, in_loop);
                    }
                }
                Step::Made(u) => {
                    self.push(key(u, STEP), false, format!("let `{}`", u.name), u.line)
                }
                Step::If(i) => {
                    // An `if` the compiler wrote, whose condition is no
                    // condition: no way of its is a choice of the program.
                    let decides = !matches!(i.cond, Expr::Lit(Value::Bool(true)));
                    if decides && i.arm {
                        self.push(
                            key(i, THEN),
                            true,
                            format!("`match` arm `{}`: never matched", i.src),
                            i.line,
                        );
                    } else if decides {
                        self.push(
                            key(i, THEN),
                            true,
                            format!("`if {}`: never true", i.src),
                            i.line,
                        );
                    }
                    self.steps(&i.then, policy, in_loop);
                    if decides && i.arm {
                        if let Some(last) = &i.last_arm {
                            self.push(
                                key(i, ELSE),
                                true,
                                format!("`match` arm `{last}`: never matched"),
                                i.else_line.max(i.line),
                            );
                        }
                    } else if decides && i.else_line > 0 {
                        self.push(
                            key(i, ELSE),
                            true,
                            format!("`else` of `if {}`: never taken", i.src),
                            i.else_line,
                        );
                    } else if decides {
                        self.push(
                            key(i, ELSE),
                            true,
                            format!("`if {}`: never false", i.src),
                            i.line,
                        );
                    }
                    self.steps(&i.els, policy, in_loop);
                }
                Step::For(f) => {
                    let mut policy = policy.clone();
                    policy.on_fail |= f.again.is_some();
                    if f.again.is_none() {
                        self.push(
                            key(f, BODY),
                            true,
                            format!("`for {} in ...`: never had an item", f.var),
                            f.line,
                        );
                    }
                    self.steps(&f.steps, &policy, true);
                }
                Step::Repeat(r) => self.steps(&r.steps, policy, true),
                Step::Listen(l) => {
                    for ear in &l.ears {
                        self.steps(&ear.steps, policy, true);
                    }
                }
                Step::Stages(g) => {
                    for s in &g.list {
                        let what = format!("stage `{}`: the run never went there", s.name);
                        self.push(key(&s.steps, THEN), true, what, s.line);
                        self.steps(&s.steps, policy, false);
                    }
                }
                Step::Ensure(en, line, _, _) => {
                    self.push(key(s, STEP), false, format!("ensure {}", en.src()), *line)
                }
                Step::Break(line) if in_loop => {
                    self.push(key(s, STEP), true, "`break`: never hit".into(), *line)
                }
                Step::Continue(line) if in_loop => {
                    self.push(key(s, STEP), true, "`continue`: never hit".into(), *line)
                }
                Step::Break(_)
                | Step::Continue(_)
                | Step::Go(_)
                | Step::Noted(_)
                | Step::Let(..)
                | Step::Fail(..)
                | Step::Return(..)
                | Step::Yield(..) => {}
            }
        }
    }
}

/// The report as `leash test --coverage yes` prints it.
pub fn text(c: &Coverage) -> String {
    let mut out = String::from(
        "coverage of the plan (steps played and branches taken by at least one test):\n",
    );
    let width = c.workflows.iter().map(|w| w.name.len()).max().unwrap_or(0);
    for w in &c.workflows {
        let (s, b) = (w.steps(), w.branches());
        let all = (s.0 + b.0, s.1 + b.1);
        out.push_str(&format!(
            "  {:<width$}  steps {}/{}  branches {}/{}  {:.1}%  ({})\n",
            w.name,
            s.0,
            s.1,
            b.0,
            b.1,
            percent(all),
            c.place(w.line),
        ));
        if !w.played && all.1 > 0 {
            out.push_str("      no test plays it\n");
            continue;
        }
        for p in w.points.iter().filter(|p| !p.covered) {
            out.push_str(&format!(
                "      {}  {} {}\n",
                c.place(p.line),
                if p.branch { "branch" } else { "step  " },
                if p.branch {
                    p.what.clone()
                } else {
                    format!("{}: never played", p.what)
                }
            ));
        }
    }
    let (s, b) = (c.steps(), c.branches());
    out.push_str(&format!(
        "total: steps {}/{}, branches {}/{}, {:.1}% of the plan\n",
        s.0,
        s.1,
        b.0,
        b.1,
        percent(c.total())
    ));
    out
}

fn pair((covered, total): (usize, usize)) -> Value {
    json!({"covered": covered, "total": total, "percent": percent((covered, total))})
}

/// The report as `--coverage json` and `--coverage-out` write it.
pub fn json(c: &Coverage) -> Value {
    let place = |line: usize| {
        let at = c.place(line);
        let (file, n) = at.rsplit_once(':').unwrap_or(("", "0"));
        (file.to_string(), n.parse::<usize>().unwrap_or(0))
    };
    let workflows: Vec<Value> = c
        .workflows
        .iter()
        .map(|w| {
            let (file, line) = place(w.line);
            let missed: Vec<Value> = w
                .points
                .iter()
                .filter(|p| !p.covered)
                .map(|p| {
                    let (file, line) = place(p.line);
                    json!({
                        "kind": if p.branch { "branch" } else { "step" },
                        "what": p.what,
                        "file": file,
                        "line": line,
                    })
                })
                .collect();
            json!({
                "workflow": w.name,
                "file": file,
                "line": line,
                "played": w.played,
                "steps": pair(w.steps()),
                "branches": pair(w.branches()),
                "percent": percent((w.steps().0 + w.branches().0, w.steps().1 + w.branches().1)),
                "missed": missed,
            })
        })
        .collect();
    json!({
        "workflows": workflows,
        "total": {
            "steps": pair(c.steps()),
            "branches": pair(c.branches()),
            "percent": percent(c.total()),
        },
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn strip_takes_out_items() {
        assert_eq!(super::strip("1.3[2].1"), "1.3.1");
        assert_eq!(super::strip("1.3[2][0].4"), "1.3.4");
        assert_eq!(super::strip("1"), "1");
    }

    #[test]
    fn percent_rounds_down() {
        assert_eq!(super::percent((2, 3)), 66.6);
        assert_eq!(super::percent((0, 0)), 100.0);
        assert!(super::at_least((4, 5), 80));
        assert!(!super::at_least((3, 5), 80));
    }
}
