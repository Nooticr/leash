//! Aether: a workflow language for agents.
//!
//! A project is a `main.aether` that imports as many files of workflows as it
//! likes. [`Program::load`] reads and checks all of it once. From there a
//! program is tested ([`Program::test`]), run ([`Engine`]) or served over HTTP
//! ([`serve::serve`]).

pub mod ast;
pub mod audit;
pub mod check;
pub mod expr;
pub mod format;
pub mod host;
pub mod journal;
pub mod lexer;
pub mod live;
pub mod migrate;
pub mod parser;
pub mod plan;
pub mod runtime;
pub mod serve;
pub mod testing;

pub use host::{Call, Host};
pub use journal::Journal;
pub use live::LiveHost;
pub use runtime::Outcome;
pub use serde_json::Value;
pub use testing::TestReport;

use runtime::{Observer, Runtime};
use std::path::{Path, PathBuf};

/// Lines of the n-th file of a program are numbered from n million, so one
/// number says both which file and which line.
const FILE_SPAN: usize = 1_000_000;

/// A parsed and checked program. Holding one means the compiler's rules
/// passed: every task has its `ensure`, every failure reaches a human.
pub struct Program {
    pub file: ast::File,
    /// The fingerprint a run records and refuses to resume without.
    pub plan: String,
    /// The files it was read from, the entry first.
    pub files: Vec<String>,
}

fn locate(err: &str, files: &[String]) -> String {
    let parsed = err
        .strip_prefix("line ")
        .and_then(|r| r.split_once(':'))
        .and_then(|(n, rest)| n.parse::<usize>().ok().map(|n| (n, rest)));
    match parsed {
        Some((n, rest)) => {
            let file = files
                .get(n / FILE_SPAN)
                .or(files.first())
                .map(String::as_str)
                .unwrap_or("");
            format!("{file}:{}:{rest}", n % FILE_SPAN)
        }
        None => format!("{}: {err}", files.first().map(String::as_str).unwrap_or("")),
    }
}

impl Program {
    /// One source, no imports.
    pub fn parse(src: &str) -> Result<Program, Vec<String>> {
        let file = parser::parse_file(src).map_err(|e| vec![e])?;
        let errs = check::check(&file);
        if !errs.is_empty() {
            return Err(errs);
        }
        Ok(Program {
            file,
            plan: plan::plan_hash(src),
            files: vec![],
        })
    }

    /// A file, or a directory holding a `main.aether`, with everything it imports.
    pub fn load(path: &str) -> Result<Program, Vec<String>> {
        let entry = if Path::new(path).is_dir() {
            Path::new(path).join("main.aether")
        } else {
            PathBuf::from(path)
        };
        let mut files: Vec<String> = vec![];
        let mut seen: Vec<PathBuf> = vec![];
        let mut queue = vec![(entry, String::new())];
        let mut merged = ast::File::default();
        let mut sources = String::new();
        while let Some((p, from)) = queue.pop() {
            let canon = p.canonicalize().unwrap_or(p.clone());
            if seen.contains(&canon) {
                continue;
            }
            seen.push(canon);
            let shown = p.to_string_lossy().to_string();
            let src =
                std::fs::read_to_string(&p).map_err(|e| vec![format!("{from}{shown}: {e}")])?;
            let idx = files.len();
            files.push(shown.clone());
            let f = parser::parse_file_at(&src, idx * FILE_SPAN)
                .map_err(|e| vec![locate(&e, &files)])?;
            // Reversed, so the stack hands them back in the order written.
            for (import, line) in f.imports.iter().rev() {
                let target = p.parent().unwrap_or(Path::new(".")).join(import);
                queue.push((target, format!("{shown}:{}: import: ", line % FILE_SPAN)));
            }
            sources.push_str(&src);
            sources.push('\n');
            merged.agents.extend(f.agents);
            merged.tools.extend(f.tools);
            merged.handler_sets.extend(f.handler_sets);
            merged.handlers.extend(f.handlers);
            merged.roles.extend(f.roles);
            merged.context.extend(f.context);
            merged.types.extend(f.types);
            merged.workflows.extend(f.workflows);
            merged.tests.extend(f.tests);
        }
        merged.roles.sort();
        merged.roles.dedup();
        merged.context.sort();
        merged.context.dedup();
        let errs = check::check(&merged);
        if !errs.is_empty() {
            return Err(errs.iter().map(|e| locate(e, &files)).collect());
        }
        Ok(Program {
            file: merged,
            plan: plan::plan_hash(&sources),
            files,
        })
    }

    /// The named workflow, or the one called `main`, or the first.
    pub fn workflow(&self, name: Option<&str>) -> Result<&ast::Workflow, String> {
        match name {
            Some(n) => self.file.workflow(n).ok_or_else(|| {
                let known: Vec<&str> = self
                    .file
                    .workflows
                    .iter()
                    .map(|w| w.name.as_str())
                    .collect();
                format!("no workflow `{n}`. This program has: {}", known.join(", "))
            }),
            None => self
                .file
                .workflow("main")
                .or(self.file.workflows.first())
                .ok_or_else(|| "this program has no workflow".to_string()),
        }
    }

    /// Every step with the address it keeps for the whole run.
    pub fn plan_text(&self, workflow: Option<&str>) -> Result<String, String> {
        Ok(plan::render(&self.file, self.workflow(workflow)?))
    }

    /// Reads a run's journal back against the plan: what was played, what is
    /// left, and anything that should not be there.
    pub fn audit(&self, journal: &str) -> Result<audit::Audit, String> {
        let j = Journal::existing(journal)?;
        let name = j
            .events
            .first()
            .and_then(|e| e["data"]["workflow"].as_str());
        let wf = self.workflow(name)?;
        Ok(audit::audit(&self.file, wf, &j.events))
    }

    /// Plays every `test` block. Nothing leaves the process.
    pub fn test(&self) -> Vec<TestReport> {
        self.file
            .tests
            .iter()
            .map(|t| {
                let mut r = testing::run_test(&self.file, &self.plan, t);
                r.failures = r.failures.iter().map(|f| locate(f, &self.files)).collect();
                r
            })
            .collect()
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
    observers: Vec<Observer<'a>>,
}

impl<'a> Engine<'a> {
    pub fn new(program: &'a Program, host: impl Host + 'a) -> Self {
        Engine {
            program,
            host: Box::new(host),
            journal: None,
            print: false,
            observers: vec![],
        }
    }

    /// With real models and tools, as the file declares them.
    pub fn live(program: &'a Program) -> Self {
        Engine::new(program, LiveHost::new(&program.file))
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

    /// Sees every new event of the run as it is written: the live feed.
    pub fn on_event(mut self, f: impl FnMut(&Value) + Send + 'a) -> Self {
        self.observers.push(Box::new(f));
        self
    }

    pub fn run(
        mut self,
        workflow: Option<&str>,
        inputs: &Value,
        context: &Value,
        role: &str,
    ) -> Result<Run, String> {
        let wf = self.program.workflow(workflow)?;
        let journal = Journal::open(self.journal.as_deref(), &self.program.plan, self.print)?;
        if journal.first_plan().is_some() {
            let old = journal.plan_now();
            if old != self.program.plan {
                return Err(format!(
                    "this run is on plan {} and the program is now plan {}.\n\
                     A run finishes on the plan it started with. If the change only touches steps\n\
                     not played yet, `aether migrate <program> <journal>` carries the run over.",
                    old.get(..12).unwrap_or(&old),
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
        // A run belongs to what it was started with. Resuming it under other
        // inputs or another role would play a different run on the same record.
        let recorded = journal.events.first().map(|e| e["data"].clone());
        let (wf, inputs, context, role) = match &recorded {
            Some(d) => {
                let same =
                    |given: &Value, kept: &Value| given == kept || given == &serde_json::json!({});
                if !same(inputs, &d["inputs"]) || !same(context, &d["context"]) {
                    return Err("this run was started with other inputs: resume it without any, or start a new run".into());
                }
                if d["by"] != role {
                    return Err(format!(
                        "this run was started by `{}`: resume it as that role",
                        d["by"].as_str().unwrap_or("")
                    ));
                }
                if workflow.is_some_and(|w| d["workflow"] != w) {
                    return Err(format!(
                        "this run is `{}`, not `{}`",
                        d["workflow"].as_str().unwrap_or(""),
                        workflow.unwrap_or("")
                    ));
                }
                (
                    self.program.workflow(d["workflow"].as_str())?,
                    &d["inputs"],
                    &d["context"],
                    d["by"].as_str().unwrap_or(role),
                )
            }
            None => (wf, inputs, context, role),
        };
        let mut rt = Runtime::new(&self.program.file, &mut *self.host, journal, self.observers);
        let outcome = rt.launch(wf, inputs, context, role);
        Ok(Run {
            outcome,
            pending: rt.journal.pending(),
            resumed_from,
        })
    }
}

/// The questions a run is waiting on, read from its journal alone.
pub fn pending(journal: &str) -> Result<Vec<Value>, String> {
    Ok(Journal::existing(journal)?.pending())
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
    let mut j = Journal::existing(journal)?;
    if j.events.is_empty() {
        return Err(format!("{journal}: no run in this journal"));
    }
    j.record_answer(id, answer, value, role)
}

/// Where a run stands, from its journal alone: its state, every step reached
/// with its own state, the questions open, and the output or the reason.
pub fn status(journal: &str) -> Result<Value, String> {
    use serde_json::json;
    let j = Journal::existing(journal)?;
    // A run accepted a moment ago has a journal and nothing in it yet.
    if j.events.is_empty() {
        return Ok(json!({"state": "starting", "events": 0, "steps": [], "pending": []}));
    }
    let plan = j.plan_now();
    let mut order: Vec<String> = vec![];
    let mut state: std::collections::HashMap<String, (&str, String)> = Default::default();
    let (mut run, mut output, mut reason) = ("running", Value::Null, Value::Null);
    for ev in &j.events {
        let p = ev["path"].as_str().unwrap_or("").to_string();
        let s = match ev["kind"].as_str().unwrap_or("") {
            "run.done" => {
                run = "done";
                output = ev["data"]["output"].clone();
                continue;
            }
            "run.failed" => {
                run = "failed";
                reason = ev["data"]["reason"].clone();
                continue;
            }
            "workflow.started" | "task.started" | "ask.answered" => "running",
            "task.attempt_failed" => "retrying",
            "workflow.done" | "task.done" | "ask.done" => "done",
            "workflow.failed" | "task.failed" | "ask.rejected" => "failed",
            "ask.waiting" => "waiting",
            _ => continue,
        };
        // By address: two steps can share a name (the same workflow run
        // twice), never an address.
        let addr = ev["addr"].as_str().unwrap_or("").to_string();
        if !state.contains_key(&addr) {
            order.push(addr.clone());
        }
        state.insert(addr, (s, p));
    }
    let pending: Vec<Value> = j.pending().iter().map(|e| e["data"].clone()).collect();
    if run == "running" && !pending.is_empty() {
        run = "waiting";
    }
    let steps: Vec<Value> = order
        .iter()
        .map(|a| json!({"addr": a, "path": state[a].1, "state": state[a].0}))
        .collect();
    // What the run has cost so far, counted from its own record.
    let sum = |kind: &str, field: &str| -> u64 {
        j.events
            .iter()
            .filter(|e| e["kind"] == kind)
            .map(|e| e["data"][field].as_u64().unwrap_or(0))
            .sum()
    };
    let count = |kind: &str| j.events.iter().filter(|e| e["kind"] == kind).count();
    let cost = json!({
        "model_turns": count("agent.turn"),
        "input_tokens": sum("agent.turn", "input_tokens"),
        "output_tokens": sum("agent.turn", "output_tokens"),
        "tool_calls": count("tool.called"),
        "attempts_refused": count("task.attempt_failed"),
        "busy_ms": sum("agent.turn", "ms") + sum("tool.returned", "ms"),
    });
    Ok(json!({
        "plan": plan, "state": run, "events": j.events.len(), "cost": cost,
        "workflow": j.events[0]["data"]["workflow"], "steps": steps,
        "pending": pending, "output": output, "reason": reason,
    }))
}

/// An error with the line it points at shown under it.
pub fn with_source(err: &str) -> String {
    let mut parts = err.splitn(3, ':');
    let (Some(file), Some(line)) = (
        parts.next(),
        parts.next().and_then(|n| n.trim().parse::<usize>().ok()),
    ) else {
        return err.to_string();
    };
    match std::fs::read_to_string(file)
        .ok()
        .and_then(|t| t.lines().nth(line.saturating_sub(1)).map(String::from))
    {
        Some(text) if !text.trim().is_empty() => {
            format!("{err}\n    {line:>4} | {}", text.trim_end())
        }
        _ => err.to_string(),
    }
}

/// What a program needs from the machine it runs on.
pub struct Need {
    /// `agent redacteur`, `tools web`...
    pub what: String,
    pub var: String,
    pub set: bool,
    /// Whether the program cannot work without it.
    pub required: bool,
}

impl Program {
    /// Every key the program names, and whether this machine has it. Keys
    /// are never in the files: only the names of the variables that hold them.
    pub fn needs(&self) -> Vec<Need> {
        let has = |v: &str| std::env::var(v).is_ok_and(|x| !x.is_empty());
        let mut out = vec![];
        for a in &self.file.agents {
            let default = match a.provider.as_str() {
                "anthropic" => Some("ANTHROPIC_API_KEY"),
                "openai" => Some("OPENAI_API_KEY"),
                _ => None,
            };
            // A model on this very machine may well ask for no key at all.
            let local = a
                .url
                .as_deref()
                .is_some_and(|u| u.contains("://127.0.0.1") || u.contains("://localhost"));
            if let Some(var) = a.key.as_deref().or(default) {
                out.push(Need {
                    what: format!("agent {}", a.name),
                    var: var.to_string(),
                    set: has(var),
                    required: a.key.is_some() || !local,
                });
            }
        }
        for (kind, sets) in [
            ("tools", &self.file.tools),
            ("handlers", &self.file.handler_sets),
        ] {
            for e in sets {
                if let Some(var) = &e.key {
                    out.push(Need {
                        what: format!("{kind} {}", e.name),
                        var: var.clone(),
                        set: has(var),
                        required: true,
                    });
                }
            }
        }
        out
    }

    /// The keys that are named and missing, as one message, or nothing.
    pub fn missing_keys(&self) -> Option<String> {
        let missing: Vec<String> = self
            .needs()
            .iter()
            .filter(|n| n.required && !n.set)
            .map(|n| format!("  {} needs the variable {}", n.what, n.var))
            .collect();
        (!missing.is_empty()).then(|| {
            format!("this machine is missing {} key(s):\n{}\nSet them in the environment, or in a file given with --env-file.", missing.len(), missing.join("\n"))
        })
    }
}

/// For a `build.rs`: checks the program at `path` (a file, or a directory with
/// a `main.aether`) and plays its tests. The build fails on the first refusal,
/// so a Rust binary never ships a workflow the compiler or its tests reject.
pub fn build_check(path: &str) {
    println!("cargo:rerun-if-changed={path}");
    let program = Program::load(path).unwrap_or_else(|errs| panic!("\n{}\n", errs.join("\n")));
    for r in program.test() {
        if !r.failures.is_empty() {
            panic!("\ntest \"{}\" failed:\n{}\n", r.name, r.failures.join("\n"));
        }
    }
}
