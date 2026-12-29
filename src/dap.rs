//! `leash dap`: a step debugger for Leash programs, on stdin and stdout.
//!
//! The protocol is the Debug Adapter Protocol, the one VS Code and other
//! editors speak to debuggers: JSON messages, each behind a `Content-Length`
//! header, like the language server's.
//!
//! What it debugs is a run played by the real engine. A test (`test` in the
//! launch arguments) is played with its scripted answers and no model, as
//! `leash test` plays it; otherwise the workflow is run as `leash run` runs
//! it, with its real models, on a journal. The engine tells the debugger of
//! each step before and after it is played, and of each event it writes
//! (`runtime::Debugger`); the debugger holds the run's thread where it
//! should stop, and answers the editor from what it saw there.
//!
//! The run is one thread. Steps played side by side (`parallel`, `for ...
//! parallel`) are shown in it: one that reaches a stop while another is
//! stopped waits its turn. A run played again from its journal (after a
//! question is answered) walks past the steps it already played without
//! stopping at them.

use crate::ast::Expr;
use crate::runtime::{Debugger, Frame, Here};
use crate::{Outcome, Program, FILE_SPAN};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

fn read_message(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            if length.is_some() {
                break;
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let mut body = vec![0u8; length?];
    input.read_exact(&mut body).ok()?;
    Some(serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// Where the messages go: one at a time, each with its number.
struct Out {
    w: Mutex<(Box<dyn Write + Send>, i64)>,
}

impl Out {
    fn send(&self, mut message: Value) {
        let mut w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        w.1 += 1;
        message["seq"] = json!(w.1);
        let body = message.to_string();
        let _ = write!(w.0, "Content-Length: {}\r\n\r\n{body}", body.len());
        let _ = w.0.flush();
    }
    fn event(&self, event: &str, body: Value) {
        self.send(json!({"type": "event", "event": event, "body": body}));
    }
    fn respond(&self, req: &Value, body: Value) {
        self.send(
            json!({"type": "response", "request_seq": req["seq"], "success": true,
            "command": req["command"], "body": body}),
        );
    }
    fn refuse(&self, req: &Value, message: &str) {
        self.send(
            json!({"type": "response", "request_seq": req["seq"], "success": false,
            "command": req["command"], "message": message,
            "body": {"error": {"id": 1, "format": message, "showUser": true}}}),
        );
    }
    fn say(&self, text: &str) {
        self.event(
            "output",
            json!({"category": "console", "output": format!("{text}\n")}),
        );
    }
}

/// How the run goes on when it is let go.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Go {
    Continue,
    /// To the next step, whatever its depth.
    StepIn,
    /// To the next step at this depth or above it.
    Next(usize),
    /// To the next step above this depth.
    StepOut(usize),
    /// At the first step: `stopOnEntry`.
    Entry,
    /// At the next step: the editor asked to pause.
    Pause,
}

struct Breakpoint {
    id: i64,
    cond: Option<Expr>,
}

/// What the run was when it stopped, read by the editor's questions.
#[derive(Clone, Default)]
struct Stopped {
    frames: Vec<Frame>,
    globals: HashMap<String, Value>,
    scopes: Vec<HashMap<String, Value>>,
    agents: Vec<(String, Value)>,
    /// The failure it stopped on, when it did: its kind and what it said.
    exception: Option<(String, String)>,
}

impl Stopped {
    fn of(here: &Here<'_>) -> Stopped {
        Stopped {
            frames: here.frames.to_vec(),
            globals: here.globals.clone(),
            scopes: here.scopes.to_vec(),
            agents: here.agents.to_vec(),
            exception: None,
        }
    }
}

#[derive(Default)]
struct State {
    /// By line (its file times `FILE_SPAN`), and the lines set in each file.
    breakpoints: HashMap<usize, Breakpoint>,
    by_file: HashMap<usize, Vec<usize>>,
    next_id: i64,
    stop_on_ensure: bool,
    stop_on_task: bool,
    go: Option<Go>,
    stopped: Option<Stopped>,
    /// Set by the editor to let a stopped run go on.
    resumed: bool,
    /// The places played already: a run played again does not stop there.
    visited: HashSet<String>,
    /// The editor has gone: nothing stops any more.
    detached: bool,
    /// The values the editor can open, by number (from `FIRST_REF`).
    refs: Vec<Value>,
    /// Run mode: the journal, who runs it, and the questions it waits on.
    journal: Option<String>,
    role: String,
    waiting: Vec<Value>,
    /// Where the run stood when it asked.
    at_ask: Option<Stopped>,
}

const LOCALS: i64 = 1;
const RUN: i64 = 2;
const FIRST_REF: i64 = 1000;

/// What the editor asked to debug.
enum Mode {
    Test(String),
    Run {
        workflow: Option<String>,
        inputs: Value,
        role: Option<String>,
        journal: Option<String>,
    },
}

struct Session {
    st: Mutex<State>,
    cv: Condvar,
    out: Arc<Out>,
    program: Mutex<Option<Arc<Program>>>,
    /// The program's files, as full paths: the entry first.
    files: Mutex<Vec<PathBuf>>,
}

impl Session {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Holds the run here until the editor lets it go.
    fn hold(
        &self,
        mut st: std::sync::MutexGuard<'_, State>,
        stopped: Stopped,
        reason: &str,
        description: Option<String>,
        text: Option<String>,
        hit: Option<i64>,
    ) {
        st.stopped = Some(stopped);
        st.refs.clear();
        st.resumed = false;
        let mut body = json!({"reason": reason, "threadId": 1, "allThreadsStopped": true});
        if let Some(d) = description {
            body["description"] = json!(d);
        }
        if let Some(t) = text {
            body["text"] = json!(t);
        }
        if let Some(id) = hit {
            body["hitBreakpointIds"] = json!([id]);
        }
        self.out.event("stopped", body);
        while !st.resumed && !st.detached {
            st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.stopped = None;
        st.refs.clear();
        drop(st);
        self.cv.notify_all();
    }

    /// Waits while another thread of the run is stopped.
    fn turn(&self) -> std::sync::MutexGuard<'_, State> {
        let mut st = self.lock();
        while st.stopped.is_some() && !st.detached {
            st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st
    }
}

impl Debugger for Session {
    fn before_step(&self, here: &Here<'_>) {
        let mut st = self.turn();
        if st.detached {
            return;
        }
        let step = here
            .frames
            .last()
            .and_then(|f| f.step.clone())
            .unwrap_or_default();
        if !st.visited.insert(format!("{}|{step}", here.place())) {
            return;
        }
        let depth = here.frames.len();
        let line = here.line();
        let hit = st.breakpoints.get(&line).and_then(|b| {
            let holds = match &b.cond {
                None => true,
                Some(c) => matches!(here.eval(c), Ok(Value::Bool(true))),
            };
            holds.then_some(b.id)
        });
        let reason = match (hit, st.go) {
            (Some(_), _) => "breakpoint",
            (None, Some(Go::Entry)) => "entry",
            (None, Some(Go::Pause)) => "pause",
            (None, Some(Go::StepIn)) => "step",
            (None, Some(Go::Next(d))) if depth <= d => "step",
            (None, Some(Go::StepOut(d))) if depth < d => "step",
            _ => return,
        };
        self.hold(st, Stopped::of(here), reason, None, None, hit);
    }

    fn event(&self, here: &Here<'_>, ev: &Value) {
        self.out.say(&crate::journal::fmt_event(ev));
        let d = &ev["data"];
        let mut st = self.turn();
        if st.detached {
            return;
        }
        let failed = match ev["kind"].as_str() {
            Some("ask.waiting") => {
                st.at_ask = Some(Stopped::of(here));
                None
            }
            Some("ensure.failed") if st.stop_on_ensure => Some((
                "ensure failed",
                format!(
                    "ensure failed: {}{}",
                    d["ensure"].as_str().unwrap_or(""),
                    match d["why"].as_str() {
                        Some(w) if !w.is_empty() => format!(" ({w})"),
                        _ => String::new(),
                    }
                ),
            )),
            Some("task.attempt_failed") if st.stop_on_task => Some((
                "task failed",
                format!(
                    "attempt {} failed: {}",
                    d["attempt"],
                    d["reason"].as_str().unwrap_or("")
                ),
            )),
            _ => None,
        };
        if let Some((kind, text)) = failed {
            let mut stopped = Stopped::of(here);
            stopped.exception = Some((kind.to_string(), text.clone()));
            self.hold(
                st,
                stopped,
                "exception",
                Some(kind.into()),
                Some(text),
                None,
            );
        }
    }
}

/// A value as one line.
fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => {
            let mut s = format!("{s:?}");
            if s.chars().count() > 300 {
                s = s.chars().take(297).collect::<String>() + "...\"";
            }
            s
        }
        Value::Array(a) => format!("[{} item(s)]", a.len()),
        Value::Object(m) => match m.get("is").and_then(Value::as_str) {
            Some(tag) if m.len() == 1 => tag.to_string(),
            _ => crate::expr::short(v, 120),
        },
        other => other.to_string(),
    }
}

fn type_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "none",
        Value::Bool(_) => "Bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "Int",
        Value::Number(_) => "Number",
        Value::String(_) => "Text",
        Value::Array(_) => "List",
        Value::Object(_) => "Record",
    }
}

/// A value the editor can open is given a number.
fn variable(st: &mut State, name: &str, v: &Value) -> Value {
    let open = match v {
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        _ => false,
    };
    let reference = if open {
        st.refs.push(v.clone());
        FIRST_REF + st.refs.len() as i64 - 1
    } else {
        0
    };
    json!({"name": name, "value": shown(v), "type": type_of(v), "variablesReference": reference})
}

/// The step lines of each workflow, by the line of the workflow.
fn step_lines(steps: &[crate::ast::Step], out: &mut Vec<usize>) {
    use crate::ast::Step;
    for s in steps {
        match s {
            Step::Seq(_) => {}
            Step::Workflow(w) => {
                out.push(w.line);
                step_lines(&w.body.steps, out);
                continue;
            }
            other => out.push(other.line()),
        }
        for b in s.blocks() {
            step_lines(b, out);
        }
    }
}

/// The line a breakpoint at `line` of the file numbered `fi` stops at: the
/// step written there, or the next step after it in the same workflow.
fn resolve(program: &Program, fi: usize, line: usize) -> Result<usize, String> {
    let at = fi * FILE_SPAN + line;
    let wf = program
        .file
        .workflows
        .iter()
        .filter(|w| w.line / FILE_SPAN == fi && w.line <= at)
        .max_by_key(|w| w.line)
        .ok_or("no workflow here: a breakpoint stops at a step of a workflow")?;
    let mut lines = vec![];
    step_lines(&wf.body.steps, &mut lines);
    lines
        .into_iter()
        .filter(|l| *l >= at && *l / FILE_SPAN == fi)
        .min()
        .ok_or_else(|| {
            format!(
                "no step of `{}` at this line or after it: a breakpoint stops at a step",
                wf.name
            )
        })
}

fn source(files: &[PathBuf], line: usize) -> (Value, usize) {
    let file = files
        .get(line / FILE_SPAN)
        .or(files.first())
        .cloned()
        .unwrap_or_default();
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    (
        json!({"name": name, "path": file.to_string_lossy()}),
        line % FILE_SPAN,
    )
}

fn full(p: &Path) -> PathBuf {
    crate::real::path(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The debugger, until the editor goes.
pub fn serve() -> Result<(), String> {
    let crate::stdio::Messages { input, output } = crate::stdio::messages();
    let out = Arc::new(Out {
        w: Mutex::new((output, 0)),
    });
    let session = Arc::new(Session {
        st: Mutex::new(State::default()),
        cv: Condvar::new(),
        out: out.clone(),
        program: Mutex::new(None),
        files: Mutex::new(vec![]),
    });
    let mut mode: Option<Mode> = None;
    let mut input = std::io::BufReader::new(input);
    while let Some(req) = read_message(&mut input) {
        if req["type"] != "request" {
            continue;
        }
        let args = &req["arguments"];
        match req["command"].as_str().unwrap_or("") {
            "initialize" => out.respond(
                &req,
                json!({
                    "supportsConfigurationDoneRequest": true,
                    "supportsConditionalBreakpoints": true,
                    "supportsEvaluateForHovers": true,
                    "supportsExceptionInfoRequest": true,
                    "supportsTerminateRequest": true,
                    "supportsStepBack": false,
                    "supportsRestartRequest": false,
                    "exceptionBreakpointFilters": [
                        {"filter": "ensure", "label": "ensure failed", "default": false,
                         "description": "Stop where an `ensure` does not hold"},
                        {"filter": "task", "label": "task failed", "default": false,
                         "description": "Stop where an attempt of a task fails"}
                    ]
                }),
            ),
            "launch" => match launch(&session, args) {
                Ok(m) => {
                    mode = Some(m);
                    out.respond(&req, json!({}));
                    out.event("initialized", json!({}));
                }
                Err(m) => {
                    out.refuse(&req, &m);
                    out.say(&m);
                    out.event("terminated", json!({}));
                }
            },
            "setBreakpoints" => {
                let body = set_breakpoints(&session, args);
                out.respond(&req, body);
            }
            "setExceptionBreakpoints" => {
                let filters: Vec<&str> = args["filters"]
                    .as_array()
                    .map(|f| f.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let mut st = session.lock();
                st.stop_on_ensure = filters.contains(&"ensure");
                st.stop_on_task = filters.contains(&"task");
                drop(st);
                out.respond(&req, json!({}));
            }
            "configurationDone" => {
                out.respond(&req, json!({}));
                if let (Some(m), Some(p)) = (mode.take(), session.program.lock().unwrap().clone()) {
                    let s = session.clone();
                    std::thread::spawn(move || play(s, p, m));
                }
            }
            "threads" => {
                let name = session
                    .program
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|p| {
                        p.root
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "run".into())
                    })
                    .unwrap_or_else(|| "run".into());
                out.respond(&req, json!({"threads": [{"id": 1, "name": name}]}));
            }
            "stackTrace" => {
                let files = session.files.lock().unwrap().clone();
                let st = session.lock();
                let mut frames = vec![];
                if let Some(s) = &st.stopped {
                    let n = s.frames.len();
                    if let Some(top) = s.frames.last() {
                        let (src, line) = source(&files, top.line);
                        frames.push(
                            json!({"id": n as i64, "name": top.step.clone().unwrap_or_default(),
                            "source": src, "line": line, "column": 1}),
                        );
                    }
                    for (i, f) in s.frames.iter().enumerate().rev() {
                        let (src, line) = source(&files, f.line);
                        frames.push(json!({"id": i as i64 + 100, "name": f.name, "source": src,
                            "line": line, "column": 1}));
                    }
                }
                let total = frames.len();
                drop(st);
                out.respond(&req, json!({"stackFrames": frames, "totalFrames": total}));
            }
            "scopes" => out.respond(
                &req,
                json!({"scopes": [
                    {"name": "Locals", "variablesReference": LOCALS, "expensive": false,
                     "presentationHint": "locals"},
                    {"name": "Run", "variablesReference": RUN, "expensive": false}
                ]}),
            ),
            "variables" => {
                let reference = args["variablesReference"].as_i64().unwrap_or(0);
                let mut st = session.lock();
                let mut list: Vec<(String, Value)> = vec![];
                if let Some(s) = &st.stopped {
                    match reference {
                        LOCALS => {
                            let mut m: HashMap<&String, &Value> = HashMap::new();
                            for scope in &s.scopes {
                                m.extend(scope.iter());
                            }
                            list = m.into_iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                            list.sort_by(|a, b| a.0.cmp(&b.0));
                        }
                        RUN => {
                            list = s
                                .globals
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect();
                            list.sort_by(|a, b| a.0.cmp(&b.0));
                        }
                        r if r >= FIRST_REF => match st.refs.get((r - FIRST_REF) as usize) {
                            Some(Value::Array(a)) => {
                                list = a
                                    .iter()
                                    .enumerate()
                                    .map(|(i, v)| (format!("[{}]", i + 1), v.clone()))
                                    .collect()
                            }
                            Some(Value::Object(m)) => {
                                list = m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                }
                let vars: Vec<Value> = list.iter().map(|(k, v)| variable(&mut st, k, v)).collect();
                drop(st);
                out.respond(&req, json!({"variables": vars}));
            }
            "evaluate" => {
                let text = args["expression"].as_str().unwrap_or("").trim().to_string();
                match evaluate(&session, &text) {
                    Ok(body) => out.respond(&req, body),
                    Err(m) => out.refuse(&req, &m),
                }
            }
            "exceptionInfo" => {
                let st = session.lock();
                let (id, text) = st
                    .stopped
                    .as_ref()
                    .and_then(|s| s.exception.clone())
                    .unwrap_or_default();
                drop(st);
                out.respond(
                    &req,
                    json!({"exceptionId": id, "description": text, "breakMode": "always"}),
                );
            }
            c @ ("continue" | "next" | "stepIn" | "stepOut" | "pause") => {
                let mut st = session.lock();
                let depth = st.stopped.as_ref().map(|s| s.frames.len()).unwrap_or(0);
                st.go = Some(match c {
                    "continue" => Go::Continue,
                    "next" => Go::Next(depth),
                    "stepIn" => Go::StepIn,
                    "stepOut" => Go::StepOut(depth),
                    _ => Go::Pause,
                });
                if c != "pause" {
                    st.resumed = true;
                }
                drop(st);
                session.cv.notify_all();
                if c == "continue" {
                    out.respond(&req, json!({"allThreadsContinued": true}));
                } else {
                    out.respond(&req, json!({}));
                }
            }
            "terminate" | "disconnect" => {
                {
                    let mut st = session.lock();
                    st.detached = true;
                }
                session.cv.notify_all();
                out.respond(&req, json!({}));
                if req["command"] == "terminate" {
                    out.event("terminated", json!({}));
                }
                // A run on a journal stays where it stood: `leash run
                // --journal` goes on with it.
                std::process::exit(0);
            }
            _ => out.refuse(
                &req,
                &format!(
                    "`{}` is not something this debugger does",
                    req["command"].as_str().unwrap_or("")
                ),
            ),
        }
    }
    Ok(())
}

fn launch(session: &Session, args: &Value) -> Result<Mode, String> {
    let program = args["program"]
        .as_str()
        .filter(|p| !p.is_empty())
        .ok_or("`program` is missing: the program's folder or its main.leash")?;
    // A relative path is read from the folder the editor names, if any.
    let path = match args["cwd"].as_str() {
        Some(cwd) if Path::new(program).is_relative() => Path::new(cwd).join(program),
        _ => PathBuf::from(program),
    };
    let p = Program::load(&path.to_string_lossy()).map_err(|errs| {
        format!(
            "{} cannot be debugged: the compiler refuses it\n{}",
            path.display(),
            errs.join("\n")
        )
    })?;
    let base = p.root.clone();
    let files: Vec<PathBuf> = p
        .files
        .iter()
        .map(|f| {
            let f = Path::new(f);
            if f.is_absolute() || f.exists() {
                full(f)
            } else {
                full(&base.join(f))
            }
        })
        .collect();
    let mode = match args["test"].as_str().filter(|t| !t.is_empty()) {
        Some(t) => {
            if !p.file.tests.iter().any(|x| x.name == t) {
                let names: Vec<String> = p
                    .file
                    .tests
                    .iter()
                    .map(|x| format!("\"{}\"", x.name))
                    .collect();
                return Err(format!(
                    "no test \"{t}\" in {}. Its tests: {}",
                    path.display(),
                    if names.is_empty() {
                        "none".to_string()
                    } else {
                        names.join(", ")
                    }
                ));
            }
            Mode::Test(t.to_string())
        }
        None => {
            let workflow = args["workflow"].as_str().map(String::from);
            p.workflow(workflow.as_deref())?;
            if let Some(m) = p.missing_keys() {
                return Err(m);
            }
            Mode::Run {
                workflow,
                inputs: match &args["inputs"] {
                    Value::Null => json!({}),
                    v => v.clone(),
                },
                role: args["as"].as_str().map(String::from),
                journal: args["journal"].as_str().map(String::from),
            }
        }
    };
    {
        let mut st = session.lock();
        if args["stopOnEntry"] == true {
            st.go = Some(Go::Entry);
        }
    }
    *session.files.lock().unwrap() = files;
    *session.program.lock().unwrap() = Some(Arc::new(p));
    Ok(mode)
}

fn set_breakpoints(session: &Session, args: &Value) -> Value {
    let asked: Vec<(usize, Option<String>)> = args["breakpoints"]
        .as_array()
        .map(|b| {
            b.iter()
                .map(|x| {
                    (
                        x["line"].as_u64().unwrap_or(0) as usize,
                        x["condition"]
                            .as_str()
                            .filter(|c| !c.trim().is_empty())
                            .map(String::from),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let path = args["source"]["path"].as_str().unwrap_or("");
    let program = session.program.lock().unwrap().clone();
    let files = session.files.lock().unwrap().clone();
    let fi = files.iter().position(|f| *f == full(Path::new(path)));
    let mut st = session.lock();
    if let Some(fi) = fi {
        for l in st.by_file.remove(&fi).unwrap_or_default() {
            st.breakpoints.remove(&l);
        }
    }
    let mut set = vec![];
    let mut lines = vec![];
    for (line, cond) in asked {
        st.next_id += 1;
        let id = st.next_id;
        let found = match (&program, fi) {
            (None, _) => Err("the program is not loaded yet".to_string()),
            (Some(_), None) => Err("this file is not part of the program being debugged".into()),
            (Some(p), Some(fi)) => resolve(p, fi, line),
        };
        let parsed = match &cond {
            Some(c) => crate::parser::parse_condition(c)
                .map(Some)
                .map_err(|m| format!("the condition `{c}`: {m}")),
            None => Ok(None),
        };
        match (found, parsed) {
            (Ok(at), Ok(cond)) => {
                st.breakpoints.insert(at, Breakpoint { id, cond });
                lines.push(at);
                set.push(json!({"id": id, "verified": true, "line": at % FILE_SPAN}));
            }
            (Err(m), _) | (_, Err(m)) => {
                set.push(json!({"id": id, "verified": false, "line": line, "message": m}))
            }
        }
    }
    if let Some(fi) = fi {
        st.by_file.insert(fi, lines);
    }
    json!({"breakpoints": set})
}

/// An expression, read in the scope the run stopped in; or, in run mode,
/// `answer ...` to the question the run waits on.
fn evaluate(session: &Session, text: &str) -> Result<Value, String> {
    let program = session
        .program
        .lock()
        .unwrap()
        .clone()
        .ok_or("no program yet")?;
    let mut st = session.lock();
    if let Some(rest) = text.strip_prefix("answer ").map(str::trim) {
        let journal = st
            .journal
            .clone()
            .ok_or("a test answers from its own script: `answer` is for a run")?;
        let ask = st
            .waiting
            .first()
            .cloned()
            .ok_or("the run is not waiting on a question")?;
        let d = &ask["data"];
        let choices: Vec<&str> = d["choices"]
            .as_array()
            .map(|c| c.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let value_of = |v: &str| serde_json::from_str(v).unwrap_or_else(|_| json!(v));
        // `answer ecology What of the reeds?`, where words go with a choice.
        let with_words = || {
            let (word, words) = rest.split_once(' ')?;
            let may = d["context"]["says"] == true && choices.contains(&word);
            may.then(|| (word.to_string(), Some(json!(words.trim()))))
        };
        let (choice, value) = if choices.contains(&rest) {
            (rest.to_string(), None)
        } else if let Some(said) = with_words() {
            said
        } else if let Some(v) = rest.strip_prefix("provide ") {
            ("provide".to_string(), Some(value_of(v.trim())))
        } else if choices.contains(&"provide") {
            ("provide".to_string(), Some(value_of(rest)))
        } else {
            return Err(format!(
                "`{rest}` is not offered here: answer {}",
                choices.join(", answer ")
            ));
        };
        let roles: Vec<&str> = d["roles"]
            .as_array()
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let role = if roles.contains(&st.role.as_str()) {
            st.role.clone()
        } else {
            roles.first().copied().unwrap_or("").to_string()
        };
        let id = d["id"].as_str().unwrap_or("").to_string();
        crate::answer_as(&journal, &id, &choice, value, &role, None)?;
        st.waiting.remove(0);
        let said = format!(
            "recorded: {role} answered `{choice}` to {id}.{}",
            if st.waiting.is_empty() {
                " Continue, and the run goes on."
            } else {
                " Another question waits."
            }
        );
        return Ok(json!({"result": said, "variablesReference": 0}));
    }
    let e = crate::parser::parse_condition(text)?;
    let s = st
        .stopped
        .as_ref()
        .ok_or("the run is not stopped: an expression is read where it stops")?;
    let env = crate::expr::Env {
        file: &program.file,
        globals: &s.globals,
        scopes: &s.scopes,
        agents: &s.agents,
    };
    let v = crate::expr::eval(&e, &env, &[], &mut crate::host::NoHost)?;
    let var = variable(&mut st, "", &v);
    Ok(json!({"result": var["value"], "type": var["type"],
        "variablesReference": var["variablesReference"]}))
}

/// The run, on its own thread, until it ends.
fn play(session: Arc<Session>, program: Arc<Program>, mode: Mode) {
    let out = session.out.clone();
    let code = match mode {
        Mode::Test(name) => {
            let test = program
                .file
                .tests
                .iter()
                .find(|t| t.name == name)
                .expect("checked at launch");
            out.say(&format!(
                "test \"{name}\": played with its script, no model"
            ));
            let hook: Arc<dyn Debugger> = session.clone();
            let spelled = crate::whole::of_test(&program.file, test);
            let on = spelled.as_ref().unwrap_or(&program.file);
            let report = crate::testing::run_test_debugged(on, &program.plan, test, Some(hook));
            if report.failures.is_empty() {
                out.say(&format!("test \"{name}\" passed"));
                0
            } else {
                out.say(&format!("test \"{name}\" failed:"));
                for f in &report.failures {
                    out.say(&format!("  {f}"));
                }
                1
            }
        }
        Mode::Run {
            workflow,
            inputs,
            role,
            journal,
        } => match run(&session, &program, workflow, inputs, role, journal) {
            Ok(code) => code,
            Err(m) => {
                out.say(&m);
                1
            }
        },
    };
    out.event("exited", json!({"exitCode": code}));
    out.event("terminated", json!({}));
}

fn run(
    session: &Arc<Session>,
    program: &Program,
    workflow: Option<String>,
    inputs: Value,
    role: Option<String>,
    journal: Option<String>,
) -> Result<i32, String> {
    let out = session.out.clone();
    let wf = program.workflow(workflow.as_deref())?;
    let role = role.unwrap_or_else(|| {
        wf.body
            .access
            .as_ref()
            .and_then(|a| a.run.first().cloned())
            .or_else(|| program.file.roles_written.first().cloned())
            .unwrap_or_default()
    });
    let journal = match journal {
        Some(j) => j,
        None => {
            let dir = program.root.join("runs");
            crate::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
            let mut n = 0;
            loop {
                let name = if n == 0 {
                    format!("debug-{}-{stamp}.jsonl", wf.name)
                } else {
                    format!("debug-{}-{stamp}-{n}.jsonl", wf.name)
                };
                let p = dir.join(name);
                if !p.exists() {
                    break p.to_string_lossy().to_string();
                }
                n += 1;
            }
        }
    };
    out.say(&format!(
        "run of `{}` as {role}, on the journal {journal}",
        wf.name
    ));
    {
        let mut st = session.lock();
        st.journal = Some(journal.clone());
        st.role = role.clone();
    }
    let started = std::fs::metadata(&journal).is_ok_and(|m| m.len() > 0);
    let mut inputs = inputs;
    let mut first = !started;
    loop {
        let hook: Arc<dyn Debugger> = session.clone();
        // Played again after an answer: with the inputs it began with.
        let given = if first { inputs.clone() } else { json!({}) };
        let ran = crate::Engine::live(program)
            // Played by hand: it is no customer's, and draws nothing.
            .trials(Default::default())
            .journal(&journal)
            .debugger(hook)
            .run(Some(&wf.name), &given, &json!({}), &role)?;
        first = false;
        inputs = json!({});
        match ran.outcome {
            Outcome::Waiting if ran.held.is_some() => {
                let why = ran.held.unwrap_or_default();
                out.say(&format!(
                    "held: {why} (nothing was done past what is on its record)"
                ));
                return Ok(1);
            }
            Outcome::Waiting if !ran.pending.is_empty() => {
                let ask = &ran.pending[0]["data"];
                let roles: Vec<&str> = ask["roles"]
                    .as_array()
                    .map(|r| r.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let choices: Vec<&str> = ask["choices"]
                    .as_array()
                    .map(|c| c.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let description = format!(
                    "waiting for {}: {}",
                    roles.join(" or "),
                    ask["message"].as_str().unwrap_or("")
                );
                let how = if choices == ["provide"] {
                    "answer <value>".to_string()
                } else {
                    choices
                        .iter()
                        .map(|c| format!("answer {c}"))
                        .collect::<Vec<_>>()
                        .join(" | ")
                };
                let stop = if description.ends_with(['?', '.', '!']) {
                    ""
                } else {
                    "."
                };
                out.say(&format!(
                    "{description}{stop} In the debug console: {how}; then continue"
                ));
                loop {
                    let mut st = session.turn();
                    if st.detached {
                        return Ok(2);
                    }
                    st.waiting = ran.pending.clone();
                    let stopped = st.at_ask.clone().unwrap_or_default();
                    session.hold(
                        st,
                        stopped,
                        "pause",
                        Some(description.clone()),
                        Some(description.clone()),
                        None,
                    );
                    let mut st = session.lock();
                    if st.waiting.len() < ran.pending.len() || st.detached {
                        st.waiting.clear();
                        st.at_ask = None;
                        break;
                    }
                    drop(st);
                    out.say(&format!("the run still waits: {how}"));
                }
            }
            Outcome::Waiting => {
                out.say(&format!(
                    "the run waits (a signal, a time): it is kept, and `leash run {} --journal {journal}` goes on with it",
                    program.root.display()
                ));
                return Ok(2);
            }
            Outcome::Done(v) => {
                out.say(&format!("done: {}", crate::expr::short(&v, 400)));
                return Ok(0);
            }
            Outcome::Failed(m) => {
                out.say(&format!("failed: {m}"));
                return Ok(1);
            }
            Outcome::Cancelled(who) => {
                out.say(&format!("cancelled by {}: {}", who.by, who.reason));
                return Ok(3);
            }
        }
    }
}
