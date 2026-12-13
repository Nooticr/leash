//! What `spina run` shows in a terminal: the whole plan as a tree, drawn
//! before anything is played and kept up to date as the run goes. Every
//! step is on it from the start, so whoever watches sees what is done, what
//! is under way, what was refused and asked again, and what is still to
//! come. A question for a person opens in the tree, where it was asked.
//!
//! The view reads the run's events and nothing else: it can be built from a
//! journal written by another process as well as from a live run.

use crate::ast::{File, Step, Workflow};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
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
            children: vec![],
        }
    }
}

fn workflow_node(f: &File, w: &Workflow, addr: String, depth: usize) -> Node {
    let mut n = Node::new(addr.clone(), &w.name, Kind::Workflow);
    n.label = w.body.label.clone();
    // A workflow run by `run` from itself is not unfolded twice.
    if depth < 12 {
        n.children = steps(f, &w.body.steps, &addr, "", depth + 1);
    }
    // `prepare { for lead in leads parallel 5 { ... } }`: the loop is the
    // workflow's whole work, so its progress goes on the workflow's line.
    if n.children.len() == 1 && n.children[0].is_loop.is_some() {
        let l = n.children.remove(0);
        n.looped = l.is_loop;
        n.children = l.children;
    }
    n
}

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
                    &format!("ask {}", a.role),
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
            Step::Parallel(list, _) | Step::Seq(list) => {
                out.extend(steps(f, list, addr, idx, depth))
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
                    parallel: l.parallel,
                    what: format!("for each {}", l.var),
                    repeat: false,
                });
                n.children = steps(f, &l.steps, addr, &format!("{idx}[{c}]"), depth);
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

#[derive(Debug, Clone, Default)]
struct St {
    status: Status,
    attempt: u64,
    started: Option<u64>,
    ended: Option<u64>,
    /// Why the last attempt was refused, while the task is tried again.
    refused: Option<String>,
    failed: Option<String>,
    turns: u64,
    agent: Option<String>,
    tool: Option<String>,
    ensures_passed: usize,
    ask: Option<Value>,
    answered: Option<String>,
}

/// Everything the view knows: the plan, and each step's state.
pub struct View {
    root: Node,
    workflow: String,
    label: Option<String>,
    credits_max: Option<i64>,
    time_max: Option<String>,
    pub journal: Option<String>,
    steps: HashMap<String, St>,
    /// `(address of the workflow, loop def)` → how many items, how many at once.
    loops: HashMap<(String, u32), (u64, Option<u64>)>,
    rounds: HashMap<(String, u32), u64>,
    started: Option<u64>,
    credits: i64,
    tools: BTreeMap<String, u64>,
    /// What the hooks did: `on finalize`, `on error`, `notify`.
    hooks: Vec<(bool, String)>,
    /// Lines the program said, not yet printed above the tree.
    said: Vec<String>,
    pub outcome: Option<Result<Value, String>>,
    cancelled: bool,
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
            journal: None,
            steps: HashMap::new(),
            loops: HashMap::new(),
            rounds: HashMap::new(),
            started: None,
            credits: 0,
            tools: BTreeMap::new(),
            hooks: vec![],
            said: vec![],
            outcome: None,
            cancelled: false,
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
            "workflow.done" | "call.done" | "wait.done" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Done;
                st.ended = Some(ts);
            }
            "wait.started" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Running;
                st.started.get_or_insert(ts);
            }
            "workflow.failed" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Failed;
                st.ended = Some(ts);
                st.failed = Some(s(&d["reason"]));
            }
            "workflow.cancelled" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Cancelled;
                st.ended = Some(ts);
            }
            "task.started" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Running;
                st.started.get_or_insert(ts);
                st.attempt = d["attempt"].as_u64().unwrap_or(1);
                st.agent = d["agent"].as_str().map(String::from);
                st.turns = 0;
                st.tool = None;
                st.ask = None;
            }
            "task.attempt_failed" => {
                let st = self.steps.entry(addr).or_default();
                st.refused = Some(s(&d["reason"]));
            }
            "task.attempt_interrupted" => {}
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
            "agent.turn" => {
                self.credits += 1;
                let st = self.steps.entry(addr).or_default();
                st.turns += 1;
            }
            "tool.called" => {
                let tool = s(&d["tool"]);
                *self.tools.entry(tool.clone()).or_default() += 1;
                self.steps.entry(addr).or_default().tool = Some(tool);
            }
            "ensure.passed" => self.steps.entry(addr).or_default().ensures_passed += 1,
            "ask.waiting" => {
                let st = self.steps.entry(addr).or_default();
                st.status = Status::Waiting;
                st.started.get_or_insert(ts);
                st.ask = Some(d.clone());
            }
            "ask.answered" => {
                let st = self.steps.entry(addr).or_default();
                let (answer, by) = (s(&d["answer"]), s(&d["by"]));
                st.answered = Some(format!("{by} said {answer}"));
                st.ask = None;
                if st.status == Status::Waiting {
                    // A question of its own (`ask owner -> ok`) ends with
                    // its answer; a task asked about goes on as answered.
                    st.status = if answer == "reject" {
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
            "loop.expanded" => {
                let def = d["def"].as_u64().unwrap_or(0) as u32;
                self.loops.insert(
                    (addr, def),
                    (d["count"].as_u64().unwrap_or(0), d["parallel"].as_u64()),
                );
            }
            "repeat.round" => {
                let def = d["def"].as_u64().unwrap_or(0) as u32;
                let r = self.rounds.entry((addr, def)).or_default();
                *r = (*r).max(d["round"].as_u64().unwrap_or(0));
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
            "said" => self.said.push(s(&d["text"])),
            _ => {}
        }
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
pub struct Line(Vec<(String, C)>);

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

fn dur(ms: u64) -> String {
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
        if let Some(q) = &st.ask {
            self.ask_box(q, &inner, &st);
        }
        // Its steps. A finished workflow folds away: its line says enough.
        let folded = n.kind == Kind::Workflow && st.status == Status::Done && !subst.is_empty();
        if folded {
            return;
        }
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
                Status::Done => {
                    if any == Status::Pending {
                        any = Status::Running
                    }
                }
                _ => {}
            }
            if st.status != Status::Done {
                all_done = false;
            }
        }
        if all_done {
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
        let (count, _) = self.items(wf_addr, l);
        if count == 0 {
            // Not begun: the steps of one item, as the plan has them.
            let kids = &n.children;
            for (i, c) in kids.iter().enumerate() {
                let shown = format!("{}", c.name);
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
                    let slot = if l.parallel.unwrap_or(1) > 1 {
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
        if n.children.len() == 1 {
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
        self.lines.push(row);
        let deeper = format!("{inner}{}", if last { "   " } else { "│  " });
        let kids = &n.children;
        for (i, c) in kids.iter().enumerate() {
            let shown = c.name.clone();
            self.node(c, &deeper, i + 1 == kids.len(), &s, &shown);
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
        if let Some(e) = ctx["last_error"].as_str() {
            let mut l = Line::default();
            bar(&mut l);
            l.push("last refusal: ", C::Dim);
            l.push(one_line(e), C::Red);
            self.lines.push(l);
        }
        // What the person is shown: a list item by item, else the value.
        let shown = ctx.get("show").or_else(|| ctx.get("value"));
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
                other => {
                    let mut l = Line::default();
                    bar(&mut l);
                    l.push(short(other, w.saturating_sub(2)), C::Plain);
                    self.lines.push(l);
                }
            }
        }
        let mut blank = Line::default();
        bar(&mut blank);
        self.lines.push(blank);
        let mut choices = Line::default();
        bar(&mut choices);
        for (i, c) in q["choices"].as_array().into_iter().flatten().enumerate() {
            let c = c.as_str().unwrap_or("");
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
            l.push(format!(" {running} running"), C::Bold);
            if retrying > 0 {
                l.push(" · ", C::Dim);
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

fn draw(view: &Mutex<View>, drawn: &Mutex<usize>, tick: usize, live: bool) {
    let (rows, cols) = term_size();
    let mut v = view.lock().unwrap_or_else(|e| e.into_inner());
    let said = std::mem::take(&mut v.said);
    let mut lines = v.frame(cols.saturating_sub(1), tick, live);
    drop(v);
    // Taller than the screen: the middle is left out, never the header or
    // the status line, so the cursor can always climb back to the top.
    let room = rows.saturating_sub(2);
    if live && lines.len() > room && room > 6 {
        let cut = lines.len() - room + 1;
        let keep_end = 3;
        let at = lines.len() - keep_end - cut;
        let mut gap = Line::default();
        gap.push(
            format!("   … {cut} line(s) left out: a taller window shows them"),
            C::Dim,
        );
        lines.splice(at..at + cut, [gap]);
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
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        draw(&self.view, &self.drawn, 0, false);
    }
}

/// The view as plain text, once: for a journal read after the fact.
pub fn render(view: &View, width: usize, colour: bool) -> String {
    view.frame(width, 0, false)
        .iter()
        .map(|l| l.text(width, colour))
        .collect::<Vec<_>>()
        .join("\n")
}
