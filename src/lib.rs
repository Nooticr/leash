//! Aether: a workflow language for agents.
//!
//! A Rust program embeds it in three steps: load a [`Program`] (the file is
//! parsed and checked once), build an [`Engine`] around a [`Host`], and
//! [`Engine::run`] a workflow. Everything a workflow needs from the outside
//! world comes through the host and the handlers registered on the engine,
//! which is how Rust code gets called from inside a run.
//!
//! ```no_run
//! use aether::{Engine, Outcome, Program, ScriptHost};
//!
//! let program = Program::load("flows/prospection.aether").expect("valid program");
//! let host = ScriptHost::load("host.json").unwrap();
//! let run = Engine::new(&program, host)
//!     .journal("run.jsonl")
//!     .handler("alert_ops", |call| eprintln!("{} failed: {:?}", call.path, call.reason))
//!     .on_event(|event| println!("{}", event["kind"]))
//!     .run(None, &serde_json::json!({"segment": {"name": "PME"}}), "owner")
//!     .unwrap();
//! match run.outcome {
//!     Outcome::Done(output) => println!("{output}"),
//!     Outcome::Waiting => println!("{} question(s) for a human", run.pending.len()),
//!     Outcome::Failed(reason) => eprintln!("{reason}"),
//! }
//! ```

pub mod ast;
pub mod check;
pub mod expr;
pub mod host;
pub mod journal;
pub mod lexer;
pub mod parser;
pub mod plan;
pub mod runtime;

pub use host::{Attempt, Host, ScriptHost, TaskCall};
pub use journal::Journal;
pub use runtime::{Call, Outcome};
pub use serde_json::Value;

use runtime::{Handler, Observer, Runtime};
use serde_json::json;
use std::collections::HashMap;

/// A parsed and checked `.aether` file. Holding one means the compiler's rules
/// passed: every task has its `ensure`, every failure reaches a human.
pub struct Program {
    pub file: ast::File,
    /// The fingerprint a run records and refuses to resume without.
    pub plan: String,
}

impl Program {
    pub fn parse(src: &str) -> Result<Program, Vec<String>> {
        let file = parser::parse_file(src).map_err(|e| vec![e])?;
        let errs = check::check(&file);
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Program {
            file,
            plan: plan::plan_hash(src),
        })
    }

    pub fn load(path: &str) -> Result<Program, Vec<String>> {
        let src = std::fs::read_to_string(path).map_err(|e| vec![format!("{path}: {e}")])?;
        Program::parse(&src).map_err(|errs| errs.iter().map(|e| format!("{path}: {e}")).collect())
    }

    /// The named workflow, or the first of the file.
    pub fn workflow(&self, name: Option<&str>) -> Result<&ast::Workflow, String> {
        match name {
            Some(n) => self
                .file
                .workflow(n)
                .ok_or_else(|| format!("no workflow `{n}` in this file")),
            None => self
                .file
                .workflows
                .first()
                .ok_or_else(|| "this file has no workflow".to_string()),
        }
    }

    /// Every step with the address it keeps for the whole run.
    pub fn plan_text(&self, workflow: Option<&str>) -> Result<String, String> {
        Ok(plan::render(&self.file, self.workflow(workflow)?))
    }
}

/// One run's outcome and what it still waits for.
#[derive(Debug)]
pub struct Run {
    pub outcome: Outcome,
    /// The `ask.waiting` events nobody has answered yet.
    pub pending: Vec<Value>,
    /// Events the journal already held when this process started.
    pub resumed_from: usize,
}

pub struct Engine<'a> {
    program: &'a Program,
    host: Box<dyn Host + 'a>,
    journal: Option<String>,
    print: bool,
    handlers: HashMap<String, Handler<'a>>,
    observers: Vec<Observer<'a>>,
}

impl<'a> Engine<'a> {
    pub fn new(program: &'a Program, host: impl Host + 'a) -> Self {
        Engine {
            program,
            host: Box::new(host),
            journal: None,
            print: false,
            handlers: HashMap::new(),
            observers: vec![],
        }
    }

    /// Where the run is written. Running again on the same file resumes it.
    pub fn journal(mut self, path: &str) -> Self {
        self.journal = Some(path.to_string());
        self
    }

    /// Print each new event as a line, as the command line does.
    pub fn print_events(mut self, on: bool) -> Self {
        self.print = on;
        self
    }

    /// The Rust code behind a `call name` in the file. It runs at most once
    /// per run for a given hook, however many times the run is resumed.
    pub fn handler(mut self, name: &str, f: impl FnMut(&Call) + 'a) -> Self {
        self.handlers.insert(name.to_string(), Box::new(f));
        self
    }

    /// Sees every new event of the run as it is written: the live feed.
    pub fn on_event(mut self, f: impl FnMut(&Value) + 'a) -> Self {
        self.observers.push(Box::new(f));
        self
    }

    pub fn run(self, workflow: Option<&str>, inputs: &Value, role: &str) -> Result<Run, String> {
        let wf = self.program.workflow(workflow)?;
        // A run must be able to do everything its file says: a `call` with no
        // Rust behind it is refused before the first step, not found mid-run.
        let missing: Vec<&str> = self
            .program
            .file
            .handlers
            .iter()
            .filter(|h| !self.handlers.contains_key(*h))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "no Rust handler registered for: {}",
                missing.join(", ")
            ));
        }
        let journal = Journal::open(self.journal.as_deref(), &self.program.plan, self.print)?;
        if let Some(old) = journal.first_plan() {
            if old != self.program.plan {
                return Err(format!(
                    "this run was started on plan {} and the file is now plan {}.\n\
                     A run finishes on the plan it started with: use the original file, or start a new run.",
                    &old[..12.min(old.len())],
                    &self.program.plan[..12]
                ));
            }
            if self.print {
                println!(
                    "-- resuming: {} event(s) already in the journal",
                    journal.loaded
                );
            }
        }
        let resumed_from = journal.loaded;
        let mut rt = Runtime::new(
            &self.program.file,
            self.host,
            journal,
            self.handlers,
            self.observers,
        );
        let outcome = rt.launch(wf, inputs, role);
        Ok(Run {
            outcome,
            pending: rt.journal.pending(),
            resumed_from,
        })
    }
}

/// The questions a run is waiting on, read from its journal alone.
pub fn pending(journal: &str) -> Result<Vec<Value>, String> {
    Ok(Journal::open(Some(journal), "", false)?.pending())
}

/// Records a human's answer in the journal. The run picks it up when it is
/// next resumed. `answer` is one of the choices the question offered.
pub fn answer(
    journal: &str,
    id: &str,
    answer: &str,
    value: Option<Value>,
    role: &str,
) -> Result<(), String> {
    let mut j = Journal::open(Some(journal), "", false)?;
    j.plan = j
        .first_plan()
        .ok_or_else(|| format!("{journal}: no run in this journal"))?;
    let pending = j.pending();
    let Some(ask) = pending.iter().find(|e| e["data"]["id"] == id) else {
        let open: Vec<&str> = pending
            .iter()
            .filter_map(|e| e["data"]["id"].as_str())
            .collect();
        return Err(format!(
            "nothing is waiting under `{id}`. Waiting now: {}",
            open.join(", ")
        ));
    };
    let d = &ask["data"];
    let list = |v: &Value, sep: &str| {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(sep)
            })
            .unwrap_or_default()
    };
    if !d["roles"]
        .as_array()
        .is_some_and(|r| r.iter().any(|x| x == role))
    {
        return Err(format!(
            "role `{role}` may not decide this: it is for {}",
            list(&d["roles"], ", ")
        ));
    }
    if !d["choices"]
        .as_array()
        .is_some_and(|c| c.iter().any(|x| x == answer))
    {
        return Err(format!(
            "`{answer}` is not offered here: choose {}",
            list(&d["choices"], " | ")
        ));
    }
    if answer == "provide" && value.is_none() {
        return Err("`provide` needs a value".into());
    }
    let n = d["n"].as_u64().unwrap_or(0) as u32;
    let (addr, path) = (
        ask["addr"].as_str().unwrap_or("").to_string(),
        ask["path"].as_str().unwrap_or("").to_string(),
    );
    j.emit(
        &addr,
        &path,
        "ask.answered",
        n,
        json!({"id": id, "answer": answer, "value": value, "by": role}),
    );
    Ok(())
}

/// For a `build.rs`: checks every `.aether` file under `dir` and fails the
/// build on the first invalid one, so a Rust binary never ships a workflow
/// the compiler would refuse.
pub fn build_check(dir: &str) {
    println!("cargo:rerun-if-changed={dir}");
    let mut stack = vec![std::path::PathBuf::from(dir)];
    while let Some(d) = stack.pop() {
        let entries = std::fs::read_dir(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "aether") {
                if let Err(errs) = Program::load(&p.to_string_lossy()) {
                    panic!("\n{}\n", errs.join("\n"));
                }
            }
        }
    }
}
