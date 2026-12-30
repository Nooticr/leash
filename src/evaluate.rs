//! `leash eval`: a workflow played on the real models, once or more for each
//! case, and scored. A test says the program does what it is written to do,
//! with the agents written in; an eval measures how often the models get it
//! right, and what that costs.

use crate::ast::{EvalCases, EvalDecl, Expr, Measure, Score};
use crate::runtime::Outcome;
use crate::Program;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// How an eval is played.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Each case this many times, in place of what the eval says.
    pub times: Option<u32>,
    /// Runs side by side.
    pub parallel: usize,
    /// Where each run's journal is kept.
    pub dir: Option<PathBuf>,
    /// Told of each run as it ends.
    pub progress: bool,
    /// In place of the agents an eval's `against` names (`--against`).
    pub against: Option<Vec<String>>,
    /// Only these cases, each by its `id` or by its number (`--case`).
    pub only: Vec<String>,
    /// The agents the program's trials give each run (`--trial name=agent`):
    /// its own for those not named. An eval draws none.
    pub trials: crate::trial::Take,
}

/// One run of one case.
#[derive(Debug, Clone)]
pub(crate) struct Played {
    /// Which of the agents an `against` names played it (0 without one).
    pub agent: usize,
    pub case: usize,
    /// The case's own name, its field `id`.
    pub id: Option<String>,
    pub time: u32,
    pub state: String,
    pub reason: String,
    pub result: Value,
    /// What each score came to.
    pub scores: Vec<Mark>,
    pub cost: Value,
    /// What the workflows that say something of the run said, each by its
    /// name, and what that cost, apart from what the run did.
    pub measures: Vec<Measured>,
    pub measured: Value,
    pub seconds: f64,
    pub journal: String,
}

/// What a workflow played on one run said of it, and what that took.
#[derive(Debug, Clone)]
pub(crate) struct Measured {
    pub name: String,
    /// What it said, or why it said nothing.
    pub said: Result<Value, String>,
    pub cost: Value,
    pub seconds: f64,
    pub journal: String,
}

impl Played {
    /// What it cost to play it and to say how good it was.
    pub(crate) fn spent(&self) -> Value {
        sum([&self.cost, &self.measured].into_iter())
    }
}

/// What one score came to on one run.
#[derive(Debug, Clone, Default)]
pub(crate) struct Mark {
    /// It holds, or, a number, reaches what it must come to.
    pub held: bool,
    /// What it comes to, where it is a number.
    pub n: Option<f64>,
    /// Why it could not be read, or came short.
    pub why: String,
    /// What the eval itself says of it (`because close.reason`).
    pub because: Option<String>,
}

impl Mark {
    fn missed(why: impl Into<String>) -> Mark {
        Mark {
            why: why.into(),
            ..Mark::default()
        }
    }
}

/// What a case is called: its field `id`, a text or a whole number.
fn id_of(case: &Value) -> Option<String> {
    match &case["id"] {
        Value::String(s) if !s.trim().is_empty() => Some(crate::expr::one_line(s)),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

/// How a run's case is named to a person: "case 3", "case 3 (late-refund)".
fn called(n: usize, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("case {n} ({id})"),
        None => format!("case {n}"),
    }
}

/// Which cases are played: all of them, or those that are asked for, by the
/// `id` they have or else by their number.
fn chosen(ev: &EvalDecl, cases: &[Value], only: &[String]) -> Result<Vec<usize>, String> {
    let ids: Vec<Option<String>> = cases.iter().map(id_of).collect();
    if only.is_empty() {
        return Ok((0..cases.len()).collect());
    }
    let mut found = std::collections::BTreeSet::new();
    for o in only {
        let its = (0..cases.len()).filter(|&i| ids[i].as_ref() == Some(o));
        let before = found.len();
        let there: Vec<usize> = its.collect();
        let by_number = || {
            o.parse::<usize>()
                .ok()
                .filter(|n| (1..=cases.len()).contains(n))
        };
        found.extend(match there.is_empty() {
            true => by_number().map(|n| n - 1).into_iter().collect(),
            false => there.clone(),
        });
        if found.len() == before && there.is_empty() && by_number().is_none() {
            let hint = crate::check::near(o, ids.iter().flatten().map(String::as_str));
            return Err(format!(
                "eval \"{}\": no case `{o}`: it has {}, each known by its number or by its field `id`{hint}",
                ev.name,
                cases.len()
            ));
        }
    }
    Ok(found.into_iter().collect())
}

/// The cases a workflow of the program gives: played once, before the runs.
/// They are kept beside them, as the file they could come from another time.
fn given_by(
    p: &Program,
    ev: &EvalDecl,
    m: &Measure,
    shared: &crate::Shared,
    dir: &Path,
) -> Result<Vec<Value>, String> {
    let says = |why: String| {
        format!(
            "eval \"{}\": the cases `{}` gives: {why}",
            ev.name, m.workflow
        )
    };
    crate::private::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let its = beside(p, ev, m, shared, &Value::Null, dir.join("cases.jsonl"));
    let Value::Array(list) = its.said.map_err(says)? else {
        return Err(says("they are a list, and it gave something else".into()));
    };
    let kept = dir.join("cases.json");
    let text = serde_json::to_string_pretty(&list).map_err(|e| says(e.to_string()))?;
    crate::private::write(&kept, text.as_bytes())
        .map_err(|e| says(format!("{}: {e}", kept.display())))?;
    Ok(list)
}

/// The cases of an eval, from the file it names, as written, or as a workflow
/// of the program gives them (its journal, and what it gave, go to `dir`).
pub(crate) fn cases(
    p: &Program,
    ev: &EvalDecl,
    shared: &crate::Shared,
    dir: &Path,
) -> Result<Vec<Value>, String> {
    match &ev.cases {
        EvalCases::Run(m) => given_by(p, ev, m, shared, dir),
        EvalCases::List(e) => match crate::testing::eval_in(&p.file, e, &Value::Null)? {
            Value::Array(items) => Ok(items),
            other => Err(format!("`cases` is a list, and this is {other}")),
        },
        EvalCases::File(path) => {
            let full = p.root.join(path);
            if full.is_dir() {
                return recorded(&full, ev);
            }
            let text = std::fs::read_to_string(&full)
                .map_err(|e| format!("cases from \"{path}\": {e}"))?;
            // A JSON list, or one JSON value a line.
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) {
                return Ok(items);
            }
            text.lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
                .map(|(i, l)| {
                    serde_json::from_str(l)
                        .map_err(|e| format!("cases from \"{path}\", line {}: {e}", i + 1))
                })
                .collect()
        }
    }
}

/// The cases a folder of runs holds: each run of the eval's workflow that
/// ended done, with what it was given and what it gave, the oldest first.
fn recorded(dir: &Path, ev: &EvalDecl) -> Result<Vec<Value>, String> {
    let mut found = vec![];
    for path in crate::whatif::journals(&dir.to_string_lossy()) {
        let Ok(j) = crate::journal::Journal::existing(&path.to_string_lossy()) else {
            continue;
        };
        let Some(first) = j.events.first().filter(|e| e["kind"] == "run.started") else {
            continue;
        };
        let ended = j.events.iter().rev().find(|e| e["kind"] == "run.done");
        let Some(ended) = ended.filter(|_| first["data"]["workflow"] == *ev.workflow) else {
            continue;
        };
        found.push((
            first["ts"].clone(),
            json!({
                "id": first["data"]["id"],
                "run": first["data"]["id"],
                "inputs": first["data"]["inputs"],
                "result": ended["data"]["output"],
            }),
        ));
    }
    found.sort_by_key(|f| f.0.as_u64());
    Ok(found.into_iter().map(|(_, c)| c).collect())
}

fn with(names: &[(&str, &Value)]) -> Value {
    Value::Object(
        names
            .iter()
            .map(|(k, v)| (k.to_string(), (*v).clone()))
            .collect(),
    )
}

/// One case played once: begun, answered where it asks, resumed, scored.
fn play(
    p: &Program,
    ev: &EvalDecl,
    agent: Option<&(String, String)>,
    (shared, trials): (&crate::Shared, &crate::trial::Take),
    case: &Value,
    journal: &Path,
) -> (Outcome, Value, f64) {
    let began = Instant::now();
    let path = journal.to_string_lossy().to_string();
    let _ = std::fs::remove_file(journal);
    let scope = with(&[("case", case)]);
    let mut inputs = Map::new();
    for (name, e) in &ev.args {
        match crate::testing::eval_in(&p.file, e, &scope) {
            Ok(v) => {
                inputs.insert(name.clone(), v);
            }
            Err(m) => {
                return (
                    Outcome::Failed(format!("the input `{name}`: {m}")),
                    Value::Null,
                    0.0,
                )
            }
        }
    }
    // The agent this run is played by, when the eval sets several side by side.
    if let Some((input, name)) = agent {
        inputs.insert(input.clone(), Value::String(name.clone()));
    }
    let inputs = Value::Object(inputs);
    // Each question's lines in order, the last one again once they are used.
    let mut given: Vec<usize> = vec![0; ev.answers.len()];
    let mut outcome = Outcome::Waiting;
    for _ in 0..200 {
        let r = crate::Engine::live_sharing(p, shared)
            .keep_version(false)
            .kept_results(false)
            .trials(trials.clone())
            .journal(&path)
            .run(Some(&ev.workflow), &inputs, &json!({}), &ev.role);
        outcome = match r {
            Ok(crate::Run {
                held: Some(why), ..
            }) => Outcome::Failed(why),
            Ok(r) => r.outcome,
            Err(m) => Outcome::Failed(m),
        };
        if !matches!(outcome, Outcome::Waiting) {
            break;
        }
        let open = crate::pending(&path).unwrap_or_default();
        let mut answered = false;
        for ask in &open {
            let step = crate::testing::step_name(ask["path"].as_str().unwrap_or(""));
            let lines: Vec<usize> = (0..ev.answers.len())
                .filter(|&i| ev.answers[i].0 == step)
                .collect();
            let Some(&last) = lines.last() else { continue };
            let i = lines
                .iter()
                .copied()
                .find(|&i| given[i] == 0)
                .unwrap_or(last);
            given[i] += 1;
            let (_, choice, value) = &ev.answers[i];
            let value = match value {
                Some(e) => match crate::testing::eval_in(&p.file, e, &scope) {
                    Ok(v) => Some(v),
                    Err(m) => {
                        return (
                            Outcome::Failed(format!("the answer to `{step}`: {m}")),
                            Value::Null,
                            began.elapsed().as_secs_f64(),
                        )
                    }
                },
                None => None,
            };
            let d = &ask["data"];
            let role = d["roles"][0].as_str().unwrap_or("").to_string();
            let id = d["id"].as_str().unwrap_or("");
            if crate::answer(&path, id, choice, value, &role).is_ok() {
                answered = true;
            }
        }
        if !answered {
            let asked: Vec<&str> = open
                .iter()
                .map(|a| crate::testing::step_name(a["path"].as_str().unwrap_or("")))
                .collect();
            outcome = Outcome::Failed(format!(
                "it waits on `{}`, and this eval does not say what to answer",
                asked.join("`, `")
            ));
            break;
        }
    }
    (outcome, spent_by(&path), began.elapsed().as_secs_f64())
}

/// What a score says of one run that ended done.
fn score(p: &Program, sc: &Score, scope: &Value) -> Mark {
    let v = match crate::testing::eval_in(&p.file, &sc.cond, scope) {
        Ok(v) => v,
        Err(m) => return Mark::missed(m),
    };
    let share = sc.bar.map(|b| b.share);
    match (&v, v.as_f64()) {
        (Value::Bool(_), _) if share == Some(false) => {
            Mark::missed(format!("is {v}, and the score's bar is a number"))
        }
        (Value::Bool(b), _) => Mark {
            held: *b,
            ..Mark::default()
        },
        (_, Some(_)) if share == Some(true) => Mark::missed(format!(
            "is {v}, and the score's bar is a share of the runs"
        )),
        (_, Some(n)) => Mark {
            held: sc.bar.is_none_or(|b| b.met(n)),
            n: Some(n),
            why: v.to_string(),
            because: None,
        },
        _ => Mark::missed(format!(
            "is {}, neither true or false nor a number",
            crate::expr::one_line(&v.to_string())
        )),
    }
}

/// Plays a workflow of the program besides those that are measured: what it
/// gave, or why it gave nothing.
fn beside(
    p: &Program,
    ev: &EvalDecl,
    m: &Measure,
    shared: &crate::Shared,
    scope: &Value,
    own: PathBuf,
) -> Measured {
    let began = Instant::now();
    let path = own.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&own);
    let mut inputs = Map::new();
    let mut why = None;
    for (name, e) in &m.args {
        match crate::testing::eval_in(&p.file, e, scope) {
            Ok(v) => drop(inputs.insert(name.clone(), v)),
            Err(e) => {
                why = Some(format!("the input `{name}` of `{}`: {e}", m.workflow));
                break;
            }
        }
    }
    let said = match why {
        Some(why) => Err(why),
        None => {
            let role = m.role.as_ref().unwrap_or(&ev.role);
            let ran = crate::Engine::live_sharing(p, shared)
                .keep_version(false)
                .kept_results(false)
                .journal(&path)
                .run(Some(&m.workflow), &Value::Object(inputs), &json!({}), role);
            match ran.map(|r| r.outcome) {
                Ok(Outcome::Done(v)) => Ok(v),
                Ok(Outcome::Failed(e)) | Err(e) => Err(e),
                Ok(Outcome::Waiting) => Err("it waits, and nobody answers it".to_string()),
                Ok(Outcome::Cancelled(who)) => Err(who.told()),
            }
        }
    };
    Measured {
        name: m.name.clone(),
        said,
        cost: spent_by(&path),
        seconds: began.elapsed().as_secs_f64(),
        journal: path,
    }
}

/// What a run took, by its journal: its cost, and beside it how many tries of
/// its tasks failed.
fn spent_by(journal: &str) -> Value {
    let Ok(j) = crate::journal::Journal::existing(journal) else {
        return Value::Null;
    };
    let mut cost = crate::standing(&j, journal)
        .map(|s| s["cost"].clone())
        .unwrap_or(Value::Null);
    if cost.is_object() {
        let failed = |e: &&Value| e["kind"] == "task.attempt_failed";
        cost["failed_tries"] = json!(j.events.iter().filter(failed).count());
    }
    cost
}

/// What the eval says of one run that ended done: each workflow that reads
/// it, in order, then each score. One that fails leaves the scores that read
/// its answer without theirs.
fn weigh(
    p: &Program,
    ev: &EvalDecl,
    shared: &crate::Shared,
    case: &Value,
    result: &Value,
    journal: &Path,
) -> (Vec<Mark>, Vec<Measured>) {
    let mut scope = with(&[("case", case), ("result", result)]);
    let mut all: Vec<Measured> = vec![];
    let mut not_said: Vec<(&str, String)> = vec![];
    // What stands on an answer that is not there cannot be read either.
    let lacking = |e: &Expr, not_said: &[(&str, String)]| {
        let mut names = vec![];
        crate::expr::reads(e, &mut vec![], &mut names);
        let it = not_said.iter().find(|(n, _)| names.iter().any(|r| r == n));
        it.map(|(_, why)| why.clone())
    };
    for m in &ev.measures {
        let own = journal.with_extension(format!("{}.jsonl", m.name));
        let mut its = match m.args.iter().find_map(|(_, e)| lacking(e, &not_said)) {
            Some(why) => Measured {
                name: m.name.clone(),
                said: Err(why),
                cost: Value::Null,
                seconds: 0.0,
                journal: String::new(),
            },
            None => {
                let mut its = beside(p, ev, m, shared, &scope, own);
                let of = |e: String| format!("`{}` said nothing of it: {e}", m.workflow);
                its.said = its.said.map_err(of);
                its
            }
        };
        match &mut its.said {
            Ok(v) => scope[&m.name] = v.clone(),
            Err(why) => not_said.push((&m.name, why.clone())),
        }
        all.push(its);
    }
    let marks = ev
        .scores
        .iter()
        .map(|s| match lacking(&s.cond, &not_said) {
            Some(why) => Mark::missed(why),
            None => because(p, s, score(p, s, &scope), &scope),
        })
        .collect();
    (marks, all)
}

/// A mark with what the eval says of it, where it says something: a reason
/// that cannot be read is no reason to lose the score.
fn because(p: &Program, sc: &Score, mut mark: Mark, scope: &Value) -> Mark {
    let said = (sc.because.as_ref()).map(|e| crate::testing::eval_in(&p.file, e, scope));
    mark.because = match said {
        Some(Ok(Value::String(s))) if !s.trim().is_empty() => Some(s),
        Some(Ok(Value::Null | Value::String(_))) | None => None,
        Some(Ok(v)) => Some(v.to_string()),
        Some(Err(m)) => Some(format!("(`because` could not be read: {m})")),
    };
    mark
}

/// Why a score came to what it did: that it could not be read or what it came
/// to, and what the eval says of it.
pub(crate) fn why(m: &Mark) -> String {
    let said = m.because.as_deref().unwrap_or("");
    let parts = [m.why.as_str(), said].into_iter().filter(|p| !p.is_empty());
    parts.collect::<Vec<_>>().join(": ")
}

/// The agents an eval is played by: those its `against` names (or the
/// command line's `--against`), each with the input that takes it; or none,
/// when the eval names no agent and the workflow chooses its own.
fn players(
    p: &Program,
    ev: &EvalDecl,
    opts: &Options,
) -> Result<Vec<Option<(String, String)>>, String> {
    let Some(against) = &ev.against else {
        if opts.against.is_some() {
            return Err(format!(
                "eval \"{}\": it has no `against`, so there is nothing for --against to replace",
                ev.name
            ));
        }
        return Ok(vec![None]);
    };
    let names = opts
        .against
        .clone()
        .unwrap_or_else(|| against.agents.clone());
    for n in &names {
        if !p.file.agents.iter().any(|a| &a.name == n) {
            return Err(format!(
                "eval \"{}\": --against names `{n}`, which is not an agent of the program (there is: {})",
                ev.name,
                p.file
                    .agents
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    Ok(names
        .into_iter()
        .map(|n| Some((against.input.clone(), n)))
        .collect())
}

/// Plays these cases (each with which time it is), so many side by side, and
/// scores them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn side_by_side(
    p: &Program,
    ev: &EvalDecl,
    who: Option<&(String, String)>,
    shared: &crate::Shared,
    opts: &Options,
    dir: &Path,
    cases: &[Value],
    jobs: &[(usize, u32)],
) -> Vec<Played> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Played>> = Mutex::new(vec![]);
    let width = opts.parallel.max(1).min(jobs.len());
    std::thread::scope(|sc| {
        for _ in 0..width {
            sc.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                let Some(&(c, t)) = jobs.get(k) else { break };
                let case = &cases[c];
                let journal = dir.join(format!("case{}-run{}.jsonl", c + 1, t + 1));
                let (outcome, cost, seconds) =
                    play(p, ev, who, (shared, &opts.trials), case, &journal);
                let (state, reason, result) = match outcome {
                    Outcome::Done(v) => ("done", String::new(), v),
                    Outcome::Failed(m) => ("failed", m, Value::Null),
                    Outcome::Waiting => ("waiting", String::new(), Value::Null),
                    Outcome::Cancelled(who) => ("cancelled", who.told(), Value::Null),
                };
                let (scores, measures) = if state == "done" {
                    weigh(p, ev, shared, case, &result, &journal)
                } else {
                    let none = Mark::missed(format!("the run ended {state}"));
                    (vec![none; ev.scores.len()], vec![])
                };
                let measured = match measures.is_empty() {
                    true => Value::Null,
                    false => sum(measures.iter().map(|m| &m.cost)),
                };
                let played = Played {
                    agent: 0,
                    case: c,
                    id: id_of(case),
                    time: t,
                    state: state.into(),
                    reason,
                    result,
                    scores,
                    cost,
                    measures,
                    measured,
                    seconds,
                    journal: journal.to_string_lossy().to_string(),
                };
                if opts.progress {
                    let held = played.scores.iter().filter(|m| m.held).count();
                    eprintln!(
                        "  {}{} run {}: {}, {held}/{} scores held, {:.0} s",
                        who.map(|(_, n)| format!("{n}, ")).unwrap_or_default(),
                        called(c + 1, played.id.as_deref()),
                        t + 1,
                        played.state,
                        played.scores.len(),
                        played.seconds
                    );
                }
                done.lock().unwrap().push(played);
            });
        }
    });
    done.into_inner().unwrap()
}

/// Plays one eval and says how it went: a report as JSON. An eval with
/// `against` is played once by each of its agents, one agent after the
/// other (a model is loaded once, used for all its runs, and let go before
/// the next is), and the report holds each agent's own and the comparison.
pub fn run(p: &Program, ev: &EvalDecl, opts: &Options) -> Result<Value, String> {
    let dir = opts.dir.clone().unwrap_or_else(|| {
        let slug: String = ev
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        p.root.join(".leash").join("evals").join(slug)
    });
    let shared = crate::Shared::new();
    let cases = cases(p, ev, &shared, &dir)?;
    if cases.is_empty() {
        return Err(match &ev.cases {
            EvalCases::File(path) if p.root.join(path).is_dir() => format!(
                "eval \"{}\": no cases: no run of `{}` in \"{path}\" has ended done",
                ev.name, ev.workflow
            ),
            _ => format!("eval \"{}\": no cases", ev.name),
        });
    }
    let players = players(p, ev, opts)?;
    let times = opts.times.unwrap_or(ev.times).max(1);
    let chosen = chosen(ev, &cases, &opts.only)?;
    let jobs: Vec<(usize, u32)> = (0..times)
        .flat_map(|t| chosen.iter().map(move |&c| (c, t)))
        .collect();
    let mut all: Vec<Played> = vec![];
    for (ai, who) in players.iter().enumerate() {
        // A comparison keeps each agent's journals apart.
        let dir = match who {
            Some((_, name)) => dir.join(name),
            None => dir.clone(),
        };
        crate::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut mine = side_by_side(p, ev, who.as_ref(), &shared, opts, &dir, &cases, &jobs);
        mine.iter_mut().for_each(|r| r.agent = ai);
        all.extend(mine);
        // This agent's model is let go before the next one's is loaded.
        shared.stop();
    }
    all.sort_by_key(|r| (r.agent, r.case, r.time));
    let Some(against) = &ev.against else {
        return Ok(report(ev, &all));
    };
    let names: Vec<String> = players.iter().flatten().map(|(_, n)| n.clone()).collect();
    let agents: Vec<Value> = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let mine: Vec<Played> = all.iter().filter(|r| r.agent == i).cloned().collect();
            let mut r = report(ev, &mine);
            r["agent"] = json!(name);
            if let Some(a) = p.file.agents.iter().find(|a| &a.name == name) {
                r["model"] = json!(a.model_here());
                r["provider"] = json!(a.provider);
            }
            r
        })
        .collect();
    let choice = choose(ev, &agents);
    Ok(json!({
        "eval": ev.name,
        "workflow": ev.workflow,
        "against": against.input,
        "cases": chosen.len(),
        "runs": all.len(),
        "done": all.iter().filter(|r| r.state == "done").count(),
        "agents": agents,
        "choice": choice,
        "met": agents.iter().any(|a| a["met"] == true),
    }))
}

/// "0.001500" in millionths.
pub(crate) fn micros_of(s: &str) -> i64 {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    let frac: String = frac.chars().chain(std::iter::repeat('0')).take(6).collect();
    whole.parse::<i64>().unwrap_or(0) * 1_000_000 + frac.parse::<i64>().unwrap_or(0)
}

/// Sums what runs cost, money by currency.
fn sum<'a>(costs: impl Iterator<Item = &'a Value>) -> Value {
    let costs: Vec<&Value> = costs.collect();
    let field = |k: &str| -> u64 { costs.iter().map(|c| c[k].as_u64().unwrap_or(0)).sum() };
    let mut money: Map<String, Value> = Map::new();
    let mut micros: std::collections::BTreeMap<String, i64> = Default::default();
    for c in &costs {
        if let Some(m) = c["money"].as_object() {
            for (cur, v) in m {
                *micros.entry(cur.clone()).or_default() += v.as_str().map_or(0, micros_of);
            }
        }
    }
    for (cur, n) in micros {
        money.insert(
            cur,
            json!(format!("{}.{:06}", n / 1_000_000, n % 1_000_000)),
        );
    }
    json!({
        "money": money,
        "input_tokens": field("input_tokens"),
        "cache_read": field("cache_read"),
        "cache_write": field("cache_write"),
        "output_tokens": field("output_tokens"),
        "model_turns": field("model_turns"),
        "model_ms": field("model_ms"),
        "failed_tries": field("failed_tries"),
    })
}

/// How fast the models wrote, in tokens a second: what they wrote over the
/// time their turns took. None when no turn was timed or nothing written.
pub fn tokens_per_second(cost: &Value) -> Option<f64> {
    let ms = cost["model_ms"].as_u64().filter(|m| *m > 0)?;
    let out = cost["output_tokens"].as_u64().filter(|n| *n > 0)?;
    Some(((out as f64 / (ms as f64 / 1000.0)) * 10.0).round() / 10.0)
}

/// What the models' time comes to, for a person: "2.9 s (41 tokens/s
/// written)". None when no model turn was timed.
pub fn speed(cost: &Value) -> Option<String> {
    let ms = cost["model_ms"].as_u64().filter(|m| *m > 0)?;
    Some(match tokens_per_second(cost) {
        Some(t) => format!("{:.1} s ({t} tokens/s written)", ms as f64 / 1000.0),
        None => format!("{:.1} s", ms as f64 / 1000.0),
    })
}

/// What a report's money comes to, in millionths of any currency (the sum:
/// agents priced in two currencies are compared on a rough figure).
fn micros_in(cost: &Value) -> i64 {
    cost["money"]
        .as_object()
        .map(|m| m.values().map(|v| v.as_str().map_or(0, micros_of)).sum())
        .unwrap_or(0)
}

fn report(ev: &EvalDecl, runs: &[Played]) -> Value {
    let n = runs.len();
    let done = runs.iter().filter(|r| r.state == "done").count();
    let scores: Vec<Value> = ev
        .scores
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let marks: Vec<&Mark> = runs.iter().map(|r| &r.scores[i]).collect();
            let held = marks.iter().filter(|m| m.held).count();
            let numbers: Vec<f64> = marks.iter().filter_map(|m| m.n).collect();
            let bar = |of: &str, most: bool| {
                let b = s
                    .bar
                    .filter(|b| b.most == most && b.share == (of == "share"));
                b.map(|b| b.n)
            };
            if !numbers.is_empty() || s.bar.is_some_and(|b| !b.share) {
                // What a run without a number would have come to is not
                // known: it keeps the bar from being met.
                let least = numbers.iter().copied().fold(f64::INFINITY, f64::min);
                let most = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let mean = numbers.iter().sum::<f64>() / numbers.len() as f64;
                let all = numbers.len() == n;
                return json!({
                    "name": s.name,
                    "condition": s.src,
                    "mean": rounded(mean),
                    "lowest": rounded(least),
                    "highest": rounded(most),
                    "numbers": numbers.len(),
                    "of": n,
                    "at_least": bar("mean", false),
                    "at_most": bar("mean", true),
                    "met": s.bar.is_none_or(|b| all && b.met(mean)),
                });
            }
            let share = 100.0 * held as f64 / n as f64;
            json!({
                "name": s.name,
                "condition": s.src,
                "held": held,
                "of": n,
                "share": (share * 10.0).round() / 10.0,
                "at_least": bar("share", false),
                "at_most": bar("share", true),
                "met": s.bar.is_none_or(|b| b.met(share)),
            })
        })
        .collect();
    let seconds: f64 = runs.iter().map(|r| r.seconds).sum();
    let cost = sum(runs.iter().map(|r| &r.cost));
    let measured = sum(runs.iter().map(|r| &r.measured));
    let mut report = json!({
        "eval": ev.name,
        "workflow": ev.workflow,
        "cases": runs.iter().map(|r| r.case).collect::<std::collections::BTreeSet<_>>().len(),
        "runs": n,
        "done": done,
        "scores": scores,
        "tokens_per_second": tokens_per_second(&cost),
        "model_seconds_a_run": if n > 0 { (cost["model_ms"].as_f64().unwrap_or(0.0) / 1000.0 / n as f64 * 10.0).round() / 10.0 } else { 0.0 },
        "cost": cost,
        "seconds_a_run": if n > 0 { (seconds / n as f64 * 10.0).round() / 10.0 } else { 0.0 },
        "met": scores.iter().all(|s| s["met"] == true),
        "played": runs.iter().map(|r| json!({
            "case": r.case + 1,
            "run": r.time + 1,
            "state": r.state,
            "reason": r.reason,
            "result": r.result,
            "scores": ev.scores.iter().zip(&r.scores)
                .map(|(s, m)| (s.name.clone(), m.n.map_or(json!(m.held), |n| json!(n))))
                .collect::<Map<_, _>>(),
            "missed": ev.scores.iter().zip(&r.scores).filter(|(_, m)| !m.held)
                .map(|(s, m)| json!({"score": s.name, "why": why(m)})).collect::<Vec<_>>(),
            "cost": r.cost,
            "seconds": (r.seconds * 1000.0).round() / 1000.0,
            "journal": r.journal,
        })).collect::<Vec<_>>(),
    });
    for (i, r) in runs.iter().enumerate() {
        if let Some(id) = &r.id {
            report["played"][i]["id"] = json!(id);
        }
        let whys = ev.scores.iter().zip(&r.scores);
        let whys = whys.filter_map(|(s, m)| Some((s.name.clone(), json!(m.because.as_ref()?))));
        let whys: Map<String, Value> = whys.collect();
        if !whys.is_empty() {
            report["played"][i]["because"] = json!(whys);
        }
    }
    // Not there for an eval that plays nothing else.
    if !ev.measures.is_empty() {
        report["measured"] = measured;
        for (i, r) in runs.iter().enumerate() {
            let said = r.measures.iter();
            let said = said.filter_map(|m| Some((m.name.clone(), m.said.clone().ok()?)));
            report["played"][i]["said"] = json!(said.collect::<Map<_, _>>());
            let each = r.measures.iter().map(|m| (m.name.clone(), took(m)));
            report["played"][i]["measures"] = json!(each.collect::<Map<_, _>>());
        }
        // Which of them each score is read from, itself or by way of another.
        for (i, s) in ev.scores.iter().enumerate() {
            report["scores"][i]["reads"] = json!(read_by(ev, s));
        }
    }
    report
}

/// What one workflow that says something of a run took, for the report.
fn took(m: &Measured) -> Value {
    let mut v = json!({
        "cost": m.cost,
        "seconds": (m.seconds * 1000.0).round() / 1000.0,
        "journal": m.journal,
    });
    if let Err(why) = &m.said {
        v["failed"] = json!(why);
    }
    v
}

/// The measures a score stands on: those it reads, and those these read.
fn read_by(ev: &EvalDecl, s: &Score) -> Vec<String> {
    let mut names = vec![];
    crate::expr::reads(&s.cond, &mut vec![], &mut names);
    if let Some(e) = &s.because {
        crate::expr::reads(e, &mut vec![], &mut names);
    }
    for m in ev.measures.iter().rev() {
        if names.contains(&m.name) {
            for (_, e) in &m.args {
                crate::expr::reads(e, &mut vec![], &mut names);
            }
        }
    }
    let all = ev.measures.iter().map(|m| m.name.clone());
    all.filter(|m| names.contains(m)).collect()
}

/// The reports as a table (CSV): a row for each score of each run, with what
/// it came to, why, and what it took to say so.
pub fn table(reports: &[Value]) -> String {
    let cell = |v: &Value| match v {
        Value::Null => String::new(),
        // (A text that begins as a formula does is shown, not worked out.)
        Value::String(s) if s.starts_with(['=', '+', '-', '@', '\t', '\r']) => {
            crate::costs::csv_cell(&format!("'{s}"))
        }
        Value::String(s) => crate::costs::csv_cell(s),
        v => crate::costs::csv_cell(&v.to_string()),
    };
    let head = [
        "eval",
        "agent",
        "case",
        "id",
        "run",
        "state",
        "score",
        "value",
        "held",
        "why",
        "seconds",
        "model_turns",
        "input_tokens",
        "output_tokens",
        "money",
        "failed_tries",
        "run_seconds",
        "run_model_turns",
        "run_input_tokens",
        "run_output_tokens",
        "run_money",
        "run_failed_tries",
        "journal",
    ];
    let mut out = head.join(",") + "\n";
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let took = |c: &Value, seconds: Value| {
        let money = c["money"].as_object().into_iter().flatten();
        let money = money.map(|(cur, v)| format!("{} {cur}", v.as_str().unwrap_or("")));
        let money = json!(money.collect::<Vec<_>>().join(" + "));
        let of = |k: &str| c[k].clone();
        let (turns, sent, wrote) = (of("model_turns"), of("input_tokens"), of("output_tokens"));
        [seconds, turns, sent, wrote, money, of("failed_tries")]
    };
    for r in reports {
        let several = list(&r["agents"]);
        let each = if several.is_empty() {
            vec![r.clone()]
        } else {
            several
        };
        for one in &each {
            for p in list(&one["played"]) {
                for s in list(&one["scores"]) {
                    let name = s["name"].as_str().unwrap_or("");
                    let missed = list(&p["missed"]);
                    let missed = missed.iter().find(|m| m["score"] == name);
                    let why = missed.map_or(&p["because"][name], |m| &m["why"]);
                    // What it is worked out from, by a workflow or several.
                    let by: Vec<Value> = list(&s["reads"])
                        .iter()
                        .map(|m| p["measures"][m.as_str().unwrap_or("")].clone())
                        .filter(|m| !m.is_null())
                        .collect();
                    let cost = sum(by.iter().map(|m| &m["cost"]));
                    let seconds = by.iter().filter_map(|m| m["seconds"].as_f64());
                    let seconds = seconds.fold(0.0, |a, b| a + b);
                    // One that the program works out alone took nothing.
                    let its = match by.is_empty() {
                        true => std::array::from_fn(|_| Value::Null),
                        false => took(&cost, rounded(seconds)),
                    };
                    let mut row = vec![
                        r["eval"].clone(),
                        one["agent"].clone(),
                        p["case"].clone(),
                        p["id"].clone(),
                        p["run"].clone(),
                        p["state"].clone(),
                        s["name"].clone(),
                        if p["state"] == "done" {
                            p["scores"][name].clone()
                        } else {
                            Value::Null
                        },
                        json!(missed.is_none()),
                        why.clone(),
                    ];
                    row.extend(its);
                    row.extend(took(&p["cost"], p["seconds"].clone()));
                    row.push(p["journal"].clone());
                    out.push_str(&row.iter().map(cell).collect::<Vec<_>>().join(","));
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// A mean as it is shown: to four places, and none where there is no number.
fn rounded(n: f64) -> Value {
    json!(n.is_finite().then(|| (n * 10_000.0).round() / 10_000.0))
}

/// Which agent to take, from what an `against` found: of those that hold
/// every `at least`, the cheapest (the fastest, where no price tells them
/// apart). Said only when the eval says what good enough is.
fn choose(ev: &EvalDecl, agents: &[Value]) -> Value {
    if ev.scores.iter().all(|s| s.bar.is_none()) {
        return json!({
            "agent": null,
            "why": "no score has an `at least`, so nothing says what is good enough; add one to have the cheapest agent that holds it named",
        });
    }
    let mut fit: Vec<&Value> = agents.iter().filter(|a| a["met"] == true).collect();
    let named: Vec<Value> = fit.iter().map(|a| a["agent"].clone()).collect();
    if fit.is_empty() {
        return json!({
            "agent": null,
            "why": "no agent holds every `at least`",
        });
    }
    let priced = fit.iter().any(|a| micros_in(&a["cost"]) > 0);
    let seconds = |a: &Value| (a["seconds_a_run"].as_f64().unwrap_or(0.0) * 10.0) as i64;
    // Stable: a tie keeps the order the eval names them in.
    fit.sort_by_key(|a| {
        if priced {
            (micros_in(&a["cost"]), seconds(a))
        } else {
            (seconds(a), 0)
        }
    });
    let cheapest = fit[0];
    let fastest = fit
        .iter()
        .min_by_key(|a| seconds(a))
        .copied()
        .unwrap_or(cheapest);
    json!({
        "agent": cheapest["agent"],
        "by": if priced { "cost" } else { "time" },
        "fit": named,
        "fastest": fastest["agent"],
        "why": if fit.len() == 1 {
            "the only agent that holds every `at least`".to_string()
        } else {
            format!(
                "holds every `at least`, and is the {} of the {} that do",
                if priced { "cheapest" } else { "fastest" },
                fit.len()
            )
        },
    })
}

/// The runs that missed, as lines for a person: the first `limit`, and a
/// line that says how many more there are, never cut silently.
fn missed_lines(r: &Value, limit: usize) -> Vec<String> {
    let all: Vec<&Value> = r["played"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["state"] != "done" || !p["missed"].as_array().is_none_or(|m| m.is_empty()))
        .collect();
    let more = all.len().saturating_sub(limit);
    let mut lines: Vec<String> = all
        .into_iter()
        .take(limit)
        .map(|p| {
            let what = if p["state"] != "done" {
                format!(
                    "ended {}: {}",
                    p["state"].as_str().unwrap_or(""),
                    p["reason"].as_str().unwrap_or("")
                )
            } else {
                p["missed"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|m| {
                        let why = m["why"].as_str().unwrap_or("");
                        if why.is_empty() {
                            format!("\"{}\"", m["score"].as_str().unwrap_or(""))
                        } else {
                            format!("\"{}\" ({why})", m["score"].as_str().unwrap_or(""))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!(
                "  {} run {}: {}  [{}]",
                called(p["case"].as_u64().unwrap_or(0) as usize, p["id"].as_str()),
                p["run"],
                crate::expr::one_line(&what),
                p["journal"].as_str().unwrap_or("")
            )
        })
        .collect();
    if more > 0 {
        lines.push(format!(
            "  ... and {more} more run(s) that missed (all of them in the report `--out FILE` writes)"
        ));
    }
    lines
}

/// What the runs cost, in a line.
fn cost_text(c: &Value) -> String {
    let money: Vec<String> = c["money"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(cur, v)| format!("{} {cur}", v.as_str().unwrap_or("")))
        .collect();
    format!(
        "{}; {} model turns, {} tokens in ({} read back, {} written to the cache), {} out",
        if money.is_empty() {
            "no price given (`price` on the agent)".to_string()
        } else {
            format!("{} in all", money.join(", "))
        },
        c["model_turns"],
        c["input_tokens"],
        c["cache_read"],
        c["cache_write"],
        c["output_tokens"]
    )
}

/// What a score came to over the runs: "7/8  87.5%", or, a number, its
/// mean and how far it goes: "0.81 on average, 0.4 to 1".
fn came_to(s: &Value) -> String {
    if !s["share"].is_null() {
        return format!("{}/{}  {}%", s["held"], s["of"], s["share"]);
    }
    if s["numbers"] == 0 {
        return format!("no number on any of the {} run(s)", s["of"]);
    }
    let some = match s["numbers"] == s["of"] {
        true => String::new(),
        false => format!(", on {} of {} runs", s["numbers"], s["of"]),
    };
    format!(
        "{} on average, {} to {}{some}",
        s["mean"], s["lowest"], s["highest"]
    )
}

/// The report as a person reads it.
pub fn text(r: &Value) -> String {
    if r["agents"].is_array() {
        return compared(r);
    }
    let mut out = String::new();
    let runs = r["runs"].as_u64().unwrap_or(0);
    out.push_str(&format!(
        "eval \"{}\": {} case(s), {} run(s) of `{}`\n",
        r["eval"].as_str().unwrap_or(""),
        r["cases"],
        runs,
        r["workflow"].as_str().unwrap_or("")
    ));
    let width = r["scores"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| s["name"].as_str().unwrap_or("").len())
        .max()
        .unwrap_or(0)
        .max("ended done".len());
    out.push_str(&format!(
        "  {:width$}  {}/{}\n",
        "ended done", r["done"], runs
    ));
    for s in r["scores"].as_array().into_iter().flatten() {
        let of = if s["share"].is_null() { "" } else { "%" };
        let side = [("at_least", "at least"), ("at_most", "at most")];
        let bar = side.iter().find_map(|(k, w)| Some((w, s[k].as_f64()?)));
        let met = if s["met"] == true { "met" } else { "NOT MET" };
        let bar = bar.map_or(String::new(), |(w, n)| format!("  ({w} {n}{of}: {met})"));
        out.push_str(&format!(
            "  {:width$}  {}{bar}\n",
            s["name"].as_str().unwrap_or(""),
            came_to(s)
        ));
    }
    out.push_str(&format!("  cost: {}\n", cost_text(&r["cost"])));
    if r["measured"].is_object() {
        out.push_str(&format!(
            "  what says how good they are: {}\n",
            cost_text(&r["measured"])
        ));
    }
    let in_model = match speed(&r["cost"]) {
        Some(s) => format!(
            ", the models {} a run of it ({s} in all)",
            r["model_seconds_a_run"]
        ),
        None => String::new(),
    };
    out.push_str(&format!(
        "  time: {} s a run{in_model}\n",
        r["seconds_a_run"]
    ));
    let missed = missed_lines(r, 20);
    if !missed.is_empty() {
        out.push_str("missed:\n");
        out.push_str(&missed.join("\n"));
        out.push('\n');
    }
    out
}

/// An eval played by several agents: one table, a column each, and the
/// agent the eval's own bars point to.
fn compared(r: &Value) -> String {
    let agents: Vec<&Value> = r["agents"].as_array().into_iter().flatten().collect();
    let mut out = format!(
        "eval \"{}\": {} case(s), {} run(s) of `{}`, `{}` one of: {}\n",
        r["eval"].as_str().unwrap_or(""),
        r["cases"],
        r["runs"],
        r["workflow"].as_str().unwrap_or(""),
        r["against"].as_str().unwrap_or(""),
        agents
            .iter()
            .map(|a| a["agent"].as_str().unwrap_or(""))
            .collect::<Vec<_>>()
            .join(", ")
    );
    // Row by row, each cell as it will be written.
    let mut rows: Vec<(String, Vec<String>)> = vec![];
    rows.push((
        "model".into(),
        agents
            .iter()
            .map(|a| {
                let m = a["model"].as_str().unwrap_or("");
                // A file's path is long and says little: its name.
                m.rsplit('/').next().unwrap_or(m).to_string()
            })
            .collect(),
    ));
    rows.push((
        "ended done".into(),
        agents
            .iter()
            .map(|a| format!("{}/{}", a["done"], a["runs"]))
            .collect(),
    ));
    let names: Vec<String> = agents
        .first()
        .map(|a| {
            a["scores"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| s["name"].as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default();
    for (i, name) in names.iter().enumerate() {
        rows.push((
            name.clone(),
            agents
                .iter()
                .map(|a| {
                    let s = &a["scores"][i];
                    let flag = if s["met"] == true { "" } else { " !" };
                    match s["share"].is_null() {
                        true if s["numbers"] == s["of"] => format!("{}{flag}", s["mean"]),
                        true => format!("{} ({}/{}){flag}", s["mean"], s["numbers"], s["of"]),
                        false => format!("{}/{} {}%{flag}", s["held"], s["of"], s["share"]),
                    }
                })
                .collect(),
        ));
    }
    rows.push((
        "cost".into(),
        agents
            .iter()
            .map(|a| {
                let money: Vec<String> = a["cost"]["money"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(cur, v)| format!("{} {cur}", v.as_str().unwrap_or("")))
                    .collect();
                if money.is_empty() {
                    "no price".to_string()
                } else {
                    money.join(", ")
                }
            })
            .collect(),
    ));
    rows.push((
        "tokens in / out".into(),
        agents
            .iter()
            .map(|a| {
                format!(
                    "{} / {}",
                    a["cost"]["input_tokens"], a["cost"]["output_tokens"]
                )
            })
            .collect(),
    ));
    rows.push((
        "time a run".into(),
        agents
            .iter()
            .map(|a| format!("{} s", a["seconds_a_run"]))
            .collect(),
    ));
    rows.push((
        "in the model".into(),
        agents
            .iter()
            .map(|a| {
                if a["cost"]["model_ms"].as_u64().unwrap_or(0) == 0 {
                    "-".to_string()
                } else {
                    format!("{} s a run", a["model_seconds_a_run"])
                }
            })
            .collect(),
    ));
    rows.push((
        "tokens/s written".into(),
        agents
            .iter()
            .map(|a| match a["tokens_per_second"].as_f64() {
                Some(t) => format!("{t}"),
                None => "-".to_string(),
            })
            .collect(),
    ));
    let label = rows
        .iter()
        .map(|(l, _)| l.chars().count())
        .max()
        .unwrap_or(0);
    let cols: Vec<usize> = (0..agents.len())
        .map(|i| {
            rows.iter()
                .map(|(_, cells)| cells[i].chars().count())
                .chain(agents[i]["agent"].as_str().map(|n| n.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |label_text: &str, cells: Vec<&str>| {
        let mut l = format!("  {label_text:label$}");
        for (c, w) in cells.iter().zip(&cols) {
            l.push_str(&format!("  {c:w$}"));
        }
        l.trim_end().to_string() + "\n"
    };
    out.push_str(&line(
        "",
        agents
            .iter()
            .map(|a| a["agent"].as_str().unwrap_or(""))
            .collect(),
    ));
    for (l, cells) in &rows {
        out.push_str(&line(l, cells.iter().map(String::as_str).collect()));
    }
    if rows
        .iter()
        .any(|(_, c)| c.iter().any(|c| c.ends_with(" !")))
    {
        out.push_str("  (! is under its `at least`)\n");
    }
    let c = &r["choice"];
    match c["agent"].as_str() {
        Some(a) => {
            out.push_str(&format!(
                "choice: `{a}`: {}",
                c["why"].as_str().unwrap_or("")
            ));
            if let Some(f) = c["fastest"].as_str().filter(|f| *f != a) {
                out.push_str(&format!("; the fastest of them is `{f}`"));
            }
            out.push('\n');
        }
        None => out.push_str(&format!(
            "choice: none: {}\n",
            c["why"].as_str().unwrap_or("")
        )),
    }
    for a in &agents {
        let missed = missed_lines(a, 20);
        if !missed.is_empty() {
            out.push_str(&format!(
                "missed by `{}`:\n",
                a["agent"].as_str().unwrap_or("")
            ));
            out.push_str(&missed.join("\n"));
            out.push('\n');
        }
    }
    out
}
