//! What `leash run` shows in a terminal: the whole plan as a tree, drawn
//! before anything is played and kept up to date as the run goes. Every
//! step is on it from the start, so whoever watches sees what is done, what
//! is under way, what was refused and asked again, and what is still to
//! come. A question for a person opens in the tree, where it was asked.
//!
//! The view reads the run's events and nothing else: it can be built from a
//! journal written by another process as well as from a live run.

use crate::ast::{File, Step, Workflow};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SPIN: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];

// ---- the plan, as a tree ----

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Workflow,
    Task,
    Ask,
    Call,
    Wait,
}

/// A loop in the plan: its steps are played once per item (`for`) or per
/// round (`repeat`). The addresses below it carry `[letter]`.
#[derive(Debug, Clone)]
struct Loop {
    def: u32,
    letter: char,
    parallel: Option<i64>,
    /// `for lead in leads`, or `repeat until ...`.
    what: String,
    repeat: bool,
}

#[derive(Debug, Clone)]
struct Node {
    /// The address in the plan, loop letters left in: `1.2.1[i].1`.
    addr: String,
    name: String,
    kind: Kind,
    label: Option<String>,
    /// Said beside the name: who does it, who decides.
    note: String,
    ensures: usize,
    /// For a workflow whose only step is a loop: the loop, its steps being
    /// the workflow's children, played once per item.
    looped: Option<Loop>,
    /// A loop that is one step among others: its steps as children.
    is_loop: Option<Loop>,
    /// A workflow run by itself again: unfolded once it is under way.
    deeper: bool,
    children: Vec<Node>,
}

impl Node {
    fn new(addr: String, name: &str, kind: Kind) -> Node {
        Node {
            addr,
            name: name.to_string(),
            kind,
            label: None,
            note: String::new(),
            ensures: 0,
            looped: None,
            is_loop: None,
            deeper: false,
            children: vec![],
        }
    }
}

fn workflow_node(f: &File, w: &Workflow, addr: String, depth: usize) -> Node {
    let mut n = Node::new(addr.clone(), &w.name, Kind::Workflow);
    n.label = w.body.label.clone();
    n.children = steps(f, &w.body.steps, &addr, "", depth + 1);
    // `prepare { for lead in leads parallel 5 { ... } }`: the loop is the
    // workflow's whole work, so its progress goes on the workflow's line.
    if n.children.len() == 1 && n.children[0].is_loop.is_some() {
        let l = n.children.remove(0);
        n.looped = l.is_loop;
        n.children = l.children;
    }
    n
}

/// The same steps at another place: the plan of a workflow an agent starts
/// as a tool, drawn where the call put it (`1.1.tool1`).
fn readdress(n: &Node, from: &str, to: &str) -> Node {
    let mut n = n.clone();
    fn walk(n: &mut Node, from: &str, to: &str) {
        if let Some(rest) = n.addr.strip_prefix(from) {
            n.addr = format!("{to}{rest}");
        }
        for c in &mut n.children {
            walk(c, from, to);
        }
    }
    walk(&mut n, from, to);
    n
}

/// Where the plan of a workflow offered as a tool is drawn from, until a
/// call says where it is played.
const NOWHERE: &str = "\u{1}";

fn letter(addr: &str, idx: &str) -> char {
    (b'i' + (addr.matches('[').count() + idx.matches('[').count()) as u8) as char
}

fn steps(f: &File, list: &[Step], addr: &str, idx: &str, depth: usize) -> Vec<Node> {
    let mut out = vec![];
    for s in list {
        match s {
            Step::Task(t) => {
                let mut n = Node::new(format!("{addr}.{}{idx}", t.num), &t.name, Kind::Task);
                n.label = t.label.clone();
                n.ensures = t.ensures.len();
                if let Some(by) = &t.by {
                    n.note = format!("by {}", by.name);
                }
                out.push(n);
            }
            Step::Workflow(w) => {
                out.push(workflow_node(f, w, format!("{addr}.{}{idx}", w.num), depth))
            }
            Step::Run(r) if r.background => {
                let mut n = Node::new(format!("{addr}.{}{idx}", r.num), &r.target, Kind::Workflow);
                n.note = "spawned: a run of its own".into();
                out.push(n);
            }
            // One that goes back to itself is unfolded as it is played.
            Step::Run(r) if r.deeper => {
                let addr = format!("{addr}.{}{idx}", r.num);
                let mut n = Node::new(addr, &r.target, Kind::Workflow);
                n.deeper = true;
                out.push(n);
            }
            Step::Run(r) => {
                if let Some(target) = f.workflow(&r.target) {
                    out.push(workflow_node(
                        f,
                        target,
                        format!("{addr}.{}{idx}", r.num),
                        depth,
                    ));
                }
            }
            Step::Ask(a) => {
                let mut n = Node::new(
                    format!("{addr}.{}{idx}", a.num),
                    &format!("ask {}", a.roles()),
                    Kind::Ask,
                );
                n.label = a.label.clone();
                out.push(n);
            }
            Step::Call(c) => {
                let mut n = Node::new(
                    format!("{addr}.{}{idx}", c.num),
                    &format!("call {}", c.tool),
                    Kind::Call,
                );
                n.note = "by the engine".into();
                out.push(n);
            }
            Step::Wait(w) => {
                let mut n = Node::new(format!("{addr}.{}{idx}", w.num), "wait", Kind::Wait);
                n.note = w.time.clone();
                out.push(n);
            }
            Step::WaitHeld(w) => {
                let mut n = Node::new(format!("{addr}.{}{idx}", w.num), "wait", Kind::Wait);
                n.note = match w.open {
                    true => w.awaited(),
                    false => format!("{}, at most {}", w.awaited(), w.timeout),
                };
                out.push(n);
            }
            Step::WaitSignal(w) => {
                let mut n = Node::new(format!("{addr}.{}{idx}", w.num), "wait", Kind::Wait);
                n.note = match w.open {
                    true => format!("for {}", w.signals()),
                    false => format!("for {}, at most {}", w.signals(), w.timeout),
                };
                out.push(n);
            }
            Step::Parallel(list, _) | Step::Seq(list) => {
                out.extend(steps(f, list, addr, idx, depth))
            }
            Step::Hold(h) => {
                let word = if h.whole { "together" } else { "hold" };
                let mut n = Node::new(format!("{addr}.{}{idx}", h.num), word, Kind::Wait);
                n.note = match h.whole {
                    true => "all of it, or none".into(),
                    false => h.names(),
                };
                out.push(n);
                for b in s.blocks() {
                    out.extend(steps(f, b, addr, idx, depth));
                }
            }
            Step::Undo(u) => {
                let mut n = Node::new(format!("{addr}.{}{idx}", u.num), "undo", Kind::Call);
                n.note = "if it fails or is stopped".into();
                out.push(n);
                out.extend(steps(f, &u.steps, addr, idx, depth));
            }
            Step::Race(r) => {
                for (k, way) in r.ways.iter().enumerate() {
                    out.extend(steps(f, way, addr, &format!("{idx}[{k}]"), depth));
                }
            }
            Step::Branches(b) => {
                for (k, one) in b.list.iter().enumerate() {
                    out.extend(steps(f, &one.steps, addr, &format!("{idx}[{k}]"), depth));
                }
            }
            Step::If(i) => {
                out.extend(steps(f, &i.then, addr, idx, depth));
                out.extend(steps(f, &i.els, addr, idx, depth));
            }
            Step::For(l) => {
                let c = letter(addr, idx);
                let mut n = Node::new(format!("{addr}{idx}"), "for", Kind::Workflow);
                n.is_loop = Some(Loop {
                    def: l.def,
                    letter: c,
                    parallel: l.parallel.as_ref().and_then(crate::ast::Width::fixed),
                    what: match l.again {
                        Some(_) => l.called(),
                        None => format!("for each {}", l.var),
                    },
                    repeat: false,
                });
                n.children = steps(f, &l.steps, addr, &format!("{idx}[{c}]"), depth);
                out.push(n);
            }
            Step::Stages(g) => {
                let c = letter(addr, idx);
                let mut n = Node::new(format!("{addr}{idx}"), "stages", Kind::Workflow);
                n.is_loop = Some(Loop {
                    def: g.def,
                    letter: c,
                    parallel: None,
                    what: g.called(),
                    repeat: true,
                });
                for (k, s) in g.list.iter().enumerate() {
                    let at = format!("{idx}[{c}][{k}]");
                    n.children.extend(steps(f, &s.steps, addr, &at, depth));
                }
                out.push(n);
            }
            Step::Listen(l) => {
                let c = letter(addr, idx);
                let mut n = Node::new(format!("{addr}{idx}"), "listen", Kind::Workflow);
                n.is_loop = Some(Loop {
                    def: l.def,
                    letter: c,
                    parallel: None,
                    what: l.called(),
                    repeat: true,
                });
                for (k, ear) in l.ears.iter().enumerate() {
                    let at = format!("{idx}[{c}][{k}]");
                    n.children.extend(steps(f, &ear.steps, addr, &at, depth));
                }
                out.push(n);
            }
            Step::Repeat(r) => {
                let c = letter(addr, idx);
                let mut n = Node::new(format!("{addr}{idx}"), "repeat", Kind::Workflow);
                n.is_loop = Some(Loop {
                    def: r.def,
                    letter: c,
                    parallel: None,
                    what: format!("repeat until {}", r.src),
                    repeat: true,
                });
                n.children = steps(f, &r.steps, addr, &format!("{idx}[{c}]"), depth);
                out.push(n);
            }
            _ => {}
        }
    }
    out
}

// ---- what the events say ----

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Status {
    #[default]
    Pending,
    Running,
    Waiting,
    Done,
    Failed,
    Cancelled,
}

/// A reason with the kind of failure it was, when the journal says one.
fn with_kind(kind: &Value, reason: String) -> String {
    match kind.as_str() {
        Some(k) if k != "other" => format!("[{k}] {reason}"),
        _ => reason,
    }
}

#[derive(Debug, Clone, Default)]
struct St {
    status: Status,
    /// Its place by name (`main/reply`), as the pieces of an answer say it.
    path: String,
    attempt: u64,
    /// How often it went to another agent: those are no tries.
    handed: u64,
    started: Option<u64>,
    ended: Option<u64>,
    /// Why the last attempt was refused, while the task is tried again.
    refused: Option<String>,
    failed: Option<String>,
    turns: u64,
    agent: Option<String>,
    tool: Option<String>,
    ensures_passed: usize,
    /// The run its result is from, when an earlier one had it.
    reused: Option<String>,
    ask: Option<Value>,
    answered: Option<String>,
    // What an opened task shows.
    goal: String,
    system: String,
    model: String,
    allowed: Vec<String>,
    tokens: (u64, u64),
    /// The agent's last words.
    words: Option<String>,
    /// Its tool calls in this try, the last few: the call, and whether it worked.
    calls: Vec<(String, Option<bool>)>,
    /// The checks of this try: what, passed, why not.
    checks: Vec<(String, bool, String)>,
}

/// Everything the view knows: the plan, and each step's state.
pub struct View {
    root: Node,
    workflow: String,
    label: Option<String>,
    credits_max: Option<i64>,
    time_max: Option<String>,
    /// The `cost` of its budget, written out, and what the run spent of it.
    cost_max: Option<(i64, String)>,
    micros: i64,
    pub journal: Option<String>,
    steps: HashMap<String, St>,
    /// `(address of the workflow, loop def)` → how many items, how many at once.
    loops: HashMap<(String, u32), (u64, Option<u64>)>,
    rounds: HashMap<(String, u32), u64>,
    /// `(address of the loop, loop def, item)`: an item or a round left by
    /// `continue` or `break`. What it did not play is not owed: it is done.
    cut: HashSet<(String, u32, u64)>,
    started: Option<u64>,
    credits: i64,
    tools: BTreeMap<String, u64>,
    call_keys: std::collections::HashSet<String>,
    /// What the hooks did: `on finalize`, `on error`, `notify`.
    hooks: Vec<(bool, String)>,
    /// Lines the program said, not yet printed above the tree.
    said: Vec<String>,
    pub outcome: Option<Result<Value, String>>,
    cancelled: bool,
    /// A keyboard is there: a step can be picked, opened, read in full.
    pub keys: bool,
    selected: Option<String>,
    opened: Option<String>,
    explain: bool,
    /// The steps on screen, in order, as last drawn: what ↑↓ move through.
    rows: Vec<String>,
    /// `--stream yes`: what each step's model is writing, by the step's path,
    /// and whether that answer is whole (what comes next begins another).
    writing: HashMap<String, (String, bool)>,
    /// Esc was pressed with nothing open: pressed again soon, the run stops.
    leaving: Option<u64>,
    /// The plan of each workflow offered to agents as a tool, by its path.
    offered: HashMap<String, Node>,
    /// The plan of each workflow that a run of itself goes back to (`depth`).
    deeper: HashMap<String, Node>,
    /// What a workflow an agent made is compiled with, to draw it: the
    /// program as read, and where it works.
    made: File,
    /// The workflows the agent of a task started as tools: by the task's
    /// place, each one's plan at the place it is played.
    called: HashMap<String, Vec<Node>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl View {
    pub fn new(file: &File, wf: &Workflow) -> View {
        let budget = wf.body.budget.as_ref();
        View {
            root: workflow_node(file, wf, "1".into(), 0),
            workflow: wf.name.clone(),
            label: wf.body.label.clone(),
            credits_max: budget.and_then(|b| b.credits),
            time_max: budget.and_then(|b| b.time.clone()),
            cost_max: budget
                .and_then(|b| b.cost.as_ref())
                .and_then(|c| match &c.most {
                    crate::ast::Most::Fixed { micros, currency } => {
                        Some((*micros, currency.clone()))
                    }
                    crate::ast::Most::Of(_) => None,
                }),
            micros: 0,
            journal: None,
            steps: HashMap::new(),
            loops: HashMap::new(),
            rounds: HashMap::new(),
            cut: HashSet::new(),
            started: None,
            credits: 0,
            tools: BTreeMap::new(),
            call_keys: Default::default(),
            hooks: vec![],
            said: vec![],
            outcome: None,
            cancelled: false,
            keys: false,
            selected: None,
            opened: None,
            explain: false,
            rows: vec![],
            writing: HashMap::new(),
            leaving: None,
            offered: crate::offered::offered(file)
                .iter()
                .filter_map(|(_, full)| file.workflow(full))
                .map(|w| (w.name.clone(), workflow_node(file, w, NOWHERE.into(), 1)))
                .collect(),
            deeper: crate::deep::again(file)
                .map(|w| (w.name.clone(), workflow_node(file, w, NOWHERE.into(), 1)))
                .collect(),
            called: HashMap::new(),
            made: File {
                made_base: file.made_base.clone(),
                root: file.root.clone(),
                pins: file.pins.clone(),
                ..Default::default()
            },
        }
    }

    /// Reads the events already in a journal: a run picked up again is
    /// shown as it stands, not from zero.
    pub fn load(&mut self, journal: &str) {
        if let Ok(text) = std::fs::read_to_string(journal) {
            for line in text.lines() {
                if let Ok(ev) = serde_json::from_str::<Value>(line) {
                    self.apply(&ev);
                }
            }
            // What was said before is in the scrollback of another day.
            self.said.clear();
        }
    }

    /// What a model is writing, as it comes: shown under its step.
    pub fn piece(&mut self, p: &crate::host::Piece) {
        let (text, whole) = self.writing.entry(p.path.clone()).or_default();
        if std::mem::take(whole) {
            text.clear();
        }
        match p.kind {
            "tool" => {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&format!("→ {}\n", p.text));
            }
            _ => text.push_str(&p.text),
        }
        // The screen shows its end.
        if text.len() > 16_000 {
            let mut at = text.len() - 8_000;
            while !text.is_char_boundary(at) {
                at += 1;
            }
            text.drain(..at);
        }
    }

    /// Whether Esc was just pressed a second time: the run is to stop.
    fn leaves(&mut self, k: &Key) -> bool {
        let asked = self.leaving.take();
        if *k != Key::Esc || self.opened.is_some() || self.selected.is_some() {
            return false;
        }
        let now = now_ms();
        if asked.is_some_and(|at| now.saturating_sub(at) < 5_000) {
            return true;
        }
        self.leaving = Some(now);
        false
    }

    pub fn apply(&mut self, ev: &Value) {
        let kind = ev["kind"].as_str().unwrap_or("");
        let addr = ev["addr"].as_str().unwrap_or("").to_string();
        let ts = ev["ts"].as_u64().unwrap_or_else(now_ms);
        let d = &ev["data"];
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        self.credits += d["credits"].as_i64().unwrap_or(0);
        match kind {
            "run.started" => {
                self.started.get_or_insert(ts);
            }
            "run.done" => self.outcome = Some(Ok(d["output"].clone())),
            "run.failed" => self.outcome = Some(Err(s(&d["reason"]))),
            "run.cancelled" => self.cancelled = true,
            "workflow.started" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Running;
                st.started.get_or_insert(ts);
            }
            "workflow.done" | "undo.ready" | "call.done" | "wait.done" | "lock.taken"
            | "together.kept" | "lock.timeout" | "until.held" | "until.timeout" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Done;
                st.ended = Some(ts);
            }
            "wait.started" | "lock.waiting" | "until.waiting" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Running;
                st.attempt = st.attempt.max(1);
                st.started.get_or_insert(ts);
            }
            "workflow.failed" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Failed;
                st.ended = Some(ts);
                st.failed = Some(with_kind(&d["kind"], s(&d["reason"])));
            }
            "workflow.cancelled" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Cancelled;
                st.ended = Some(ts);
            }
            "task.started" => {
                let st = self.steps.entry(addr).or_default();
                st.path = s(&ev["path"]);
                st.status = Status::Running;
                st.started.get_or_insert(ts);
                let n = d["attempt"].as_u64().unwrap_or(1);
                st.attempt = n.saturating_sub(st.handed).max(1);
                st.agent = d["agent"].as_str().map(String::from);
                st.turns = 0;
                st.tool = None;
                st.ask = None;
                st.goal = s(&d["goal"]);
                st.system = s(&d["system"]);
                st.model = s(&d["model"]);
                st.allowed = d["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect();
                st.calls.clear();
                st.checks.clear();
            }
            "task.attempt_failed" | "task.attempt_interrupted" if crate::journal::fell(ev) => {
                let st = self.steps.entry(addr).or_default();
                st.refused = Some(with_kind(&d["kind"], s(&d["reason"])));
            }
            "task.attempt_interrupted" => {}
            "task.handed" if d["person"] == true => {}
            "task.handed" => self.steps.entry(addr).or_default().handed += 1,
            "task.attempt_resumed" => {
                let st = self.steps.entry(addr).or_default();
                if st.status == Status::Waiting {
                    st.status = Status::Running;
                }
            }
            // A workflow the task's agent started as a tool: drawn under
            // the task, where it is played.
            "workflow.called" => {
                let child = s(&d["child"]);
                let have = self
                    .called
                    .get(&addr)
                    .is_some_and(|k| k.iter().any(|n| n.addr == child));
                // One an agent made is drawn from its source on record.
                let made = (!have && !child.is_empty() && d["source"].is_string())
                    .then(|| crate::made::of_journal(&self.made, d))
                    .flatten()
                    .and_then(|m| {
                        m.file
                            .workflow(&m.name)
                            .map(|w| workflow_node(m.file, w, NOWHERE.into(), 1))
                    });
                let plan = made
                    .as_ref()
                    .or_else(|| self.offered.get(&s(&d["workflow"])));
                if let (false, Some(plan)) = (have || child.is_empty(), plan) {
                    let mut n = readdress(plan, NOWHERE, &child);
                    n.name = crate::offered::written(&n.name).to_string();
                    let who = d["agent"].as_str().filter(|a| !a.is_empty());
                    n.note = match (d["made"].as_str(), who) {
                        (Some("workflow"), Some(a)) => format!("written by {a}"),
                        (Some("task"), Some(a)) => format!("made by {a}"),
                        (_, Some(a)) => {
                            format!("{} {a}", crate::offered::begun_by(&s(&d["key"])))
                        }
                        _ => "started as a tool".into(),
                    };
                    self.called.entry(addr).or_default().push(n);
                }
            }
            "workflow.waiting" => {
                for at in [s(&d["child"]), addr] {
                    let st = self.steps.entry(at).or_default();
                    if matches!(st.status, Status::Running | Status::Pending) {
                        st.status = Status::Waiting;
                    }
                }
            }
            "task.done" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Done;
                st.ended = Some(ts);
                st.ask = None;
            }
            "task.failed" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Failed;
                st.ended = Some(ts);
                st.failed = Some(s(&d["reason"]));
                st.ask = None;
            }
            // Whose answer is waited for: the model's own turn, or a judge's.
            "turn.asked" => {
                let other = d["what"].is_string();
                let st = self.steps.entry(addr).or_default();
                st.tool = other.then(|| format!("asking {}", s(&d["agent"])));
            }
            "agent.turn" => {
                if let Some(w) = self.writing.get_mut(ev["path"].as_str().unwrap_or("")) {
                    w.1 = true;
                }
                let asked = d["replayed"] != true;
                self.credits += i64::from(asked);
                if (self.cost_max.as_ref()).is_some_and(|(_, c)| d["money"]["currency"] == *c) {
                    self.micros += d["money"]["micros"].as_i64().unwrap_or(0);
                }
                let st = self.steps.entry(addr).or_default();
                st.turns += u64::from(asked);
                st.tokens.0 += d["input_tokens"].as_u64().unwrap_or(0);
                st.tokens.1 += d["output_tokens"].as_u64().unwrap_or(0);
                if let Some(w) = d["text"].as_str().filter(|w| !w.trim().is_empty()) {
                    st.words = Some(w.to_string());
                }
            }
            "tool.called" => {
                let tool = s(&d["tool"]);
                // One read back from the record is the same call, made once.
                let new = d["key"]
                    .as_str()
                    .is_none_or(|k| self.call_keys.insert(k.into()));
                *self.tools.entry(tool.clone()).or_default() += u64::from(new);
                let st = self.steps.entry(addr).or_default();
                st.calls
                    .push((format!("{tool}({})", short(&d["args"], 60)), None));
                if st.calls.len() > 4 {
                    st.calls.remove(0);
                }
                st.tool = Some(tool);
            }
            // The calls that only read, sent together: each is on record
            // when its place in the turn comes.
            "tools.together" => {
                let names = d["tools"].as_array().into_iter().flatten().map(&s);
                let names: Vec<String> = names.collect();
                self.steps.entry(addr).or_default().tool = Some(names.join(", "));
            }
            "tool.returned" => {
                if let Some(c) = self.steps.entry(addr).or_default().calls.last_mut() {
                    c.1 = Some(d["ok"] == true);
                }
            }
            "ensure.passed" => {
                let st = self.steps.entry(addr).or_default();
                st.ensures_passed += 1;
                st.checks.push((s(&d["ensure"]), true, String::new()));
            }
            "ensure.failed" => {
                let st = self.steps.entry(addr).or_default();
                st.checks.push((s(&d["ensure"]), false, s(&d["why"])));
            }
            "task.reused" => {
                let st = self.steps.entry(addr).or_default();
                st.reused = Some(s(&d["run"]));
            }
            "should.unmet" => {
                let st = self.steps.entry(addr).or_default();
                st.checks.push((s(&d["should"]), false, s(&d["why"])));
            }
            "ask.waiting" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Waiting;
                st.started.get_or_insert(ts);
                st.ask = Some(d.clone());
            }
            "ask.answered" => {
                // A workflow started as a tool that waited on it goes on.
                let inside: Vec<String> = self
                    .called
                    .values()
                    .flatten()
                    .filter(|n| crate::offered::under(&addr, &n.addr))
                    .map(|n| n.addr.clone())
                    .collect();
                for c in inside {
                    let st = self.steps.entry(c).or_default();
                    if st.status == Status::Waiting {
                        st.status = Status::Running;
                    }
                }
                let st = self.steps.entry(addr).or_default();
                let (answer, by) = (s(&d["answer"]), s(&d["by"]));
                // What was given, where a value was; else the answer itself.
                let given = &d["value"];
                let optional = st.ask.as_ref().map(|q| q["context"]["optional"] == true);
                let declined = answer == "reject" && optional == Some(true);
                st.answered = Some(match (answer.as_str(), given.is_null()) {
                    ("provide", false) => format!("{by}: {}", short(given, 48)),
                    _ if declined => format!("{by} gave none"),
                    _ => format!("{by} said {answer}"),
                });
                st.ask = None;
                if st.status == Status::Waiting {
                    // A question of its own (`ask owner -> ok`) ends with
                    // its answer; a task asked about goes on as answered.
                    st.status = if answer == "reject" && !declined {
                        st.failed = Some(format!("rejected by {by}"));
                        Status::Failed
                    } else {
                        Status::Running
                    };
                }
            }
            "ask.done" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Done;
                st.ended = Some(ts);
                st.ask = None;
            }
            "ask.timeout" | "ask.rejected" => {
                let st = self.steps.entry(addr).or_default();
                st.ask = None;
            }
            "loop.expanded" | "loop.grew" => {
                let def = d["def"].as_u64().unwrap_or(0) as u32;
                let had = self.loops.get(&(addr.clone(), def)).and_then(|l| l.1);
                let parallel = d["parallel"].as_u64().or(had);
                self.loops
                    .insert((addr, def), (d["count"].as_u64().unwrap_or(0), parallel));
            }
            "repeat.round" | "listen.round" => {
                let def = d["def"].as_u64().unwrap_or(0) as u32;
                let r = self.rounds.entry((addr, def)).or_default();
                *r = (*r).max(d["round"].as_u64().unwrap_or(0));
            }
            "loop.broke" | "item.skipped" => {
                let def = d["def"].as_u64().unwrap_or(0) as u32;
                let k = match d["item"].as_u64() {
                    Some(i) => i,
                    None => d["round"].as_u64().unwrap_or(1).saturating_sub(1),
                };
                // After a `break`, no item past this one is begun.
                if kind == "loop.broke" && d["item"].is_u64() {
                    if let Some((count, _)) = self.loops.get_mut(&(addr.clone(), def)) {
                        *count = (*count).min(k + 1);
                    }
                }
                self.cut.insert((addr, def, k));
            }
            "handler.called" => self
                .hooks
                .push((true, format!("call {}", s(&d["handler"])))),
            "handler.failed" => self
                .hooks
                .push((false, format!("call {}", s(&d["handler"])))),
            "notify.sent" => self.hooks.push((
                true,
                format!(
                    "notify {} \"{}\"",
                    strs(&d["to"]),
                    one_line(&s(&d["message"]))
                ),
            )),
            "said" => self.said.push(match d["name"].as_str() {
                Some(name) => format!("{name}: {}", s(&d["text"])),
                None => s(&d["text"]),
            }),
            _ => {}
        }
    }

    /// The view read again from its journal, as it is now: the steps picked
    /// and opened stay so.
    pub fn reload(&mut self, file: &File, wf: &Workflow) {
        let mut fresh = View::new(file, wf);
        fresh.journal = self.journal.clone();
        if let Some(j) = &self.journal {
            fresh.load(j);
        }
        fresh.keys = self.keys;
        fresh.selected = self.selected.take();
        fresh.opened = self.opened.take();
        fresh.explain = self.explain;
        fresh.writing = std::mem::take(&mut self.writing);
        *self = fresh;
    }

    /// A key pressed while the run is shown.
    pub fn key(&mut self, k: &Key) {
        let at = self
            .selected
            .as_ref()
            .and_then(|s| self.rows.iter().position(|r| r == s));
        match k {
            Key::Up | Key::Down if !self.rows.is_empty() => {
                let last = self.rows.len() - 1;
                let i = match (k, at) {
                    (Key::Up, Some(i)) => i.saturating_sub(1),
                    (Key::Down, Some(i)) => (i + 1).min(last),
                    (Key::Up, None) => last,
                    _ => 0,
                };
                self.selected = Some(self.rows[i].clone());
            }
            Key::Enter => {
                if self.selected.is_some() && self.opened == self.selected {
                    self.opened = None;
                } else {
                    self.opened = self.selected.clone();
                }
                self.explain = false;
            }
            Key::Esc => {
                if self.opened.take().is_none() {
                    self.selected = None;
                }
                self.explain = false;
            }
            Key::Char('e') => {
                if self.opened.is_none() {
                    self.opened = self.selected.clone();
                    self.explain = true;
                } else {
                    self.explain = !self.explain;
                }
            }
            _ => {}
        }
    }

    /// Whether a step is under way: a run that is not, and waits on a
    /// person, goes no further until it is answered.
    pub fn busy(&self) -> bool {
        // A task or a wait under way: a workflow is under way only through them.
        self.outcome.is_none()
            && self
                .steps
                .values()
                .any(|s| s.status == Status::Running && s.attempt > 0)
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled
    }

    /// The questions the run is waiting on: `(id, data)`.
    pub fn waiting(&self) -> Vec<Value> {
        let mut out: Vec<(&String, &Value)> = self
            .steps
            .iter()
            .filter_map(|(a, st)| st.ask.as_ref().map(|q| (a, q)))
            .collect();
        out.sort_by(|a, b| a.0.cmp(b.0));
        out.into_iter().map(|(_, q)| q.clone()).collect()
    }

    fn st(&self, addr: &str) -> St {
        self.steps.get(addr).cloned().unwrap_or_default()
    }
}

fn strs(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .or_else(|| v.as_str().map(String::from))
        .unwrap_or_default()
}

// ---- drawing ----

#[derive(Clone, Copy, PartialEq)]
enum C {
    Plain,
    Dim,
    Bold,
    Green,
    Amber,
    Red,
    Blue,
    Violet,
    VioletBold,
}

impl C {
    fn code(self) -> &'static str {
        match self {
            C::Plain => "",
            C::Dim => "\x1b[2m",
            C::Bold => "\x1b[1m",
            C::Green => "\x1b[32m",
            C::Amber => "\x1b[33m",
            C::Red => "\x1b[31m",
            C::Blue => "\x1b[36m",
            C::Violet => "\x1b[35m",
            C::VioletBold => "\x1b[1;35m",
        }
    }
}

#[derive(Default, Clone)]
pub struct Line(Vec<(String, C)>, Option<String>);

impl Line {
    fn push(&mut self, t: impl Into<String>, c: C) -> &mut Self {
        self.0.push((t.into(), c));
        self
    }
    fn width(&self) -> usize {
        self.0.iter().map(|(t, _)| t.chars().count()).sum()
    }
    fn pad_to(&mut self, col: usize) -> &mut Self {
        let w = self.width();
        self.push(" ".repeat(col.saturating_sub(w).max(1)), C::Plain)
    }
    /// The line, cut to `width` characters, with colours or without.
    pub fn text(&self, width: usize, colour: bool) -> String {
        let mut out = String::new();
        let mut left = width;
        for (t, c) in &self.0 {
            if left == 0 {
                break;
            }
            let n = t.chars().count();
            let piece: String = if n > left {
                let mut p: String = t.chars().take(left.saturating_sub(1)).collect();
                p.push('…');
                p
            } else {
                t.clone()
            };
            left = left.saturating_sub(n.min(left));
            if colour && *c != C::Plain {
                out.push_str(c.code());
                out.push_str(&piece);
                out.push_str("\x1b[0m");
            } else {
                out.push_str(&piece);
            }
        }
        out
    }
}

pub fn dur(ms: u64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{}h{:02}m", s / 3600, (s / 60) % 60)
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A value, short, on one line.
fn short(v: &Value, n: usize) -> String {
    let t = match v {
        Value::String(s) => format!("\"{}\"", one_line(s)),
        Value::Null => String::new(),
        other => one_line(&other.to_string()),
    };
    if t.chars().count() > n {
        let mut p: String = t.chars().take(n.saturating_sub(1)).collect();
        p.push('…');
        p
    } else {
        t
    }
}

struct Draw<'v> {
    v: &'v View,
    now: u64,
    tick: usize,
    lines: Vec<Line>,
    width: usize,
    /// No spinner once the run has stopped: the last frame stays on screen.
    live: bool,
}

/// Where what is said beside a step begins, and how wide the right column is.
const NAME_COL: usize = 30;
const RIGHT: usize = 22;

impl<'v> Draw<'v> {
    fn spinner(&self) -> &'static str {
        if self.live {
            SPIN[self.tick % SPIN.len()]
        } else {
            "●"
        }
    }

    fn icon(&self, st: &St) -> (String, C) {
        match st.status {
            Status::Pending => ("○".into(), C::Dim),
            Status::Running if st.attempt > 1 => ("↻".into(), C::Amber),
            Status::Running => (self.spinner().into(), C::Blue),
            Status::Waiting => ("⏸".into(), C::Violet),
            Status::Done => ("✓".into(), C::Green),
            Status::Failed => ("✗".into(), C::Red),
            Status::Cancelled => ("■".into(), C::Dim),
        }
    }

    fn concrete(addr: &str, subst: &[(char, u64)]) -> String {
        let mut a = addr.to_string();
        for (c, k) in subst {
            a = a.replace(&format!("[{c}]"), &format!("[{k}]"));
        }
        a
    }

    /// One step's row, and what goes under it.
    fn node(&mut self, n: &Node, prefix: &str, last: bool, subst: &[(char, u64)], shown: &str) {
        if let Some(l) = &n.is_loop {
            // A loop among other steps: a row of its own, its items under it.
            let wf_addr = Self::concrete(&n.addr, subst);
            let mut row = Line::default();
            let (count, _) = self.items(&wf_addr, l);
            row.push(
                format!("{prefix}{}", if last { "└─ " } else { "├─ " }),
                C::Dim,
            );
            let all_done = count > 0 && self.done_items(n, &wf_addr, l, subst, count) == count;
            row.push(
                if all_done { "✓" } else { "◇" },
                if all_done { C::Green } else { C::Dim },
            );
            row.push(format!(" {}", l.what), C::Plain);
            self.lines.push(row);
            let inner = format!("{prefix}{}", if last { "   " } else { "│  " });
            self.items_of(n, &wf_addr, l, &inner, subst);
            return;
        }
        let addr = Self::concrete(&n.addr, subst);
        let st = self.v.st(&addr);
        let (icon, ic) = self.icon(&st);
        let mut row = Line::default();
        row.push(
            format!("{prefix}{}", if last { "└─ " } else { "├─ " }),
            C::Dim,
        );
        row.push(icon, ic);
        row.push(" ", C::Plain);
        let pending = st.status == Status::Pending;
        let name_c = if pending {
            C::Dim
        } else if matches!(st.status, Status::Running | Status::Waiting) {
            C::Bold
        } else {
            C::Plain
        };
        row.push(shown.to_string(), name_c);
        row.pad_to(NAME_COL);
        // What is said beside it.
        let mut beside = vec![];
        if let Some(l) = &n.label {
            beside.push(l.clone());
        }
        if !n.note.is_empty() {
            beside.push(n.note.clone());
        }
        if pending && !self.live && self.v.outcome.as_ref().is_some_and(|o| o.is_err()) {
            beside.push("not played".into());
        }
        let mut right: Vec<(String, C)> = vec![];
        let elapsed = st
            .started
            .map(|s| st.ended.unwrap_or(self.now).saturating_sub(s));
        match st.status {
            Status::Running if n.kind == Kind::Task => {
                if let Some(a) = &st.agent {
                    if n.note.is_empty() {
                        beside.push(format!("by {a}"));
                    }
                }
                let mut what = format!("turn {}", st.turns + 1);
                if let Some(t) = &st.tool {
                    what.push_str(&format!(" · {t}"));
                }
                if st.attempt > 1 {
                    right.push((format!("try {}", st.attempt), C::Amber));
                    right.push((" · ".into(), C::Dim));
                }
                right.push((what, C::Dim));
            }
            Status::Waiting => {
                if n.kind == Kind::Workflow || n.kind == Kind::Task {
                    beside.push("waiting on a person".into());
                }
                right.push((format!("waiting {}", dur(elapsed.unwrap_or(0))), C::Violet))
            }
            Status::Done | Status::Failed | Status::Cancelled => {
                if n.kind == Kind::Task && st.ensures_passed > 0 {
                    beside.push(format!(
                        "{} ensure passed{}",
                        st.ensures_passed,
                        if st.attempt > 1 {
                            format!(", on try {}", st.attempt)
                        } else {
                            String::new()
                        }
                    ));
                }
                if let Some(run) = &st.reused {
                    beside.push(format!("result of run {run}, used again"));
                }
                if let Some(a) = &st.answered {
                    beside.push(a.clone());
                }
                if let Some(e) = elapsed {
                    right.push((dur(e), C::Dim));
                }
            }
            _ => {}
        }
        // The loop of a workflow whose work is a loop: its progress.
        let looped = n.looped.as_ref();
        if let Some(l) = looped {
            let (count, par) = self.items(&addr, l);
            if count > 0 {
                let done = self.done_items(n, &addr, l, subst, count);
                let running = self.running_items(n, &addr, l, subst, count);
                beside.push(match par {
                    Some(p) => format!("parallel {p}"),
                    None => l.what.clone(),
                });
                let bar = 10usize.min(count as usize);
                let full = (done as usize * bar) / count.max(1) as usize;
                let busy = ((running as usize * bar) / count.max(1) as usize).min(bar - full);
                let mut segs = vec![
                    ("▰".repeat(full), C::Green),
                    ("▰".repeat(busy), C::Blue),
                    ("▱".repeat(bar - full - busy) + "  ", C::Dim),
                    (format!("{done} of {count}"), C::Dim),
                ];
                if !right.is_empty() {
                    segs.push(("  ".into(), C::Dim));
                }
                segs.extend(right);
                right = segs;
            } else if pending {
                beside.push(l.what.clone());
            }
        }
        row.push(beside.join(" · "), C::Dim);
        if !right.is_empty() {
            let wide: usize = right.iter().map(|(t, _)| t.chars().count()).sum();
            row.pad_to(self.width.saturating_sub(wide.max(RIGHT) + 1));
            for (t, c) in right {
                row.push(t, c);
            }
        }
        row.1 = Some(addr.clone());
        self.lines.push(row);

        let inner = format!("{prefix}{}", if last { "   " } else { "│  " });
        // Under it: why the last try was refused, why it failed, a question.
        if st.status == Status::Running && st.attempt > 1 {
            if let Some(r) = &st.refused {
                let mut l = Line::default();
                l.push(format!("{inner}   "), C::Dim);
                l.push("✗ ", C::Red);
                l.push(one_line(r), C::Red);
                l.push("  → asked again", C::Dim);
                self.lines.push(l);
            }
        }
        // Why it failed, said once: where it happened, not again by each
        // workflow it happened in.
        if st.status == Status::Failed && (n.kind != Kind::Workflow || n.children.is_empty()) {
            if let Some(r) = st.failed.as_ref().or(st.refused.as_ref()) {
                let mut l = Line::default();
                l.push(format!("{inner}   "), C::Dim);
                l.push(one_line(r), C::Red);
                self.lines.push(l);
            }
        }
        // What its model is writing now: the last lines of it.
        let writing = self.v.writing.get(&st.path).map(|w| w.0.trim_end());
        if let (Status::Running, true, Some(text)) = (st.status, self.live, writing) {
            let wide = self.width.saturating_sub(inner.chars().count() + 4).max(20);
            let mut lines: Vec<String> = text.lines().flat_map(|l| wrap(l, wide)).collect();
            lines.drain(..lines.len().saturating_sub(WRITING_LINES));
            for line in lines {
                let mut l = Line::default();
                l.push(format!("{inner}   "), C::Dim);
                l.push(line, C::Plain);
                self.lines.push(l);
            }
        }
        if let Some(q) = &st.ask {
            self.ask_box(q, &inner, &st);
        }
        if self.v.opened.as_deref() == Some(addr.as_str()) {
            self.detail(n, &st, &inner);
        }
        // The workflows its agent started as tools, under it.
        let v = self.v;
        if let Some(kids) = v.called.get(&addr) {
            for (i, c) in kids.iter().enumerate() {
                let last = i + 1 == kids.len() && n.children.is_empty();
                self.node(c, &inner, last, &[], &c.name);
            }
        }
        // Its steps. A finished workflow folds away: its line says enough.
        let folded = n.kind == Kind::Workflow && st.status == Status::Done && !subst.is_empty();
        if folded {
            return;
        }
        // One that is itself again is unfolded once it is under way.
        let again = (n.deeper && st.status != Status::Pending)
            .then(|| v.deeper.get(&n.name))
            .flatten()
            .map(|plan| readdress(plan, NOWHERE, &addr));
        let (n, subst, looped) = match &again {
            Some(whole) => (whole, &[][..], whole.looped.as_ref()),
            None => (n, subst, looped),
        };
        if let Some(l) = looped {
            self.items_of(n, &addr, l, &inner, subst);
        } else {
            let kids = &n.children;
            for (i, c) in kids.iter().enumerate() {
                let shown = c.name.clone();
                self.node(c, &inner, i + 1 == kids.len(), subst, &shown);
            }
        }
    }

    /// How many items a loop has, and how many it plays at once.
    fn items(&self, wf_addr: &str, l: &Loop) -> (u64, Option<u64>) {
        if l.repeat {
            let r = self
                .v
                .rounds
                .get(&(wf_addr.to_string(), l.def))
                .copied()
                .unwrap_or(0);
            // The round under way is not counted yet.
            return (r + 1, None);
        }
        self.v
            .loops
            .get(&(wf_addr.to_string(), l.def))
            .copied()
            .unwrap_or((0, l.parallel.map(|p| p as u64)))
    }

    fn item_state(&self, n: &Node, subst: &[(char, u64)], l: &Loop, k: u64) -> Status {
        if self
            .v
            .cut
            .contains(&(Self::concrete(&n.addr, subst), l.def, k))
        {
            return Status::Done;
        }
        let mut s = subst.to_vec();
        s.push((l.letter, k));
        let mut any = Status::Pending;
        let mut all_done = !n.children.is_empty();
        for c in &n.children {
            let st = self.v.st(&Self::concrete(&c.addr, &s));
            match st.status {
                Status::Waiting => return Status::Waiting,
                Status::Failed => return Status::Failed,
                Status::Running => any = Status::Running,
                Status::Done if any == Status::Pending => any = Status::Running,
                _ => {}
            }
            if st.status != Status::Done {
                all_done = false;
            }
        }
        // An item that only says lines, or looks at a value, leaves no step of
        // its own: once the run is done, it is.
        let over = matches!(self.v.outcome, Some(Ok(_)));
        if all_done || over && any == Status::Pending {
            Status::Done
        } else {
            any
        }
    }

    fn done_items(&self, n: &Node, _a: &str, l: &Loop, subst: &[(char, u64)], count: u64) -> u64 {
        (0..count)
            .filter(|k| self.item_state(n, subst, l, *k) == Status::Done)
            .count() as u64
    }

    fn running_items(
        &self,
        n: &Node,
        _a: &str,
        l: &Loop,
        subst: &[(char, u64)],
        count: u64,
    ) -> u64 {
        (0..count)
            .filter(|k| {
                matches!(
                    self.item_state(n, subst, l, *k),
                    Status::Running | Status::Waiting
                )
            })
            .count() as u64
    }

    /// The items of a loop: those under way in full, the others counted.
    fn items_of(&mut self, n: &Node, wf_addr: &str, l: &Loop, inner: &str, subst: &[(char, u64)]) {
        let (count, width) = self.items(wf_addr, l);
        if count == 0 {
            // Not begun: the steps of one item, as the plan has them.
            let kids = &n.children;
            for (i, c) in kids.iter().enumerate() {
                let shown = c.name.to_string();
                self.node(c, inner, i + 1 == kids.len(), subst, &shown);
            }
            return;
        }
        let states: Vec<Status> = (0..count)
            .map(|k| self.item_state(n, subst, l, k))
            .collect();
        let done: Vec<u64> = (0..count)
            .filter(|k| states[*k as usize] == Status::Done)
            .collect();
        let open: Vec<u64> = (0..count)
            .filter(|k| {
                matches!(
                    states[*k as usize],
                    Status::Running | Status::Waiting | Status::Failed
                )
            })
            .collect();
        let waiting = (0..count)
            .filter(|k| states[*k as usize] == Status::Pending)
            .count();
        enum Row {
            Item(u64),
            Done(String),
            More(usize),
        }
        let mut rows = vec![];
        // Two finished items are named; more are counted on one row.
        if done.len() <= 2 {
            rows.extend(done.iter().map(|k| Row::Item(*k)));
        } else {
            rows.push(Row::Done(ranges(&done)));
        }
        rows.extend(open.into_iter().map(Row::Item));
        if waiting > 0 {
            rows.push(Row::More(waiting));
        }
        let total = rows.len();
        let name = n
            .children
            .first()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        for (i, r) in rows.into_iter().enumerate() {
            let last = i + 1 == total;
            let branch = format!("{inner}{}", if last { "└─ " } else { "├─ " });
            match r {
                Row::Item(k) => self.item(n, l, k, inner, subst, last),
                Row::Done(names) => {
                    let mut row = Line::default();
                    row.push(branch, C::Dim);
                    row.push("✓", C::Green);
                    row.push(format!(" {name}[{names}]"), C::Plain);
                    row.pad_to(NAME_COL);
                    row.push(format!("{} done", done.len()), C::Dim);
                    self.lines.push(row);
                }
                Row::More(w) => {
                    let mut row = Line::default();
                    row.push(branch, C::Dim);
                    let slot = if width.unwrap_or(1) > 1 {
                        " · waiting for a slot"
                    } else {
                        ""
                    };
                    row.push(format!("○ {w} more, not begun{slot}"), C::Dim);
                    self.lines.push(row);
                }
            }
        }
    }

    /// One item of a loop: its single step named after it, or its steps.
    fn item(&mut self, n: &Node, l: &Loop, k: u64, inner: &str, subst: &[(char, u64)], last: bool) {
        let mut s = subst.to_vec();
        s.push((l.letter, k));
        // Left by `continue` or `break`: done, with the steps it played.
        let cut = self
            .v
            .cut
            .contains(&(Self::concrete(&n.addr, subst), l.def, k));
        if n.children.len() == 1 && !cut {
            let c = &n.children[0];
            let shown = format!("{}[{k}]", c.name);
            self.node(c, inner, last, &s, &shown);
            return;
        }
        let state = self.item_state(n, subst, l, k);
        let mut row = Line::default();
        row.push(
            format!("{inner}{}", if last { "└─ " } else { "├─ " }),
            C::Dim,
        );
        let st = St {
            status: state,
            ..Default::default()
        };
        let (icon, c) = self.icon(&st);
        row.push(icon, c);
        row.push(
            format!(
                " {}",
                if l.repeat {
                    format!("round {}", k + 1)
                } else {
                    format!("item [{k}]")
                }
            ),
            C::Plain,
        );
        if cut {
            row.push(" · left early", C::Dim);
        }
        self.lines.push(row);
        let deeper = format!("{inner}{}", if last { "   " } else { "│  " });
        let kids: Vec<&Node> = n
            .children
            .iter()
            .filter(|c| !cut || self.v.st(&Self::concrete(&c.addr, &s)).status != Status::Pending)
            .collect();
        for (i, c) in kids.iter().enumerate() {
            let shown = c.name.clone();
            self.node(c, &deeper, i + 1 == kids.len(), &s, &shown);
        }
    }

    /// A step opened with ⏎: what it was asked, by whom, what it did, what
    /// it cost, and with `e`, what its agent is sent, word for word.
    fn detail(&mut self, n: &Node, st: &St, inner: &str) {
        let lead = format!("{inner}   ");
        let w = self.width.saturating_sub(lead.chars().count() + 12).max(30);
        let put = |me: &mut Self, key: &str, parts: Vec<(String, C)>| {
            let mut l = Line::default();
            l.push(lead.clone(), C::Dim);
            l.push("┊ ", C::Blue);
            l.push(format!("{key:<7}"), C::Dim);
            for (t, c) in parts {
                l.push(t, c);
            }
            me.lines.push(l);
        };
        if n.kind != Kind::Task {
            let mut what = vec![];
            if let Some(l) = &n.label {
                what.push(l.clone());
            }
            what.push(format!("{} step(s) under it", count_steps(n)));
            put(self, "what", vec![(what.join(" · "), C::Plain)]);
            if let (Some(a), e) = (st.started, st.ended) {
                put(
                    self,
                    "time",
                    vec![(dur(e.unwrap_or(self.now).saturating_sub(a)), C::Plain)],
                );
            }
            put(self, "", vec![("esc closes".into(), C::Dim)]);
            return;
        }
        if st.status == Status::Pending {
            put(
                self,
                "",
                vec![(
                    "not begun: what it is sent is known once it begins".into(),
                    C::Dim,
                )],
            );
            return;
        }
        for (i, g) in wrap(&st.goal, w).into_iter().take(4).enumerate() {
            put(self, if i == 0 { "goal" } else { "" }, vec![(g, C::Plain)]);
        }
        let mut who = vec![st.agent.clone().unwrap_or_default()];
        if !st.model.is_empty() {
            who.push(st.model.clone());
        }
        who.push(format!("try {} · turn {}", st.attempt.max(1), st.turns));
        who.push(if st.allowed.is_empty() {
            "no tools".into()
        } else {
            format!("tools: {}", st.allowed.join(", "))
        });
        put(self, "agent", vec![(who.join(" · "), C::Plain)]);
        for (i, (src, ok, why)) in st.checks.iter().enumerate() {
            let mut parts = vec![
                (
                    if *ok { "✓ " } else { "✗ " }.to_string(),
                    if *ok { C::Green } else { C::Red },
                ),
                (src.clone(), if *ok { C::Plain } else { C::Red }),
            ];
            if !why.is_empty() {
                parts.push((format!("  {}", one_line(why)), C::Dim));
            }
            put(self, if i == 0 { "ensure" } else { "" }, parts);
        }
        if st.checks.is_empty() && n.ensures > 0 {
            put(
                self,
                "ensure",
                vec![(
                    format!("{} check(s), measured when it hands in", n.ensures),
                    C::Dim,
                )],
            );
        }
        for (i, (call, ok)) in st.calls.iter().enumerate() {
            let (mark, c) = match ok {
                Some(true) => ("✓ ", C::Green),
                Some(false) => ("✗ ", C::Red),
                None => ("… ", C::Blue),
            };
            put(
                self,
                if i == 0 { "tools" } else { "" },
                vec![(mark.into(), c), (call.clone(), C::Plain)],
            );
        }
        if let Some(words) = &st.words {
            for (i, l) in wrap(words, w).into_iter().take(3).enumerate() {
                put(self, if i == 0 { "said" } else { "" }, vec![(l, C::Plain)]);
            }
        }
        let mut cost = format!(
            "{} turn(s) · {} tokens in · {} out",
            st.turns, st.tokens.0, st.tokens.1
        );
        if let Some(a) = st.started {
            cost.push_str(&format!(
                " · {}",
                dur(st.ended.unwrap_or(self.now).saturating_sub(a))
            ));
        }
        put(self, "cost", vec![(cost, C::Dim)]);
        if self.v.explain {
            put(
                self,
                "",
                vec![(
                    "── its system prompt and goal, as the task gives them ──".into(),
                    C::Blue,
                )],
            );
            let mut sent = vec![];
            if !st.system.trim().is_empty() {
                sent.extend(st.system.lines().map(String::from));
                sent.push(String::new());
            }
            sent.extend(st.goal.lines().map(String::from));
            let wrapped: Vec<String> = sent
                .iter()
                .flat_map(|l| {
                    let w = wrap(l, w);
                    if w.is_empty() {
                        vec![String::new()]
                    } else {
                        w
                    }
                })
                .collect();
            let more = wrapped.len().saturating_sub(24);
            for l in wrapped.into_iter().take(24) {
                put(self, "", vec![(l, C::Plain)]);
            }
            if more > 0 {
                put(self, "", vec![(format!("… {more} more line(s)"), C::Dim)]);
            }
            put(self, "", vec![("leash explain shows the whole message the agent is sent · e hides this · esc closes".into(), C::Dim)]);
        } else {
            put(
                self,
                "",
                vec![("e: its system prompt and goal · esc closes".into(), C::Dim)],
            );
        }
    }

    /// A question for a person, open in the tree where it was asked.
    fn ask_box(&mut self, q: &Value, inner: &str, _st: &St) {
        let w = (self.width.saturating_sub(inner.chars().count() + 6)).clamp(40, 96);
        let lead = format!("{inner}   ");
        let bar = |l: &mut Line| {
            l.push(lead.clone(), C::Dim);
            l.push("│ ", C::Violet);
        };
        let mut top = Line::default();
        top.push(lead.clone(), C::Dim);
        top.push(format!("┌{}", "─".repeat(w)), C::Violet);
        self.lines.push(top);
        let mut msg = Line::default();
        bar(&mut msg);
        msg.push(one_line(q["message"].as_str().unwrap_or("")), C::Bold);
        self.lines.push(msg);
        let ctx = &q["context"];
        for (lead, why) in [
            ("last refusal: ", "last_error"),
            ("not taken: ", "not_taken"),
        ] {
            if let Some(e) = ctx[why].as_str() {
                let mut l = Line::default();
                bar(&mut l);
                l.push(lead, C::Dim);
                l.push(one_line(e), C::Red);
                self.lines.push(l);
            }
        }
        for m in ctx["must"].as_array().into_iter().flatten() {
            let mut l = Line::default();
            bar(&mut l);
            l.push(one_line(m.as_str().unwrap_or("")), C::Dim);
            self.lines.push(l);
        }
        // What the person is shown: a list item by item, else the value.
        let of = Some(crate::people::looked_at(ctx)).filter(|v| !v.is_null());
        let shown = of.or_else(|| ctx.get("value"));
        if let Some(v) = shown {
            match v {
                Value::Array(items) => {
                    for (i, it) in items.iter().take(4).enumerate() {
                        let mut l = Line::default();
                        bar(&mut l);
                        l.push(if i == 0 { "▸ " } else { "  " }, C::Violet);
                        l.push(short(it, w.saturating_sub(4)), C::Plain);
                        self.lines.push(l);
                    }
                    if items.len() > 4 {
                        let mut l = Line::default();
                        bar(&mut l);
                        l.push(format!("  + {} more", items.len() - 4), C::Dim);
                        self.lines.push(l);
                    }
                }
                Value::Null => {}
                // A text is there to be read, whole if it can be.
                Value::String(t) => {
                    let wide = w.saturating_sub(2);
                    let lines: Vec<String> = (t.lines())
                        .flat_map(|x| match x.trim() {
                            "" => vec![String::new()],
                            _ => wrap(x, wide),
                        })
                        .collect();
                    let more = lines.len().saturating_sub(SHOWN_LINES);
                    for line in lines.into_iter().take(SHOWN_LINES) {
                        let mut l = Line::default();
                        bar(&mut l);
                        l.push(line, C::Plain);
                        self.lines.push(l);
                    }
                    if more > 0 {
                        let mut l = Line::default();
                        bar(&mut l);
                        l.push(
                            format!("+ {more} more line(s): `leash pending` prints them"),
                            C::Dim,
                        );
                        self.lines.push(l);
                    }
                }
                other => {
                    let mut l = Line::default();
                    bar(&mut l);
                    l.push(short(other, w.saturating_sub(2)), C::Plain);
                    self.lines.push(l);
                }
            }
        }
        if let Some(v) = crate::people::starts_as(ctx) {
            let mut l = Line::default();
            bar(&mut l);
            l.push("starts as: ", C::Dim);
            l.push(short(v, w.saturating_sub(13)), C::Plain);
            self.lines.push(l);
        }
        let mut blank = Line::default();
        bar(&mut blank);
        self.lines.push(blank);
        let mut choices = Line::default();
        bar(&mut choices);
        let all: Vec<&Value> = q["choices"].as_array().into_iter().flatten().collect();
        for (i, c) in all.iter().enumerate() {
            let c = c.as_str().unwrap_or("");
            // Nothing to pick: it is answered in place.
            if all.len() == 1 && c == "provide" {
                break;
            }
            let key = c.chars().next().unwrap_or(' ');
            choices.push(
                format!(" {key} "),
                if i == 0 { C::VioletBold } else { C::Bold },
            );
            choices.push(format!(" {c}   "), C::Plain);
        }
        choices.push(format!(" who may answer: {}", strs(&q["roles"])), C::Dim);
        self.lines.push(choices);
        let mut bottom = Line::default();
        bottom.push(lead.clone(), C::Dim);
        let id = q["id"].as_str().unwrap_or("");
        bottom.push(
            format!(
                "└{} {id} ─",
                "─".repeat(w.saturating_sub(id.chars().count() + 3))
            ),
            C::Violet,
        );
        self.lines.push(bottom);
    }
}

/// How much of what a model is writing is shown under its step.
const WRITING_LINES: usize = 8;

/// How many lines of a text put to a person are shown in the question.
const SHOWN_LINES: usize = 24;

/// A text cut into lines of at most `w` characters, at spaces.
fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let n = cur.chars().count();
        if n > 0 && n + 1 + word.chars().count() > w {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn count_steps(n: &Node) -> usize {
    n.children.iter().map(|c| 1 + count_steps(c)).sum()
}

/// `0, 1, 2, 4` → `0–2, 4`.
fn ranges(ks: &[u64]) -> String {
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < ks.len() {
        let mut j = i;
        while j + 1 < ks.len() && ks[j + 1] == ks[j] + 1 {
            j += 1;
        }
        out.push(if j > i + 1 {
            format!("{}–{}", ks[i], ks[j])
        } else if j == i + 1 {
            format!("{}, {}", ks[i], ks[j])
        } else {
            ks[i].to_string()
        });
        i = j + 1;
    }
    out.join(", ")
}

impl View {
    /// The whole picture at this instant: a header, the tree, a status line.
    pub fn frame(&self, width: usize, tick: usize, live: bool) -> Vec<Line> {
        let now = now_ms();
        // With a keyboard, a margin for the mark of the step picked.
        let width = if self.keys {
            width.saturating_sub(2)
        } else {
            width
        };
        let mut d = Draw {
            v: self,
            now,
            tick,
            lines: vec![],
            width,
            live,
        };
        // The header: the run, its budget, its time.
        let root_st = self.st("1");
        let mut h = Line::default();
        let (icon, ic) = match (&self.outcome, self.cancelled) {
            (Some(Ok(_)), _) => ("✓", C::Green),
            (Some(Err(_)), _) => ("✗", C::Red),
            (_, true) => ("■", C::Dim),
            _ if root_st.status == Status::Waiting || !self.waiting().is_empty() => {
                ("⏸", C::Violet)
            }
            _ => ("◆", C::Violet),
        };
        h.push(icon, ic);
        h.push(format!(" {}", self.workflow), C::Bold);
        match (&self.outcome, self.cancelled) {
            (Some(Ok(_)), _) => {
                h.push("  succeeded", C::Green);
            }
            (Some(Err(_)), _) => {
                h.push("  failed", C::Red);
            }
            (_, true) => {
                h.push("  cancelled", C::Dim);
            }
            _ => {
                if let Some(l) = &self.label {
                    h.push(format!("  {l}"), C::Dim);
                }
            }
        }
        let elapsed = self
            .started
            .map(|s| root_st.ended.unwrap_or(now).saturating_sub(s))
            .unwrap_or(0);
        let mut right = Line::default();
        right.push("credits ", C::Dim);
        let warn = self
            .credits_max
            .is_some_and(|m| m > 0 && self.credits * 100 / m >= 80);
        right.push(
            self.credits.to_string(),
            if warn { C::Amber } else { C::Plain },
        );
        if let Some(m) = self.credits_max {
            right.push(format!("/{m}"), C::Dim);
            if warn {
                right.push(format!("  ▲ {}%", self.credits * 100 / m.max(1)), C::Amber);
            }
        }
        right.push(" · ", C::Dim);
        right.push(dur(elapsed), C::Plain);
        if let Some(t) = &self.time_max {
            right.push(format!("/{t}"), C::Dim);
        }
        if let Some((most, currency)) = &self.cost_max {
            let warn = self.micros as i128 * 100 / (*most).max(1) as i128 >= 80;
            right.push(" · ", C::Dim);
            right.push(
                crate::spending::written(self.micros),
                if warn { C::Amber } else { C::Plain },
            );
            right.push(
                format!("/{} {currency}", crate::spending::written(*most)),
                C::Dim,
            );
        }
        let col = width.saturating_sub(right.width() + 1).max(h.width() + 2);
        h.pad_to(col);
        h.0.extend(right.0);
        d.lines.push(h);
        // The steps.
        let kids = &self.root.children;
        if let Some(l) = &self.root.looped {
            d.items_of(&self.root, "1", l, "", &[]);
        } else {
            for (i, c) in kids.iter().enumerate() {
                let shown = c.name.clone();
                d.node(c, "", i + 1 == kids.len(), &[], &shown);
            }
        }
        // What the hooks did.
        for (ok, what) in &self.hooks {
            let mut l = Line::default();
            l.push("   hook  ", C::Dim);
            l.push(
                if *ok { "✓ " } else { "✗ " },
                if *ok { C::Green } else { C::Red },
            );
            l.push(what.clone(), C::Dim);
            d.lines.push(l);
        }
        if live {
            d.lines.push(Line::default());
            let mut l = Line::default();
            l.push("─".repeat(width.min(112)), C::Dim);
            d.lines.push(l);
            d.lines.push(self.status_line(tick));
            if self.keys {
                let mut l = Line::default();
                let soon = |at| now.saturating_sub(at) < 5_000;
                match self.leaving.is_some_and(soon) {
                    true => l.push(
                        "esc again stops the run for good: it winds up, and does not go on",
                        C::Amber,
                    ),
                    false => l.push(
                        "↑↓ pick a step · ⏎ open it · e its prompt and goal · esc close, or stop the run",
                        C::Dim,
                    ),
                };
                d.lines.push(l);
            }
        }
        if self.keys {
            for l in &mut d.lines {
                let picked = l.1.is_some() && l.1 == self.selected;
                l.0.insert(0, (if picked { "❯ " } else { "  " }.into(), C::Blue));
            }
        }
        d.lines
    }

    fn status_line(&self, tick: usize) -> Line {
        let (mut running, mut retrying, mut done) = (0, 0, 0);
        for st in self.steps.values() {
            match st.status {
                Status::Running if st.attempt > 1 => retrying += 1,
                Status::Running if st.attempt > 0 => running += 1,
                Status::Done if st.attempt > 0 => done += 1,
                _ => {}
            }
        }
        let asks = self.waiting().len();
        let mut l = Line::default();
        if asks > 0 && running + retrying == 0 {
            l.push(format!("⏸ waiting for a person ({asks})"), C::Violet);
        } else {
            l.push(SPIN[tick % SPIN.len()], C::Blue);
            let mut first = true;
            if running > 0 || retrying == 0 {
                l.push(format!(" {running} running"), C::Bold);
                first = false;
            }
            if retrying > 0 {
                l.push(if first { " " } else { " · " }, C::Dim);
                l.push(format!("{retrying} tried again"), C::Amber);
            }
            if asks > 0 {
                l.push(" · ", C::Dim);
                l.push(format!("{asks} waiting for a person"), C::Violet);
            }
        }
        l.push(format!(" · {done} task(s) done"), C::Dim);
        if !self.tools.is_empty() {
            l.push(" · tools ", C::Dim);
            let t: Vec<String> = self.tools.iter().map(|(k, n)| format!("{k}×{n}")).collect();
            l.push(t.join(" "), C::Plain);
        }
        l.push("   ctrl-c stops", C::Dim);
        if self.journal.is_some() {
            l.push(": the journal keeps the run", C::Dim);
        }
        l
    }
}

// ---- the screen ----

/// The terminal's size, asked of the terminal itself.
pub fn term_size() -> (usize, usize) {
    let from_env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse().ok());
    let asked = std::fs::File::open("/dev/tty").ok().and_then(|tty| {
        let out = std::process::Command::new("stty")
            .arg("size")
            .stdin(tty)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let t = String::from_utf8_lossy(&out.stdout).to_string();
        let mut it = t.split_whitespace();
        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    });
    let (rows, cols) = asked.unwrap_or((
        from_env("LINES").unwrap_or(40),
        from_env("COLUMNS").unwrap_or(120),
    ));
    (rows.max(10), cols.max(40))
}

/// Draws the view in place, again and again, until told to stop.
pub struct Screen {
    view: Arc<Mutex<View>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    drawn: Arc<Mutex<usize>>,
}

/// Draws the view once, over what was drawn before (`drawn` lines).
pub fn draw(view: &Mutex<View>, drawn: &Mutex<usize>, tick: usize, live: bool) {
    let (rows, cols) = term_size();
    let mut v = view.lock().unwrap_or_else(|e| e.into_inner());
    let said = std::mem::take(&mut v.said);
    let mut lines = v.frame(cols.saturating_sub(1), tick, live);
    v.rows = lines.iter().filter_map(|l| l.1.clone()).collect();
    let picked = v
        .selected
        .as_ref()
        .and_then(|s| lines.iter().position(|l| l.1.as_ref() == Some(s)));
    let foot = if v.keys { 4 } else { 3 };
    drop(v);
    // Taller than the screen: the middle is left out, never the header or
    // the status line, so the cursor can always climb back to the top. A
    // step picked stays in sight.
    let room = rows.saturating_sub(2);
    if let (true, Some(p)) = (live && lines.len() > room && room > 8, picked) {
        let body = lines.len() - 1 - foot;
        let size = room - 1 - foot - 2;
        let start = (p.saturating_sub(1))
            .saturating_sub(size / 2)
            .min(body - size);
        let mut kept = vec![lines[0].clone()];
        let mut above = Line::default();
        above.push(format!("   ↑ {start} line(s) above"), C::Dim);
        kept.push(above);
        kept.extend(lines[1 + start..1 + start + size].iter().cloned());
        let mut below = Line::default();
        below.push(
            format!("   ↓ {} line(s) below", body - start - size),
            C::Dim,
        );
        kept.push(below);
        kept.extend(lines[lines.len() - foot..].iter().cloned());
        lines = kept;
    } else if live && lines.len() > room && room > 6 {
        let cut = lines.len() - room + 1;
        let keep_end = foot;
        let at = lines.len() - keep_end - cut;
        let mut gap = Line::default();
        gap.push(
            format!("   … {cut} line(s) left out: a taller window shows them"),
            C::Dim,
        );
        lines.splice(at..at + cut, [gap]);
    }
    // A model being fetched is shown as a bar right under the header: it
    // can take minutes, and nothing else on the screen moves meanwhile.
    if live {
        if let Some(f) = crate::hub::fetching() {
            let mut head = Line::default();
            head.push(format!("   ⇣ fetching the model {}, once", f.what), C::Dim);
            let mut bar = Line::default();
            bar.push(
                format!("     {}", crate::hub::fetch_bar(&f, cols.saturating_sub(8))),
                C::Dim,
            );
            let at = 1.min(lines.len());
            lines.splice(at..at, [head, bar]);
        }
        if let Some((what, since)) = crate::hub::busy() {
            let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][tick % 10];
            let t = since.elapsed().as_secs();
            let mut l = Line::default();
            l.push(
                format!("   {spin} {what} · {} min {:02} s", t / 60, t % 60),
                C::Dim,
            );
            let at = 1.min(lines.len());
            lines.splice(at..at, [l]);
        }
    }
    let mut out = String::new();
    let mut n = drawn.lock().unwrap_or_else(|e| e.into_inner());
    if *n > 0 {
        out.push_str(&format!("\x1b[{}F", *n));
    }
    out.push_str("\x1b[J");
    for s in said {
        out.push_str(&s);
        out.push('\n');
    }
    for l in &lines {
        out.push_str(&l.text(cols.saturating_sub(1), true));
        out.push('\n');
    }
    *n = lines.len();
    let mut so = std::io::stdout().lock();
    let _ = so.write_all(out.as_bytes());
    let _ = so.flush();
}

impl Screen {
    pub fn start(view: Arc<Mutex<View>>) -> Screen {
        let stop = Arc::new(AtomicBool::new(false));
        let drawn = Arc::new(Mutex::new(0usize));
        let (v, s, dr) = (view.clone(), stop.clone(), drawn.clone());
        crate::hub::SCREEN_SHOWS_FETCH.store(true, Ordering::Relaxed);
        let thread = std::thread::spawn(move || {
            let mut tick = 0;
            while !s.load(Ordering::Relaxed) {
                draw(&v, &dr, tick, true);
                tick += 1;
                std::thread::sleep(Duration::from_millis(90));
            }
        });
        Screen {
            view,
            stop,
            thread: Some(thread),
            drawn,
        }
    }

    /// Stops drawing, and leaves the last picture, still, on the screen.
    pub fn finish(mut self) {
        crate::hub::SCREEN_SHOWS_FETCH.store(false, Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        draw(&self.view, &self.drawn, 0, false);
    }
}

/// The view as plain text, as a person with a keyboard sees it: the steps
/// it shows are those ↑↓ then move through.
pub fn show(view: &mut View, width: usize) -> String {
    let lines = view.frame(width, 0, false);
    view.rows = lines.iter().filter_map(|l| l.1.clone()).collect();
    lines
        .iter()
        .map(|l| l.text(width, false))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The view as plain text, once: for a journal read after the fact.
pub fn render(view: &View, width: usize, colour: bool) -> String {
    view.frame(width, 0, false)
        .iter()
        .map(|l| l.text(width, colour))
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- the keyboard ----

/// A key, as the view and the questions read it.
#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Up,
    Down,
    Enter,
    Esc,
    Backspace,
    CtrlC,
    Char(char),
}

fn stty(args: &[&str]) -> Option<String> {
    let tty = std::fs::File::open("/dev/tty").ok()?;
    let out = std::process::Command::new("stty")
        .args(args)
        .stdin(tty)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Reads keys one at a time, as they are pressed. While nobody is being
/// asked, they move through the tree; while a question is put, they go to
/// whoever asks it. The terminal is given back as it was, however this ends.
pub struct Keyboard {
    saved: String,
    asking: Arc<AtomicBool>,
    pub keys: std::sync::mpsc::Receiver<Key>,
}

impl Keyboard {
    /// `None` where there is no terminal to read keys from. `on_stop` is
    /// what ctrl-c prints once the terminal is given back, before leaving.
    /// `on_cancel`: Esc, pressed twice with nothing open, stops the run.
    pub fn start(
        view: Arc<Mutex<View>>,
        on_stop: String,
        on_cancel: Box<dyn Fn() -> Result<(), String> + Send>,
    ) -> Option<Keyboard> {
        let saved = stty(&["-g"])?;
        stty(&["-icanon", "-echo", "-isig", "min", "1", "time", "0"])?;
        let asking = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (asks, restore, seen) = (asking.clone(), saved.clone(), view.clone());
        std::thread::spawn(move || {
            use std::io::Read;
            let Ok(mut tty) = std::fs::File::open("/dev/tty") else {
                return;
            };
            let mut buf = [0u8; 64];
            let mut held: Vec<u8> = vec![];
            loop {
                match tty.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => held.extend(&buf[..n]),
                };
                // A letter of several bytes may be cut where the read ends.
                let whole = match std::str::from_utf8(&held) {
                    Err(e) if e.error_len().is_none() => e.valid_up_to(),
                    _ => held.len(),
                };
                let now: Vec<u8> = held.drain(..whole).collect();
                for k in keys_of(&now) {
                    if k == Key::CtrlC {
                        stty(&[&restore]);
                        // Below what is on screen, never over it.
                        println!("\n{on_stop}");
                        std::process::exit(130);
                    }
                    if asks.load(Ordering::Relaxed) {
                        if tx.send(k).is_err() {
                            return;
                        }
                    } else {
                        let see = || seen.lock().unwrap_or_else(|e| e.into_inner());
                        let leaves = see().leaves(&k);
                        if leaves {
                            let said = match on_cancel() {
                                Ok(()) => "told to stop".to_string(),
                                Err(m) => format!("not stopped: {m}"),
                            };
                            see().said.push(said);
                        } else {
                            see().key(&k);
                        }
                    }
                }
            }
        });
        view.lock().unwrap_or_else(|e| e.into_inner()).keys = true;
        Some(Keyboard {
            saved,
            asking,
            keys: rx,
        })
    }

    /// From now on, keys go to a question, until `asking(false)`.
    pub fn asking(&self, on: bool) {
        while self.keys.try_recv().is_ok() {}
        self.asking.store(on, Ordering::Relaxed);
    }

    pub fn next(&self) -> Option<Key> {
        self.keys.recv().ok()
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        stty(&[&self.saved]);
    }
}

/// The keys in what the terminal sent: an arrow comes as three bytes.
fn keys_of(bytes: &[u8]) -> Vec<Key> {
    let mut out = vec![];
    let text = String::from_utf8_lossy(bytes);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        out.push(match c {
            '\x1b' => match (it.peek().copied(), it.clone().nth(1)) {
                (Some('[') | Some('O'), Some(d)) => {
                    it.next();
                    it.next();
                    match d {
                        'A' => Key::Up,
                        'B' => Key::Down,
                        _ => continue,
                    }
                }
                _ => Key::Esc,
            },
            '\r' | '\n' => Key::Enter,
            '\x7f' | '\x08' => Key::Backspace,
            '\x03' => Key::CtrlC,
            c => Key::Char(c),
        });
    }
    out
}
