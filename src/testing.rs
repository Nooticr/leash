//! Tests written in Leash. A `test` block plays a whole run: the agents and
//! the humans are scripted in the file, the runtime is the real one. It is how
//! a person checks the entire loop (order, tools, `ensure`, retries, questions,
//! hooks) without a model, a key or a network.

use crate::ast::*;
use crate::expr::{self, Env};
use crate::host::{open_spec, Call, Host, Msg, NoHost, ToolCall, ToolSpec, Turn, TurnRequest};
use crate::journal::Journal;
use crate::runtime::{Outcome, Runtime};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub struct TestReport {
    pub name: String,
    pub failures: Vec<String>,
    pub events: usize,
    /// Wrong results the checks of the tasks this test played would let
    /// through: made from what the test handed in, played with no model.
    pub holes: Vec<crate::runtime::Hole>,
    /// Each turn of an agent the test played: what the engine sent it, and
    /// what the test had it answer.
    pub said: Vec<Exchange>,
    /// Each call the engine refused on its own (a policy, `egress`, a
    /// gate): where (`main/read`), the attempt, the tool, and why.
    pub denied: Vec<Denied>,
    /// The workflows agents started as tools as the test played: where,
    /// by whom, how each ended.
    pub calls: Vec<crate::offered::Called>,
    /// The run's journal, every event as written: what coverage reads.
    pub journal: Vec<Value>,
    /// What each `expect snapshot` took of the run, to be compared with
    /// its file by `leash test`.
    pub snapshots: Vec<crate::snapshot::Taken>,
}

impl TestReport {
    /// What the next run of the test gave, after what this one did.
    fn goes_on(&mut self, next: TestReport) {
        self.failures.extend(next.failures);
        self.events += next.events;
        self.holes.extend(next.holes);
        self.said.extend(next.said);
        self.denied.extend(next.denied);
        self.calls.extend(next.calls);
        self.journal.extend(next.journal);
        self.snapshots.extend(next.snapshots);
    }
}

/// A call the engine refused, as the journal says it.
#[derive(Debug, Clone)]
pub struct Denied {
    pub path: String,
    pub attempt: u32,
    pub tool: String,
    pub reason: String,
}

/// By the place of a `task` line among the steps: the furthest of its answers
/// that was asked for, from 0.
type Parts = Arc<Mutex<HashMap<usize, usize>>>;

/// One turn of an agent, as the engine made it: what `leash explain`
/// shows, so that nothing an agent is told has to be guessed.
#[derive(Debug, Clone)]
pub struct Exchange {
    /// Where the task stands (`main/answer`), and its name.
    pub path: String,
    pub task: String,
    pub agent: String,
    pub attempt: u32,
    pub turn: u32,
    /// The system text: the agent's, the workflows', the task's.
    pub system: String,
    /// The conversation so far, each message with who says it (`engine`,
    /// `agent`, `tool`).
    pub messages: Vec<(&'static str, String)>,
    /// The shape of what is handed in, as the model is given it.
    pub shape: Value,
    /// The tools it may call, `submit` aside.
    pub tools: Vec<String>,
    /// What the test had the agent do.
    pub answer: String,
}

struct TestHost<'a> {
    file: &'a File,
    test: &'a TestDecl,
    called: Arc<Mutex<Vec<String>>>,
    /// What the run asked for and the test says nothing of: each a sentence,
    /// and each fails the test.
    unscripted: Arc<Mutex<Vec<String>>>,
    said: Arc<Mutex<Vec<Exchange>>>,
    /// The `task` and `tool` lines that answered at least once.
    played: Arc<Mutex<Vec<usize>>>,
    /// The furthest answer (`then returns ...`) each `task` line got to.
    parts: Parts,
    /// How many times each judge was asked about each task, and each `tool`
    /// line with the same arguments, over the whole test.
    asked: Arc<Mutex<HashMap<String, usize>>>,
    /// Where each task stands in what its line says, by its place in the run.
    stands: Arc<Mutex<HashMap<String, Stand>>>,
    /// What the turn being answered costs, as the test says.
    paid: Option<(i64, String)>,
    /// Of each question, by its id, the `answer` lines whose `when` holds
    /// where it is asked; or why one could not be read there.
    open: Open,
    /// The answers of a recorded run, in the place of the test's lines.
    tape: Option<Arc<Mutex<crate::recorded::Tape>>>,
    /// The databases the test filled, and whose run it is.
    dbs: Dbs,
    /// Where the process ends, in `leash test --crash`.
    crash: Option<Arc<crate::crash::Crash>>,
}

/// The databases a test filled (`given db shop holds schema`), by their name:
/// one run leaves them to the next. And the tenant whose run plays on them.
#[derive(Default, Clone)]
struct Dbs {
    held: Arc<Mutex<HashMap<String, Arc<crate::db::tried::Tried>>>>,
    tenant: String,
}

impl Dbs {
    /// The same databases, for a run of this tenant.
    fn of(&self, tenant: &str) -> Dbs {
        Dbs {
            held: self.held.clone(),
            tenant: tenant.to_string(),
        }
    }

    fn get(&self, name: &str) -> Option<Arc<crate::db::tried::Tried>> {
        self.held.lock().unwrap().get(name).cloned()
    }

    /// Plays one `given db` line: the first of a database makes it.
    fn fill(&self, file: &File, d: &crate::ast::GivenDb) -> Result<(), String> {
        let text = eval_in(file, &d.text, &Value::Null)?;
        let text = text.as_str().ok_or("it is given a text of statements")?;
        let db = match self.get(&d.db) {
            Some(db) => db,
            None => {
                let dsn = match &d.on {
                    None => None,
                    Some(v) => match std::env::var(v) {
                        Ok(dsn) if !dsn.trim().is_empty() => Some(dsn),
                        _ => {
                            return Err(format!(
                                "{v} is not set: it holds the connection string of a database for tests"
                            ))
                        }
                    },
                };
                let certs = crate::tls::Certs::of(file);
                let db = Arc::new(crate::db::tried::Tried::new(dsn.as_deref(), &certs)?);
                let set = file.tools.iter().find(|e| e.name == d.db);
                let named = set.and_then(|e| e.db_kind.as_deref());
                if let Some(is) = named.and_then(crate::db::kind_named) {
                    if is != db.kind() {
                        return Err(format!(
                            "db `{}` is `kind: {}`, and {} holds the connection string of another",
                            d.db,
                            named.unwrap_or(""),
                            d.on.as_deref().unwrap_or("the test")
                        ));
                    }
                }
                self.held.lock().unwrap().insert(d.db.clone(), db.clone());
                db
            }
        };
        db.put(text)
    }

    /// The tool of a database the test filled, and that database.
    fn tool<'f>(
        &self,
        file: &'f File,
        full: &str,
    ) -> Option<(
        &'f crate::ast::Endpoint,
        &'f crate::ast::ApiTool,
        Arc<crate::db::tried::Tried>,
    )> {
        let (set, name) = full.split_once('.')?;
        let ep = file.tools.iter().find(|e| e.db && e.name == set)?;
        let tool = ep.apis.iter().find(|t| t.name == name)?;
        Some((ep, tool, self.get(set)?))
    }
}

/// Where a task stands in `task t calls a() then calls b() then returns v`:
/// the part that answers now, and whether its calls were made.
#[derive(Default, Clone, PartialEq)]
struct Stand {
    attempt: u32,
    /// The part its attempt began with: where one that is gone through again,
    /// once a person has answered, begins too.
    first: usize,
    part: usize,
    called: bool,
    /// Its attempts are those of the run a `fork failed` goes on from: the
    /// first one after them begins the line.
    before: bool,
    /// The process ended in the middle of it: the attempt after it is the
    /// same one, played again from what is on record.
    cut: bool,
}

/// The attempts under way when the process ended.
fn cut_short(stands: &Mutex<HashMap<String, Stand>>, events: &[Value]) {
    let mut open: HashMap<&str, u32> = HashMap::new();
    for e in events {
        let path = e["path"].as_str().unwrap_or("");
        match e["kind"].as_str().unwrap_or("") {
            "task.started" => {
                let n = e["data"]["attempt"].as_u64().unwrap_or(1);
                open.insert(path, n as u32);
            }
            // It goes on with the same agent, now with a person beside it.
            "task.handed" if crate::desks::by_person(e) => {}
            "task.handed"
            | "task.attempt_failed"
            | "task.attempt_interrupted"
            | "task.done"
            | "task.abandoned"
            | "task.failed" => {
                open.remove(path);
            }
            _ => {}
        };
    }
    let mut all = stands.lock().unwrap_or_else(|e| e.into_inner());
    all.values_mut().for_each(|s| s.cut = false);
    for (path, attempt) in open {
        // One that was told nothing yet stands at the line it would have had.
        let first = first_part(all.get(path), attempt);
        let s = all.entry(path.to_string()).or_default();
        if s.attempt != attempt {
            *s = Stand {
                attempt,
                first,
                part: first,
                ..Stand::default()
            };
        }
        s.cut = true;
    }
}

/// Which part of its line an attempt begins with, from where the ones before
/// it stood.
fn first_part(stood: Option<&Stand>, attempt: u32) -> usize {
    match stood {
        Some(s) if s.attempt == attempt => s.first,
        Some(s) if s.attempt < attempt && s.cut => s.first + (attempt - s.attempt - 1) as usize,
        Some(s) if s.attempt < attempt => {
            s.part + (attempt - s.attempt) as usize - usize::from(s.before)
        }
        _ => attempt as usize - 1,
    }
}

/// Where a script stands, before and after an answer: how to put it back.
fn put_back(
    asked: Arc<Mutex<HashMap<String, usize>>>,
    stands: Arc<Mutex<HashMap<String, Stand>>>,
) -> Box<dyn FnOnce() -> crate::crash::Undo> {
    fn changed<V: Clone + PartialEq>(
        was: &HashMap<String, V>,
        is: &HashMap<String, V>,
    ) -> Vec<(String, Option<V>)> {
        let other = is.iter().filter(|(k, v)| was.get(*k) != Some(*v));
        other
            .map(|(k, _)| (k.clone(), was.get(k).cloned()))
            .collect()
    }
    fn put<V>(all: &Mutex<HashMap<String, V>>, was: Vec<(String, Option<V>)>) {
        let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
        for (k, v) in was {
            match v {
                Some(v) => all.insert(k, v),
                None => all.remove(&k),
            };
        }
    }
    let was = asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let stood = stands.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Box::new(move || {
        let was = changed(&was, &asked.lock().unwrap_or_else(|e| e.into_inner()));
        let stood = changed(&stood, &stands.lock().unwrap_or_else(|e| e.into_inner()));
        Box::new(move || {
            put(&asked, was);
            put(&stands, stood);
        })
    })
}

/// Where the tasks stand that a run goes on from, tried again.
fn tried(events: &[Value]) -> HashMap<String, Stand> {
    let mut out: HashMap<String, Stand> = HashMap::new();
    for e in events.iter().filter(|e| e["kind"] == "task.started") {
        let s = out.entry(e["path"].as_str().unwrap_or("").to_string());
        let s = s.or_default();
        s.attempt += 1;
        s.before = true;
    }
    out
}

type Open = Arc<Mutex<HashMap<String, Result<Vec<usize>, String>>>>;

/// A failure written as a service gives it, `fails "503 busy"`: the status is
/// one, as in a real run, where the engine writes `HTTP 503 from ...: busy`.
fn as_a_service(said: String) -> String {
    let status = said.split(|c: char| !c.is_ascii_digit()).next();
    match status.and_then(|d| d.parse::<u16>().ok()) {
        Some(300..=599) if said.len() == 3 || said[3..].starts_with([' ', ':']) => {
            format!("HTTP {said}")
        }
        _ => said,
    }
}

/// Whether a tool that may give nothing (`-> Order?`) was told that there is
/// no such thing: its answer is `none` then, in a test as in a run.
fn nothing_there(file: &File, full: &str, said: &str) -> bool {
    let of_an_api = |set: &str| (file.tools.iter()).any(|e| e.name == set && !e.apis.is_empty());
    matches!(crate::failure::status_of(said), Some(404 | 410))
        && full.split_once('.').is_some_and(|(set, _)| of_an_api(set))
        && file
            .contract(full)
            .is_some_and(|t| matches!(t.output, Some(crate::ast::Type::Optional(_))))
}

/// How many runs a test looks for were begun, of that workflow and with those
/// inputs; and, where that is not the number it wants, what is wrong.
fn runs_begun(
    file: &File,
    want: &CallSeen,
    all: &[(String, Value)],
    scope: &Value,
    many: Option<usize>,
) -> Option<String> {
    let mut args = vec![];
    for (n, x) in &want.args {
        match eval_in(file, x, scope) {
            Ok(v) => args.push((n.as_str(), v)),
            Err(m) => return Some(format!("`{n}` of `{}`: {m}", want.tool)),
        }
    }
    let of: Vec<&Value> = all
        .iter()
        .filter(|(w, _)| *w == want.tool)
        .map(|(_, given)| given)
        .collect();
    let fits = |given: &&&Value| {
        args.iter()
            .all(|(n, v)| crate::expr::same(v, &given[*n], file))
    };
    let count = of.iter().filter(fits).count();
    if let Some(n) = many {
        return (count != n).then(|| {
            let with: Vec<String> = args.iter().map(|(n, v)| format!("{n}: {v}")).collect();
            let with = match with.is_empty() {
                true => String::new(),
                false => format!("({})", with.join(", ")),
            };
            not_so_many(&format!("`{}{with}` was", want.tool), "begun", count, n)
        });
    }
    if count > 0 {
        return None;
    }
    if of.is_empty() {
        fn played(steps: &[Step], name: &str) -> bool {
            steps.iter().any(|s| {
                matches!(s, Step::Run(r) if r.target == name)
                    || s.blocks().into_iter().any(|b| played(b, name))
            })
        }
        let mut all_steps = file.workflows.iter().map(|w| &w.body.steps);
        let part = match all_steps.any(|b| played(b, &want.tool)) {
            true => ". What a `run` step plays is a part of the run it stands in, and none of its own: look at what comes of it",
            false => "",
        };
        let names: Vec<&str> = all.iter().map(|(w, _)| w.as_str()).collect();
        return Some(match names.is_empty() {
            true => format!("`{}` was never begun: no run was{part}", want.tool),
            false => format!(
                "`{}` was never begun (begun: {}){part}",
                want.tool,
                names.join(", ")
            ),
        });
    }
    let args: Vec<String> = args.iter().map(|(n, v)| format!("{n}: {v}")).collect();
    let of: Vec<String> = of.iter().map(|v| crate::expr::short(v, 200)).collect();
    Some(format!(
        "`{}` was not begun with {} (begun with: {})",
        want.tool,
        args.join(", "),
        of.join(", ")
    ))
}

/// Whether a `given` of this name says what a step makes (`let id = uuid()`),
/// and not what a note or a figure of the team holds.
fn made_by_a_step(file: &File, wf: &Workflow, name: &str) -> bool {
    use crate::ast::Making::{Chance, Id, Least, Run, This, Turn, Version, Worked};
    file.metric(name).is_none()
        && !wf.body.notes.iter().any(|n| n.name == name)
        && match crate::memory::made(file, name) {
            Some(u) => {
                !u.keys.is_empty()
                    || matches!(
                        u.what,
                        Id | Chance | Turn | Least | Worked | Run | Version | This
                    )
            }
            None => crate::memory::given_by(file, name).is_some(),
        }
}

/// The call that went out and is not answered yet (`takes 10s`), of the wait
/// for its answer: it is on record as called once it is.
fn on_its_way<'e>(events: &[Value], ev: &'e Value) -> Option<&'e Value> {
    let call = ev["data"].get("call")?;
    let there = |e: &Value| e["kind"] == "wait.done" && e["addr"] == ev["addr"];
    (ev["kind"] == "wait.started" && !events.iter().any(there)).then_some(call)
}

/// What is wrong with the calls a test looks for, if anything. A call asked
/// again after it failed is one call, as it is for a limit.
fn calls_seen(file: &File, e: &Expectation, events: &[Value], scope: &Value) -> Option<String> {
    let mut keys = std::collections::HashSet::new();
    let sent = events.iter().filter_map(|ev| match &ev["kind"] {
        k if k == "tool.called" && ev["data"]["by"] != "ensure" => Some(&ev["data"]),
        k if k == "handler.called" => Some(&ev["data"]),
        _ => on_its_way(events, ev),
    });
    let call = |d: &'_ Value| -> (String, Value) {
        // (A function of the application is given nothing the run says.)
        let name = d["tool"].as_str().or(d["handler"].as_str());
        (name.unwrap_or("").to_string(), d["args"].clone())
    };
    let tries: Vec<(String, Value)> = sent.clone().map(call).collect();
    let made: Vec<(String, Value)> = sent
        .filter(|d| d["key"].as_str().is_none_or(|k| keys.insert(k.to_string())))
        .map(call)
        .collect();
    let mut want: Vec<(&CallSeen, Vec<(&str, Value)>)> = vec![];
    for c in e.seen() {
        let mut args = vec![];
        for (n, x) in &c.args {
            match eval_in(file, x, scope) {
                Ok(v) => args.push((n.as_str(), v)),
                Err(m) => return Some(format!("`{n}` of `{}`: {m}", c.tool)),
            }
        }
        want.push((c, args));
    }
    let short = |t: &str| t.rsplit('.').next().unwrap_or(t).to_string();
    let same = |a: &Value, b: &Value| match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    };
    let fits = |(c, args): &(&CallSeen, Vec<(&str, Value)>), (tool, given): &(String, Value)| {
        (c.tool == *tool || c.tool == short(tool)) && args.iter().all(|(n, v)| same(v, &given[*n]))
    };
    let said = |c: &CallSeen, args: &[(&str, Value)]| {
        if args.is_empty() {
            return format!("`{}`", c.tool);
        }
        let args: Vec<String> = args.iter().map(|(n, v)| format!("{n}: {v}")).collect();
        format!("`{}({})`", c.tool, args.join(", "))
    };
    // What the reader needs next is what was called instead.
    let all = || {
        let list: Vec<String> = made
            .iter()
            .map(|(t, args)| format!("{}{}", short(t), crate::expr::short(args, 300)))
            .collect();
        match list.is_empty() {
            true => " (no tool was called)".to_string(),
            false => format!(" (called: {})", list.join(", ")),
        }
    };
    let (first, args) = want.first()?;
    let count = made.iter().filter(|m| fits(&want[0], m)).count();
    match e {
        Expectation::NotCalled(_) if count > 0 => {
            Some(format!("{} was called {}", said(first, args), times(count)))
        }
        Expectation::CalledTimes(_, n) if count != *n => {
            // Sent again after it failed: one call, tried so many times.
            let tried = tries.iter().filter(|m| fits(&want[0], m)).count();
            let tried = match tried > count {
                true => format!(
                    " (a call made again after it failed is one call: this was tried {})",
                    times(tried)
                ),
                false => String::new(),
            };
            Some(format!(
                "{} was called {}, and not {}{tried}{}",
                said(first, args),
                times(count),
                times(*n),
                all()
            ))
        }
        Expectation::Called(_) => {
            let mut left = made.iter();
            for (k, w) in want.iter().enumerate() {
                if left.any(|m| fits(w, m)) {
                    continue;
                }
                let ever = made.iter().any(|m| fits(w, m));
                let what = said(w.0, &w.1);
                return Some(match ever && k > 0 {
                    true => format!(
                        "{what} was not called after {}{}",
                        said(want[k - 1].0, &want[k - 1].1),
                        all()
                    ),
                    false => format!("{what} was never called{}", all()),
                });
            }
            None
        }
        _ => None,
    }
}

/// "`paid` was never emitted", "`paid` was emitted 3 times, and not once":
/// what was counted, and how often it was wanted.
fn not_so_many(who: &str, did: &str, count: usize, want: usize) -> String {
    let is = match count {
        0 => format!("{who} never {did}"),
        n => format!("{who} {did} {}", times(n)),
    };
    match want {
        0 => is,
        // One is what is wanted where no number is said.
        1 if count == 0 => is,
        n => format!("{is}, and not {}", times(n)),
    }
}

fn times(n: usize) -> String {
    match n {
        0 => "never".into(),
        1 => "once".into(),
        n => format!("{n} times"),
    }
}

pub(crate) fn eval_in(file: &File, e: &Expr, vars: &Value) -> Result<Value, String> {
    eval_with(file, e, vars, &mut NoHost)
}

/// A `when` as it is asked of one call: an input that was left out is `none`
/// there, and equal to nothing else. (Between two values of a program, the
/// compiler has said it: a test reads its lines as if all were given.)
fn as_given(cond: &Expr, scope: &Value) -> Expr {
    fn go(e: &mut Expr, scope: &Value) {
        if let Expr::Binary(l, "==" | "!=", r) = e {
            for side in [l, r] {
                let left_out =
                    matches!(&**side, Expr::Var(n) if scope.get(n).is_some_and(Value::is_null));
                if left_out {
                    **side = Expr::Lit(Value::Null);
                }
            }
        }
        for (inner, _) in e.inner_mut() {
            go(inner, scope);
        }
    }
    let mut cond = cond.clone();
    go(&mut cond, scope);
    cond
}

/// Why a scripted tool or model fails, as a text.
fn text_in(file: &File, e: &Expr, vars: &Value) -> Result<String, String> {
    eval_in(file, e, vars).map(|v| match v {
        Value::String(t) => t,
        other => other.to_string(),
    })
}

/// The same, with a host of the caller's: `leash repl` says what an
/// expression would have reached outside.
pub(crate) fn eval_with(
    file: &File,
    e: &Expr,
    vars: &Value,
    host: &mut dyn Host,
) -> Result<Value, String> {
    let scope: HashMap<String, Value> = vars
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    // What every step can read, a test can read too; and an agent, named,
    // is the agent as a value (its name).
    let globals: HashMap<String, Value> = file
        .agents
        .iter()
        .map(|a| (a.name.clone(), Value::String(a.name.clone())))
        .chain(file.texts.iter().map(|t| (t.name.clone(), t.value.clone())))
        .collect();
    let scopes = [scope];
    let env = Env {
        file,
        globals: &globals,
        scopes: &scopes,
        agents: &[],
    };
    expr::eval(e, &env, &[], host)
}

impl TestHost<'_> {
    /// What the test's `judge` lines make this judge say about this task,
    /// in turn: yes or no, why, and whether it is sure.
    fn scripted_judge(&mut self, agent: &AgentDecl, task: &str) -> Option<(bool, String, bool)> {
        let of = crate::crash::Asked::Judge(&agent.name);
        self.answers_as(of, |me| me.judge_said(agent, task))
    }

    fn judge_said(&mut self, agent: &AgentDecl, task: &str) -> Option<(bool, String, bool)> {
        if let Some(tape) = &self.tape {
            return tape.lock().unwrap().judge(&agent.name, task);
        }
        let lines: Vec<(&Option<String>, bool, &Option<String>, bool)> = self
            .test
            .steps
            .iter()
            .filter_map(|s| match s {
                TestStep::Judge(n, by, v, why, sure) if n == task => Some((by, *v, why, *sure)),
                _ => None,
            })
            .collect();
        // The lines that name this judge, else those that name none.
        let named: Vec<_> = lines
            .iter()
            .filter(|(by, _, _, _)| by.as_deref() == Some(agent.name.as_str()))
            .collect();
        let mine: Vec<_> = if named.is_empty() {
            lines.iter().filter(|(by, _, _, _)| by.is_none()).collect()
        } else {
            named
        };
        if mine.is_empty() {
            return None;
        }
        // Answered in turn: the last answer stands from then on.
        let nth = {
            let mut asked = self.asked.lock().unwrap();
            let n = asked
                .entry(format!("{task}\u{0}{}", agent.name))
                .or_insert(0usize);
            let at = *n;
            *n += 1;
            at
        };
        let (_, v, why, sure) = mine[nth.min(mine.len() - 1)];
        Some((*v, (**why).clone().unwrap_or_default(), *sure))
    }

    /// What the test says of the next signal that a step waits to see sent by
    /// this block: the last it says stands from then on.
    fn sent_by(&self, block: &str) -> Result<(), String> {
        let line = self.test.steps.iter().find_map(|s| match s {
            TestStep::Sends(b, says, _) if b == block => Some(says),
            _ => None,
        });
        let Some(says) = line else { return Ok(()) };
        let nth = {
            let mut asked = self.asked.lock().unwrap();
            let n = asked.entry(format!("events\u{0}{block}")).or_insert(0usize);
            *n += 1;
            *n - 1
        };
        match &says[nth.min(says.len() - 1)] {
            None => Ok(()),
            Some(e) => Err(as_a_service(text_in(self.file, e, &Value::Null)?)),
        }
    }

    /// The run asked for something the test does not answer.
    fn met(&self, what: String) {
        let mut seen = self.unscripted.lock().unwrap();
        if !seen.contains(&what) {
            seen.push(what);
        }
    }

    /// The test's lines for a tool, each with its place among the steps.
    fn lines_of(&self, short: &str) -> Vec<(usize, &Option<Expr>)> {
        let all = self.test.steps.iter().enumerate();
        all.filter_map(|(i, s)| match s {
            TestStep::Tool(n, _, when) if n == short => Some((i, when)),
            _ => None,
        })
        .collect()
    }

    /// Of the test's lines for this task or tool, the one that answers here:
    /// the first whose `when` holds (read in `scope`), those under the run that
    /// asks before those under another, else the one written without a `when`.
    fn pick(
        &self,
        mut lines: Vec<(usize, &Option<Expr>)>,
        scope: &Value,
        what: &str,
    ) -> Result<Option<usize>, String> {
        lines.sort_by_key(|(i, _)| !self.test.own.contains(i));
        // An input that the call leaves out is read as `none`.
        let tool = what.strip_prefix("tool ");
        let mut whole = None;
        if let (Some(c), Some(given)) = (
            tool.and_then(|n| match self.file.full_tool(n) {
                Some(full) => self.file.contract(&full),
                None => self.file.contract(n),
            }),
            scope.as_object(),
        ) {
            let mut all = given.clone();
            for (n, _) in &c.inputs {
                all.entry(n.clone()).or_insert(Value::Null);
            }
            whole = Some(Value::Object(all));
        }
        let scope = whole.as_ref().unwrap_or(scope);
        for (i, when) in &lines {
            let Some(cond) = when else { continue };
            match eval_in(self.file, &as_given(cond, scope), scope) {
                Ok(Value::Bool(true)) => {
                    let mut played = self.played.lock().unwrap();
                    if !played.contains(i) {
                        played.push(*i);
                    }
                    return Ok(Some(*i));
                }
                Ok(Value::Bool(false)) => {}
                Ok(v) => return Err(format!("the `when` of `{what}` is {v}, not true or false")),
                Err(m) => return Err(format!("the `when` of `{what}`: {m}")),
            }
        }
        let rest = lines.iter().find(|(_, w)| w.is_none()).map(|(i, _)| *i);
        if let Some(i) = rest {
            let mut played = self.played.lock().unwrap();
            if !played.contains(&i) {
                played.push(i);
            }
        }
        Ok(rest)
    }

    fn makes_candidates(&self, task: &str) -> bool {
        let tasks = crate::memory::tasks(self.file);
        tasks.iter().any(|t| t.name == task && t.best.is_some())
    }

    /// Which of a task's answers this turn is for, from 0: of a recorded run,
    /// and of a task that makes candidates.
    fn which(&self, req: &TurnRequest) -> usize {
        // A task that makes candidates takes the lines of its script one
        // for each candidate it makes, over all of its attempts.
        let makes_candidates = self.makes_candidates(req.task);
        let mut asked = self.asked.lock().unwrap();
        if makes_candidates {
            let n = asked
                .entry(format!("{}\u{0}candidate", req.task))
                .or_insert(0usize);
            if req.turn == 0 {
                *n += 1;
            }
            return n.saturating_sub(1);
        }
        // Asked once more for what a `should` says: the next line of the
        // script answers, as it does for an attempt that was refused.
        let n = asked
            .entry(format!("{}\u{0}again", req.path))
            .or_insert(0usize);
        if crate::runtime::asked_again(req.messages) {
            *n += 1;
        }
        req.attempt as usize - 1 + *n
    }

    /// What the test says of how this attempt of a task ends.
    fn said_of(
        &mut self,
        (path, task): (&str, &str),
        attempt: u32,
        scope: &Value,
    ) -> Option<&ScriptAttempt> {
        let line = |s: &TestStep| matches!(s, TestStep::Task(n, ..) if n == task);
        let lines = self.test.steps.iter().enumerate();
        let lines = lines.filter(|(_, s)| line(s)).filter_map(|(i, s)| match s {
            TestStep::Task(_, _, when) => Some((i, when)),
            _ => None,
        });
        let at = self.pick(lines.collect(), scope, &format!("task {task}"));
        let first = self.begins(path, attempt.max(1));
        let TestStep::Task(_, parts, _) = &self.test.steps[at.ok()??] else {
            return None;
        };
        let last = parts.len().checked_sub(1)?;
        let from = parts.get(first.min(last)..)?;
        from.iter().find(|p| !p.goes_on()).or(from.last())
    }

    /// The part of its line an attempt begins with: the one after the last
    /// that the attempts before it got to.
    fn begins(&self, path: &str, attempt: u32) -> usize {
        first_part(self.stands.lock().unwrap().get(path), attempt)
    }

    /// Which part of its line answers this turn, and whether by calling the
    /// tools it says. `task t calls a() then calls b() then returns v` goes on
    /// from one part to the next for as long as the attempt does; one that
    /// failed leaves the next part to the attempt after it.
    fn part(&self, req: &TurnRequest, parts: &[ScriptAttempt]) -> (usize, bool) {
        let last = parts.len() - 1;
        if self.makes_candidates(req.task) {
            let part = self.which(req).min(last);
            return (part, req.turn == 0 && !parts[part].calls.is_empty());
        }
        let first = self.begins(req.path, req.attempt);
        let mut all = self.stands.lock().unwrap();
        let s = all.entry(req.path.to_string()).or_default();
        if std::mem::take(&mut s.cut) && req.turn > 0 {
            s.attempt = req.attempt;
        }
        if s.attempt != req.attempt || req.turn == 0 {
            *s = Stand {
                attempt: req.attempt,
                first,
                part: first,
                called: false,
                before: false,
                cut: false,
            };
        } else if crate::runtime::asked_again(req.messages)
            || s.called && s.part < last && parts[s.part].goes_on()
        {
            // Asked once more for what a `should` says: the next part
            // answers, as it does for an attempt that was refused.
            s.part += 1;
            s.called = false;
        }
        let part = s.part.min(last);
        let calls = !s.called && !parts[part].calls.is_empty();
        s.called |= calls;
        (part, calls)
    }

    /// What the test says this agent does on this turn.
    fn scripted(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        if let Some(tape) = &self.tape {
            let nth = self.which(req);
            return tape.lock().unwrap().turn(req, nth);
        }
        let lines = self
            .test
            .steps
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s {
                TestStep::Task(n, _, when) if n == req.task => Some((i, when)),
                _ => None,
            })
            .collect();
        let at = self.pick(lines, req.scope, &format!("task {}", req.task))?;
        let attempts = at
            .and_then(|i| match &self.test.steps[i] {
                TestStep::Task(_, a, _) => Some(a),
                _ => None,
            })
            .ok_or_else(|| {
                self.met(format!(
                    "task `{}` ran, but the test does not say what it does",
                    req.task
                ));
                format!("this test does not say what task `{}` does", req.task)
            })?;
        let (nth, calls) = self.part(req, attempts);
        let script = &attempts[nth];
        if calls || script.calls.is_empty() {
            self.paid.clone_from(&script.costs);
        }
        if let Some(line) = at {
            let mut parts = self.parts.lock().unwrap();
            let got = parts.entry(line).or_insert(0);
            *got = nth.max(*got);
        }
        // First the scripted tool calls, turn by turn, then the result.
        if calls {
            let mut calls = vec![];
            let bare = |t: &crate::host::ToolSpec| script.calls.iter().any(|(n, _)| *n == t.name);
            let exact = req.tools.iter().any(bare);
            for (i, (tool, args)) in script.calls.iter().enumerate() {
                let mut obj = Map::new();
                for (name, e) in args {
                    obj.insert(name.clone(), eval_in(self.file, e, req.scope)?);
                }
                // A question comes with the words it is answered with, or
                // with none: the test need not say so, a real one does.
                if let Some(asked) = req.asked.filter(|a| a.tool == *tool) {
                    if let Some(c) = &asked.choices {
                        obj.entry(c.clone()).or_insert_with(|| json!([]));
                    }
                }
                // Called by the name the model is shown, as a model would.
                calls.push(ToolCall {
                    id: call_id(req.turn, i),
                    name: crate::offered::to_model(self.file, tool, exact),
                    args: Value::Object(obj),
                });
            }
            return Ok(Turn {
                calls,
                ..Default::default()
            });
        }
        // It gives the task to another agent.
        if let Some((to, why)) = &script.hands {
            let why = text_in(self.file, why, req.scope)?;
            // A real one would be told no, and go on with the task itself:
            // the test must not pass as if it had changed hands. (Once more
            // than the program allows, is how a test sees that it holds: the
            // agent is told that there is no such tool, as a real one is.)
            let tasks = crate::memory::tasks(self.file);
            let most = tasks.iter().find(|t| t.name == req.task);
            let most = most.and_then(|t| t.hands.as_ref()).map(|h| h.most);
            let went = attempts[..nth].iter().filter(|s| s.hands.is_some());
            let spent = most.is_some_and(|m| went.count() >= m as usize);
            let hand = req.tools.iter().find(|t| t.name == crate::desks::TOOL);
            let may = hand.map(|t| crate::desks::whom(&t.schema));
            let lets = may.as_ref().is_some_and(|m| m.contains(&to.as_str()));
            if !lets && !(may.is_none() && spent) {
                let who = &req.agent.name;
                let goes = match may {
                    Some(all) => format!(
                        "only to {}",
                        all.iter()
                            .map(|n| format!("`{n}`"))
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ),
                    None => "to nobody: its `handoffs` say where it goes".to_string(),
                };
                self.met(format!(
                    "`task {}` cannot go from `{who}` to `{to}`: there it goes {goes}",
                    req.task
                ));
            }
            let args = json!({"to": to, "why": why});
            return Ok(Turn {
                calls: vec![ToolCall {
                    id: call_id(req.turn, 0),
                    name: crate::desks::TOOL.into(),
                    args,
                }],
                ..Default::default()
            });
        }
        // Its words, where another agent leads.
        if let Some(e) = &script.says {
            return Ok(Turn {
                text: text_in(self.file, e, req.scope)?,
                ..Default::default()
            });
        }
        // The model itself did not answer.
        if let Some(e) = &script.fails {
            if let Some(cut) = &script.so_far {
                req.wrote(&text_in(self.file, cut, req.scope)?);
            }
            return Err(as_a_service(text_in(self.file, e, req.scope)?));
        }
        let Some(e) = &script.returns else {
            // Put as it is written, a task takes any words for its result:
            // these would be it, and the test would pass on nothing.
            if !req.tools.iter().any(|t| t.name == "submit") {
                self.met(format!(
                    "`task {}` called what the test says, and the test does not say what it answers then: add `then returns ...`",
                    req.task
                ));
            }
            return Ok(Turn {
                text: String::new(),
                ..Default::default()
            });
        };
        let out = req
            .tools
            .iter()
            .find(|t| t.name == "submit")
            .and_then(|t| t.schema["required"][0].as_str())
            .unwrap_or("result")
            .to_string();
        let value = eval_in(self.file, e, req.scope)?;
        // A task put as it is written answers in words.
        if !req.tools.iter().any(|t| t.name == "submit") {
            return Ok(Turn {
                text: value.as_str().unwrap_or_default().to_string(),
                ..Default::default()
            });
        }
        Ok(Turn {
            calls: vec![ToolCall {
                id: "submit".into(),
                name: "submit".into(),
                args: json!({out: value}),
            }],
            ..Default::default()
        })
    }
}

/// The id of the `i`th call of a scripted turn.
pub(crate) fn call_id(turn: u32, i: usize) -> String {
    match turn {
        0 => format!("call_{i}"),
        n => format!("call_{n}_{i}"),
    }
}

/// What is asked in each way of each race of the program, by name: an answer
/// to one way is a moment, and one to another way of it is the next.
fn asked_in_races(file: &File) -> Vec<Vec<HashSet<&str>>> {
    use crate::ast::Step;
    fn names<'f>(steps: &'f [Step], out: &mut HashSet<&'f str>) {
        for s in steps {
            match s {
                Step::Ask(a) => drop(out.insert(&a.out_name)),
                Step::Task(t) => drop(out.insert(&t.name)),
                Step::Workflow(w) => names(&w.body.steps, out),
                _ => {}
            }
            s.blocks().into_iter().for_each(|b| names(b, out));
        }
    }
    fn races<'f>(steps: &'f [Step], out: &mut Vec<Vec<HashSet<&'f str>>>) {
        for s in steps {
            if let Step::Race(r) = s {
                let ways = r.ways.iter().map(|w| {
                    let mut all = HashSet::new();
                    names(w, &mut all);
                    all
                });
                out.push(ways.collect());
            }
            if let Step::Workflow(w) = s {
                races(&w.body.steps, out);
            }
            s.blocks().into_iter().for_each(|b| races(b, out));
        }
    }
    let mut out = vec![];
    for w in &file.workflows {
        races(&w.body.steps, &mut out);
    }
    out
}

/// Where a signal goes: the inbox, and the runs that signals begin.
type Told<'t> = (&'t dyn crate::inbox::Inbox, &'t Begins);

/// A run that another of the test began. It is played by a `run begun` below,
/// and by nothing else: it is a run of its own.
struct Due {
    spawn: crate::runtime::Spawn,
    /// The moment it was begun, and what was said since.
    at: u64,
    inbox: Arc<crate::inbox::MemoryInbox>,
}

/// Where the runs that a run begins go.
struct Begins {
    /// Each, with what it was given: what `expect begun` reads.
    seen: Mutex<Vec<(String, Value)>>,
    ids: Mutex<HashSet<String>>,
    /// Those of the whole test that are still to be played.
    due: Dues,
    /// The moment it is, and the inbox of the run being played.
    now: Mutex<(u64, Arc<crate::inbox::MemoryInbox>)>,
    /// The run went back in the one above it: what it begins is begun again.
    fork: bool,
}

/// The runs begun and not played, and the ids of all that were begun.
#[derive(Default)]
struct NotPlayed {
    left: Vec<Due>,
    ids: HashSet<String>,
}
type Dues = Arc<Mutex<NotPlayed>>;

impl Begins {
    /// Under an id that was begun already it is the same run, as it is for a
    /// server. `false`: it was.
    fn begin(&self, spawn: &crate::runtime::Spawn) -> bool {
        if !self.ids.lock().unwrap().insert(spawn.id.clone()) {
            return false;
        }
        if spawn.origin["queued"].is_object() {
            return true;
        }
        let with = (spawn.workflow.clone(), spawn.inputs.clone());
        self.seen.lock().unwrap().push(with);
        let mut due = self.due.lock().unwrap();
        if !due.ids.insert(spawn.id.clone()) && !self.fork {
            return true;
        }
        let (at, inbox) = &*self.now.lock().unwrap();
        // One that goes on in the place of another has what that one was told
        // and did not take.
        let inbox = match spawn.origin["again"].is_u64() {
            true => inbox.copied(),
            false => crate::inbox::MemoryInbox::new(),
        };
        due.left.push(Due {
            spawn: spawn.clone(),
            at: *at,
            inbox: Arc::new(inbox),
        });
        true
    }

    /// The moment it is as a run is played on, and where it hears.
    fn at(&self, now: u64, inbox: &Arc<crate::inbox::MemoryInbox>) {
        *self.now.lock().unwrap() = (now, inbox.clone());
    }
}

/// A signal that comes while the run is played: whoever waits for it hears
/// it, and the workflows that listen begin.
fn said_now(
    file: &File,
    to: &mut Told,
    (name, value, about): (&str, &Value, crate::inbox::About),
    id: &str,
    role: &str,
    now: u64,
) -> Result<(), String> {
    let mut s = crate::inbox::signal_for(file, name, value, id, role, now)?;
    s.about = about;
    // Sent again, by the id its sender gave it, it is the same one; and one
    // that is past is for nobody.
    if !to.0.put(&s)? || s.gone(now) {
        return Ok(());
    }
    for (w, l) in file.listeners(name) {
        let skipped = l
            .skip
            .as_ref()
            .is_some_and(|(b, c, src)| crate::events::skips(file, b, c, src, &s).unwrap_or(false));
        if !skipped && l.gather.is_none() {
            to.1.begin(&crate::runtime::Spawn {
                id: crate::run_of_signal(name, id, &w.name),
                workflow: w.name.clone(),
                inputs: json!({w.params[0].name.clone(): s.value.clone()}),
                context: json!({}),
                role: l.role.clone(),
                origin: json!({"signal": name, "from": "outside", "by": role,
                    "signals": [s.brief()]}),
            });
        }
    }
    Ok(())
}

/// What a person does with an item of a queue, as the test says it.
fn by_hand(
    file: &File,
    board: &dyn crate::board::Board,
    h: &crate::ast::ItemHand,
    now: u64,
) -> Result<Value, String> {
    let of = |e: &Expr| eval_in(file, e, &Value::Null);
    let text = |e: &Expr| of(e).map(|v| crate::expr::text(&v));
    let words = h.said.as_ref().map(of).transpose()?;
    let said = words.as_ref().map(crate::expr::text).unwrap_or_default();
    let evidence = h.evidence.as_ref().map(of).transpose()?;
    let to = ["pass", "share"].contains(&h.what.as_str());
    let hand = crate::keep_admin::Hand {
        role: h.by.role.as_deref().unwrap_or(""),
        who: &h.by.who,
        to: if to { &said } else { "" },
        said: if to { "" } else { &said },
        blocked: h.blocked,
        evidence: evidence.as_ref(),
        draft: words.as_ref(),
        fresh: h.by.fresh,
    };
    crate::keep_admin::act_at(file, board, &h.queue, &text(&h.id)?, &h.what, &hand, now)
}

/// The runs before this one that still wait, at the moment it is.
fn asleep(all: &mut [Asleep], now: u64) -> impl Iterator<Item = (&mut Journal, u64)> {
    all.iter_mut().map(move |a| (&mut a.journal, now))
}

/// Somebody is away, or back, as the test says it: what they have in hand in
/// these runs, and on the queues, is handed on.
fn away(
    file: &File,
    board: &dyn crate::board::Board,
    a: &crate::ast::AwayLine,
    journals: &mut [(&mut Journal, u64)],
    now: u64,
) -> Result<(), String> {
    let me = a.by.as_ref().map(|b| {
        let role = b.role.as_deref().unwrap_or("");
        crate::people::Person::new(role, Some(&b.who))
    });
    if a.back {
        return crate::away::returns(file, board, &a.who, &me, now).map(|_| ());
    }
    let leave = crate::away::Leave {
        who: &a.who,
        until: crate::away::back_at(file, a.until.as_deref(), a.long.as_deref(), now)?,
        cover: a.cover.as_deref(),
        fresh: a.fresh,
        me,
    };
    let mark = crate::away::leaves(file, board, &leave, now)?;
    let marks = crate::away::all(board, now);
    for (j, its) in journals.iter_mut() {
        let done = crate::away::hand_on(j, file, &marks, None, a.fresh, *its);
        crate::away::counted(j, board, &done, now);
    }
    crate::away::items(file, board, &mark, a.fresh, now);
    Ok(())
}

/// What a person did, held to what the line says of it: that it is taken, or
/// `refused "for these words"`.
fn as_expected<T>(by: Option<&crate::ast::By>, done: Result<T, String>) -> Result<(), String> {
    let words = by.and_then(|b| b.refused.as_deref());
    match (words, done) {
        (None, done) => done.map(|_| ()),
        (Some(_), Ok(_)) => Err("expected to be refused, and it was taken".into()),
        (Some(w), Err(m)) if m.contains(w) => Ok(()),
        (Some(w), Err(m)) => Err(format!("expected to be refused for \"{w}\": {m}")),
    }
}

/// The times that have passed on the items of queues: who is told of each,
/// and the signal said, as `leash serve` would have it. `out`: what a journal
/// would hold of them, for what the test expects.
fn lateness(
    file: &File,
    board: &dyn crate::board::Board,
    to: &mut Told,
    now: u64,
    out: &mut Vec<Value>,
) -> Result<(), String> {
    for e in crate::keep::escalate_now(board, now)? {
        if e["notify"].as_str().is_some_and(|n| !n.is_empty()) {
            let d = json!({"to": e["notify"], "message": e["message"]});
            out.push(json!({"kind": "notify.sent", "addr": "", "path": "", "data": d}));
        }
    }
    let mut failed = None;
    crate::keep::say_late(board, now, |s| {
        let of = |k: &str| s[k].as_str().unwrap_or("");
        let said = said_now(
            file,
            to,
            (of("signal"), &s["value"], Default::default()),
            of("id"),
            of("by"),
            now,
        );
        failed = failed.take().or(said.err());
        let d = json!({"signal": s["signal"], "value": s["value"]});
        out.push(json!({"kind": "signal.emitted", "addr": "", "path": "", "data": d}));
        true
    })?;
    failed.map_or(Ok(()), Err)
}

/// Where a task of this name stands that may be done several times: a
/// `repeat`, a `listen` or `stages`, whose `round` says which this is.
#[derive(Clone, Copy, PartialEq)]
enum Rounds {
    /// Each round of a loop.
    Loop,
    /// Each stage that is begun, whichever it is.
    Stages,
}

fn in_rounds(file: &File, name: &str) -> Option<Rounds> {
    use crate::ast::Step;
    fn within(steps: &[Step], name: &str, round: Option<Rounds>) -> Option<Rounds> {
        steps.iter().find_map(|s| {
            let round = match s {
                Step::Repeat(_) | Step::Listen(_) => Some(Rounds::Loop),
                Step::Stages(_) => Some(Rounds::Stages),
                _ => round,
            };
            match s {
                Step::Task(t) => round.filter(|_| t.name == name),
                Step::Workflow(w) => within(&w.body.steps, name, round),
                _ => (s.blocks().into_iter()).find_map(|b| within(b, name, round)),
            }
        })
    }
    let mut all = file.workflows.iter();
    all.find_map(|w| within(&w.body.steps, name, None))
}

/// Whether these two are asked in two ways of one race, and never in one.
fn are_rivals(races: &[Vec<HashSet<&str>>], a: &str, b: &str) -> bool {
    races.iter().any(|ways| {
        let holds = |n: &str| ways.iter().any(|w| w.contains(n));
        holds(a) && holds(b) && !ways.iter().any(|w| w.contains(a) && w.contains(b))
    })
}

/// Whether a race of this run was over while task `name` stood in one of its
/// ways: it may well have been stopped before it was asked anything.
fn lost_race(file: &File, journal: &Journal, name: &str) -> bool {
    fn stands(steps: &[crate::ast::Step], name: &str, racing: bool) -> bool {
        use crate::ast::Step;
        steps.iter().any(|s| match s {
            Step::Task(t) => racing && t.name == name,
            Step::Workflow(w) => stands(&w.body.steps, name, racing),
            _ => {
                let ends_others = match s {
                    Step::Race(_) => true,
                    Step::Branches(b) => {
                        (b.list.iter()).any(|b| b.stopped || crate::ast::leaves(&b.steps))
                    }
                    Step::For(f) => f.deep || f.parallel.is_some() && crate::ast::leaves(&f.steps),
                    _ => false,
                };
                let racing = racing || ends_others;
                s.blocks().into_iter().any(|b| stands(b, name, racing))
            }
        })
    }
    let over = |e: &Value| {
        let kind = e["kind"].as_str().unwrap_or("");
        matches!(
            kind,
            "race.won" | "race.failed" | "block.left" | "branch.stopped"
        )
    };
    journal.events.iter().any(over)
        && file
            .workflows
            .iter()
            .any(|w| stands(&w.body.steps, name, false))
}

impl TestHost<'_> {
    /// An answer of the script. In `leash test --crash`, one that the end of
    /// the process loses is given again.
    fn answers<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        self.answers_as(crate::crash::Asked::Anyone, f)
    }

    /// The same, of a judge or of a tool.
    fn answers_as<T>(&mut self, of: crate::crash::Asked, f: impl FnOnce(&mut Self) -> T) -> T {
        let Some(c) = self.crash.clone() else {
            return f(self);
        };
        let (asked, stands) = (self.asked.clone(), self.stands.clone());
        c.answers(of, || put_back(asked, stands), || f(self))
    }

    fn turn_said(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        let mut answered = self.scripted(req);
        // What the test says the turn costs.
        let paid = self.paid.take();
        if let (Ok(turn), Some((micros, currency))) = (&mut answered, paid) {
            let theirs = req.agent.price.as_ref().map(|p| p.2.as_str());
            if theirs != Some(currency.as_str()) {
                self.met(format!(
                    "`task {}` costs {} {currency}, and agent `{}` has no `price` in {currency}: a run counts nothing of it",
                    req.task,
                    crate::spending::written(micros),
                    req.agent.name
                ));
            }
            turn.paid = Some((micros, currency));
        }
        let messages = req
            .messages
            .iter()
            .flat_map(|m| match m {
                Msg::User(text) => vec![("engine", text.clone())],
                Msg::Earlier { agent, text, calls } => vec![(
                    crate::history::side(*agent),
                    crate::history::whole(text, calls),
                )],
                Msg::Assistant { text, calls, .. } => {
                    let mut said: Vec<String> = vec![];
                    if !text.trim().is_empty() {
                        said.push(text.clone());
                    }
                    said.extend(calls.iter().map(|c| format!("{}({})", c.name, c.args)));
                    vec![("agent", said.join("\n"))]
                }
                // What a tool answered, and what the engine says of a result
                // handed in: that it is not taken yet, and why.
                Msg::ToolResults(results) => [("tool", false), ("submit", true)]
                    .into_iter()
                    .filter_map(|(side, engine)| {
                        let of: Vec<String> = results
                            .iter()
                            .filter(|r| (r.name == "submit") == engine)
                            .map(|r| match engine {
                                true => r.content.clone(),
                                false => format!("{}: {}", r.name, r.content),
                            })
                            .collect();
                        (!of.is_empty()).then(|| (side, of.join("\n")))
                    })
                    .collect(),
            })
            .collect();
        let answer = match &answered {
            Ok(turn) if !turn.calls.is_empty() => turn
                .calls
                .iter()
                .map(|c| format!("{}({})", c.name, c.args))
                .collect::<Vec<_>>()
                .join("\n"),
            Ok(turn) => turn.text.clone(),
            Err(why) => format!("({why})"),
        };
        self.said.lock().unwrap().push(Exchange {
            path: req.path.to_string(),
            task: req.task.to_string(),
            agent: req.agent.name.clone(),
            attempt: req.attempt,
            turn: req.turn,
            system: req.system.to_string(),
            messages,
            shape: req
                .tools
                .iter()
                .find(|t| t.name == "submit")
                .map(|t| t.schema.clone())
                .unwrap_or(Value::Null),
            tools: req
                .tools
                .iter()
                .filter(|t| t.name != "submit")
                .map(|t| t.name.clone())
                .collect(),
            answer,
        });
        answered
    }

    fn id_given_said(&mut self, name: &str) -> Option<Value> {
        let e = self.test.steps.iter().find_map(|s| match s {
            TestStep::Given(n, e) if n == name => Some(e),
            _ => None,
        })?;
        // One text is the first it makes; a list, the first ones in order.
        let mut asked = self.asked.lock().unwrap();
        let n = asked.entry(format!("given\u{0}{name}")).or_default();
        *n += 1;
        match eval_in(self.file, e, &Value::Null).ok()? {
            Value::Array(all) => all.get(*n - 1).cloned(),
            v if *n == 1 => Some(v),
            _ => None,
        }
    }

    fn given_whole_said(&mut self, name: &str) -> Option<Value> {
        let said = self.test.steps.iter().find_map(|s| match s {
            TestStep::Given(n, e) if n == name => eval_in(self.file, e, &Value::Null).ok(),
            _ => None,
        })?;
        // The list is one answer: all of it is used.
        let mut asked = self.asked.lock().unwrap();
        asked.insert(format!("given\u{0}{name}"), usize::MAX);
        Some(said)
    }

    fn tool_was_late_said(&mut self, full: &str, args: &Value) {
        let short = full.rsplit('.').next().unwrap_or(full);
        if self.tape.is_some() {
            return;
        }
        let lines = self.lines_of(short);
        if let Ok(Some(i)) = self.pick(lines, args, &format!("tool {short}")) {
            let mut asked = self.asked.lock().unwrap();
            *asked.entry(format!("{i}\u{0}{args}")).or_default() += 1;
        }
    }

    fn tool_keyed_said(&mut self, full: &str, args: &Value, key: &str) -> Result<Value, String> {
        let own = match self.answers_for(full) {
            true => None,
            false => self.dbs.tool(self.file, full),
        };
        let Some((ep, tool, db)) = own else {
            return self.tool(full, args);
        };
        crate::db::query(
            (&db.dsn, &crate::tls::Certs::of(self.file)),
            None,
            tool,
            args,
            &self.dbs.tenant,
            crate::live::call_limit(ep),
            self.file,
            (full, key),
        )
    }

    fn tool_said(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        let short = full.rsplit('.').next().unwrap_or(full);
        if let Some(tape) = &self.tape {
            return tape.lock().unwrap().tool(short, args);
        }
        let lines = self.lines_of(short);
        // A tool's `when` reads the call's arguments by name.
        let at = self.pick(lines, args, &format!("tool {short}"))?;
        match at.map(|i| &self.test.steps[i]) {
            Some(TestStep::Tool(_, says, _)) => {
                // Each call made with the same arguments takes the next: an
                // item of a `parallel` loop has its own, whichever comes first.
                let nth = {
                    let mut asked = self.asked.lock().unwrap();
                    let line = at.unwrap_or(0);
                    let n = asked.entry(format!("{line}\u{0}{args}")).or_insert(0usize);
                    *n += 1;
                    *n - 1
                };
                if let Some(line) = at {
                    let mut parts = self.parts.lock().unwrap();
                    let got = parts.entry(line).or_insert(0);
                    *got = nth.max(*got);
                }
                let mut said = &says[nth.min(says.len() - 1)];
                while let ToolSays::Takes(_, then) = said {
                    said = then;
                }
                match said {
                    ToolSays::Fails(e) => {
                        let why = as_a_service(text_in(self.file, e, &Value::Null)?);
                        match nothing_there(self.file, full, &why) {
                            true => Ok(Value::Null),
                            false => Err(why),
                        }
                    }
                    said => {
                        let v = eval_in(self.file, said.expr(), &Value::Null)?;
                        match crate::reply::ends(self.file, full) {
                            true => crate::reply::as_read(short, v),
                            false => Ok(v),
                        }
                    }
                }
            }
            // The run hears of it as of any tool that failed, and may well go
            // on without: the test is told all the same.
            _ if self.answers_for(full) => {
                let call = crate::expr::one_line(&args.to_string());
                self.met(format!(
                    "`{short}` was called with {call}, and no `tool {short}` line of the test answers that"
                ));
                Err(format!(
                    "no `tool {short}` line of this test answers this call ({call})"
                ))
            }
            _ => {
                let mut of_a_db = self.file.tools.iter().filter(|e| e.db);
                let set = full.split_once('.').map_or("", |f| f.0);
                let or = match of_a_db.any(|e| e.name == set) {
                    true => format!("; or say what its database holds, `given db {set} holds ...`, and its own query is played"),
                    false => String::new(),
                };
                self.met(format!(
                    "tool `{short}` was called, but the test does not say what it answers: add `tool {short} returns ...`, or `tool {short} fails \"...\"`{or}"
                ));
                Err(format!(
                    "this test does not say what tool `{short}` returns"
                ))
            }
        }
    }

    fn pick_one_said(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        _: &str,
        _: &[Value],
    ) -> Option<(usize, String)> {
        if let Some(tape) = &self.tape {
            return tape.lock().unwrap().pick(&agent.name, task);
        }
        let lines: Vec<(&Option<String>, usize, &Option<String>)> = self
            .test
            .steps
            .iter()
            .filter_map(|s| match s {
                TestStep::Pick(n, by, k, why) if n == task => Some((by, *k, why)),
                _ => None,
            })
            .collect();
        let named: Vec<_> = lines
            .iter()
            .filter(|(by, _, _)| by.as_deref() == Some(agent.name.as_str()))
            .collect();
        let mine: Vec<_> = if named.is_empty() {
            lines.iter().filter(|(by, _, _)| by.is_none()).collect()
        } else {
            named
        };
        if mine.is_empty() {
            return None;
        }
        let nth = {
            let mut asked = self.asked.lock().unwrap();
            let n = asked
                .entry(format!("{task}\u{0}{}\u{0}pick", agent.name))
                .or_insert(0usize);
            let at = *n;
            *n += 1;
            at
        };
        let (_, k, why) = mine[nth.min(mine.len() - 1)];
        Some((*k, (**why).clone().unwrap_or_default()))
    }
}

impl Host for TestHost<'_> {
    fn fork(&self) -> Option<Box<dyn Host + '_>> {
        // The same script, and one shared record of what was called.
        Some(Box::new(TestHost {
            file: self.file,
            test: self.test,
            called: self.called.clone(),
            unscripted: self.unscripted.clone(),
            said: self.said.clone(),
            played: self.played.clone(),
            asked: self.asked.clone(),
            parts: self.parts.clone(),
            stands: self.stands.clone(),
            paid: None,
            open: self.open.clone(),
            tape: self.tape.clone(),
            dbs: self.dbs.clone(),
            crash: self.crash.clone(),
        }))
    }

    /// No model is asked in a test: the stand-in that hashes words takes the
    /// place of every embedding model (`knowledge::stand_in`).
    fn embed(&mut self, _: &AgentDecl, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|t| crate::knowledge::stand_in(t))
            .collect())
    }

    fn turn(&mut self, req: &TurnRequest) -> Result<Turn, String> {
        self.answers(|me| me.turn_said(req))
    }

    fn asks(&mut self, name: &str, id: &str, scope: &Value) {
        let mut holds = Ok(vec![]);
        for (i, s) in self.test.steps.iter().enumerate() {
            let TestStep::Answer(n, _, _, Some(when), _) = s else {
                continue;
            };
            if n != name {
                continue;
            }
            match (eval_in(self.file, when, scope), &mut holds) {
                (Ok(Value::Bool(true)), Ok(lines)) => lines.push(i),
                (Ok(Value::Bool(false)), _) | (_, Err(_)) => {}
                (Ok(v), _) => {
                    holds = Err(format!(
                        "the `when` of `answer {n}` is {v}, not true or false"
                    ))
                }
                // A name only the inputs of another tool have (the checker
                // knows them all): this question is not the one meant.
                (Err(m), _) if m.ends_with("is not defined here") => {}
                (Err(m), _) => holds = Err(format!("the `when` of `answer {n}`: {m}")),
            }
        }
        self.open.lock().unwrap().insert(id.to_string(), holds);
    }

    fn not_asked(&mut self, path: &str, attempt: u32) {
        let part = self.begins(path, attempt);
        let still = Stand {
            attempt,
            first: part,
            part,
            called: false,
            before: true,
            cut: false,
        };
        self.stands.lock().unwrap().insert(path.to_string(), still);
    }

    fn takes(&mut self, at: (&str, &str), attempt: u32, scope: &Value) -> u64 {
        if let Some(tape) = &self.tape {
            return tape.lock().unwrap().takes(at.1);
        }
        let said = self.said_of(at, attempt, scope);
        let takes = said.and_then(|a| a.takes.as_deref());
        let takes = takes.and_then(crate::expr::duration_ms);
        let takes = takes.unwrap_or(0).max(0) as u64;
        // One that is not waited for to its end has had this part all the
        // same.
        if takes > 0 {
            let first = self.begins(at.0, attempt.max(1));
            let mut all = self.stands.lock().unwrap();
            let s = all.entry(at.0.to_string()).or_default();
            if s.attempt < attempt.max(1) {
                *s = Stand {
                    attempt: attempt.max(1),
                    first,
                    part: first,
                    ..Stand::default()
                };
            }
        }
        takes
    }

    fn tried_anew(&mut self, path: &str, names: &[&str], from: &str, to: &str) {
        let mut all = self.stands.lock().unwrap();
        let anew: Vec<(String, Stand)> = all
            .iter()
            .filter_map(|(at, s)| {
                let rest = at.strip_prefix(path)?.strip_prefix('/')?;
                let (name, rest) = rest.split_at(rest.find('[')?);
                let rest = rest.strip_prefix(from).filter(|_| names.contains(&name))?;
                let s = Stand {
                    attempt: 0,
                    first: s.part,
                    part: s.part,
                    called: false,
                    before: s.before && s.attempt > 0,
                    cut: false,
                };
                Some((format!("{path}/{name}{to}{rest}"), s))
            })
            .collect();
        for (at, s) in anew {
            all.entry(at).or_insert(s);
        }
    }

    fn so_far(&mut self, at: (&str, &str), attempt: u32, scope: &Value) -> Option<String> {
        if let Some(tape) = &self.tape {
            return tape.lock().unwrap().so_far(at.1);
        }
        let e = self.said_of(at, attempt, scope)?.so_far.clone()?;
        text_in(self.file, &e, scope).ok()
    }

    fn setting(&mut self, name: &str, var: &str, other: Option<String>) -> Option<String> {
        let given = self.test.steps.iter().find_map(|s| match s {
            TestStep::Given(n, e) if n == name => eval_in(self.file, e, &Value::Null).ok(),
            _ => None,
        });
        let said = given.as_ref().and_then(Value::as_str).map(String::from);
        said.or(other).or_else(|| Some(var.to_string()))
    }

    fn id_given(&mut self, name: &str) -> Option<Value> {
        self.answers(|me| me.id_given_said(name))
    }

    fn key(&mut self, k: &crate::ast::KeyVar) -> Result<String, String> {
        Ok(crate::seals::of_a_test(&k.var))
    }

    fn given_whole(&mut self, name: &str) -> Option<Value> {
        self.answers(|me| me.given_whole_said(name))
    }

    fn tool_was_late(&mut self, full: &str, args: &Value) {
        self.answers(|me| me.tool_was_late_said(full, args))
    }

    fn tool_takes(&mut self, full: &str, args: &Value) -> u64 {
        let short = full.rsplit('.').next().unwrap_or(full);
        let lines = self.lines_of(short);
        if self.tape.is_some() || lines.is_empty() {
            return 0;
        }
        let Ok(Some(i)) = self.pick(lines, args, &format!("tool {short}")) else {
            return 0;
        };
        let TestStep::Tool(_, says, _) = &self.test.steps[i] else {
            return 0;
        };
        let nth = self
            .asked
            .lock()
            .unwrap()
            .get(&format!("{i}\u{0}{args}"))
            .copied();
        let takes = says[nth.unwrap_or(0).min(says.len() - 1)].takes();
        takes.and_then(crate::expr::duration_ms).unwrap_or(0).max(0) as u64
    }

    fn tool_spec(&mut self, full: &str) -> ToolSpec {
        open_spec(full)
    }

    fn hands_over(&mut self, block: &str) -> Result<(), String> {
        match &self.tape {
            Some(tape) => tape.lock().unwrap().hands_over(block),
            None => self.sent_by(block),
        }
    }

    fn writes_files(&self) -> bool {
        false
    }

    fn answers_for(&self, full: &str) -> bool {
        let short = full.rsplit('.').next().unwrap_or(full);
        if let Some(tape) = &self.tape {
            return tape.lock().unwrap().answers_for(short);
        }
        self.test
            .steps
            .iter()
            .any(|s| matches!(s, TestStep::Tool(n, _, _) if n == short))
    }

    fn in_database(&mut self, full: &str, key: &str) -> Option<bool> {
        let (ep, _, db) = self.dbs.tool(self.file, full)?;
        let certs = crate::tls::Certs::of(self.file);
        let limit = crate::live::call_limit(ep);
        let tenant = &self.dbs.tenant;
        let done = crate::db::done((&db.dsn, &certs), None, tenant, limit, (full, key));
        Some(done.unwrap_or(false))
    }

    /// A tool of a database the test filled plays its own query on it, where
    /// no `tool` line of the test answers for it.
    fn tool_keyed(&mut self, full: &str, args: &Value, key: &str) -> Result<Value, String> {
        // What a database was given under a key it is not given again.
        let of = match self.dbs.tool(self.file, full).is_some() && !self.answers_for(full) {
            true => crate::crash::Asked::Anyone,
            false => crate::crash::Asked::Tool(full),
        };
        self.answers_as(of, |me| me.tool_keyed_said(full, args, key))
    }

    fn tool(&mut self, full: &str, args: &Value) -> Result<Value, String> {
        let of = crate::crash::Asked::Tool(full);
        self.answers_as(of, |me| me.tool_said(full, args))
    }

    fn judge(&mut self, agent: &AgentDecl, task: &str, p: &str, o: &Value) -> Option<bool> {
        self.judge_why(agent, task, p, o).map(|v| v.0)
    }

    fn judge_why(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        _: &str,
        _: &Value,
    ) -> Option<(bool, String)> {
        self.scripted_judge(agent, task).map(|(v, why, _)| (v, why))
    }

    fn judge_kit(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        _: &str,
        _: &Value,
        kit: &crate::host::JudgeKit,
    ) -> Option<crate::host::Said> {
        // What it is shown is on the journal; the script says what it answers.
        self.scripted_judge(agent, task)
            .map(|(pass, why, sure)| crate::host::Said {
                pass,
                why,
                sure: kit.sure.then_some(sure),
            })
    }

    fn pick_one(
        &mut self,
        agent: &AgentDecl,
        task: &str,
        p0: &str,
        p1: &[Value],
    ) -> Option<(usize, String)> {
        self.answers(|me| me.pick_one_said(agent, task, p0, p1))
    }

    fn handler(&mut self, call: &Call) -> Result<(), String> {
        self.called.lock().unwrap().push(call.handler.clone());
        Ok(())
    }
}

/// What a memory or a session held of one subject before the run.
fn given_kept(
    file: &File,
    board: &dyn crate::board::Board,
    name: &str,
    key: &Expr,
    value: &Expr,
    at: u64,
) -> Result<(), String> {
    use crate::keep::Op;
    use crate::memory::Mop;
    // `given refund("A-17") = "refunded"`: a tool done once by an input,
    // already done for that value before the run.
    if let (Some(Some(_)), Some(full)) = (file.once_of(name), file.full_tool(name)) {
        let k = eval_in(file, key, &Value::Null)?;
        let k = crate::once::value_text(&k).ok_or("the value names nothing")?;
        let answer = match eval_in(file, value, &Value::Null)? {
            Value::String(t) => t,
            other => other.to_string(),
        };
        crate::once::record(board, &full, &k, &answer, "a test")?;
        return Ok(());
    }
    let named = eval_in(file, key, &Value::Null)?;
    let key = crate::memory::key_of(&named)?;
    let mut v = eval_in(file, value, &Value::Null)?;
    // Whose it is need not be said twice.
    if let (Some(m), Some(rec)) = (file.memory(name), v.as_object_mut()) {
        rec.entry(m.by.clone()).or_insert(named);
    }
    let ty = crate::memory::read_type(file, name)
        .ok_or_else(|| format!("no memory or session `{name}`"))?;
    crate::expr::fit(&mut v, &ty, file)
        .map_err(|m| format!("not a {}: {m}", crate::expr::type_name(&ty)))?;
    let stored = if file.session(name).is_some() {
        json!({"turns": v})
    } else {
        v
    };
    let got = crate::board::kept(
        board,
        "",
        &Op::Memory(Mop::Get {
            memory: name.into(),
            key: key.clone(),
        }),
        0,
    )?;
    crate::board::kept(
        board,
        "",
        &Op::Memory(Mop::Put {
            was: false,
            memory: name.into(),
            key,
            value: stored,
            expect: got["version"].as_u64().unwrap_or(0),
            run: "a test".into(),
        }),
        at,
    )?;
    Ok(())
}

/// What a queue knows of an item beside its fields, as `given queue` says it.
const KNOWN_OF_AN_ITEM: [&str; 14] = [
    "state", "priority", "due", "expires", "assignee", "stage", "next", "evidence", "reopened",
    "attempts", "failed", "reason", "until", "handoff",
];

/// The fields the items of a queue have of their own.
pub(crate) fn own_fields(file: &File, q: &crate::ast::QueueDecl) -> Vec<String> {
    match &q.ty {
        crate::ast::Type::Named(b) => file
            .type_decl(b)
            .map(|t| t.fields.iter().map(|(n, _)| n.clone()).collect())
            .unwrap_or_default(),
        _ => vec![],
    }
}

/// The items of a `given queue`, and beside each what is said of it that is
/// the queue's to know: `Lead { email: "a@b.c", state: "done" }` is a Lead,
/// and it is done.
pub(crate) fn apart(list: &Expr, own: &[String]) -> (Expr, Vec<Vec<(String, Expr)>>) {
    use crate::ast::StructItem;
    let one = |e: &Expr| match e {
        Expr::Struct(name, fields) if !name.is_empty() => {
            let (mut kept, mut beside) = (vec![], vec![]);
            for f in fields {
                match f {
                    StructItem::Field(k, x)
                        if KNOWN_OF_AN_ITEM.contains(&k.as_str())
                            && !own.iter().any(|f| f == k) =>
                    {
                        beside.push((k.clone(), x.clone()))
                    }
                    _ => kept.push(f.clone()),
                }
            }
            (Expr::Struct(name.clone(), kept), beside)
        }
        _ => (e.clone(), vec![]),
    };
    match list {
        Expr::List(items) => {
            let (items, beside) = items.iter().map(one).unzip();
            (Expr::List(items), beside)
        }
        _ => {
            let (e, beside) = one(list);
            (e, vec![beside])
        }
    }
}

/// `given queue fixes has [...]`: each item put on the test's board as an
/// earlier run would have left it. A field the queue's type does not have
/// is what the queue knows of the item.
fn given_queue(
    file: &File,
    board: &dyn crate::board::Board,
    queue: &str,
    list: &Expr,
    now: u64,
) -> Result<(), String> {
    let q = file
        .queue(queue)
        .ok_or_else(|| format!("no queue `{queue}`"))?;
    let own = own_fields(file, q);
    let (list, beside) = apart(list, &own);
    let v = eval_in(file, &list, &Value::Null)?;
    let mut items = match v {
        Value::Array(a) => a,
        one @ Value::Object(_) => vec![one],
        other => return Err(format!("a list of items, and got {other}")),
    };
    for (item, more) in items.iter_mut().zip(beside) {
        for (k, e) in more {
            let known = eval_in(file, &e, &Value::Null)?;
            if let Some(o) = item.as_object_mut() {
                o.insert(k, known);
            }
        }
    }
    let zone = crate::zone::of_run(file, &Value::Null);
    let moment = |v: &Value, what: &str| -> Result<Value, String> {
        match v {
            Value::Null => Ok(Value::Null),
            Value::String(t) if t.is_empty() => Ok(Value::Null),
            Value::String(t) => crate::keep::moment(t, zone.as_deref())
                .map(|ms| json!(ms))
                .ok_or_else(|| format!("`{what}` is a date or a moment, and got {t:?}")),
            other => Err(format!("`{what}` is a date or a moment, and got {other}")),
        }
    };
    for raw in items {
        let Value::Object(mut o) = raw else {
            return Err("an item is a record".into());
        };
        let mut engine = Map::new();
        for k in KNOWN_OF_AN_ITEM {
            if !own.iter().any(|f| f == k) {
                if let Some(x) = o.remove(k) {
                    engine.insert(k.into(), x);
                }
            }
        }
        // Carried as the test begins, where it says no time of its own: for
        // as long as its queue says.
        let open = !matches!(
            engine.get("state").and_then(Value::as_str),
            Some("done" | "blocked")
        );
        let (long, to) = match &q.expires {
            Some((long, to)) => (crate::expr::duration_ms(long), to.as_deref()),
            None => (None, None),
        };
        let expires = match engine.get("expires") {
            Some(at) => moment(at, "expires")?,
            None => json!(long.filter(|_| open).map(|ms| now + ms.max(0) as u64)),
        };
        let mut value = Value::Object(o);
        crate::expr::fit(&mut value, &q.ty, file)
            .map_err(|m| format!("not a {}: {m}", crate::expr::type_name(&q.ty)))?;
        let id = crate::keep::identity(&value, &q.by)?;
        let state = engine
            .get("state")
            .and_then(|s| s.as_str())
            .unwrap_or("ready")
            .to_string();
        if !["ready", "deferred", "taken", "done", "blocked"].contains(&state.as_str()) {
            return Err(format!(
                "`state` is ready, deferred, taken, done or blocked, and got {state:?}"
            ));
        }
        let priority = engine
            .get("priority")
            .and_then(|s| s.as_str())
            .unwrap_or("normal")
            .to_string();
        if !crate::ast::PRIORITIES.contains(&priority.as_str()) {
            return Err(format!(
                "`priority` is urgent, high, normal or low, and got {priority:?}"
            ));
        }
        let until = match moment(engine.get("until").unwrap_or(&Value::Null), "until")? {
            Value::Null => Value::Null,
            at => json!({"at": at}),
        };
        let handoff = match engine.get("handoff") {
            None | Some(Value::Null) => Value::Null,
            Some(h) => {
                let at = match moment(&h["at"], "handoff.at")? {
                    Value::Null => json!(now),
                    t => t,
                };
                json!({
                    "from": h["from"], "by": h["by"].as_str().unwrap_or("a test"), "run": "a test", "at": at,
                    "accept_by": moment(&h["accept_by"], "handoff.accept_by")?,
                    "done_by": moment(&h["done_by"], "handoff.done_by")?,
                    "notify": h["notify"], "message": h["message"].as_str().unwrap_or(""),
                    "accepted_at": if h["accepted"] == true { json!(at) } else { Value::Null },
                    "refused": null, "escalated": [],
                })
            }
        };
        let event = match state.as_str() {
            "deferred" => "deferred",
            "taken" => "taken",
            "done" => "done",
            "blocked" => "blocked",
            _ => "added",
        };
        let item = json!({
            "id": id, "value": value, "state": state, "until": until,
            "attempts": engine.get("attempts").cloned().unwrap_or(json!(if state == "taken" { 1 } else { 0 })),
            "failed": engine.get("failed").cloned().unwrap_or(json!(0)),
            "reason": engine.get("reason").cloned().unwrap_or(json!("")),
            "taken_by": if state == "taken" { json!("an earlier run") } else { Value::Null },
            "by": "a test", "created": now, "updated": now,
            "history": [{"at": now, "run": "a test", "event": if handoff.is_null() { event } else { "handed in" }, "reason": ""}],
            "priority": priority, "due": moment(engine.get("due").unwrap_or(&Value::Null), "due")?,
            "expires": expires, "gone": {"to": to},
            "assignee": engine.get("assignee").cloned().unwrap_or(json!("")),
            "stage": engine.get("stage").cloned().unwrap_or(json!("")),
            "next": engine.get("next").cloned().unwrap_or(json!("")),
            "evidence": engine.get("evidence").cloned().unwrap_or(json!([])),
            "reopened": engine.get("reopened").cloned().unwrap_or(json!(0)),
            "handoff": handoff,
        });
        crate::board::kept(
            board,
            "",
            &crate::keep::Op::Load {
                queue: queue.to_string(),
                item,
            },
            now,
        )?;
    }
    Ok(())
}

/// `given account("ana") done after 10m returns State { ... }`.
fn given_run(
    file: &File,
    g: &crate::ast::GivenRun,
    start: u64,
) -> Result<crate::runtime::others::Given, String> {
    let w = file
        .workflow(&g.workflow)
        .ok_or("there is no such workflow")?;
    let which = eval_in(file, &g.which, &Value::Null)?;
    let value = |e: &Option<Expr>, ty: Option<&Type>| -> Result<Value, String> {
        let Some(e) = e else { return Ok(Value::Null) };
        let mut v = eval_in(file, e, &Value::Null)?;
        if let Some(ty) = ty {
            crate::expr::fit(&mut v, ty, file)?;
        }
        Ok(v)
    };
    let shows = w.body.shows.as_ref().map(|(t, _)| t);
    let (shown, result) = (
        value(&g.shows, shows)?,
        value(&g.returns, Some(&w.out_type))?,
    );
    if g.state == "done" && result.is_null() && !matches!(w.out_type, Type::Optional(_)) {
        return Err(format!(
            "a run that is done gave something: `returns ...`, of type `{}`",
            crate::expr::type_name(&w.out_type)
        ));
    }
    let why = value(&g.why, Some(&Type::Text))?;
    let after = g.after.as_deref().and_then(crate::expr::duration_ms);
    let from = start + after.unwrap_or(0) as u64;
    let over = matches!(g.state.as_str(), "done" | "failed" | "cancelled");
    let moment = |ms: u64| {
        chrono::DateTime::from_timestamp_millis(ms as i64)
            .map(|t| json!(t.format("%Y-%m-%dT%H:%M:%SZ").to_string()))
            .unwrap_or(Value::Null)
    };
    // The id of a run that is of something is any: it is named by that.
    let run = match (&w.body.one_per, which.as_str()) {
        (None, Some(id)) => id.to_string(),
        _ => format!(
            "{}-of-{}",
            g.workflow,
            crate::expr::short(&which, 60).replace('"', "")
        ),
    };
    Ok(crate::runtime::others::Given {
        workflow: g.workflow.clone(),
        which,
        stands: json!({
            "state": g.state, "alive": !over, "run": run, "shown": shown, "result": result,
            "error": why, "asks": [], "began": moment(start),
            "ended": if over { moment(from) } else { Value::Null },
        }),
        from: if after.is_some() { from } else { 0 },
        after: None,
        begun: w.body.one_per.is_some(),
        asked_as: String::new(),
        // One that is `done after 15m` is at work until then.
        at_work: g.state != "waiting" && (!over || after.is_some()),
    })
}

/// What a run says to another in a test: one that runs hears a word, and one
/// that is told to stop has stopped.
fn reacher(runs: crate::runtime::others::Runs) -> crate::others::Reacher<'static> {
    Arc::new(move |ask| {
        let mut all = runs.lock().unwrap_or_else(|e| e.into_inner());
        let one = all
            .runs
            .iter_mut()
            .rev()
            .find(|g| g.workflow == ask.workflow && g.stands["run"] == ask.run.as_str());
        let Some(one) = one else { return Ok(false) };
        if ask.tell.is_some() {
            return Ok(one.at_work);
        }
        let s = &mut one.stands;
        (s["state"], s["alive"], s["error"]) =
            (json!("cancelled"), json!(false), json!(ask.reason));
        (s["result"], s["ended"]) = (Value::Null, s["began"].clone());
        s["stopped_by"] = json!(ask.role);
        s["stopped_from"] = json!(ask.step());
        one.from = 0;
        Ok(true)
    })
}

/// What an expectation can read: the run's result and the team's figures.
fn scope_after(
    file: &File,
    wf: &str,
    holder: &str,
    result: &Value,
    (board, journal): (&dyn crate::board::Board, &Journal),
    now: u64,
) -> Value {
    use crate::keep::Op;
    let case = crate::until::case(&journal.events, None);
    let mut scope = Map::new();
    scope.insert("result".into(), result.clone());
    // What the workflow kept, as the run left it; and each queue's items,
    // each as its fields with `id`, `state`, `attempts` and `reason`.
    if let Some(w) = file.workflow(wf) {
        let kept = crate::board::kept(
            board,
            "",
            &Op::Notes {
                workflow: holder.to_string(),
            },
            0,
        )
        .unwrap_or_default();
        for n in &w.body.notes {
            if let Some(h) = kept.get(&n.name) {
                let v = crate::expr::whole(h["value"].clone(), &n.ty, file);
                scope.insert(n.name.clone(), v);
            }
        }
    }
    // Each shared set, as a record of its notes as the run left them (what
    // was never written reads as its start).
    for set in &file.shared_notes {
        let of = Op::Notes {
            workflow: set.name.clone(),
        };
        let kept = match set.per_run {
            true => case[&set.name].clone(),
            false => crate::board::kept(board, "", &of, 0).unwrap_or_default(),
        };
        let mut rec = Map::new();
        for n in &set.notes {
            let v = match kept.get(&n.name) {
                Some(h) => crate::expr::whole(h["value"].clone(), &n.ty, file),
                None => eval_in(file, &n.default, &Value::Null).unwrap_or(Value::Null),
            };
            rec.insert(n.name.clone(), v);
        }
        scope.insert(set.name.clone(), Value::Object(rec));
    }
    for q in &file.queues {
        let items = crate::board::kept(
            board,
            "",
            &Op::Items {
                queue: q.name.clone(),
            },
            0,
        )
        .unwrap_or_default();
        let own: Vec<String> = match &q.ty {
            crate::ast::Type::Named(b) => file
                .type_decl(b)
                .map(|t| t.fields.iter().map(|(n, _)| n.clone()).collect())
                .unwrap_or_default(),
            _ => vec![],
        };
        let owner = q.owner.clone().unwrap_or_default();
        let list: Vec<Value> = items
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| {
                let v = crate::keep::view_as(i, now, &owner, &own);
                let mut v = crate::expr::whole(v, &q.ty, file);
                if let Some(o) = v.as_object_mut() {
                    o.insert("id".into(), i["id"].clone());
                    o.insert("state".into(), i["state"].clone());
                    // Where its handoff stands, and what it went through.
                    let h = &i["handoff"];
                    o.insert("accepted".into(), json!(h["accepted_at"].is_u64()));
                    o.insert("escalated".into(), json!(crate::keep::has_escalated(i)));
                    o.insert("refused".into(), json!(h["refused"].is_object()));
                    // (A field of the item's own type keeps its name.)
                    for (k, v) in [
                        ("by", json!(i["by"].as_str().unwrap_or(""))),
                        ("failed", json!(i["failed"].as_u64().unwrap_or(0))),
                        ("aside", json!(crate::keep::is_aside(i))),
                    ] {
                        if !own.iter().any(|f| f == k) {
                            o.insert(k.into(), v);
                        }
                    }
                    o.insert("handed_by".into(), json!(h["by"].as_str().unwrap_or("")));
                    let events: Vec<Value> = i["history"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|e| e["event"].clone())
                        .collect();
                    o.insert("history".into(), Value::Array(events));
                }
                v
            })
            .collect();
        scope.insert(q.name.clone(), Value::Array(list));
    }
    // What is remembered: each memory as the list of what it holds of its
    // subjects, by key; each session as the list of its conversations, each
    // the list of its turns.
    for name in file
        .memories
        .iter()
        .map(|m| &m.name)
        .chain(file.sessions.iter().map(|s| &s.name))
    {
        let all = crate::board::kept(
            board,
            "",
            &Op::Memory(crate::memory::Mop::List {
                memory: name.clone(),
            }),
            0,
        )
        .unwrap_or_default();
        let list: Vec<Value> = all
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["erased"] != true)
            .map(|e| {
                if file.session(name).is_some() {
                    e["value"]["turns"].clone()
                } else {
                    e["value"].clone()
                }
            })
            .collect();
        let list = match crate::memory::read_type(file, name) {
            Some(ty) if file.session(name).is_none() => {
                crate::expr::whole(list.into(), &Type::List(Box::new(ty)), file)
            }
            _ => Value::Array(list),
        };
        scope.insert(name.clone(), list);
    }
    let posted = board.read().unwrap_or_default();
    for m in file.team.iter().flat_map(|t| &t.metrics) {
        scope.insert(
            m.name.clone(),
            posted
                .get(&m.name)
                .cloned()
                .unwrap_or_else(|| m.start.clone()),
        );
    }
    Value::Object(scope)
}

/// A step's address as numbers, so `1.2[2].3` comes after `1.2[1].3` and
/// `1.10` after `1.9`.
pub(crate) fn plan_order(addr: &str) -> Vec<u64> {
    addr.split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or(u64::MAX))
        .collect()
}

/// `rule refunds set auto as owner when cents <= 5000`, carried out on the
/// test's board as a person would from the command line.
fn set_rule(
    file: &File,
    test: &TestDecl,
    board: &dyn crate::board::Board,
    step: &TestStep,
) -> Result<(), String> {
    let TestStep::RuleSet {
        rule,
        level,
        role,
        when,
        scope,
        ..
    } = step
    else {
        return Ok(());
    };
    let r = crate::autonomy::rule(file, rule)?;
    let role = role.clone().unwrap_or_else(|| {
        r.bounds
            .first()
            .map(|b| b.role.clone())
            .or_else(|| {
                r.arms.iter().find_map(|a| match &a.level {
                    crate::ast::Level::Ask(w) => Some(w.clone()),
                    _ => None,
                })
            })
            .unwrap_or_else(|| test.role.clone())
    });
    let said = match level {
        Some(l) => format!("rule {rule} set {l}"),
        None => format!("rule {rule} reset"),
    };
    let scope = crate::autonomy::parse_scope(file, r, scope).map_err(|m| format!("{said}: {m}"))?;
    match level {
        Some(l) => crate::autonomy::set_for(
            file,
            board,
            rule,
            l,
            when.as_deref(),
            &scope,
            &role,
            "",
            "test",
        ),
        None => crate::autonomy::reset_for(file, board, rule, &scope, &role, "", "test"),
    }
    .map(|_| ())
    .map_err(|m| format!("{said}: {m}"))
}

/// `prospection/prepare/one_contact[3]/write` -> `write`
pub(crate) fn step_name(path: &str) -> &str {
    let last = path.rsplit('/').next().unwrap_or(path);
    last.split('[').next().unwrap_or(last)
}

/// One asking of a question: a step asked again in a later round is another.
fn asked_as(ask: &Value) -> String {
    let d = &ask["data"];
    format!("{} {}", d["id"].as_str().unwrap_or(""), d["n"])
}

fn reads_result(e: &Expr) -> bool {
    let mut read = vec![];
    crate::expr::reads(e, &mut vec![], &mut read);
    read.iter().any(|n| n == "result")
}

/// What is said to one who answers a question of this name that the run
/// asked, and asks no more: none where it never asked it, or still does.
fn asked_no_more(journal: &Journal, name: &str, choice: &str) -> Option<String> {
    let named = |e: &Value| step_name(e["path"].as_str().unwrap_or("")) == name;
    if journal.pending().iter().any(named) {
        return None;
    }
    let mut asks = journal.of_kind("ask.waiting").filter(|e| named(e));
    let ask = asks.next_back()?;
    let id = ask["data"]["id"].as_str()?;
    let role = ask["data"]["roles"][0].as_str().unwrap_or("");
    let mut j = Journal::of_a_test(&journal.plan, journal.events.clone());
    j.record_answer_as(id, choice, None, role, None).err()
}

/// What is said of an `answer` no question took.
fn never(file: &File, due: &Dues, name: &str, choice: &str, s: &TestStep) -> String {
    match s {
        TestStep::Answer(_, _, _, Some(_), _) => {
            format!("`answer {name} when ... with {choice}` was for no question: its `when` held for none")
        }
        _ => format!(
            "`answer {name} with {choice}` was never asked for{}",
            in_one_begun(file, due, name)
        ),
    }
}

/// Where a line of the test is for a step of a run that was begun, and that
/// no line plays: what does.
fn in_one_begun(file: &File, due: &Dues, step: &str) -> String {
    fn has(steps: &[Step], name: &str) -> bool {
        steps.iter().any(|s| {
            let its = match s {
                Step::Task(t) => t.name == name,
                Step::Ask(a) => a.out_name == name,
                _ => false,
            };
            its || s.blocks().into_iter().any(|b| has(b, name))
        })
    }
    let due = due.lock().unwrap();
    let mut names = due.left.iter().map(|d| &d.spawn.workflow);
    let one = names.find(|w| (file.workflow(w)).is_some_and(|w| has(&w.body.steps, step)));
    one.map_or(String::new(), |w| {
        format!(": a run of `{w}` was begun, and is a run of its own: `run begun {w}` plays it")
    })
}

pub fn run_test(file: &File, plan: &str, test: &TestDecl) -> TestReport {
    // A set that is all its server lists has, in a test, what it speaks for.
    let spelled = crate::whole::of_test(file, test);
    run_test_debugged(spelled.as_ref().unwrap_or(file), plan, test, None)
}

/// A test that says how a run begins, played from the answers of a run that
/// was recorded (see `recorded`).
pub(crate) fn run_recorded(
    file: &File,
    plan: &str,
    test: &TestDecl,
    tape: Arc<Mutex<crate::recorded::Tape>>,
) -> TestReport {
    play(file, plan, test, None, Some(tape), Trial::None)
}

/// A test whose process ends at one line, and whose run is taken up again:
/// `leash test --crash`.
pub(crate) fn run_test_ended(
    file: &File,
    plan: &str,
    test: &TestDecl,
    crash: Arc<crate::crash::Crash>,
) -> TestReport {
    let spelled = crate::whole::of_test(file, test);
    let file = spelled.as_ref().unwrap_or(file);
    play(file, plan, test, None, None, Trial::Crash(crash))
}

/// A test, what plays side by side in it in one order of many: `leash test
/// --orders`.
pub(crate) fn run_test_in_order(
    file: &File,
    plan: &str,
    test: &TestDecl,
    orders: Arc<crate::orders::Orders>,
) -> TestReport {
    let spelled = crate::whole::of_test(file, test);
    let file = spelled.as_ref().unwrap_or(file);
    play(file, plan, test, None, None, Trial::Orders(orders))
}

/// What is tried with a test besides whether it holds.
enum Trial {
    None,
    Crash(Arc<crate::crash::Crash>),
    Orders(Arc<crate::orders::Orders>),
}

/// A test played with a debugger told of each step and event: `leash dap`.
pub fn run_test_debugged<'f>(
    file: &'f File,
    plan: &str,
    test: &'f TestDecl,
    debug: Option<Arc<dyn crate::runtime::Debugger + 'f>>,
) -> TestReport {
    play(file, plan, test, debug, None, Trial::None)
}

/// What the runs of one test share: what each leaves is what the next finds.
#[derive(Default)]
struct World {
    board: Arc<crate::board::MemoryBoard>,
    runs: crate::runtime::others::Runs,
    /// Which lines have answered, and how often each tool was asked the same.
    played: Arc<Mutex<Vec<usize>>>,
    asked: Arc<Mutex<HashMap<String, usize>>>,
    parts: Parts,
    stands: Arc<Mutex<HashMap<String, Stand>>>,
    /// Where the clock stands as the next run begins, once one has been, and
    /// whether the test said it: else it began at the hour it is played.
    clock: Option<u64>,
    said: bool,
    /// Why the test ended before its run did: it would have gone on for ever.
    enough: crate::runtime::Enough,
    /// Which run this is, from 0, and whether it is the last.
    nth: usize,
    last: bool,
    /// The file of each snapshot of the test, by its line.
    snapshots: Vec<(String, usize)>,
    /// The runs before this one that still wait.
    asleep: Vec<Asleep>,
    /// The test says how time goes by (`later`): every `wait` takes its time.
    timed: bool,
    /// What the run before this one put on record.
    above: Vec<Value>,
    /// What the program's `watch` lines have seen, in one run as in the next.
    watched: Arc<crate::events::MemorySeen>,
    dbs: Dbs,
    /// Where the process ends, in `leash test --crash`.
    crash: Option<Arc<crate::crash::Crash>>,
    /// Who goes on, in `leash test --orders`.
    orders: Option<Arc<crate::orders::Orders>>,
    /// The runs that those played so far began.
    due: Dues,
    /// The runs that had ended as the line under them did, each with what it
    /// was given.
    over: Vec<(String, Value)>,
}

/// A run of the test that waited when the next one began. It goes on as a
/// run of its own would: it hears the signals the later runs give, and its
/// time runs out as theirs goes by.
struct Asleep {
    /// The run's own lines (`one_of`).
    test: TestDecl,
    journal: Journal,
    inputs: Value,
    context: Value,
    origin: Value,
    tenant: (String, Value),
    /// What it was answered in turn, and where its attempts stand.
    own: HashMap<String, usize>,
    stands: Arc<Mutex<HashMap<String, Stand>>>,
    inbox: Arc<crate::inbox::MemoryInbox>,
    /// The moment it began: what went by since is its own `later`.
    began: u64,
    /// How far its own clock got: past what it slept through.
    skew: u64,
    watched: Arc<crate::events::MemorySeen>,
    trials: crate::trial::Take,
    /// The signals it could hear, and where the clock stood, when it was
    /// last played.
    looked_at: (Vec<String>, u64),
    /// How what it waits to see change stood as it was last played.
    stood: Option<Value>,
    outcome: Outcome,
    nth: usize,
    /// The runs its queued calls were handed to.
    children: Vec<(crate::runtime::Spawn, Journal, Outcome)>,
}

/// What a run of a test that goes on beside another one shares with it.
struct With<'a, 'f> {
    file: &'f File,
    plan: &'a str,
    board: Arc<crate::board::MemoryBoard>,
    runs: crate::runtime::others::Runs,
    played: Arc<Mutex<Vec<usize>>>,
    asked: Arc<Mutex<HashMap<String, usize>>>,
    parts: Parts,
    spawner: crate::runtime::Spawner<'a>,
    holes: Arc<Mutex<Vec<crate::runtime::Hole>>>,
    said: Arc<Mutex<Vec<Exchange>>>,
    /// The inbox of the run being played, and the moment it began.
    inbox: Arc<crate::inbox::MemoryInbox>,
    began: u64,
    begins: Arc<Begins>,
    timed: bool,
    unsaid: bool,
    enough: crate::runtime::Enough,
    dbs: Dbs,
    crash: Option<Arc<crate::crash::Crash>>,
    orders: Option<Arc<crate::orders::Orders>>,
}

/// Whether another run of the test told this one to stop: as whom, and why.
fn told_to_stop(
    runs: &crate::runtime::others::Runs,
    journal: &Journal,
    named: &str,
) -> Option<(String, String)> {
    let began = journal.events.first();
    let id = began.map_or(json!(named), |e| e["data"]["id"].clone());
    let all = runs.lock().unwrap_or_else(|e| e.into_inner());
    let one = all.runs.iter().rev().find(|g| g.stands["run"] == id)?;
    let (by, why) = (&one.stands["stopped_by"], &one.stands["error"]);
    Some((by.as_str()?.into(), why.as_str().unwrap_or("").into()))
}

/// Plays on the runs that still wait, for as long as one of them has a signal
/// to hear or a time that has come. What no line answers is said.
fn wake(asleep: &mut [Asleep], with: &With, skew: u64) -> Vec<String> {
    let now = with.began + skew;
    let mut unscripted = vec![];
    let mut next = 0;
    let mut still = 0;
    while still < asleep.len() {
        let i = next % asleep.len();
        (next, still) = (next + 1, still + 1);
        let others = asleep
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != i)
            .map(|(_, a)| a.inbox.clone())
            .chain([with.inbox.clone()])
            .collect();
        let one = &mut asleep[i];
        if !matches!(one.outcome, Outcome::Waiting) {
            continue;
        }
        let hears = crate::inbox::to_hear(&one.journal.events, &*one.inbox, now);
        let stands = data_stands([&one.journal], (&*with.board, &with.runs), now);
        let told = told_to_stop(&with.runs, &one.journal, "");
        let news =
            !hears.is_empty() && hears != one.looked_at.0 || stands != one.stood || told.is_some();
        if !news && one.looked_at.1 == now {
            continue;
        }
        one.looked_at = (hears, now);
        one.stood = stands;
        still = 0;
        with.begins.at(now, &one.inbox);
        let test = one.test.clone();
        let Some(wf) = with.file.workflow(&test.workflow) else {
            continue;
        };
        // What its attempts took of the script is put back for it, and taken
        // out again for the run beside it.
        let theirs = swap_own(&with.asked, std::mem::take(&mut one.own));
        let mut host = TestHost {
            file: with.file,
            test: &test,
            called: Arc::default(),
            unscripted: Arc::default(),
            said: with.said.clone(),
            played: with.played.clone(),
            asked: with.asked.clone(),
            parts: with.parts.clone(),
            stands: one.stands.clone(),
            paid: None,
            open: Arc::default(),
            tape: None,
            dbs: with.dbs.of(&one.tenant.0),
            crash: with.crash.clone(),
        };
        let empty = Journal::of_a_test(with.plan, vec![]);
        let mut journal = std::mem::replace(&mut one.journal, empty);
        journal.rewind();
        let mut rt = Runtime::new(with.file, &mut host, journal, vec![]);
        rt.spawner(with.spawner.clone());
        rt.given_runs(with.runs.clone());
        rt.reacher(reacher(with.runs.clone()));
        rt.board(with.board.clone());
        rt.inbox(Arc::new(Beside {
            own: one.inbox.clone(),
            others,
            due: with.begins.due.clone(),
        }));
        rt.seen(one.watched.clone());
        rt.holes = Some(with.holes.clone());
        rt.who = test.who.clone();
        (rt.tenant, rt.profile) = one.tenant.clone();
        rt.frozen = Some(one.began);
        rt.trials = one.trials.clone();
        rt.origin = one.origin.clone();
        rt.skew_ms = now.saturating_sub(one.began).max(one.skew);
        rt.no_sleep = true;
        rt.orders = with.orders.clone();
        rt.nth = Some(one.nth);
        rt.enough = with.enough.clone();
        rt.unsaid = with.unsaid;
        rt.timed = with.timed;
        // Another of the test's runs told it to stop.
        if let Some((by, why)) = &told {
            let stopper = crate::host::Stopper::new();
            stopper.stop(by, why);
            rt.halt_on(stopper.halt());
        }
        let out = crate::crash::until_it_ends(&with.crash, || {
            rt.launch(wf, &one.inputs, &one.context, &test.role)
        });
        one.skew = rt.skew_ms;
        match out {
            Ok(out) => {
                one.outcome = out;
                rt.stands_now();
                one.journal = rt.into_journal();
            }
            Err(left) => {
                drop(rt);
                cut_short(&one.stands, &left);
                one.journal = taken_up(with.plan, left, &with.crash);
                one.looked_at.1 = 0;
            }
        }
        unscripted.extend(host.unscripted.lock().unwrap().drain(..));
        one.own = swap_own(&with.asked, theirs);
    }
    unscripted
}

/// The journal of a run whose process has ended, as the next one reads it.
fn taken_up(plan: &str, events: Vec<Value>, crash: &Option<Arc<crate::crash::Crash>>) -> Journal {
    let mut j = Journal::of_a_test(plan, events);
    j.crash = crash.clone();
    j
}

/// Whether a line of a test reads how the run ended, or that something in it
/// failed: one whose run fails unsaid is not one that holds.
fn speaks_of_failing(s: &TestStep) -> bool {
    let of_the_end =
        |e: &Expectation| matches!(e, Expectation::Outcome(_) | Expectation::EndedFor(..));
    speaks_of_a_failure(s) || matches!(s, TestStep::Expect(e, _) if of_the_end(e))
}

/// Whether it says that something failed, in whichever of the runs: how the
/// last one ended (`expect done`) says nothing of one before it.
fn speaks_of_a_failure(s: &TestStep) -> bool {
    fn it(e: &Expectation) -> bool {
        match e {
            Expectation::Event(kind, _) => kind.contains("fail"),
            Expectation::Count(of, _) => it(of),
            _ => false,
        }
    }
    matches!(s, TestStep::Expect(e, _) if it(e))
}

/// At how many moments one `later` stops, at most: what is left of it then
/// goes by at once. A watcher that looks each minute is not played for a month.
const MOST_STOPS: usize = 200;

/// How many short waits of a race go by with no `later`, at most: one that
/// looks each second for ever is left waiting.
const MOST_BY_THEMSELVES: usize = 2_000;

/// How the notes and figures stand that these runs wait to see change
/// (`wait until`), if any of them does.
fn data_stands<'j>(
    runs: impl IntoIterator<Item = &'j Journal>,
    (board, beside): (&dyn crate::board::Board, &crate::runtime::others::Runs),
    now: u64,
) -> Option<Value> {
    let waits = runs.into_iter();
    let waits: Vec<Value> = waits
        .flat_map(|j| crate::until::open_waits(&j.events))
        .collect();
    (!waits.is_empty()).then(|| {
        let reads: Vec<&Value> = waits.iter().map(|w| &w["reads"]).collect();
        let mut stands = crate::until::stands(board, reads.clone(), now);
        for r in crate::until::runs_read(reads) {
            let (name, is) = crate::until::run_seen(r, Ok(beside_it(beside, r, now).0));
            stands[name] = is;
        }
        stands
    })
}

/// How a run that a wait reads stands, of those the test speaks of or has
/// begun, and when it comes to what the test says of it.
fn beside_it(
    beside: &crate::runtime::others::Runs,
    read: &Value,
    now: u64,
) -> (Value, Option<u64>) {
    let workflow = read["workflow"].as_str().unwrap_or("");
    crate::runtime::others::given(beside, workflow, &read["which"], now)
        .unwrap_or_else(|| (crate::others::none(), None))
}

/// How long until one of the runs that these wait for has come to what the
/// test says of it (`given archive("r-1") done "kept" after 2h`).
fn next_of_those_beside<'j>(
    runs: impl IntoIterator<Item = &'j Journal>,
    beside: &crate::runtime::others::Runs,
    now: u64,
) -> Option<u64> {
    let waits = runs
        .into_iter()
        .flat_map(|j| crate::until::open_waits(&j.events));
    let at = |w: Value| {
        let runs =
            crate::until::runs_read([&w["reads"]]).filter_map(|r| beside_it(beside, r, now).1);
        runs.min()
    };
    waits.filter_map(at).min().map(|at| at - now)
}

/// How long until the next moment a run waits for: a `wait`, an answer that
/// takes its time, the end of a question or of a wait for a signal.
///
/// None at all is `0`: a moment a hair after the one before it came while the
/// run was played, and the run has yet to go on from it.
fn next_moment(journal: &Journal, now: u64) -> Option<u64> {
    let stands = crate::standing(journal, "").ok()?;
    let at = stands["wakes_at"].as_u64();
    // A call that acts, and whose way lost its race, is let finish.
    let settles = match journal.over() {
        None => {
            let behind = crate::race::Behind::of(&journal.events);
            crate::race::out_until(journal, |at| behind.has(at))
        }
        Some(_) => None,
    };
    let at = at.into_iter().chain(settles).min()?;
    Some(at.saturating_sub(now))
}

/// Whether a way of a race is held for the seconds before it tries again: they
/// go by themselves, whoever else might be heard meanwhile.
fn held_shortly(journal: &Journal) -> bool {
    let of = |kind: &'static str| {
        let all = journal.events.iter().filter(move |e| e["kind"] == kind);
        all.filter(|e| e["data"]["why"] == "retry")
    };
    let over: Vec<&Value> = of("wait.done").map(|e| &e["addr"]).collect();
    of("wait.started")
        .filter(|e| e["data"]["ms"].as_u64() <= Some(crate::runtime::SHORT_HOLD_MS))
        .any(|e| !over.contains(&&e["addr"]))
}

/// Whether the test had an answer take its time (`takes 20m`): it is a
/// `later` that lets that go by, and the waits beside it.
fn is_awaited(journal: &Journal) -> bool {
    let mut all = journal.events.iter();
    all.any(|e| e["kind"] == "wait.started" && e["data"]["why"] == "answer")
}

/// What tells a question or a pause from another: its place, and the round.
fn place_of(e: &Value) -> Value {
    json!([e["addr"], e["data"]["id"], e["round"]])
}

/// What a run waits for now.
fn open_now(journal: &Journal) -> Vec<Value> {
    let asked = journal.pending();
    let waits = crate::inbox::open_waits(&journal.events);
    asked.iter().chain(&waits).map(place_of).collect()
}

/// Whether the lines before the next `later` are for what the run waits for
/// now, and did not when the time began to go by (`before`): a question they
/// answer, a signal they send.
fn is_for_these(lines: &[TestStep], journal: &Journal, before: &[Value]) -> bool {
    let came = |e: &Value| !before.contains(&place_of(e));
    let mut asked = journal.pending();
    asked.retain(came);
    let asks = |name: &str| {
        let mut all = asked.iter();
        all.any(|a| step_name(a["path"].as_str().unwrap_or("")) == name)
    };
    let mut waits = crate::inbox::open_waits(&journal.events);
    waits.retain(came);
    let hears = |name: &str| waits.iter().any(|w| w["signal"] == name);
    let mut lines = lines.iter();
    lines
        .by_ref()
        .take_while(|s| !matches!(s, TestStep::Later(_)))
        .any(|s| match s {
            TestStep::Answer(name, ..) | TestStep::Always(name, ..) => asks(name),
            TestStep::Signal(s) => hears(&s.signal),
            TestStep::Webhook(_) => !waits.is_empty(),
            TestStep::ItemHand(_) | TestStep::Away(_) | TestStep::Signs(_) => {
                !waits.is_empty() || !asked.is_empty()
            }
            TestStep::Cancel(..) => !asked.is_empty(),
            _ => false,
        })
}

/// The events a test's `fork` begins with.
fn gone_back(
    file: &File,
    test: &TestDecl,
    fork: &ForkTest,
    above: &[Value],
) -> Result<Vec<Value>, String> {
    let mut back = crate::travel::Back {
        before: fork.before.clone(),
        failed: fork.failed,
        ..Default::default()
    };
    for (name, e) in &fork.set {
        let v = eval_in(file, e, &Value::Null)
            .map_err(|m| format!("line {}: fork with `{name}`: {m}", fork.line))?;
        back.set.push((name.clone(), v));
    }
    crate::travel::cut(
        file,
        above.to_vec(),
        "the run above",
        &back,
        &test.role,
        None,
    )
    .map(|(events, _)| events)
    // It is said as the command line writes it.
    .map_err(|m| {
        format!(
            "line {}: fork: {}",
            fork.line,
            m.replace("`--before ", "`before ")
                .replace("`--set ", "`with ")
        )
    })
}

/// Why a run may wait for ever: one before it, that it may have waited for,
/// went wrong.
fn gone_wrong(asleep: &[Asleep]) -> String {
    let wrong = asleep.iter().filter_map(|a| match &a.outcome {
        Outcome::Failed(m) => Some(format!(
            "the run of `{}` before it failed: {m}",
            a.test.workflow
        )),
        _ => None,
    });
    wrong.collect::<Vec<_>>().join("; ")
}

/// What a run that waits is waiting for, for whoever expected it to be done:
/// the questions put to people, the signals, the answers that take their time
/// (`takes 20m`) and the waits.
fn waits_on(journal: &Journal) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for ask in journal.pending() {
        let mut m = format!(
            "waiting on `{}`: {}",
            step_name(ask["path"].as_str().unwrap_or("")),
            ask["data"]["message"].as_str().unwrap_or("")
        );
        if let Some(why) = ask["data"]["not_taken"].as_str() {
            m.push_str(&format!(", asked again: the answer was not taken, {why}"));
        }
        out.push(m);
    }
    for w in crate::inbox::open_waits(&journal.events) {
        if let Some(s) = w["signal"].as_str() {
            out.push(format!("waiting for the signal `{s}`"));
        }
    }
    let of = |kind: &'static str| journal.events.iter().filter(move |e| e["kind"] == kind);
    let over: Vec<(&Value, &Value)> = of("wait.done").map(|e| (&e["addr"], &e["round"])).collect();
    let behind = crate::race::Behind::of(&journal.events);
    let open = |w: &&Value| {
        !over.contains(&(&w["addr"], &w["round"])) && !behind.has(w["addr"].as_str().unwrap_or(""))
    };
    for w in of("wait.started").filter(open) {
        let long = crate::runtime::spelled(w["data"]["ms"].as_u64().unwrap_or(0));
        out.push(match w["data"]["why"].as_str() {
            Some("answer") => {
                let whose = w["path"].as_str().unwrap_or("");
                let whose = whose.split('#').next().unwrap_or("");
                format!(
                    "the answer of `{}` takes {long}: a `later {long}` in the test lets that go by",
                    step_name(whose)
                )
            }
            None => {
                let long = w["data"]["for"].as_str().unwrap_or("");
                match w["data"]["limit"] == true {
                    true => format!("it has {long} for it"),
                    false => format!("in a `wait` of {long}"),
                }
            }
            _ => continue,
        });
    }
    out.truncate(5);
    out
}

/// Puts a run's own share of what was answered in turn in the place of
/// another's, which is given back.
fn swap_own(
    asked: &Mutex<HashMap<String, usize>>,
    own: HashMap<String, usize>,
) -> HashMap<String, usize> {
    let mut all = asked.lock().unwrap();
    let was = all.extract_if(|key, _| a_runs_own(key)).collect();
    all.extend(own);
    was
}

/// The inbox of a run that others of its test wait beside: what is given in
/// it is heard by each of them, from when it began. Each run counts the time
/// that goes by from its own beginning (`began`).
struct Beside {
    own: Arc<crate::inbox::MemoryInbox>,
    others: Vec<Arc<crate::inbox::MemoryInbox>>,
    /// Those of the runs that were begun and are still to be played.
    due: Dues,
}

impl crate::inbox::Inbox for Beside {
    fn put(&self, s: &crate::inbox::Signal) -> Result<bool, String> {
        for inbox in &self.others {
            inbox.put(s)?;
        }
        for due in &self.due.lock().unwrap().left {
            due.inbox.put(s)?;
        }
        self.own.put(s)
    }

    fn kept(&self, id: &str) -> Option<crate::inbox::Signal> {
        self.own.kept(id)
    }

    fn list(
        &self,
        name: &str,
        since: u64,
        until: u64,
        taken: &std::collections::HashSet<String>,
    ) -> Result<Vec<crate::inbox::Signal>, String> {
        self.own.list(name, since, until, taken)
    }
}

/// The moment a test says it is (`clock "2027-01-04T09:00:00Z"`), if it does.
fn clock_of(test: &TestDecl) -> Option<u64> {
    test.steps.iter().find_map(|s| match s {
        TestStep::Clock(at, _) => chrono::DateTime::parse_from_rfc3339(at)
            .ok()
            .map(|t| t.timestamp_millis() as u64),
        _ => None,
    })
}

/// What an attempt, or a candidate, took of the script is a run's own.
fn a_runs_own(key: &str) -> bool {
    key.ends_with("\u{0}again") || key.ends_with("\u{0}candidate") || key.starts_with("given\u{0}")
}

/// A test, played: each of its runs in turn, on what the ones before it left.
fn play<'f>(
    file: &'f File,
    plan: &str,
    test: &'f TestDecl,
    debug: Option<Arc<dyn crate::runtime::Debugger + 'f>>,
    tape: Option<Arc<Mutex<crate::recorded::Tape>>>,
    trial: Trial,
) -> TestReport {
    let (crash, orders) = match trial {
        Trial::None => (None, None),
        Trial::Crash(c) => (Some(c), None),
        Trial::Orders(o) => (None, Some(o)),
    };
    let mut world = World {
        crash,
        orders,
        last: test.then.is_empty(),
        snapshots: crate::snapshot::of_test(test),
        ..Default::default()
    };
    world.timed = test
        .then
        .iter()
        .flat_map(|t| &t.steps)
        .chain(&test.steps)
        .any(|s| matches!(s, TestStep::Later(_)))
        || tape.as_ref().is_some_and(|t| t.lock().unwrap().timed());
    if world.last {
        return play_run(file, plan, test, debug, tape, &mut world);
    }
    // One clock for all of them: it stands still between what the test says.
    world.clock = Some(crate::inbox::now_ms());
    let mut whole: Option<TestReport> = None;
    for k in 0..=test.then.len() {
        (world.nth, world.last) = (k, k == test.then.len());
        let run = one_of(file, test, k);
        world
            .asked
            .lock()
            .unwrap()
            .retain(|key, _| !a_runs_own(key));
        world.stands = Arc::default();
        let r = play_run(file, plan, &run, debug.clone(), tape.clone(), &mut world);
        let failed = !r.failures.is_empty();
        match &mut whole {
            None => whole = Some(r),
            Some(w) => w.goes_on(r),
        }
        // What comes after a run that went wrong says little.
        if failed {
            break;
        }
    }
    whole.expect("a test has a run")
}

/// Run `k` of a test as a test of its own, each line where it stands in the
/// whole: what another run is given, does or is expected to do is left out,
/// and what a task or a tool answers is said by the lines under this run, or,
/// for one that has none there, by those of the others.
fn one_of(file: &File, test: &TestDecl, k: usize) -> TestDecl {
    let own = test.plays().nth(k).expect("one of its runs");
    let here: Vec<_> = own.steps.iter().filter_map(TestStep::stands_for).collect();
    let mut steps = vec![];
    let before: usize = test.plays().take(k).map(|t| t.steps.len()).sum();
    for (j, run) in test.plays().enumerate() {
        for s in &run.steps {
            let kept = j == k
                || match s {
                    TestStep::Tenant(..) | TestStep::Trial(..) | TestStep::Trusted(..) => true,
                    // What the application gives every run (`use context`).
                    TestStep::Given(name, _) => j < k && file.context.contains(name),
                    s => s.stands_for().is_some_and(|(what, name, _)| {
                        !here
                            .iter()
                            .any(|(w, n, always)| *w == what && *n == name && *always)
                    }),
                };
            steps.push(if kept { s.clone() } else { TestStep::Elsewhere });
        }
    }
    TestDecl {
        steps,
        own: before..before + own.steps.len(),
        then: vec![],
        ..own.clone()
    }
}

impl World {
    /// The run that a `run begun` or a `run above` goes on with: what it was
    /// given tells which.
    fn takes(
        &mut self,
        file: &File,
        test: &TestDecl,
    ) -> Result<(Option<Due>, Option<Asleep>), String> {
        if test.which == WhichRun::New {
            return Ok((None, None));
        }
        let name = &test.workflow;
        let mut with = vec![];
        for (n, e) in &test.args {
            let v = eval_in(file, e, &Value::Null).map_err(|m| format!("`{n}`: {m}"))?;
            with.push((n, v));
        }
        let its = |workflow: &str, inputs: &Value| {
            workflow == name
                && (with.iter()).all(|(n, v)| crate::expr::same(v, &inputs[n.as_str()], file))
        };
        let words: Vec<String> = with.iter().map(|(n, v)| format!("{n}: {v}")).collect();
        let words = match words.is_empty() {
            true => String::new(),
            false => format!(" with {}", words.join(", ")),
        };
        // Those of the name that were given something else, or the others.
        let others = |all: Vec<(&str, &Value)>| {
            let of: Vec<String> = (all.iter())
                .filter(|(w, _)| w == name)
                .map(|(_, v)| crate::expr::short(v, 200))
                .collect();
            let mut names: Vec<&str> = all.iter().map(|(w, _)| *w).collect();
            names.dedup();
            match (of.is_empty(), names.is_empty()) {
                (false, _) => format!(" (of `{name}`: {})", of.join(", ")),
                (true, false) => format!(" (of others: {})", names.join(", ")),
                (true, true) => String::new(),
            }
        };
        if test.which == WhichRun::Begun {
            let left = &mut self.due.lock().unwrap().left;
            let at = left
                .iter()
                .position(|d| its(&d.spawn.workflow, &d.spawn.inputs));
            return match at {
                Some(at) => Ok((Some(left.remove(at)), None)),
                None => {
                    let all = left.iter();
                    let all = all.map(|d| (d.spawn.workflow.as_str(), &d.spawn.inputs));
                    Err(format!(
                        "`run begun {name}`: no run above began one{words} that is still to be played{}",
                        others(all.collect())
                    ))
                }
            };
        }
        let of = |a: &Asleep| its(&a.test.workflow, &a.inputs);
        let first = self.asleep.iter().find(|a| of(a)).map(|a| a.inputs.clone());
        let several = (self.asleep.iter()).any(|a| of(a) && Some(&a.inputs) != first.as_ref());
        if several {
            let all = self.asleep.iter();
            let all = all.map(|a| (a.test.workflow.as_str(), &a.inputs));
            return Err(format!(
                "`run above {name}` may be one of several: say which, by what it was given{}",
                others(all.collect())
            ));
        }
        if let Some(at) = self.asleep.iter().rposition(of) {
            return Ok((None, Some(self.asleep.remove(at))));
        }
        let all = self.asleep.iter();
        let all = all.map(|a| (a.test.workflow.as_str(), &a.inputs));
        Err(match self.over.iter().any(|(w, v)| its(w, v)) {
            true => format!(
                "`run above {name}`: it had ended before the next `run` line: what became of it is said under its own"
            ),
            false => format!(
                "`run above {name}`: no run above{words} went on beside the others{}",
                others(all.collect())
            ),
        })
    }
}

fn play_run<'f>(
    file: &'f File,
    plan: &str,
    test: &TestDecl,
    debug: Option<Arc<dyn crate::runtime::Debugger + 'f>>,
    tape: Option<Arc<Mutex<crate::recorded::Tape>>>,
    world: &mut World,
) -> TestReport {
    let mut report = TestReport {
        name: test.name.clone(),
        failures: vec![],
        events: 0,
        holes: vec![],
        said: vec![],
        denied: vec![],
        calls: vec![],
        journal: vec![],
        snapshots: vec![],
    };
    let holes: Arc<Mutex<Vec<crate::runtime::Hole>>> = Arc::default();
    let fail = |report: &mut TestReport, m: String| report.failures.push(m);
    let Some(wf) = file.workflow(&test.workflow) else {
        fail(&mut report, format!("no workflow `{}`", test.workflow));
        return report;
    };
    // One the test has already: another run began it, or it has waited since.
    let (due, back) = match world.takes(file, test) {
        Ok(it) => it,
        Err(m) => {
            fail(&mut report, format!("line {}: {m}", test.line));
            return report;
        }
    };
    let (own, already);
    let test = match (&due, &back) {
        (Some(d), _) => {
            crate::runtime::others::takes_over(&world.runs, &d.spawn);
            own = TestDecl {
                role: d.spawn.role.clone(),
                ..test.clone()
            };
            already = Some((d.spawn.inputs.clone(), d.spawn.context.clone()));
            &own
        }
        (_, Some(b)) => {
            own = TestDecl {
                role: b.test.role.clone(),
                who: b.test.who.clone(),
                ..test.clone()
            };
            already = Some((b.inputs.clone(), b.context.clone()));
            &own
        }
        _ => {
            already = None;
            test
        }
    };
    // A `fork` begins with what the run above it had on record there, and with
    // that run's inputs.
    let forked = match test.fork().map(|f| gone_back(file, test, f, &world.above)) {
        Some(Err(m)) => {
            fail(&mut report, m);
            return report;
        }
        Some(Ok(events)) => Some(events),
        None => None,
    };
    // A call that begins nothing is a run refused, as a launch is.
    let mut unheard = None;
    // The signal that the call at a webhook says.
    let mut by = vec![];
    let now = clock_of(test)
        .or(world.clock)
        .unwrap_or_else(crate::inbox::now_ms);
    let begun = match (&test.hook, &test.said) {
        (Some(call), _) => Some(crate::webhook::begins(file, &wf.name, call, now)),
        (None, Some(said)) => {
            let all = std::iter::once(said).chain(&test.also);
            Some(crate::webhook::begun_by(file, &wf.name, all, now))
        }
        (None, None) => None,
    };
    let given = match (&forked, begun) {
        _ if already.is_some() => Ok(already.as_ref().map(|a| a.0.clone()).unwrap_or_default()),
        (Some(events), _) => Ok(events[0]["data"]["inputs"].clone()),
        (None, Some(begun)) => match begun {
            Ok((inputs, signal)) => {
                by = signal;
                Ok(inputs)
            }
            Err(m) => {
                unheard = Some(m);
                Ok(Value::Null)
            }
        },
        (None, None) => crate::runtime::plain_inputs(file, wf, &test.args),
    };
    let inputs = match given {
        Ok(Value::Object(inputs)) => inputs,
        Ok(_) => Map::new(),
        // What a type refuses is refused before anything runs.
        Err(m) => {
            unheard = Some(m);
            Map::new()
        }
    };
    let mut context = match already {
        Some((_, Value::Object(context))) => context,
        _ => Map::new(),
    };
    // Whose notes the run's are: refused as it begins if that cannot be told.
    let holder = crate::others::holder(file, wf, &Value::Object(inputs.clone()))
        .unwrap_or_else(|_| wf.name.clone());
    // The team's board for this test: its own, begun from what the test gives.
    let board = world.board.clone();
    board.for_test();
    let mut given_at = 0;
    for s in &test.steps {
        if let TestStep::GivenKept(name, key, value) = s {
            // Each written after the one above it: a `recall` gives the last
            // first.
            given_at += 1;
            if let Err(m) = given_kept(file, &*board, name, key, value, given_at) {
                fail(&mut report, format!("given `{name}(...)`: {m}"));
            }
        }
        if let TestStep::Given(name, e) = s {
            match (eval_in(file, e, &Value::Null), file.metric(name)) {
                (Ok(mut v), Some(metric)) => {
                    use crate::board::Board;
                    if let Err(m) = crate::expr::fit(&mut v, &metric.ty, file) {
                        fail(&mut report, format!("given `{name}`: {m}"));
                    }
                    let _ = board.post(&format!("given:{name}"), name, false, &v, &metric.start);
                }
                (Ok(mut v), None) => {
                    // A shared note (`given care.last_run = ...`), as an
                    // earlier run of any workflow left it.
                    let shared = name.split_once('.').and_then(|(set, note)| {
                        Some((set, file.note_decl("", Some(set), note)?, note))
                    });
                    if let Some((set, n, note)) = shared {
                        if let Err(m) = crate::expr::fit(&mut v, &n.ty, file) {
                            fail(&mut report, format!("given `{name}`: {m}"));
                        }
                        let _ = crate::board::kept(
                            &*board,
                            "",
                            &crate::keep::Op::NoteSet {
                                workflow: set.to_string(),
                                name: note.to_string(),
                                value: v,
                            },
                            0,
                        );
                    } else if let Some(n) = wf.body.notes.iter().find(|n| &n.name == name) {
                        if let Err(m) = crate::expr::fit(&mut v, &n.ty, file) {
                            fail(&mut report, format!("given `{name}`: {m}"));
                        }
                        let _ = crate::board::kept(
                            &*board,
                            "",
                            &crate::keep::Op::NoteSet {
                                workflow: holder.clone(),
                                name: name.clone(),
                                value: v,
                            },
                            0,
                        );
                    } else if !file.context.contains(name) {
                        // An id the run makes, handed out as it is made.
                        let texts = v.as_array().map_or(vec![&v], |a| a.iter().collect());
                        let made = crate::memory::made(file, name);
                        let drawn = made.is_some_and(|u| {
                            use crate::ast::Making::{Chance, Seeded};
                            matches!(u.what, Chance | Seeded)
                        });
                        // One of a list may be anything: that it is one of
                        // them is looked at when the step is reached.
                        let any = match made {
                            Some(u) => {
                                use crate::ast::Making::{Present, Worked};
                                u.of_list().is_some() || matches!(u.what, Present | Worked)
                            }
                            None => crate::memory::given_by(file, name).is_some(),
                        };
                        // What is made with a key is of the type it makes, and
                        // so is what a run knows of itself.
                        let typed = |u: &&crate::ast::Made| {
                            !u.keys.is_empty() || u.what == crate::ast::Making::This
                        };
                        let its = made.filter(typed).and_then(|u| u.ty());
                        let of = |v: &Value| match &its {
                            Some(t) => crate::expr::conform(v, t, file).err(),
                            None => None,
                        };
                        if let Some(m) = texts.iter().find_map(|v| of(v)) {
                            fail(&mut report, format!("given `{name}`: {m}"));
                        }
                        let any = any || its.is_some();
                        let fits = |v: &&Value| match drawn {
                            _ if any => true,
                            true => v.is_i64(),
                            false => v.is_string(),
                        };
                        if texts.is_empty() || !texts.iter().all(fits) {
                            let why = match drawn {
                                true => "`random` draws an Int: one, or a list of them for the ones it draws one after the other",
                                false => "an id or a setting is a Text, or a list of them for the ones it makes one after the other",
                            };
                            fail(&mut report, format!("given `{name}`: {why}"));
                        }
                    } else {
                        context.insert(name.clone(), v);
                    }
                }
                (Err(m), _) => fail(&mut report, format!("given `{name}`: {m}")),
            }
        }
    }
    // A judged step that has its record: every `sample` of the task holds.
    for s in &test.steps {
        if let TestStep::Trusted(name, since) = s {
            for t in crate::memory::tasks(file)
                .into_iter()
                .filter(|t| &t.name == name)
            {
                for en in &t.ensures {
                    if let Ensure::Judge(_, _, Some(by), _) = en {
                        if let Some(sample) = &by.sample {
                            let id = crate::sampling::id(&t.name, t.def, &en.src());
                            crate::sampling::trust(&*board, &id, sample.after as i64, *since);
                        }
                    }
                }
            }
        }
    }
    // What a person set of the policy's rules before the run: the lines
    // written before any answer, `later`, signal or cancel.
    let mut used = vec![false; test.steps.len()];
    // The lines that found the run waiting.
    let mut waited: Vec<usize> = vec![];
    for (i, s) in test.steps.iter().enumerate() {
        match s {
            TestStep::RuleSet { .. } => {
                used[i] = true;
                if let Err(m) = set_rule(file, test, &*board, s) {
                    fail(&mut report, m);
                }
            }
            TestStep::Answer(..)
            | TestStep::AnswerQueued(..)
            | TestStep::Always(..)
            | TestStep::Later(_)
            | TestStep::Signal(..)
            | TestStep::ItemHand(..)
            | TestStep::Away(..)
            | TestStep::Webhook(..)
            | TestStep::Cancel(..) => break,
            TestStep::Signs(s) if s.is => break,
            _ => {}
        }
    }
    // Whose run it is: `tenant acme` reads `tenants/acme.json`, `tenant acme
    // = Shop { ... }` is the profile as written. A program with a `tenant`
    // is tested for one.
    let (tenant_id, profile) = match test.steps.iter().find_map(|s| match s {
        TestStep::Tenant(id, v, l) => Some((id, v, l)),
        _ => None,
    }) {
        Some((id, v, l)) => {
            let got = crate::tenant::check(id).and_then(|_| match v {
                Some(e) => eval_in(file, e, &Value::Null)
                    .and_then(|v| crate::tenant::resolve(file, id, &v)),
                None => crate::tenant::from_file(file, id),
            });
            match got {
                Ok(p) => (id.clone(), p),
                Err(m) => {
                    fail(&mut report, format!("line {l}: {m}"));
                    return report;
                }
            }
        }
        None if file.tenant.is_some() => {
            fail(
                &mut report,
                format!(
                    "the program declares `tenant {}`: say which tenant the test is for, `tenant acme` (its profile is read from `tenants/acme.json`) or `tenant acme = {} {{ ... }}`",
                    file.tenant.as_ref().map(|t| t.name.as_str()).unwrap_or(""),
                    file.tenant.as_ref().map(|t| t.name.as_str()).unwrap_or("")
                ),
            );
            return report;
        }
        None => (crate::tenant::DEFAULT.to_string(), Value::Null),
    };
    let (tenant_id, profile) = match &back {
        Some(b) => b.tenant.clone(),
        None => (tenant_id, profile),
    };
    let open: Open = Arc::default();
    // Which `answer ... when` lines answered which question.
    let mut gave: Vec<(usize, String)> = vec![];
    // Where the clock stands when the run begins, if the test says.
    // The agent each trial gives the run: the program's own, unsaid.
    let takes = crate::trial::Take::Said(
        test.steps
            .iter()
            .filter_map(|s| match s {
                TestStep::Trial(name, agent, _) => Some((name.clone(), agent.clone())),
                _ => None,
            })
            .collect(),
    );
    let takes = back.as_ref().map_or(takes, |b| b.trials.clone());
    let frozen = clock_of(test);
    if let (Some(at), Some(was), true) = (frozen, world.clock, world.nth > 0) {
        if at < was {
            fail(
                &mut report,
                "`clock` goes back to before the end of the run before it".into(),
            );
            return report;
        }
    }
    // An id made in a test begins with the time only where the test says the
    // time: it is the same whenever the test is played.
    world.said |= frozen.is_some();
    let unsaid = !world.said;
    let frozen = frozen.or(world.clock);
    // The clock of a test stands still between what the test says and what
    // its waits take: what it finds is never how fast a machine is.
    let frozen = frozen.or_else(|| Some(crate::inbox::now_ms()));
    // What each queue holds before the run, as earlier runs left it.
    let opens = frozen.unwrap_or_else(crate::inbox::now_ms);
    // And what people had done with them.
    for (i, s) in test.steps.iter().enumerate() {
        match s {
            TestStep::GivenQueue(q, e, line) => {
                if let Err(m) = given_queue(file, &*board, q, e, opens) {
                    fail(&mut report, format!("line {line}: given queue {q}: {m}"));
                }
            }
            // What comes after a database that could not be filled says
            // nothing of the program.
            TestStep::GivenDb(d) => {
                if let Err(m) = world.dbs.fill(file, d) {
                    fail(
                        &mut report,
                        format!("line {}: given db {}: {m}", d.line, d.db),
                    );
                    return report;
                }
            }
            TestStep::ItemHand(h) if h.early => {
                used[i] = true;
                if let Err(m) = as_expected(Some(&h.by), by_hand(file, &*board, h, opens)) {
                    fail(&mut report, format!("{} {}: {m}", h.what, h.queue));
                }
            }
            // Who has not signed in where, as the run finds them.
            TestStep::Signs(s) if !s.is => {
                used[i] = true;
                let set = crate::accounts::of(file, &s.set).unwrap_or(&s.set);
                board.signs(set, s.who.as_deref().unwrap_or(""), false);
            }
            TestStep::Away(a) if a.early => {
                used[i] = true;
                let done = away(file, &*board, a, &mut [], opens);
                if let Err(m) = as_expected(a.by.as_ref(), done) {
                    fail(&mut report, format!("away {}: {m}", a.who));
                }
            }
            _ => {}
        }
    }
    // The runs of other workflows, as this one finds them.
    let runs = world.runs.clone();
    // Those an earlier run of the test found, or began, are as this one now says.
    let earlier = runs.lock().unwrap().runs.len();
    for s in &test.steps {
        if let TestStep::GivenRun(g) = s {
            match given_run(file, g, opens) {
                Ok(mut one) => {
                    let runs = &mut runs.lock().unwrap().runs;
                    let same = |r: &&crate::runtime::others::Given| {
                        r.workflow == one.workflow && r.which == one.which
                    };
                    // A second of the same is the one begun once the first is
                    // over.
                    let before = runs[earlier..].iter().filter(same).count();
                    if before > 0 && one.begun {
                        let run = one.stands["run"].as_str().unwrap_or("");
                        one.stands["run"] = json!(format!("{run}-{}", before + 1));
                        one.after = (one.from > opens).then(|| one.from - opens);
                        one.begun = false;
                    }
                    runs.push(one)
                }
                Err(m) => fail(
                    &mut report,
                    format!(
                        "line {}: given {}(...) {}: {m}",
                        g.line, g.workflow, g.state
                    ),
                ),
            }
        }
    }
    // The locks another run holds before this one, for ever or for a time,
    // and when each of those is let go of.
    let mut let_go_at: Vec<u64> = vec![];
    for s in &test.steps {
        if let TestStep::GivenHeld(on, time, line) = s {
            let params = file.lock(&on.lock).map(|l| &l.params);
            let key: Result<Vec<Value>, String> = on
                .args
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    let ty = params.and_then(|p| p.get(i)).map(|p| &p.1);
                    let v = eval_in(file, e, &Value::Null)?;
                    Ok(match ty {
                        Some(Type::Agent) => crate::expr::as_key(v, file),
                        _ => v,
                    })
                })
                .collect();
            let held = key.and_then(|key| {
                let until = time.as_deref().and_then(crate::expr::duration_ms);
                let_go_at.extend(until.map(|ms| opens + ms as u64));
                let op = crate::lock::Lop::Given {
                    slot: crate::lock::slot(
                        &file
                            .lock(&on.lock)
                            .map_or_else(|| on.lock.clone(), |l| l.named()),
                        &key,
                    ),
                    shared: on.shared,
                    until: until.map(|ms| opens + ms as u64),
                };
                crate::board::kept(&*board, "", &crate::keep::Op::Lock(op), opens)
            });
            if let Err(m) = held {
                fail(
                    &mut report,
                    format!("line {line}: given {} held: {m}", on.lock),
                );
            }
        }
    }
    if !report.failures.is_empty() {
        return report;
    }
    // How things stand as the test begins is nothing new to anybody.
    let any = crate::when::Wrote::Any;
    if let Err(m) = crate::when::look(file, &*board, any, opens, true) {
        fail(&mut report, m);
    }
    let (inputs, context) = (Value::Object(inputs), Value::Object(context));
    // A run that waited is on the clock it began by: what went by since is
    // behind it.
    let start = back.as_ref().map_or(opens, |b| b.began);
    let past = (back.as_ref()).map_or(0, |b| opens.saturating_sub(b.began).max(b.skew));
    let nth = back.as_ref().map_or(world.nth, |b| b.nth);
    // A workflow begun by a signal, played by a test, reads `received` as
    // if each signal it is given had come in as the run began: `<signal>-test-1`, ...
    let test_origin = match wf.body.listens.first() {
        Some(l) if !l.and.is_empty() => {
            let at = start;
            let nth = match world.nth {
                0 => String::new(),
                nth => format!("{}-", nth + 1),
            };
            let given: Vec<Value> = match by.is_empty() {
                false => (by.iter().map(|s| (s.brief(), s.name.as_str())))
                    .map(|(mut b, name)| {
                        b["signal"] = json!(name);
                        b
                    })
                    .collect(),
                true => (l.signals())
                    .map(|name| {
                        json!({"signal": name, "id": format!("{name}-test-{nth}1"),
                            "at": at, "by": test.role})
                    })
                    .collect(),
            };
            json!({"signal": l.signals().collect::<Vec<_>>().join(" and "), "from": "test", "signals": given})
        }
        Some(l) => {
            let first = wf
                .params
                .first()
                .and_then(|p| inputs.get(&p.name))
                .cloned()
                .unwrap_or(Value::Null);
            let n = match (&first, &l.gather) {
                (Value::Array(a), Some(_)) => a.len(),
                (Value::Null, _) => 0,
                _ => 1,
            };
            let at = start;
            let signals: Vec<Value> = (1..=n)
                .map(|i| {
                    let i = match world.nth {
                        0 => i.to_string(),
                        nth => format!("{}-{i}", nth + 1),
                    };
                    json!({"signal": l.signal, "id": format!("{}-test-{i}", l.signal),
                           "at": at, "by": test.role})
                })
                .collect();
            let signals = match by.is_empty() {
                false => by.iter().map(|s| s.brief()).collect(),
                true => signals,
            };
            json!({"signal": l.signal, "from": "test", "signals": signals})
        }
        None => Value::Null,
    };

    let test_origin = match (&due, &back) {
        (Some(d), _) => d.spawn.origin.clone(),
        (_, Some(b)) => b.origin.clone(),
        _ => test_origin,
    };

    // A launch the runtime refuses (role, inputs, context) is its own outcome:
    // it must not pass for a run that started and failed.
    let refusal = match &back {
        Some(_) => None,
        None => unheard.or_else(|| {
            crate::runtime::may_begin(file, wf, &inputs, &context, &test.role, start).err()
        }),
    };
    if test.fork().is_some_and(|f| f.failed) {
        *world.stands.lock().unwrap() = tried(forked.as_deref().unwrap_or(&[]));
    }
    // The moment one that was begun was asked for: from then on it is told.
    let asked_at = due.as_ref().map(|d| d.at);
    // The name of a run that has it before its first line.
    let mut named = due.as_ref().map_or(String::new(), |d| d.spawn.id.clone());
    let (due_inbox, mut children, journal, had, watched) = match (due, back) {
        (Some(d), _) => (Some(d.inbox), vec![], None, 0, None),
        (_, Some(mut b)) => {
            swap_own(&world.asked, b.own);
            world.stands = b.stands;
            let had = b.journal.events.len();
            // Read from its first line again, as every run that goes on is.
            b.journal.rewind();
            b.children.iter_mut().for_each(|c| c.1.rewind());
            (
                Some(b.inbox),
                b.children,
                Some(b.journal),
                had,
                Some(b.watched),
            )
        }
        _ => (None, vec![], None, 0, None),
    };
    let mut journal =
        journal.unwrap_or_else(|| taken_up(plan, forked.unwrap_or_default(), &world.crash));
    let mut called = vec![];
    let mut skew = past;
    let mut unscripted: Vec<String> = vec![];
    let stopper = crate::host::Stopper::new();
    // Signals the test sends last as long as the test: each walk of the run
    // is a look at the same inbox.
    let own_inbox = due_inbox.unwrap_or_default();
    let inbox = Arc::new(Beside {
        own: own_inbox.clone(),
        others: world.asleep.iter().map(|a| a.inbox.clone()).collect(),
        due: world.due.clone(),
    });
    let begun = Arc::new(Begins {
        seen: Mutex::default(),
        ids: Mutex::default(),
        due: world.due.clone(),
        now: Mutex::new((start + past, own_inbox.clone())),
        fork: test.fork().is_some(),
    });
    // What the runs before this one had on record as it began.
    let asleep_had: Vec<usize> = world
        .asleep
        .iter()
        .map(|a| a.journal.events.len())
        .collect();
    let watched = watched.unwrap_or_else(|| world.watched.clone());
    let mut outcome;
    let said: Arc<Mutex<Vec<Exchange>>> = Arc::default();
    let played = world.played.clone();
    // What was answered in turn goes on where it was when the run had to
    // wait for someone.
    let asked = world.asked.clone();
    let parts = world.parts.clone();
    let stands = world.stands.clone();
    // The runs queued calls were handed to: each with its journal and where
    // it stands.
    let queued_asked: Arc<Mutex<Vec<crate::runtime::Spawn>>> = Arc::default();
    // How much was on record when a wait last looked for a signal the run
    // had given itself.
    let mut looked_at: Option<(usize, Vec<String>)> = None;
    let races = asked_in_races(file);
    // What the times that passed on the items of queues told and said.
    let mut late: Vec<Value> = vec![];
    // How many locks had been let go of when a wait last looked for one.
    let mut let_go_of = 0usize;
    // How what a `wait until` reads stood when it last looked.
    let mut stood: Option<Value> = None;
    // In a test a spawned run is put on record and not played: it is a
    // run of its own, for a `run begun` below.
    let seen = begun.clone();
    let handed = queued_asked.clone();
    let spawner: crate::runtime::Spawner = Arc::new(move |req| {
        // A queued call is handed to a run of its own: the test plays
        // it beside this one, and answers it with `answer queued`.
        if seen.begin(req) && req.origin["queued"].is_object() {
            handed.lock().unwrap().push(req.clone());
        }
        Ok(())
    });
    let with = With {
        file,
        plan,
        board: board.clone(),
        runs: runs.clone(),
        played: played.clone(),
        asked: asked.clone(),
        parts: parts.clone(),
        spawner: spawner.clone(),
        holes: holes.clone(),
        said: said.clone(),
        inbox: own_inbox.clone(),
        began: start,
        begins: begun.clone(),
        timed: world.timed,
        unsaid,
        enough: world.enough.clone(),
        dbs: world.dbs.clone(),
        crash: world.crash.clone(),
        orders: world.orders.clone(),
    };
    // The `later` under way: its line, what is left of it, and how often time
    // has stopped on the way, and what the run waited for as it began.
    let mut going: Option<(usize, u64, usize, Vec<Value>)> = None;
    let mut by_themselves = 0usize;
    // What was on record when a moment was last looked for.
    let mut due_at: Option<usize> = None;
    // The signals that nobody took in the days they are kept.
    let mut let_go: Vec<(String, bool)> = vec![];
    // Its process has just ended: it is taken up again before others go on.
    let mut cut = false;
    // Run, answer what the test answers, resume: as a real run would be.
    loop {
        let here = start + skew;
        let_go.extend(own_inbox.let_go(here));
        for a in &world.asleep {
            a.inbox.let_go(here);
        }
        // Work handed over whose time has passed says so.
        let has_terms = world.timed && !file.queues.is_empty();
        if has_terms {
            let now = start + skew;
            let mut to = (&*inbox as &dyn crate::inbox::Inbox, &*begun);
            if let Err(m) = lateness(file, &*board, &mut to, now, &mut late) {
                fail(&mut report, m);
            }
        }
        // The runs before this one whose time has come go on first.
        let first: &mut [Asleep] = match std::mem::take(&mut cut) {
            true => &mut [],
            false => &mut world.asleep,
        };
        for t in wake(first, &with, skew) {
            if !unscripted.contains(&t) {
                unscripted.push(t);
            }
        }
        begun.at(start + skew, &own_inbox);
        // Another run of the test told it to stop, before its first step too.
        if let Some((by, why)) = told_to_stop(&runs, &journal, &named) {
            stopper.stop(&by, &why);
        }
        if journal.events.is_empty() {
            journal.asked = asked_at;
        }
        let mut host = TestHost {
            file,
            test,
            called: Arc::default(),
            unscripted: Arc::default(),
            said: said.clone(),
            played: played.clone(),
            asked: asked.clone(),
            parts: parts.clone(),
            stands: stands.clone(),
            paid: None,
            open: open.clone(),
            tape: tape.clone(),
            dbs: world.dbs.of(&tenant_id),
            crash: world.crash.clone(),
        };
        let mut rt = Runtime::new(file, &mut host, journal, vec![]);
        if let Some(d) = &debug {
            rt.debugger(d.clone());
        }
        rt.spawner(spawner.clone());
        rt.given_runs(runs.clone());
        rt.reacher(reacher(runs.clone()));
        rt.board(board.clone());
        rt.inbox(inbox.clone());
        rt.seen(watched.clone());
        rt.holes = Some(holes.clone());
        rt.who = test.who.clone();
        rt.run_id = named.clone();
        rt.tenant = tenant_id.clone();
        rt.profile = profile.clone();
        rt.frozen = Some(start);
        rt.unsaid = unsaid;
        rt.trials = takes.clone();
        rt.origin = test_origin.clone();
        rt.halt_on(stopper.halt());
        rt.skew_ms = skew;
        rt.no_sleep = true;
        rt.orders = world.orders.clone();
        rt.nth = Some(nth);
        rt.enough = world.enough.clone();
        rt.timed = world.timed;
        let out = crate::crash::until_it_ends(&world.crash, || {
            rt.launch(wf, &inputs, &context, &test.role)
        });
        // What it slept through has gone by for everything that follows.
        let mut slept = rt.skew_ms;
        let ended = match out {
            Ok(out) => {
                outcome = out;
                rt.stands_now();
                journal = rt.into_journal();
                false
            }
            Err(left) => {
                if left.is_empty() {
                    named = rt.run_id.clone();
                }
                drop(rt);
                cut_short(&stands, &left);
                outcome = Outcome::Waiting;
                journal = taken_up(plan, left, &world.crash);
                true
            }
        };
        called.append(&mut host.called.lock().unwrap_or_else(|e| e.into_inner()));
        let seen: Vec<String> = host.unscripted.lock().unwrap().drain(..).collect();
        for t in seen {
            if !unscripted.contains(&t) {
                unscripted.push(t);
            }
        }
        // The runs queued calls were handed to, played beside this one with
        // the same tools, board and clock.
        for req in queued_asked.lock().unwrap().drain(..) {
            if !children.iter().any(|c| c.0.id == req.id) {
                let j = taken_up(plan, vec![], &world.crash);
                children.push((req, j, Outcome::Waiting));
            }
        }
        if ended {
            skew = slept;
            cut = true;
            continue;
        }
        let mut ended = false;
        for child in children.iter_mut() {
            if !matches!(child.2, Outcome::Waiting) {
                continue;
            }
            let mut host = TestHost {
                file,
                test,
                called: Arc::default(),
                unscripted: Arc::default(),
                said: said.clone(),
                played: played.clone(),
                asked: asked.clone(),
                parts: parts.clone(),
                stands: stands.clone(),
                paid: None,
                open: Arc::default(),
                tape: tape.clone(),
                dbs: world.dbs.of(&tenant_id),
                crash: world.crash.clone(),
            };
            let j = std::mem::replace(&mut child.1, Journal::of_a_test(plan, vec![]));
            let mut rt = Runtime::new(file, &mut host, j, vec![]);
            rt.spawner(spawner.clone());
            rt.given_runs(runs.clone());
            rt.reacher(reacher(runs.clone()));
            rt.board(board.clone());
            rt.inbox(inbox.clone());
            rt.seen(watched.clone());
            rt.tenant = tenant_id.clone();
            rt.profile = profile.clone();
            rt.frozen = Some(start);
            rt.unsaid = unsaid;
            rt.enough = world.enough.clone();
            rt.origin = child.0.origin.clone();
            rt.skew_ms = skew;
            rt.no_sleep = true;
            rt.orders = world.orders.clone();
            rt.timed = world.timed;
            let out = crate::crash::until_it_ends(&world.crash, || {
                rt.launch(wf, &json!({}), &json!({}), &child.0.role)
            });
            slept = slept.max(rt.skew_ms);
            match out {
                Ok(out) => {
                    child.2 = out;
                    rt.stands_now();
                    child.1 = rt.into_journal();
                }
                Err(left) => {
                    drop(rt);
                    cut_short(&stands, &left);
                    child.1 = taken_up(plan, left, &world.crash);
                    ended = true;
                }
            }
            called.append(&mut host.called.lock().unwrap_or_else(|e| e.into_inner()));
        }
        skew = slept;
        if ended {
            journal.rewind();
            children.iter_mut().for_each(|c| c.1.rewind());
            continue;
        }
        // What this run gave, the ones that wait hear at once.
        for t in wake(&mut world.asleep, &with, skew) {
            if !unscripted.contains(&t) {
                unscripted.push(t);
            }
        }
        let children_wait = children.iter().any(|c| matches!(c.2, Outcome::Waiting));
        if !matches!(outcome, Outcome::Waiting) && !children_wait {
            break;
        }
        // A signal the run gave itself, or that one it began gave it, is in
        // the inbox: heard before anything else comes, and before time goes
        // by. Looked at once for what is on record: a `where` may refuse it.
        // (That an attempt which waits was picked up to look is not news.)
        let news = |j: &Journal| {
            let look = |e: &&Value| {
                let kind = e["kind"].as_str().unwrap_or("");
                !matches!(kind, "task.started" | "task.attempt_resumed")
            };
            j.events.iter().filter(look).count()
        };
        let on_record = news(&journal) + children.iter().map(|c| news(&c.1)).sum::<usize>();
        let here = start + skew;
        let mut to_hear = crate::inbox::to_hear(&journal.events, &*inbox, here);
        for c in &children {
            to_hear.extend(crate::inbox::to_hear(&c.1.events, &*inbox, here));
        }
        let now_at = Some((on_record, to_hear));
        if now_at.as_ref().is_some_and(|(_, ids)| !ids.is_empty()) && looked_at != now_at {
            looked_at = now_at;
            journal.rewind();
            for child in children.iter_mut() {
                child.1.rewind();
            }
            continue;
        }
        // A lock let go of while the run was played is had by one that waits
        // for it, before time goes by: that one may have looked just before.
        let journals = || {
            let own = std::iter::once(&journal).chain(children.iter().map(|c| &c.1));
            own.chain(world.asleep.iter().map(|a| &a.journal))
        };
        let freed: usize = journals().map(|j| j.of_kind("lock.released").count()).sum();
        let for_locks = journals().any(|j| !crate::lock::open_waits(&j.events).is_empty());
        if std::mem::replace(&mut let_go_of, freed) < freed && for_locks {
            journal.rewind();
            for child in children.iter_mut() {
                child.1.rewind();
            }
            continue;
        }
        // So with a note or a figure that a `wait until` reads.
        let now = start + skew;
        let own = std::iter::once(&journal).chain(children.iter().map(|c| &c.1));
        let stands = data_stands(own, (&*board, &runs), now);
        if stands.is_some() && stood != stands {
            stood = stands;
            journal.rewind();
            for child in children.iter_mut() {
                child.1.rewind();
            }
            continue;
        }
        // The rest of a `later`: time stops at each moment something waits
        // for, as it would, and goes on from there. Not past a question or a
        // wait that the next lines are for: the time given brought it here.
        let next = {
            let now = start + skew;
            let mut all = vec![next_moment(&journal, now)];
            all.extend(children.iter().map(|c| next_moment(&c.1, now)));
            let asleep = world.asleep.iter();
            all.extend(asleep.map(|a| next_moment(&a.journal, now)));
            let own = std::iter::once(&journal).chain(children.iter().map(|c| &c.1));
            all.push(next_of_those_beside(own, &runs, now));
            if has_terms {
                let term = crate::keep::next_term_of(&*board, now);
                all.push(term.map(|at| at.saturating_sub(now)));
            }
            if for_locks {
                let ends = let_go_at.iter().filter(|at| **at > now);
                all.extend(ends.map(|at| Some(at - now)));
            }
            // One that is past is gone on from, once: a run that stands at it
            // all the same has nothing more to do for it.
            let past = due_at.replace(on_record) != Some(on_record);
            let ahead = all.into_iter().flatten().filter(|ms| *ms > 0 || past);
            ahead.min()
        };
        // Ways of a race that stand at moments alone, all within the hour, in
        // a test that says nothing of the time: the nearest comes, as a short
        // wait goes by. Not where somebody might be heard before it.
        let nobody = |j: &Journal| {
            let mut waits = crate::inbox::open_waits(&j.events).into_iter();
            // Nor one that waits for a lock another run holds: it may let go.
            let free = crate::lock::open_waits(&j.events).is_empty()
                && crate::until::open_waits(&j.events).is_empty();
            j.pending().is_empty()
                && !waits.any(|w| w["signal"].is_string())
                && !is_awaited(j)
                && free
        };
        let by_itself = !world.timed
            && tape.is_none()
            && by_themselves < MOST_BY_THEMSELVES
            && (nobody(&journal) || held_shortly(&journal))
            && children.iter().all(|c| nobody(&c.1))
            && world.asleep.is_empty();
        if let Some(by) = next.filter(|ms| by_itself && *ms <= 3_600_000) {
            by_themselves += 1;
            skew += by;
            journal.rewind();
            for child in children.iter_mut() {
                child.1.rewind();
            }
            continue;
        }
        let stop_after = move |left: u64, stops: usize| {
            next.filter(|ms| *ms <= left && stops < MOST_STOPS)
                .unwrap_or(left)
        };
        if let Some((line, left, stops, before)) = going.take() {
            // One off a recorded run stands after the test's own lines.
            let after = test.steps.get(line + 1..).unwrap_or(&[]);
            if !is_for_these(after, &journal, &before) {
                let by = stop_after(left, stops);
                skew += by;
                if by < left {
                    going = Some((line, left - by, stops + 1, before));
                }
                journal.rewind();
                for child in children.iter_mut() {
                    child.1.rewind();
                }
                continue;
            }
        }
        // The script is played in the order written. Every `answer` whose
        // question is open is given, up to the next `later`; a `later` is
        // reached only when no answer before it can be given.
        // Questions asked side by side (a `parallel` loop, an `async`) are
        // open in whatever order their threads reached them. The script
        // answers them in the order of the plan, item 1 before item 2, so a
        // test reads the same on every run.
        let mut pending = journal.pending();
        pending.sort_by_key(|ask| plan_order(ask["addr"].as_str().unwrap_or("")));
        let mut given: Vec<String> = vec![];
        let mut told: Vec<&str> = vec![];
        let mut moved = false;
        // A line with a `when` answers each question it holds for, once.
        let picks = |s: &TestStep| matches!(s, TestStep::Answer(_, _, _, Some(_), _));
        // From a recorded run, what came next is said as it is reached.
        let next_on_tape: Vec<TestStep> = match &tape {
            Some(t) => {
                let now = start + skew;
                t.lock().unwrap().next(file, &journal, now)
            }
            None => vec![],
        };
        used.resize(test.steps.len(), false);
        used.resize(test.steps.len() + next_on_tape.len(), false);
        let script: Vec<(usize, &TestStep)> = test
            .steps
            .iter()
            .chain(&next_on_tape)
            .enumerate()
            .flat_map(|(i, s)| {
                let times = if picks(s) { pending.len() } else { 1 };
                std::iter::repeat_n((i, s), times)
            })
            .collect();
        let was = used.clone();
        // The lines with a `when` that hold for none of those left.
        let mut dry: HashSet<usize> = HashSet::new();
        let mut answered = false;
        for (i, step) in script {
            if used[i] && !picks(step) || dry.contains(&i) {
                continue;
            }
            // The question this line answers: of the open ones of this name,
            // the first its `when` holds for, or that no `when` does.
            let next = |name: &str, given: &[String], gave: &[(usize, String)]| {
                let open = open.lock().unwrap();
                pending
                    .iter()
                    .find(|ask| {
                        let id = ask["data"]["id"].as_str().unwrap_or("");
                        let holds = match open.get(id) {
                            Some(Ok(lines)) if picks(step) => {
                                lines.contains(&i) && !gave.contains(&(i, asked_as(ask)))
                            }
                            Some(Ok(lines)) => lines.is_empty(),
                            _ => !picks(step),
                        };
                        step_name(ask["path"].as_str().unwrap_or("")) == name
                            && holds
                            && !given.iter().any(|g| g == id)
                    })
                    .cloned()
            };
            match step {
                TestStep::Later(d) => {
                    if !moved {
                        used[i] = true;
                        moved = true;
                        let long = crate::expr::duration_ms(d).unwrap_or(0) as u64;
                        let by = stop_after(long, 0);
                        skew += by;
                        if by < long {
                            going = Some((i, long - by, 1, open_now(&journal)));
                        }
                    }
                    break;
                }
                // Like `later`, reached when no answer before it can be
                // given: the run waits, and is told to stop.
                TestStep::Cancel(role, why) => {
                    if !moved {
                        used[i] = true;
                        moved = true;
                        stopper.stop(role, why);
                    }
                    break;
                }
                // Somebody is away from now on, or there again.
                TestStep::Away(a) => {
                    if moved {
                        break;
                    }
                    used[i] = true;
                    moved = true;
                    let now = start + skew;
                    let others = children.iter_mut().map(|c| (&mut c.1, now));
                    let mut all = vec![(&mut journal, now)];
                    all.extend(others.chain(asleep(&mut world.asleep, now)));
                    let done = as_expected(a.by.as_ref(), away(file, &*board, a, &mut all, now));
                    if let Err(m) = done {
                        fail(&mut report, format!("away {}: {m}", a.who));
                    }
                    break;
                }
                // Somebody signs in at a service.
                TestStep::Signs(s) if s.is => {
                    if moved {
                        break;
                    }
                    used[i] = true;
                    moved = true;
                    let set = crate::accounts::of(file, &s.set).unwrap_or(&s.set);
                    board.signs(set, s.who.as_deref().unwrap_or(""), true);
                    break;
                }
                // A person works an item while the run waits.
                TestStep::ItemHand(h) => {
                    if moved {
                        break;
                    }
                    used[i] = true;
                    moved = true;
                    let now = start + skew;
                    let mut to = (&*inbox as &dyn crate::inbox::Inbox, &*begun);
                    let done = as_expected(Some(&h.by), by_hand(file, &*board, h, now))
                        .and_then(|_| lateness(file, &*board, &mut to, now, &mut late));
                    if let Err(m) = done {
                        fail(&mut report, format!("{} {}: {m}", h.what, h.queue));
                    }
                    break;
                }
                // A signal arrives from outside while the run waits. The
                // run hears it before what the script says next, as it
                // would: two signals are two moments.
                TestStep::Signal(..) | TestStep::Webhook(..) => {
                    if moved {
                        break;
                    }
                    used[i] = true;
                    moved = true;
                    let now = start + skew;
                    let says = match step {
                        TestStep::Webhook(call) => crate::webhook::played(file, call, now),
                        TestStep::Signal(s) => {
                            let of = |e: &Expr| eval_in(file, e, &Value::Null);
                            of(&s.value).and_then(|value| {
                                let (id, about) = s.about(now, None, &mut { of })?;
                                let told = crate::webhook::Told { value, id, about };
                                Ok(vec![(s.signal.clone(), test.role.clone(), told)])
                            })
                        }
                        _ => Ok(vec![]),
                    };
                    // (A call that no line's `where` lets in says nothing.)
                    let says = match says {
                        Ok(all) => all,
                        Err(m) => {
                            let what = match step {
                                TestStep::Signal(s) => format!("signal `{}`", s.signal),
                                _ => "webhook".to_string(),
                            };
                            fail(&mut report, format!("{what}: {m}"));
                            break;
                        }
                    };
                    for (name, role, told) in says {
                        let id = told.id.unwrap_or_else(|| crate::inbox::fresh_id(&name));
                        let mut to = (&*inbox as &dyn crate::inbox::Inbox, &*begun);
                        let it = (name.as_str(), &told.value, told.about);
                        if let Err(m) = said_now(file, &mut to, it, &id, &role, now) {
                            fail(&mut report, format!("signal `{name}`: {m}"));
                        }
                    }
                    break;
                }
                // A person changes a rule while the run waits.
                TestStep::RuleSet { .. } => {
                    used[i] = true;
                    moved = true;
                    if let Err(m) = set_rule(file, test, &*board, step) {
                        fail(&mut report, m);
                    }
                }
                TestStep::Always(name, choice, this_run, when, _) => {
                    let open = pending.iter().find(|ask| {
                        step_name(ask["path"].as_str().unwrap_or("")) == name
                            && ask["data"]["context"]["rule"].is_string()
                            && !given
                                .contains(&ask["data"]["id"].as_str().unwrap_or("").to_string())
                    });
                    let Some(ask) = open else { continue };
                    let d = &ask["data"];
                    let id = d["id"].as_str().unwrap_or("").to_string();
                    used[i] = true;
                    moved = true;
                    let role = d["roles"][0].as_str().unwrap_or("").to_string();
                    let ctx = &d["context"];
                    let here = if *this_run { " this run" } else { "" };
                    let said = format!("answer {name} with {choice} always{here}");
                    let change = crate::autonomy::always(
                        file,
                        ctx["rule"].as_str().unwrap_or(""),
                        ctx["tool"].as_str().unwrap_or(""),
                        &ctx["args"],
                        choice == "approve",
                        when.as_deref(),
                        &role,
                        *this_run,
                    );
                    match change {
                        Ok(c) if *this_run => {
                            let at = crate::inbox::now_ms() + skew;
                            let value = Some(c.here(at));
                            if let Err(m) = journal.record_answer(&id, choice, value, &role) {
                                fail(&mut report, format!("{said}: {m}"));
                            }
                        }
                        Ok(mut c) => {
                            c.answers(choice, &id, None);
                            c.via = "test".into();
                            match crate::autonomy::record(
                                &*board,
                                &c,
                                crate::inbox::now_ms() + skew,
                            ) {
                                Ok(done) => {
                                    let value = json!({"always": true, "rule": c.rule, "version": done["version"], "to": done["to"]});
                                    if let Err(m) =
                                        journal.record_answer(&id, choice, Some(value), &role)
                                    {
                                        fail(&mut report, format!("{said}: {m}"));
                                    }
                                }
                                Err(m) => fail(&mut report, format!("{said}: {m}")),
                            }
                        }
                        Err(m) => fail(&mut report, format!("{said}: {m}")),
                    }
                    given.extend(crate::autonomy::also_answered(
                        file,
                        &*board,
                        &mut journal,
                        &id,
                        choice,
                        (&role, None),
                    ));
                    given.push(id);
                }
                TestStep::AnswerQueued(tool, choice, edits, _) => {
                    let mut hit = None;
                    for (n, child) in children.iter().enumerate() {
                        for ask in child.1.pending() {
                            let d = &ask["data"];
                            let id = d["id"].as_str().unwrap_or("").to_string();
                            let t = d["context"]["tool"].as_str().unwrap_or("");
                            let same = t == tool || t.rsplit('.').next() == Some(tool.as_str());
                            if same && !given.contains(&id) && hit.is_none() {
                                let role = d["roles"][0].as_str().unwrap_or("").to_string();
                                hit = Some((n, id, role));
                            }
                        }
                    }
                    let Some((n, id, role)) = hit else { continue };
                    used[i] = true;
                    moved = true;
                    let done = match edits.is_empty() {
                        true => children[n].1.record_answer(&id, choice, None, &role),
                        false => edits
                            .iter()
                            .map(|(k, e)| eval_in(file, e, &Value::Null).map(|v| (k.clone(), v)))
                            .collect::<Result<serde_json::Map<String, Value>, String>>()
                            .map(Value::Object)
                            .and_then(|given| {
                                let stored = crate::autonomy::stored(&*board);
                                let j = &mut children[n].1;
                                crate::runtime::queued::check_edits(
                                    file, j, &id, &given, &role, &stored,
                                )?;
                                j.record_answer_edited(&id, choice, None, Some(&given), &role, None)
                            }),
                    };
                    if let Err(m) = done {
                        fail(&mut report, format!("answer queued `{tool}`: {m}"));
                    }
                    given.push(id);
                }
                // With no name, the first role that may answer does; `as finance
                // who dana`: that person, and no other.
                TestStep::Answer(name, choice, value, _, by) => {
                    // What the answer above brings comes first: the run may go
                    // on without the question this one is refused for.
                    if answered && by.as_ref().is_some_and(|b| b.refused.is_some()) {
                        break;
                    }
                    let Some(ask) = next(name, &given, &gave) else {
                        // It is for a question to come: what the lines above
                        // it gave may bring that, and goes first.
                        if moved && !picks(step) {
                            break;
                        }
                        dry.insert(i);
                        continue;
                    };
                    if told.iter().any(|t| are_rivals(&races, t, name)) {
                        break;
                    }
                    told.push(name);
                    gave.push((i, asked_as(&ask)));
                    let d = &ask["data"];
                    let id = d["id"].as_str().unwrap_or("").to_string();
                    used[i] = true;
                    moved = true;
                    let value = match value.as_ref().map(|e| eval_in(file, e, &Value::Null)) {
                        Some(Ok(v)) => Some(v),
                        Some(Err(m)) => {
                            fail(&mut report, format!("answer `{name}`: {m}"));
                            None
                        }
                        None => None,
                    };
                    let first = d["roles"][0].as_str().unwrap_or("");
                    let role = by.as_ref().and_then(|b| b.role.as_deref()).unwrap_or(first);
                    let who = by
                        .as_ref()
                        .map(|b| b.who.as_str())
                        .filter(|w| !w.is_empty());
                    // One of the program's people, where it says who they are.
                    let one = match by {
                        Some(_) => crate::staff::says(file, role, who.unwrap_or("")),
                        None => Ok(()),
                    };
                    // `refused`, said of a question that holds its answer to something.
                    let held = by.as_ref().is_some_and(|b| b.refused.is_some())
                        && choice == "provide"
                        && journal.pending().iter().any(|q| {
                            q["data"]["id"] == *id && !q["data"]["context"]["must"].is_null()
                        });
                    let done = match crate::people::HANDS.contains(&choice.as_str()) {
                        _ if one.is_err() => one,
                        true => {
                            let words = value.as_ref().and_then(Value::as_str);
                            let mut with = crate::people::Doing {
                                at: Some(start + skew),
                                file: Some(file),
                                fresh: by.as_ref().is_some_and(|b| b.fresh),
                                ..Default::default()
                            };
                            match choice.as_str() {
                                "pass" | "share" => with.to = words,
                                "draft" => with.value = value.as_ref(),
                                _ => with.note = words,
                            }
                            let me = crate::people::Person::new(role, who);
                            let away = || crate::away::all(&*board, with.at.unwrap_or(0));
                            let there = match (choice.as_str(), with.to) {
                                ("pass", Some(to)) => crate::away::not_there(&away(), to),
                                _ => Ok(()),
                            };
                            let done =
                                there.and_then(|_| journal.record_hand(&id, choice, &me, &with));
                            let open = journal.pending();
                            let its = open.iter().find(|q| q["data"]["id"] == *id);
                            crate::staff::moved(&*board, its, with.at.unwrap_or(0));
                            done
                        }
                        false => {
                            let done = journal.record_answer_as(&id, choice, value, role, who);
                            // Refused, as the line says: it waits for another.
                            let waits =
                                done.is_err() && by.as_ref().is_some_and(|b| b.refused.is_some());
                            if !waits {
                                given.push(id.clone());
                            }
                            done
                        }
                    };
                    let took = done.is_ok();
                    answered |= took && !crate::people::HANDS.contains(&choice.as_str());
                    if let Err(m) = as_expected(by.as_ref(), done) {
                        // Whoever they are was let: what they said may not do.
                        let again = match took && held {
                            true => ". `refused` is said of who is not let; an answer that an `ensure` does not hold for is taken, and asked for again: the next `answer` line gives it",
                            false => "",
                        };
                        fail(&mut report, format!("answer `{name}`: {m}{again}"));
                    }
                }
                _ => {}
            }
        }
        // (While one it began waits, the run itself may have ended.)
        if matches!(outcome, Outcome::Waiting) {
            let came = used.iter().zip(&was).enumerate();
            waited.extend(came.filter(|(_, (u, w))| **u && !**w).map(|(i, _)| i));
        }
        if !moved {
            break;
        }
        journal.rewind();
        for child in children.iter_mut() {
            child.1.rewind();
        }
    }
    // Time that goes by after the run has ended (`later` lines the run
    // never waited for): a handoff whose time passes escalates, and the runs
    // before this one that still wait go on when their time has come.
    for (i, s) in test.steps.iter().enumerate() {
        if let (TestStep::Away(a), false, false) = (s, used[i], matches!(outcome, Outcome::Waiting))
        {
            used[i] = true;
            let now = start + skew;
            let mut all: Vec<_> = asleep(&mut world.asleep, now).collect();
            if let Err(m) = as_expected(a.by.as_ref(), away(file, &*board, a, &mut all, now)) {
                fail(&mut report, format!("away {}: {m}", a.who));
            }
        }
        // A person works what the run left them.
        if let (TestStep::ItemHand(h), false, false) =
            (s, used[i], matches!(outcome, Outcome::Waiting))
        {
            used[i] = true;
            let now = start + skew;
            let mut to = (&*inbox as &dyn crate::inbox::Inbox, &*begun);
            let done = as_expected(Some(&h.by), by_hand(file, &*board, h, now))
                .and_then(|_| lateness(file, &*board, &mut to, now, &mut late));
            if let Err(m) = done {
                fail(&mut report, format!("{} {}: {m}", h.what, h.queue));
            }
        }
        if let (TestStep::Later(d), false) = (s, used[i]) {
            used[i] = true;
            let mut left = crate::expr::duration_ms(d).unwrap_or(0) as u64;
            for stops in 0..=MOST_STOPS {
                let now = start + skew;
                let waits = (world.asleep.iter()).filter(|a| matches!(a.outcome, Outcome::Waiting));
                let term = match file.queues.is_empty() {
                    true => None,
                    false => crate::keep::next_term_of(&*board, now),
                };
                let next = waits
                    .filter_map(|a| next_moment(&a.journal, now))
                    .chain(term.map(|at| at.saturating_sub(now)))
                    .filter(|ms| *ms > 0 && *ms <= left && stops < MOST_STOPS)
                    .min()
                    .filter(|_| world.last);
                let by = next.unwrap_or(left);
                (skew, left) = (skew + by, left - by);
                if !file.queues.is_empty() {
                    let now = start + skew;
                    let mut to = (&*inbox as &dyn crate::inbox::Inbox, &*begun);
                    if let Err(m) = lateness(file, &*board, &mut to, now, &mut late) {
                        fail(&mut report, format!("later {d}: {m}"));
                    }
                }
                // (Between two runs, they go on beside the next one.)
                if world.last {
                    for t in wake(&mut world.asleep, &with, skew) {
                        if !unscripted.contains(&t) {
                            unscripted.push(t);
                        }
                    }
                }
                if next.is_none() {
                    break;
                }
            }
        }
    }
    // What the runs queued calls were handed to wrote, read with the run's
    // own by `expect event` and `expect emitted`.
    // So is what the runs before this one did while it was played.
    let child_events: Vec<Value> = children
        .iter()
        .flat_map(|c| c.1.events.iter())
        .chain(
            world
                .asleep
                .iter()
                .zip(&asleep_had)
                .flat_map(|(a, had)| a.journal.events.get(*had..).unwrap_or(&[])),
        )
        .chain(&late)
        .cloned()
        .collect();
    for m in open
        .lock()
        .unwrap()
        .values()
        .filter_map(|h| h.as_ref().err())
    {
        if !report.failures.contains(m) {
            report.failures.push(m.clone());
        }
    }
    let clock_now = start + skew;
    if world.clock.is_some() {
        world.clock = Some(clock_now);
    }
    report.events = journal.events.len() - had;
    report.journal = journal.events.clone();
    report.calls = crate::offered::calls(&journal.events);
    report.holes = holes.lock().unwrap().clone();
    report.said = said.lock().unwrap().clone();
    report.denied = journal
        .events
        .iter()
        .filter(|e| e["kind"] == "tool.denied" && e["data"]["why"].is_string())
        .map(|e| Denied {
            path: e["path"].as_str().unwrap_or("").to_string(),
            // The attempt is the number in its key: `addr|kind|n|ord`.
            attempt: e["k"]
                .as_str()
                .and_then(|k| k.split('|').nth(2))
                .and_then(|n| n.parse().ok())
                .unwrap_or(0),
            tool: e["data"]["tool"].as_str().unwrap_or("").to_string(),
            reason: match e["data"]["reason"].as_str() {
                Some(r) if !r.is_empty() => {
                    format!("{r}: {}", e["data"]["why"].as_str().unwrap_or(""))
                }
                _ => e["data"]["why"].as_str().unwrap_or("").to_string(),
            },
        })
        .collect();

    let (state, result, reason) = match (&refusal, &outcome) {
        (Some(m), _) => ("refused", Value::Null, m.clone()),
        (None, Outcome::Done(v)) => ("done", v.clone(), gone_wrong(&world.asleep)),
        (None, Outcome::Waiting) => {
            let mut why = waits_on(&journal);
            why.extend(Some(gone_wrong(&world.asleep)).filter(|w| !w.is_empty()));
            ("waiting", Value::Null, why.join("; "))
        }
        (None, Outcome::Failed(m)) => ("failed", Value::Null, m.clone()),
        (None, Outcome::Cancelled(who)) => ("cancelled", Value::Null, who.told()),
    };
    // What the test wrote and the run never met would let it pass by accident.
    for t in &unscripted {
        report.failures.push(t.clone());
    }
    // It was stopped as it would have gone on for ever: that is no failure
    // the test may expect.
    if let Some(why) = world.enough.get() {
        report.failures.push(why.clone());
    } else if state == "failed" && !test.steps.iter().any(speaks_of_failing) {
        // Where nothing is said of it, whoever reads the test would think
        // the run did its work.
        report.failures.push(format!(
            "the run failed, and no line of the test says it does (`expect failed \"...\"`): {reason}"
        ));
    }
    // What an attempt says again once its process has ended (`--crash`).
    let again = match world.crash.is_some() {
        true => crate::crash::repeats(journal.events.iter().chain(child_events.iter())),
        false => Default::default(),
    };
    let counted = |tool: &str| {
        let of = |e: &Expectation| matches!(e, Expectation::CalledTimes(c, _) if c.tool == tool);
        test.steps
            .iter()
            .any(|s| matches!(s, TestStep::Expect(e, ..) if of(e)))
    };
    let made = |tool: &str| {
        journal.events.iter().any(|e| {
            let full = e["data"]["tool"].as_str().unwrap_or("");
            e["kind"] == "tool.called"
                && e["data"]["by"] != "ensure"
                && (full == tool || full.rsplit('.').next() == Some(tool))
        })
    };
    // In another order (`--orders`) one may end before its neighbour asked for
    // what the test has for it: that is no mistake of the test.
    let lines = match world.orders.is_some() {
        true => &[][..],
        false => &test.steps[..],
    };
    for (i, s) in lines.iter().enumerate() {
        if let (TestStep::Signal(s), false) = (s, used[i]) {
            let name = &s.signal;
            report.failures.push(format!(
                "`signal {name}` was never sent: a test sends it while the run waits, and this one was {state} first"
            ));
        }
        if let (TestStep::Signs(l), false) = (s, used[i]) {
            fail(
                &mut report,
                format!(
                    "`connect {} for \"{}\"` was never reached: a person signs in while the run waits for it (`given {} not connected` before the run has it wait), and this one is {state}",
                    l.set,
                    l.who.as_deref().unwrap_or(""),
                    l.set
                ),
            );
        }
        if let (TestStep::ItemHand(h), false) = (s, used[i]) {
            report.failures.push(format!(
                "`{} {}` was never reached: a person works an item while the run waits, or once it has ended, and this one is {state}",
                h.what, h.queue
            ));
        }
        if let (TestStep::Webhook(call), false) = (s, used[i]) {
            report.failures.push(format!(
                "`webhook \"{}\"` was never sent: a test sends it while the run waits, and this one was {state} first",
                call.path
            ));
        }
        if let (TestStep::Cancel(role, _), false) = (s, used[i]) {
            report.failures.push(format!(
                "`cancel as {role}` was never reached: a test stops a run while it waits on a person, and this one was {state} first{}",
                match world.clock.is_none() && journal.of_kind("wait.done").next().is_some() {
                    true => ". Its waits for time went by at once: with a `later 10s` before the `cancel`, the test has a clock, and the run is stopped while it waits",
                    false => "",
                }
            ));
        }
        let played = played.lock().unwrap();
        let reached = |i: usize| parts.lock().unwrap().get(&i).copied();
        // Which line it is, among the test's lines for the same task or tool.
        let nth = |same: &dyn Fn(&TestStep) -> bool| {
            let k = test.steps[..=i].iter().filter(|x| same(x)).count();
            match k {
                1 => "1st".to_string(),
                2 => "2nd".to_string(),
                3 => "3rd".to_string(),
                k => format!("{k}th"),
            }
        };
        match s {
            // Another run of the test may yet need it.
            _ if !world.last => {}
            TestStep::Task(n, _, Some(_)) if !played.contains(&i) => {
                let k = nth(&|x| matches!(x, TestStep::Task(m, ..) if m == n));
                report.failures.push(format!(
                    "the {k} `task {n}` line never answered: its `when` held nowhere the task ran"
                ))
            }
            TestStep::Tool(n, _, Some(_)) if !played.contains(&i) => {
                let k = nth(&|x| matches!(x, TestStep::Tool(m, ..) if m == n));
                report.failures.push(format!(
                    "the {k} `tool {n}` line never answered: no call made its `when` hold"
                ))
            }
            // An answer after a `then` is there for a refusal, or a call, that
            // the test counts on. (Not where the run stopped at a call the
            // agent made, waiting on a person or left by a race: what would
            // have come next may be said.)
            TestStep::Task(n, says, _)
                if played.contains(&i)
                    && reached(i)
                        .is_some_and(|k| k + 1 < says.len() && says[k].calls.is_empty()) =>
            {
                let got = reached(i).unwrap_or(0) + 1;
                let what = match got {
                    1 => "its first answer was taken".to_string(),
                    k => format!("its first {k} answers were enough"),
                };
                let round = match in_rounds(file, n) {
                    None => String::new(),
                    Some(Rounds::Loop) => format!(". It is done anew in each round it stands in, and each begins with the first answer again: one for the second is `task {n} when round == 2 returns ...`"),
                    Some(Rounds::Stages) => format!(". It is done anew each time its stage is played, and each begins with the first answer again: `round` counts the stages begun, whichever they are, so that one for the third stage is `task {n} when round == 3 returns ...`"),
                };
                report.failures.push(format!(
                    "`task {n}` has {} answers in turn (`then`), and {} never asked for: {what}{round}",
                    says.len(),
                    match says.len() - got {
                        1 => "the last was".to_string(),
                        k => format!("the last {k} were"),
                    }
                ))
            }
            // The same for a tool: no call, with whatever arguments, came as
            // far as its last answers. (Not where the test counts its calls:
            // the answer is there to show that nothing asked for it. Nor
            // where the run failed, and stopped what else was under way; nor
            // of a tool that only checks: `expect called` does not see it.)
            TestStep::Tool(n, says, _)
                if played.contains(&i)
                    && !matches!(state, "failed" | "cancelled")
                    && !counted(n)
                    && made(n)
                    && reached(i).is_some_and(|k| k + 1 < says.len()) =>
            {
                let got = reached(i).unwrap_or(0) + 1;
                report.failures.push(format!(
                    "`tool {n}` has {} answers in turn (`then`), and {} never asked for: no call was made {} with the same inputs (to show that it is not, count them: `expect called {n} {}`{})",
                    says.len(),
                    match says.len() - got {
                        1 => "the last was".to_string(),
                        k => format!("the last {k} were"),
                    },
                    match got {
                        1 => "twice".to_string(),
                        k => format!("{} times", k + 1),
                    },
                    match got {
                        1 => "1 time".to_string(),
                        k => format!("{k} times"),
                    },
                    // Each try of a call that failed took one of the answers.
                    match says.iter().any(|s| s.fails().is_some()) {
                        true => ", less those made again after they failed, which are one call",
                        false => "",
                    },
                ))
            }
            // What an id is, for a run that made none of that name (or not so
            // many): the test speaks of another way through the program.
            TestStep::Given(n, e) if !file.context.contains(n) && made_by_a_step(file, wf, n) => {
                let many = match eval_in(file, e, &Value::Null) {
                    Ok(Value::Array(all)) => all.len(),
                    _ => 1,
                };
                let had = asked
                    .lock()
                    .unwrap()
                    .get(&format!("given\u{0}{n}"))
                    .copied();
                let had = had.unwrap_or(0);
                if had < many {
                    report.failures.push(match had {
                        0 => {
                            format!("`given {n}` was never used: no step made a `{n}` in this run")
                        }
                        k => format!("`given {n}` says {many} of them, and this run made {k}"),
                    });
                }
            }
            // A line with no `when` answers what the others leave: one that
            // never did was written for a run that went elsewhere.
            // A task the run reached and stopped before its model was asked
            // (a person's no, or a sibling in a `parallel` loop failing first,
            // which races with it) does not make its line a mistake.
            TestStep::Task(n, _, None)
                if !played.contains(&i)
                    && (test.steps.iter().enumerate().any(|(j, x)| {
                        matches!(x, TestStep::Task(m, ..) if m == n) && played.contains(&j)
                    }) || !lost_race(file, &journal, n)
                        && !journal.events.iter().any(|ev| {
                            ev["kind"]
                                .as_str()
                                .is_some_and(|k| k == "task.started" || k.starts_with("ask."))
                                && step_name(ev["path"].as_str().unwrap_or("")) == n.as_str()
                        })) =>
            {
                let k = nth(&|x| matches!(x, TestStep::Task(m, ..) if m == n));
                let ran = test.steps.iter().enumerate().any(|(j, x)| {
                    matches!(x, TestStep::Task(m, ..) if m == n) && played.contains(&j)
                });
                // Begun more than once, in a loop: each time begins its
                // answers again.
                let begun: HashSet<&str> = (journal.events.iter())
                    .filter(|e| {
                        e["kind"] == "task.started"
                            && step_name(e["path"].as_str().unwrap_or("")) == n.as_str()
                    })
                    .filter_map(|e| e["addr"].as_str())
                    .collect();
                let again = match begun.len() > 1 {
                    true => format!(" (`then` is what its next attempt hands in; each item and each round begins at the first answer again: for another answer there, `task {n} when <condition> returns ...`)"),
                    false => String::new(),
                };
                report.failures.push(if ran {
                    format!("the {k} `task {n}` line never answered: another line answered each time the task ran{again}")
                } else {
                    let where_it_is = in_one_begun(file, &world.due, n);
                    format!("the {k} `task {n}` line never answered: task `{n}` never ran{where_it_is}")
                })
            }
            // A tool line whose tool was never called stays allowed: it says
            // what the call would answer, in a test that shows the call is
            // not made. One the other lines always answered first is a mistake.
            TestStep::Tool(n, _, None)
                if !played.contains(&i)
                    && test.steps.iter().enumerate().any(|(j, x)| {
                        matches!(x, TestStep::Tool(m, ..) if m == n) && played.contains(&j)
                    }) =>
            {
                let k = nth(&|x| matches!(x, TestStep::Tool(m, ..) if m == n));
                report.failures.push(format!(
                    "the {k} `tool {n}` line never answered: another line answered each call"
                ))
            }
            // The lines of a judge answer in turn, the last from then on: one
            // past what was asked of it says what nothing asked. (One that
            // was asked nothing says what it would have said.)
            // Of several judges, one is not asked once the others have
            // decided: what it would have said is no mistake.
            TestStep::Judge(n, by, ..)
                if (world.clock.is_none() || test.own.contains(&i))
                    && !(test.steps.iter())
                        .any(|x| matches!(x, TestStep::Judge(m, b, ..) if m == n && b != by))
                    && !matches!(state, "failed" | "cancelled") =>
            {
                let same =
                    |x: &TestStep| matches!(x, TestStep::Judge(m, b, ..) if m == n && b == by);
                let before = test.steps[..i].iter().filter(|x| same(x)).count();
                let asked = asked.lock().unwrap();
                let times = (asked.iter())
                    .filter(|(key, _)| match (key.split_once('\u{0}'), by) {
                        (Some((task, _)), None) => task == n,
                        (Some((task, agent)), Some(by)) => task == n && agent == by,
                        _ => false,
                    })
                    .map(|(_, times)| *times)
                    .max()
                    .unwrap_or(0);
                if times > 0 && before >= times {
                    let k = nth(&same);
                    let times = match times {
                        1 => "once".to_string(),
                        t => format!("{t} times"),
                    };
                    report.failures.push(format!(
                        "the {k} `judge {n}` line never answered: this judge was asked {times}, and its lines answer in turn"
                    ))
                }
            }
            _ => {}
        }
        drop(played);
        if let (TestStep::Always(name, choice, ..), false) = (s, used[i]) {
            report.failures.push(format!(
                "`answer {name} with {choice} always` was never asked for by a rule"
            ));
        }
        if let (TestStep::RuleSet { rule, .. }, false) = (s, used[i]) {
            report.failures.push(format!(
                "`rule {rule} ...` was never reached: a test changes a rule before the run, or while it waits, and this one was {state} first"
            ));
        }
        if let (TestStep::Answer(name, choice, _, _, by), false) = (s, used[i]) {
            // Refused, as it says: it was asked, and is asked no more.
            match by.as_ref().filter(|b| b.refused.is_some()) {
                Some(by) => match asked_no_more(&journal, name, choice) {
                    Some(why) => {
                        if let Err(m) = as_expected(Some(by), Err::<(), _>(why)) {
                            report.failures.push(format!("answer `{name}`: {m}"));
                        }
                    }
                    None => report
                        .failures
                        .push(never(file, &world.due, name, choice, s)),
                },
                None => report
                    .failures
                    .push(never(file, &world.due, name, choice, s)),
            }
        }
        if let (TestStep::AnswerQueued(tool, choice, ..), false) = (s, used[i]) {
            report.failures.push(format!(
                "`answer queued {tool} with {choice}` was never asked for: no queued call to it waited"
            ));
        }
    }
    // What an expression of an `expect` reads: the run's result, what the
    // run left, the day and the moment it began.
    let scope_now = || {
        let mut scope = scope_after(
            file,
            &test.workflow,
            &holder,
            &result,
            (&*board, &journal),
            clock_now,
        );
        // The day and the moment the run began, as its steps read
        // them (a test's `clock` sets them).
        if let Some(t) = chrono::DateTime::from_timestamp_millis(start as i64) {
            let zone = journal.events.first().and_then(crate::zone::recorded);
            if let Some(day) = crate::zone::day_at(t.timestamp_millis(), zone.as_deref()) {
                scope["today"] = json!(day);
            }
            scope["started"] = json!(t.format("%Y-%m-%dT%H:%M:%SZ").to_string());
        }
        scope
    };
    for (i, s) in test.steps.iter().enumerate() {
        let TestStep::Expect(e, line) = s else {
            continue;
        };
        // The next line that moved the run on, if this one is not the last.
        let on = (i + 1..test.steps.len()).find(|j| {
            let moves = matches!(
                test.steps[*j],
                TestStep::Later(_)
                    | TestStep::Answer(..)
                    | TestStep::Always(..)
                    | TestStep::AnswerQueued(..)
                    | TestStep::Signal(..)
                    | TestStep::ItemHand(..)
                    | TestStep::Away(..)
                    | TestStep::Signs(..)
                    | TestStep::Webhook(..)
                    | TestStep::Cancel(..)
            );
            moves && used[*j]
        });
        let (e, many) = match e {
            Expectation::Count(of, n) => (&**of, Some(*n)),
            e => (e, None),
        };
        // Of what the journals hold: at least one, or so many.
        let counted = |who: &str, did: &str, fits: &dyn Fn(&Value) -> bool| {
            // An attempt under way when time goes by (`takes 2h`) is picked up
            // by each playing of the run: it began once.
            let mut under_way: HashMap<&str, &Value> = HashMap::new();
            let mut each: Vec<&Value> = vec![];
            for ev in journal.events.iter().chain(child_events.iter()) {
                if again.contains(&(ev as *const Value)) {
                    continue;
                }
                let (addr, kind) = (ev["addr"].as_str().unwrap_or(""), ev["kind"].as_str());
                let attempt = &ev["data"]["attempt"];
                match kind.unwrap_or("") {
                    "task.started" if under_way.insert(addr, attempt) == Some(attempt) => continue,
                    "task.done" | "task.failed" => {
                        under_way.remove(addr);
                    }
                    _ => {}
                }
                each.push(ev);
            }
            let count = each.into_iter().filter(|ev| fits(ev)).count();
            match many {
                Some(n) if n != count => Some(not_so_many(who, did, count, n)),
                None if count == 0 => Some(not_so_many(who, did, 0, 0)),
                _ => None,
            }
        };
        let problem = match e {
            Expectation::Snapshot { of, src, .. } => {
                let at = world.snapshots.iter().find(|(_, l)| l == line);
                let file_name = at.map(|(f, _)| f.clone()).unwrap_or_default();
                report.snapshots.push(crate::snapshot::Taken {
                    line: *line,
                    file: file_name,
                    of: src.clone(),
                    value: eval_in(file, of, &scope_now()),
                });
                None
            }
            Expectation::Outcome(want) if want == state => None,
            // The run was waiting there: a line after this one moved it on.
            Expectation::Outcome(want)
                if want == "waiting" && on.is_some_and(|j| waited.contains(&j)) =>
            {
                None
            }
            Expectation::Rows { db, sql, are, src } => {
                match (eval_in(file, are, &scope_now()), world.dbs.get(db)) {
                    (Err(m), _) => Some(m),
                    (_, None) => Some(format!(
                        "no `given db {db} holds ...` line of the test says what it held"
                    )),
                    (Ok(want), Some(held)) => match held.rows(sql) {
                        Err(m) => Some(format!("expect db {db} \"{sql}\": {m}")),
                        Ok(got) if crate::expr::same(&got, &want, file) => None,
                        Ok(got) => Some(format!(
                            "expect db {db} \"{sql}\" == {src}: the rows are {}",
                            crate::expr::short(&got, 600)
                        )),
                    },
                }
            }
            Expectation::Outcome(want) => {
                let mut m = format!("expected {want}, the run is {state}");
                if want == "waiting" && on.is_some() {
                    m.push_str(": it had ended before the line that comes after this one");
                }
                if !reason.is_empty() {
                    m.push_str(&format!(" ({reason})"));
                }
                Some(m)
            }
            Expectation::Begun(c) => {
                let mut all = begun.seen.lock().unwrap().clone();
                // Started by an agent, as a tool: played in this run. One that
                // waited inside is told of again as the run goes on, under the
                // key it had.
                let played = journal.events.iter();
                let mut keys = std::collections::HashSet::new();
                let mut first = |ev: &Value| {
                    let key = ev["data"]["key"].as_str();
                    key.is_none_or(|k| keys.insert(k.to_string()))
                };
                all.extend(
                    played
                        .filter(|ev| ev["kind"] == "workflow.called" && first(ev))
                        .map(|ev| {
                            let w = ev["data"]["workflow"].as_str().unwrap_or("");
                            (w.to_string(), ev["data"]["args"].clone())
                        }),
                );
                let part = journal.events.iter().find(|ev| {
                    let path = ev["path"].as_str().unwrap_or("");
                    let its = path.rsplit('/').next().unwrap_or("");
                    let inside = path.contains('/');
                    ev["kind"] == "workflow.started" && inside && its == c.tool
                });
                match part.filter(|_| many == Some(0) && all.iter().all(|(w, _)| *w != c.tool)) {
                    // Played all the same, by a step of the run.
                    Some(_) => Some(format!(
                        "`{0}` was played, by the step `run {0}(...)`, as a part of this run: `begun` counts the runs begun on their own, by a `spawn`, a signal or a door. `expect !event workflow.started in {0}` says that it was not played either",
                        c.tool
                    )),
                    None => runs_begun(file, c, &all, &scope_now(), many),
                }
            }
            Expectation::Reached {
                workflow,
                which,
                text,
                stopped,
            } => match which.as_ref().map(|w| eval_in(file, w, &scope_now())) {
                Some(Err(m)) => Some(m),
                of => {
                    let of = of.and_then(Result::ok);
                    let (kind, says, did) = match stopped {
                        true => ("run.stopped", "reason", "cancelled"),
                        false => ("run.spoken", "text", "told"),
                    };
                    let to = |ev: &Value| {
                        ev["kind"] == kind
                            && ev["data"]["workflow"] == workflow.as_str()
                            && of.as_ref().is_none_or(|of| {
                                ev["data"]["which"] == *of || ev["data"]["run"] == *of
                            })
                    };
                    let holds = |ev: &Value| {
                        let said = ev["data"][says].as_str().unwrap_or("");
                        text.as_ref().is_none_or(|t| said.contains(t.as_str()))
                    };
                    let did = match text {
                        Some(t) => format!("{did} \"{t}\""),
                        None => did.to_string(),
                    };
                    let who = match &of {
                        Some(of) => format!("`{workflow}({})` was", crate::expr::short(of, 60)),
                        None => format!("a run of `{workflow}` was"),
                    };
                    counted(&who, &did, &|ev| {
                        to(ev) && holds(ev) && ev["data"]["heard"] == true
                    })
                    .map(|m| {
                        let all = journal.events.iter().chain(child_events.iter());
                        let mut said: Vec<String> = vec![];
                        for ev in all.filter(|ev| to(ev)) {
                            let words = crate::expr::short(&ev["data"][says], 200);
                            said.push(match ev["data"]["heard"] == true {
                                true => words,
                                false => format!("{words}, and nobody was there to hear"),
                            });
                        }
                        match said.is_empty() || many == Some(0) {
                            true => m,
                            false => format!("{m} (it was said: {})", said.join("; ")),
                        }
                    })
                }
            },
            Expectation::Emitted(c) => {
                let sent = |ev: &Value| {
                    ev["kind"] == "signal.emitted" && ev["data"]["signal"] == c.tool.as_str()
                };
                let args = c.args.iter().map(|(n, x)| {
                    let v = eval_in(file, x, &scope_now()).map_err(|m| format!("`{n}`: {m}"))?;
                    Ok((n.as_str(), v))
                });
                match args.collect::<Result<Vec<(&str, Value)>, String>>() {
                    Err(m) => Some(m),
                    Ok(args) => {
                        let holds = |ev: &Value| {
                            let v = &ev["data"]["value"];
                            let part = |n: &str| if n.is_empty() { v } else { &v[n] };
                            args.iter().all(|(n, want)| *part(n) == *want)
                        };
                        let given = args.iter().map(|(n, v)| match n.is_empty() {
                            true => v.to_string(),
                            false => format!("{n}: {v}"),
                        });
                        let given: Vec<String> = given.collect();
                        let who = match given.is_empty() {
                            true => format!("`{}` was", c.tool),
                            false => format!("`{}({})` was", c.tool, given.join(", ")),
                        };
                        counted(&who, "emitted", &|ev| sent(ev) && holds(ev)).map(|m| {
                            let all = journal.events.iter().chain(child_events.iter());
                            let said: Vec<String> = all
                                .filter(|ev| sent(ev))
                                .map(|ev| crate::expr::short(&ev["data"]["value"], 200))
                                .collect();
                            match args.is_empty() || said.is_empty() || many == Some(0) {
                                true => m,
                                false => format!("{m} (it carried: {})", said.join("; ")),
                            }
                        })
                    }
                }
            }
            Expectation::Notified(role, text) => {
                let sent =
                    |ev: &Value| ev["kind"] == "notify.sent" && ev["data"]["to"] == role.as_str();
                let holds = |ev: &Value| {
                    let said = ev["data"]["message"].as_str().unwrap_or("");
                    text.as_ref().is_none_or(|t| said.contains(t.as_str()))
                };
                let did = match text {
                    Some(t) => format!("notified \"{t}\""),
                    None => "notified".into(),
                };
                counted(&format!("`{role}` was"), &did, &|ev| sent(ev) && holds(ev)).map(|m| {
                    let all = journal.events.iter().chain(child_events.iter());
                    let told: Vec<String> = all
                        .filter(|ev| sent(ev))
                        .map(|ev| crate::expr::short(&ev["data"]["message"], 200))
                        .collect();
                    match told.is_empty() || many == Some(0) {
                        true => m,
                        false => format!("{m} (told: {})", told.join(", ")),
                    }
                })
            }
            Expectation::Count(..) => None,
            Expectation::EndedFor(end, why) if state == end && reason.contains(why.as_str()) => {
                None
            }
            Expectation::EndedFor(end, why) if state == end => Some(match state {
                "failed" => {
                    format!("expected a failure that says \"{why}\", the run failed ({reason})")
                }
                _ => {
                    format!("expected to be refused with \"{why}\", the run is refused ({reason})")
                }
            }),
            Expectation::EndedFor(end, _) if !reason.is_empty() => {
                Some(format!("expected {end}, the run is {state} ({reason})"))
            }
            Expectation::EndedFor(end, _) => Some(format!("expected {end}, the run is {state}")),
            Expectation::Said(text) => {
                let said: Vec<&str> = journal
                    .events
                    .iter()
                    .chain(child_events.iter())
                    .filter(|ev| ev["kind"] == "said")
                    .filter_map(|ev| ev["data"]["text"].as_str())
                    .collect();
                let times = said.iter().filter(|t| t.contains(text.as_str())).count();
                if let Some(n) = many {
                    (times != n).then(|| not_so_many(&format!("\"{text}\" was"), "said", times, n))
                } else if times > 0 {
                    None
                } else if said.is_empty() {
                    Some(match (state, reason.is_empty()) {
                        ("failed" | "refused", false) => {
                            format!("\"{text}\" was never said: the run is {state} ({reason})")
                        }
                        _ => format!("\"{text}\" was never said: the run said nothing"),
                    })
                } else {
                    let said: Vec<String> = said
                        .iter()
                        .map(|t| format!("{:?}", crate::expr::short(&json!(t), 80)))
                        .collect();
                    Some(format!(
                        "\"{text}\" was never said (said: {})",
                        said.join(", ")
                    ))
                }
            }
            // `result == none` holds of a run that returned none, and not of
            // one that never came to its end.
            Expectation::Expr(x, src) if state != "done" && reads_result(x) => {
                Some(match reason.is_empty() {
                    true => format!("expected {src}, the run is {state}"),
                    false => format!("expected {src}, the run is {state} ({reason})"),
                })
            }
            Expectation::Expr(x, src) => match eval_in(file, x, &scope_now()) {
                Ok(Value::Bool(true)) => None,
                // What was compared, beside what was written: `result` is
                // what the reader goes looking for otherwise.
                Ok(Value::Bool(false)) => {
                    let mut sides = vec![];
                    crate::expr::measurable(x, &mut sides);
                    // `result.contains("Ana")`: of what it was asked.
                    let asked = match x {
                        Expr::Not(x) => x,
                        x => x,
                    };
                    if let Expr::Call(of, _, _) | Expr::Field(of, _) = asked {
                        if let Some(name) = crate::expr::named(of) {
                            sides.insert(0, (name, (**of).clone()));
                        }
                    }
                    let is: Vec<String> = sides
                        .iter()
                        .filter_map(|(name, x)| {
                            let v = eval_in(file, x, &scope_now()).ok()?;
                            let v = match &v {
                                Value::String(_) => {
                                    format!("{:?}", crate::expr::short(&v, 200))
                                }
                                _ => crate::expr::short(&v, 200),
                            };
                            Some(format!("{name} is {v}"))
                        })
                        .collect();
                    Some(match is.is_empty() {
                        true => format!("expected {src}, it is false"),
                        false => format!("expected {src}: {}", is.join(", ")),
                    })
                }
                Ok(v) => Some(format!("expected {src}, it is {v}")),
                // What it reads was never there: the run did not get so far.
                Err(m) => Some(match (state, reason.is_empty()) {
                    ("failed" | "refused", false) => {
                        format!("expected {src}: {m} (the run is {state}: {reason})")
                    }
                    _ => format!("expected {src}: {m}"),
                }),
            },
            Expectation::Told(task, text) => {
                let told: Vec<&Exchange> = report.said.iter().filter(|x| &x.task == task).collect();
                // In its messages, or in what stands above them (`system:`).
                let hears = |x: &&&Exchange| {
                    let mut all = x.messages.iter();
                    x.system.contains(text.as_str())
                        || all.any(|(who, m)| {
                            ["engine", "submit", "user", "assistant"].contains(who)
                                && m.contains(text.as_str())
                        })
                };
                let times = told.iter().filter(hears).count();
                if let Some(n) = many {
                    let who = format!("`{task}`'s agent was");
                    let did = format!("told \"{text}\"");
                    (times != n).then(|| not_so_many(&who, &did, times, n))
                } else if told.is_empty() {
                    Some(format!("`{task}`'s agent was never asked anything"))
                } else if times > 0 {
                    None
                } else {
                    // It read it all the same, in what a tool answered or in
                    // its own words: `told` is what the program says to it.
                    let from = |who: &str| {
                        let mut all = told.iter().flat_map(|x| &x.messages);
                        all.any(|(w, m)| *w == who && m.contains(text.as_str()))
                    };
                    let hint = match (from("tool"), from("agent")) {
                        (true, _) => ": a tool answered it, and `told` looks at what the program and the engine tell the agent (which tool was called, and with what, is `expect called`)",
                        (_, true) => ": it wrote that itself, and `told` looks at what the program and the engine tell the agent",
                        _ => "",
                    };
                    Some(format!("`{task}`'s agent was never told \"{text}\"{hint}"))
                }
            }
            Expectation::Called(one) if one.len() == 1 && file.handlers.contains(&one[0].tool) => {
                // One is called once at most: on record first, and not again
                // where the process ended right then (`--crash`).
                let its = |kind: &str| {
                    let of = |e: &&Value| {
                        e["kind"] == kind && e["data"]["handler"] == one[0].tool.as_str()
                    };
                    journal.events.iter().filter(of).count()
                };
                let went = its("handler.called") > its("handler.failed");
                (!called.contains(&one[0].tool) && !went)
                    .then(|| format!("handler `{}` was never called", one[0].tool))
            }
            Expectation::Called(_) | Expectation::CalledTimes(..) | Expectation::NotCalled(_) => {
                calls_seen(file, e, &journal.events, &scope_now())
            }
            Expectation::Asked(agent, task) => {
                let within = |ev: &Value| {
                    let at = step_name(ev["path"].as_str().unwrap_or(""));
                    task.as_ref().is_none_or(|t| at == t)
                };
                let asks = |ev: &Value| {
                    ev["kind"] == "task.started"
                        && ev["data"]["resting"] != true
                        && ev["data"]["few"] != true
                        || ev["kind"] == "agent.turn" && ev["data"]["judge"] == true
                };
                let place = task
                    .as_ref()
                    .map_or(String::new(), |t| format!(" in `{t}`"));
                let m = counted(
                    &format!("agent `{agent}` was"),
                    &format!("asked{place}"),
                    &|ev| asks(ev) && within(ev) && ev["data"]["agent"] == agent.as_str(),
                );
                let all = journal.events.iter().chain(child_events.iter());
                let mut others: Vec<String> = all
                    .filter(|ev| asks(ev) && within(ev))
                    .filter_map(|ev| ev["data"]["agent"].as_str())
                    .filter(|a| a != agent)
                    .map(|a| format!("`{a}`"))
                    .collect();
                others.sort();
                others.dedup();
                m.map(|m| match others.is_empty() {
                    true => m,
                    false => format!("{m} ({} was)", others.join(", ")),
                })
            }
            Expectation::Loaded(n) | Expectation::ReadSkill(n, _) => {
                let want = match e {
                    Expectation::ReadSkill(_, path) => path.as_str(),
                    _ => "SKILL.md",
                };
                let (who, did) = match e {
                    Expectation::Loaded(_) => (format!("skill `{n}` was"), "loaded"),
                    _ => (format!("`{want}` of skill `{n}` was"), "read"),
                };
                counted(&who, did, &|ev| {
                    ev["kind"] == "tool.returned"
                        && ev["data"]["by"] == "skill"
                        && ev["data"]["ok"] == true
                        && ev["data"]["skill"] == n.as_str()
                        && ev["data"]["file"] == want
                })
            }
            Expectation::Rule(name, level) => {
                let last =
                    journal.events.iter().rev().find(|ev| {
                        ev["kind"] == "rule.applied" && ev["data"]["rule"] == name.as_str()
                    });
                match last {
                    Some(ev) if ev["data"]["level"] == level.as_str() => None,
                    Some(ev) => Some(format!(
                        "rule `{name}` let the last call through at `{}`, not `{level}`",
                        ev["data"]["level"].as_str().unwrap_or("")
                    )),
                    None => Some(format!("rule `{name}` weighed no call")),
                }
            }
            Expectation::Event(kind, step) => {
                let place = match step {
                    Some(s) => format!(" in `{s}`"),
                    None => String::new(),
                };
                let out =
                    |ev: &Value| kind == "tool.called" && on_its_way(&journal.events, ev).is_some();
                let m = counted(&format!("`{kind}`"), &format!("happened{place}"), &|ev| {
                    (ev["kind"] == kind.as_str() || out(ev))
                        && step
                            .as_ref()
                            .is_none_or(|s| step_name(ev["path"].as_str().unwrap_or("")) == s)
                });
                match many {
                    None => m.map(|_| format!("no `{kind}` event{place}")),
                    Some(_) => m,
                }
            }
        };
        if let Some(mut m) = problem {
            let stands = matches!(e, Expectation::Outcome(w) if w == "waiting");
            if on.is_some() && !stands {
                m.push_str(". It was judged as the run ended, after the lines below it: what an `expect` says is of the whole run (`expect waiting` alone is of where it stands)");
            }
            report.failures.push(format!("line {line}: {m}"));
        }
    }
    if !report.failures.is_empty() {
        let_go.sort();
        let_go.dedup();
        for (name, expired) in &let_go {
            if *expired {
                report.failures.push(format!(
                    "a signal `{name}` was past the moment it `expires` before a run took it: nobody hears it"
                ));
                continue;
            }
            let kept = file.signal(name).and_then(|s| s.kept.clone());
            let kept = kept.map_or("for 7 days".to_string(), |k| format!("`{k}`"));
            report.failures.push(format!("a signal `{name}` was let go of before a run asked for it: one that nobody takes is kept {kept} (`signal {name}: … kept 30d` says how long)"));
        }
    }
    // What a test says is printed, where a key of this machine is not.
    for f in &mut report.failures {
        *f = crate::redact::text(f);
    }
    if !world.last {
        world.above = journal.events.clone();
    }
    if !world.last && !matches!(outcome, Outcome::Waiting) {
        world.over.push((wf.name.clone(), inputs.clone()));
    }
    // One that waits as the next begins goes on beside it.
    if !world.last && matches!(outcome, Outcome::Waiting) {
        journal.rewind();
        children.iter_mut().for_each(|c| c.1.rewind());
        crate::runtime::others::goes_by(&world.runs, file, wf, &inputs, &journal);
        world.asleep.push(Asleep {
            test: test.clone(),
            journal,
            inputs,
            context,
            origin: test_origin,
            tenant: (tenant_id, profile),
            own: swap_own(&world.asked, HashMap::new()),
            stands: world.stands.clone(),
            looked_at: (vec![], clock_now),
            stood: None,
            inbox: own_inbox,
            began: start,
            skew,
            watched,
            trials: takes,
            outcome,
            nth,
            children,
        });
    }
    // What they played counts as played.
    if world.last {
        for a in &world.asleep {
            report.journal.extend(a.journal.events.iter().cloned());
        }
    }
    // Nor one before it that went on while this one was played, or after.
    // (A failure that the test itself hands in is one it knows of.)
    let wrong = gone_wrong(&world.asleep);
    let handed_in = |s: &TestStep| {
        let words: Vec<&Expr> = match s {
            TestStep::Tool(_, says, _) => says.iter().filter_map(|s| s.fails()).collect(),
            TestStep::Task(_, tries, _) => tries.iter().filter_map(|t| t.fails.as_ref()).collect(),
            TestStep::Sends(_, says, _) => says.iter().flatten().collect(),
            _ => vec![],
        };
        let said = words
            .into_iter()
            .filter_map(|e| text_in(file, e, &Value::Null).ok());
        said.into_iter()
            .any(|w| !w.is_empty() && wrong.contains(&w))
    };
    let unsaid = !test
        .steps
        .iter()
        .any(|s| speaks_of_a_failure(s) || handed_in(s))
        && !report.failures.iter().any(|m| m.contains(&wrong));
    if world.last && !wrong.is_empty() && unsaid {
        report.failures.push(format!(
            "{wrong}, and no line of the test says it does (`expect event workflow.failed`)"
        ));
    }
    report
}

#[cfg(test)]
mod order {
    #[test]
    fn plan_order_reads_numbers() {
        let mut v = vec!["1.10", "1.2[2].3", "1.9", "1.2[1].3"];
        v.sort_by_key(|a| super::plan_order(a));
        assert_eq!(v, ["1.2[1].3", "1.2[2].3", "1.9", "1.10"]);
    }
}
