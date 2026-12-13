//! `spina eval`: a workflow played on the real models, once or more for each
//! case, and scored. A test says the program does what it is written to do,
//! with the agents written in; an eval measures how often the models get it
//! right, and what that costs.

use crate::ast::{EvalCases, EvalDecl};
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
}

/// One run of one case.
#[derive(Debug, Clone)]
struct Played {
    case: usize,
    time: u32,
    state: String,
    reason: String,
    result: Value,
    /// Each score, held or not, and why not when it could not be read.
    scores: Vec<(bool, String)>,
    cost: Value,
    seconds: f64,
    journal: String,
}

/// The cases of an eval, from the file it names or as written.
fn cases(p: &Program, ev: &EvalDecl) -> Result<Vec<Value>, String> {
    match &ev.cases {
        EvalCases::List(e) => match crate::testing::eval_in(&p.file, e, &Value::Null)? {
            Value::Array(items) => Ok(items),
            other => Err(format!("`cases` is a list, and this is {other}")),
        },
        EvalCases::File(path) => {
            let full = p.root.join(path);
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

fn with(names: &[(&str, &Value)]) -> Value {
    Value::Object(
        names
            .iter()
            .map(|(k, v)| (k.to_string(), (*v).clone()))
            .collect(),
    )
}

/// One case played once: begun, answered where it asks, resumed, scored.
fn play(p: &Program, ev: &EvalDecl, case: &Value, journal: &Path) -> (Outcome, Value, f64) {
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
    let inputs = Value::Object(inputs);
    // Each question's lines in order, the last one again once they are used.
    let mut given: Vec<usize> = vec![0; ev.answers.len()];
    let mut outcome = Outcome::Waiting;
    for _ in 0..200 {
        let r = crate::Engine::live(p).journal(&path).run(
            Some(&ev.workflow),
            &inputs,
            &json!({}),
            &ev.role,
        );
        outcome = match r {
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
    let cost = crate::status(&path)
        .map(|s| s["cost"].clone())
        .unwrap_or(Value::Null);
    (outcome, cost, began.elapsed().as_secs_f64())
}

/// What a score says of one run that ended done.
fn score(p: &Program, cond: &crate::ast::Expr, case: &Value, result: &Value) -> (bool, String) {
    match crate::testing::eval_in(&p.file, cond, &with(&[("case", case), ("result", result)])) {
        Ok(Value::Bool(b)) => (b, String::new()),
        Ok(v) => (false, format!("is {v}, not true or false")),
        Err(m) => (false, m),
    }
}

/// Plays one eval and says how it went: a report as JSON.
pub fn run(p: &Program, ev: &EvalDecl, opts: &Options) -> Result<Value, String> {
    let cases = cases(p, ev)?;
    if cases.is_empty() {
        return Err(format!("eval \"{}\": no cases", ev.name));
    }
    let times = opts.times.unwrap_or(ev.times).max(1);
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
        p.root.join(".spina").join("evals").join(slug)
    });
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let jobs: Vec<(usize, u32)> = (0..times)
        .flat_map(|t| (0..cases.len()).map(move |c| (c, t)))
        .collect();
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
                let (outcome, cost, seconds) = play(p, ev, case, &journal);
                let (state, reason, result) = match outcome {
                    Outcome::Done(v) => ("done", String::new(), v),
                    Outcome::Failed(m) => ("failed", m, Value::Null),
                    Outcome::Waiting => ("waiting", String::new(), Value::Null),
                    Outcome::Cancelled(who) => ("cancelled", who.told(), Value::Null),
                };
                let scores = ev
                    .scores
                    .iter()
                    .map(|s| {
                        if state == "done" {
                            score(p, &s.cond, case, &result)
                        } else {
                            (false, format!("the run ended {state}"))
                        }
                    })
                    .collect();
                let played = Played {
                    case: c,
                    time: t,
                    state: state.into(),
                    reason,
                    result,
                    scores,
                    cost,
                    seconds,
                    journal: journal.to_string_lossy().to_string(),
                };
                if opts.progress {
                    let held = played.scores.iter().filter(|(b, _)| *b).count();
                    eprintln!(
                        "  case {} run {}: {}, {held}/{} scores held, {:.0} s",
                        c + 1,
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
    let mut runs = done.into_inner().unwrap();
    runs.sort_by_key(|r| (r.case, r.time));
    Ok(report(ev, &runs))
}

/// "0.001500" in millionths.
fn micros_of(s: &str) -> i64 {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    let frac: String = frac.chars().chain(std::iter::repeat('0')).take(6).collect();
    whole.parse::<i64>().unwrap_or(0) * 1_000_000 + frac.parse::<i64>().unwrap_or(0)
}

/// Sums what the runs cost, money by currency.
fn total(runs: &[Played]) -> Value {
    let field = |k: &str| -> u64 { runs.iter().map(|r| r.cost[k].as_u64().unwrap_or(0)).sum() };
    let mut money: Map<String, Value> = Map::new();
    let mut micros: std::collections::BTreeMap<String, i64> = Default::default();
    for r in runs {
        if let Some(m) = r.cost["money"].as_object() {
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
    })
}

fn report(ev: &EvalDecl, runs: &[Played]) -> Value {
    let n = runs.len();
    let done = runs.iter().filter(|r| r.state == "done").count();
    let scores: Vec<Value> = ev
        .scores
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let held = runs.iter().filter(|r| r.scores[i].0).count();
            let share = 100.0 * held as f64 / n as f64;
            json!({
                "name": s.name,
                "condition": s.src,
                "held": held,
                "of": n,
                "share": (share * 10.0).round() / 10.0,
                "at_least": s.at_least,
                "met": s.at_least.is_none_or(|a| share + 1e-9 >= a),
            })
        })
        .collect();
    let seconds: f64 = runs.iter().map(|r| r.seconds).sum();
    json!({
        "eval": ev.name,
        "workflow": ev.workflow,
        "cases": runs.iter().map(|r| r.case).max().map_or(0, |m| m + 1),
        "runs": n,
        "done": done,
        "scores": scores,
        "cost": total(runs),
        "seconds_a_run": if n > 0 { (seconds / n as f64 * 10.0).round() / 10.0 } else { 0.0 },
        "met": scores.iter().all(|s| s["met"] == true),
        "played": runs.iter().map(|r| json!({
            "case": r.case + 1,
            "run": r.time + 1,
            "state": r.state,
            "reason": r.reason,
            "result": r.result,
            "missed": ev.scores.iter().zip(&r.scores).filter(|(_, (b, _))| !b)
                .map(|(s, (_, why))| json!({"score": s.name, "why": why})).collect::<Vec<_>>(),
            "cost": r.cost,
            "seconds": (r.seconds * 10.0).round() / 10.0,
            "journal": r.journal,
        })).collect::<Vec<_>>(),
    })
}

/// The report as a person reads it.
pub fn text(r: &Value) -> String {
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
        let bar = match s["at_least"].as_f64() {
            Some(a) if s["met"] == true => format!("  (at least {a}%: met)"),
            Some(a) => format!("  (at least {a}%: NOT MET)"),
            None => String::new(),
        };
        out.push_str(&format!(
            "  {:width$}  {}/{}  {}%{bar}\n",
            s["name"].as_str().unwrap_or(""),
            s["held"],
            s["of"],
            s["share"]
        ));
    }
    let c = &r["cost"];
    let money: Vec<String> = c["money"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(cur, v)| format!("{} {cur}", v.as_str().unwrap_or("")))
        .collect();
    out.push_str(&format!(
        "  cost: {}; {} model turns, {} tokens in ({} read back, {} written to the cache), {} out\n",
        if money.is_empty() { "no price given (`price` on the agent)".to_string() } else { format!("{} in all", money.join(", ")) },
        c["model_turns"],
        c["input_tokens"],
        c["cache_read"],
        c["cache_write"],
        c["output_tokens"]
    ));
    out.push_str(&format!("  time: {} s a run\n", r["seconds_a_run"]));
    let missed: Vec<String> = r["played"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["state"] != "done" || !p["missed"].as_array().is_none_or(|m| m.is_empty()))
        .take(20)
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
                "  case {} run {}: {}  [{}]",
                p["case"],
                p["run"],
                crate::expr::one_line(&what),
                p["journal"].as_str().unwrap_or("")
            )
        })
        .collect();
    if !missed.is_empty() {
        out.push_str("missed:\n");
        out.push_str(&missed.join("\n"));
        out.push('\n');
    }
    out
}
