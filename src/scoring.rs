//! Live scoring: a judge reads a share of the runs that finished.
//!
//! `eval live "tone" sample 10% { ... }` in a program names a share of its
//! finished runs, an agent that judges and a few criteria. Which runs are in
//! the share is settled by the run's id and the eval's name alone (a hash, not
//! a dice), so the same runs are always chosen, by whichever process looks.
//! For each, the judge is asked each criterion once, over what the run was
//! given, what it did and what it returned, read from its journal. The
//! judge is the only model call. It is written down in a journal of its own,
//! `scores/<eval>/<run>.jsonl` beside the runs, chained and signed as any
//! journal is; the run's journal is read and never touched. `leash scores`
//! reads the results back.

use crate::ast::{AgentDecl, LiveEval};
use crate::host::Host;
use crate::journal::Journal;
use crate::Program;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A name for a folder: what is not a letter or a digit becomes a dash.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "eval".into()
    } else {
        s
    }
}

/// Where an eval keeps what it found, under the runs' folder.
pub fn folder(runs: &Path, eval: &str) -> PathBuf {
    runs.join("scores").join(slug(eval))
}

/// Whether the run with this id is among the share an eval reads. Settled by
/// the eval's name and the id and nothing else: never by when it is asked,
/// nor by who asks, nor by what else has run.
pub fn sampled(eval: &str, run_id: &str, percent: f64) -> bool {
    let h = Sha256::digest(format!("leash-live-eval\n{eval}\n{run_id}").as_bytes());
    let n = u64::from_be_bytes(h[..8].try_into().expect("eight bytes"));
    (n as f64 / 18446744073709551616.0) < percent / 100.0
}

/// A run's id, as the engine names it: the one on its first line, or for a
/// run from before runs had ids, when it began and on which plan.
pub fn run_id(first: &Value) -> String {
    match first["data"]["id"].as_str() {
        Some(id) => id.to_string(),
        None => format!("{}-{}", first["ts"], first["plan"].as_str().unwrap_or("")),
    }
}

/// A run that finished, as the judge is shown it.
pub struct Finished {
    pub file: PathBuf,
    pub id: String,
    pub workflow: String,
    pub plan: String,
    /// What the judge is given of it.
    pub digest: Value,
}

/// The runs under `runs` that ended `done`, whose workflow the eval reads.
/// Unfinished runs, failed ones and the journals that are not runs are not
/// here: what is not finished is read when it is.
pub fn finished(runs: &Path, only: &str) -> Vec<Finished> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(runs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    let mut out = vec![];
    for file in files {
        let Ok(text) = crate::journal::text(&file) else {
            continue;
        };
        let events: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|e| e.is_object() && e["kind"].is_string())
            .collect();
        let Some(first) = events.first().filter(|e| e["kind"] == "run.started") else {
            continue;
        };
        let workflow = first["data"]["workflow"].as_str().unwrap_or("").to_string();
        if !only.is_empty() && workflow != only {
            continue;
        }
        let Some(done) = events.iter().rev().find(|e| e["kind"] == "run.done") else {
            continue;
        };
        // Only a run that ended `done`: a later `run.failed` or cancel is
        // not a result to judge.
        if events
            .iter()
            .any(|e| matches!(e["kind"].as_str(), Some("run.failed" | "run.cancelled")))
        {
            continue;
        }
        let calls: Vec<Value> = events
            .iter()
            .filter(|e| e["kind"] == "tool.called" && e["data"]["by"].is_null())
            .take(30)
            .map(|e| json!({"tool": e["data"]["tool"], "args": e["data"]["args"]}))
            .collect();
        out.push(Finished {
            id: run_id(first),
            workflow: workflow.clone(),
            plan: first["plan"].as_str().unwrap_or("").to_string(),
            digest: json!({
                "workflow": workflow,
                "inputs": first["data"]["inputs"],
                "calls": calls,
                "result": done["data"]["output"],
            }),
            file,
        });
    }
    out
}

/// What one sweep did.
#[derive(Debug, Default)]
pub struct Sweep {
    /// (eval, run's journal, how many criteria the judge said yes to, of how many).
    pub scored: Vec<(String, String, usize, usize)>,
    /// Runs read and already scored.
    pub already: usize,
}

fn money(agent: &AgentDecl, input: u64, output: u64) -> Value {
    match &agent.price {
        Some((p_in, p_out, currency)) => {
            let micros =
                (input as i128 * *p_in as i128 + output as i128 * *p_out as i128) / 1_000_000;
            json!({"currency": currency, "micros": micros as i64})
        }
        None => Value::Null,
    }
}

/// Scores the share of the runs under `runs` that each `eval live` reads and
/// has not read yet. `judge` is the only thing asked anything. `only` names
/// one eval.
pub fn sweep(
    program: &Program,
    runs: &Path,
    judge: &mut dyn Host,
    only: Option<&str>,
) -> Result<Sweep, String> {
    let mut out = Sweep::default();
    let evals: Vec<&LiveEval> = program
        .file
        .live_evals
        .iter()
        .filter(|e| only.is_none_or(|n| n == e.name))
        .collect();
    if evals.is_empty() {
        return Err(match only {
            Some(n) => format!("no `eval live \"{n}\"` in this program"),
            None => "no `eval live` in this program".into(),
        });
    }
    for ev in evals {
        let agent = program
            .file
            .agents
            .iter()
            .find(|a| a.name == ev.judge)
            .ok_or(format!(
                "eval live \"{}\": no agent `{}`",
                ev.name, ev.judge
            ))?;
        let dir = folder(runs, &ev.name);
        let mut prepared = false;
        for run in finished(runs, &ev.workflow) {
            if !sampled(&ev.name, &run.id, ev.sample) {
                continue;
            }
            let stem = run
                .file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("run")
                .to_string();
            let path = dir.join(format!("{stem}.jsonl"));
            if is_scored(&path) {
                out.already += 1;
                continue;
            }
            if !prepared {
                judge.prepare(agent)?;
                prepared = true;
            }
            crate::durable::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let r = score_run(program, ev, agent, &run, &path, judge)?;
            out.scored.push((
                ev.name.clone(),
                run.file.to_string_lossy().to_string(),
                r.0,
                r.1,
            ));
        }
    }
    Ok(out)
}

fn is_scored(path: &Path) -> bool {
    crate::journal::text(path)
        .map(|t| t.lines().any(|l| l.contains("\"kind\":\"score.done\"")))
        .unwrap_or(false)
}

/// One run, one judge's journal. Picked up where it stopped if it was cut
/// short: a criterion already on record is not asked again.
fn score_run(
    program: &Program,
    ev: &LiveEval,
    agent: &AgentDecl,
    run: &Finished,
    path: &Path,
    judge: &mut dyn Host,
) -> Result<(usize, usize), String> {
    let p = path.to_string_lossy().to_string();
    let mut j = Journal::play_signed(Some(&p), &program.plan, false, program.file.signing_var())?;
    j.emit(
        "1",
        &ev.name,
        "score.begun",
        0,
        json!({
            "eval": ev.name, "run": run.file.to_string_lossy(), "id": run.id,
            "workflow": run.workflow, "plan": run.plan, "sample": ev.sample,
            "judge": ev.judge,
        }),
    );
    let (mut passed, mut total) = (0, 0);
    for (i, c) in ev.criteria.iter().enumerate() {
        // Nobody is asked, and paid, for what could not be kept.
        j.written()?;
        let n = i as u32;
        if let Some(done) = j.recorded("1", "score.recorded", n) {
            total += 1;
            passed += (done["data"]["pass"] == true) as usize;
            continue;
        }
        let began = std::time::Instant::now();
        let said = judge.judge(agent, &ev.name, &c.criterion, &run.digest);
        let ms = began.elapsed().as_millis() as i64;
        // Nobody answered: nothing is known of the run, and it is asked of
        // again the next time.
        if let (None, Some(why)) = (said, judge.judge_silent()) {
            return Err(format!(
                "eval live \"{}\": the judge `{}` did not answer: {why}",
                ev.name, ev.judge
            ));
        }
        let (input, output) = judge.judge_tokens();
        j.emit(
            "1",
            &ev.name,
            "agent.turn",
            n,
            json!({
                "judge": true, "text": c.criterion, "calls": [], "ms": ms, "verdict": said,
                "input_tokens": input, "output_tokens": output,
                "money": money(agent, input, output),
            }),
        );
        j.emit(
            "1",
            &ev.name,
            "score.recorded",
            n,
            json!({"score": c.name, "criterion": c.criterion, "pass": said}),
        );
        total += 1;
        passed += (said == Some(true)) as usize;
    }
    j.emit(
        "1",
        &ev.name,
        "score.done",
        0,
        json!({"passed": passed, "of": total, "id": run.id}),
    );
    if let Some(b) = j.broken.clone() {
        return Err(b);
    }
    Ok((passed, total))
}

/// What the live scoring has found, per eval.
pub fn report(program: &Program, runs: &Path) -> Value {
    let mut evals = vec![];
    let mut met = true;
    for ev in &program.file.live_evals {
        let all = finished(runs, &ev.workflow);
        let chosen: Vec<&Finished> = all
            .iter()
            .filter(|r| sampled(&ev.name, &r.id, ev.sample))
            .collect();
        let dir = folder(runs, &ev.name);
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        files.sort();
        // For each criterion: runs it was said of, yes, no answer.
        let mut tally: Vec<(usize, usize, usize)> = vec![(0, 0, 0); ev.criteria.len()];
        let mut misses = vec![];
        let (mut scored, mut turns) = (0, 0u64);
        let (mut input, mut output) = (0u64, 0u64);
        let mut spent: std::collections::BTreeMap<String, i64> = Default::default();
        for f in files {
            let Ok(text) = crate::journal::text(&f) else {
                continue;
            };
            let events: Vec<Value> = text
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter(|e| e.is_object() && e["kind"].is_string())
                .collect();
            if !events.iter().any(|e| e["kind"] == "score.done") {
                continue;
            }
            scored += 1;
            let run = events
                .first()
                .and_then(|e| e["data"]["run"].as_str())
                .unwrap_or("")
                .to_string();
            for e in &events {
                match e["kind"].as_str() {
                    Some("score.recorded") => {
                        let Some(i) = ev
                            .criteria
                            .iter()
                            .position(|c| Some(c.name.as_str()) == e["data"]["score"].as_str())
                        else {
                            continue;
                        };
                        match e["data"]["pass"].as_bool() {
                            Some(true) => tally[i].0 += 1,
                            Some(false) => {
                                tally[i].1 += 1;
                                misses.push(json!({"run": run, "score": ev.criteria[i].name}));
                            }
                            None => tally[i].2 += 1,
                        }
                    }
                    Some("agent.turn") => {
                        turns += 1;
                        input += e["data"]["input_tokens"].as_u64().unwrap_or(0);
                        output += e["data"]["output_tokens"].as_u64().unwrap_or(0);
                        if let Some(c) = e["data"]["money"]["currency"].as_str() {
                            *spent.entry(c.to_string()).or_default() +=
                                e["data"]["money"]["micros"].as_i64().unwrap_or(0);
                        }
                    }
                    _ => {}
                }
            }
        }
        let scores: Vec<Value> = ev
            .criteria
            .iter()
            .zip(&tally)
            .map(|(c, (yes, no, none))| {
                let held = yes + no;
                let rate = (held > 0).then(|| *yes as f64 / held as f64);
                let ok = match (rate, c.at_least) {
                    (Some(r), Some(min)) => r * 100.0 + 1e-9 >= min,
                    // Runs were read, and the judge said nothing of any.
                    (None, Some(_)) => *none == 0,
                    _ => true,
                };
                met &= ok;
                json!({
                    "score": c.name, "criterion": c.criterion, "scored": held,
                    "passed": yes, "no_verdict": none, "rate": rate,
                    "at_least": c.at_least, "met": ok,
                })
            })
            .collect();
        evals.push(json!({
            "eval": ev.name, "workflow": ev.workflow, "sample": ev.sample, "judge": ev.judge,
            "runs": {
                "finished": all.len(), "sampled": chosen.len(), "scored": scored,
                "waiting": chosen.len().saturating_sub(scored),
            },
            "scores": scores,
            "misses": misses,
            "cost": {
                "judge_turns": turns, "input_tokens": input, "output_tokens": output,
                "money": spent.iter().map(|(c, m)| (c.clone(), json!(format!("{}.{:06}", m / 1_000_000, m % 1_000_000)))).collect::<serde_json::Map<_, _>>(),
            },
        }));
    }
    json!({"evals": evals, "met": met})
}

/// The report as `leash scores` prints it.
pub fn text(r: &Value) -> String {
    let mut out = String::new();
    let list = r["evals"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return "no `eval live` in this program\n".to_string();
    }
    for e in &list {
        out.push_str(&format!(
            "eval live \"{}\"{}: {}% of finished runs, judged by {}\n",
            e["eval"].as_str().unwrap_or(""),
            match e["workflow"].as_str() {
                Some(w) if !w.is_empty() => format!(" ({w})"),
                _ => String::new(),
            },
            e["sample"]
                .as_f64()
                .map(|n| if n.fract() == 0.0 {
                    format!("{n:.0}")
                } else {
                    n.to_string()
                })
                .unwrap_or_default(),
            e["judge"].as_str().unwrap_or("")
        ));
        let r = &e["runs"];
        out.push_str(&format!(
            "  {} finished run(s), {} in the share, {} scored, {} waiting\n",
            r["finished"], r["sampled"], r["scored"], r["waiting"]
        ));
        for s in e["scores"].as_array().into_iter().flatten() {
            let rate = s["rate"]
                .as_f64()
                .map(|r| format!("{:.1}%", r * 100.0))
                .unwrap_or_else(|| "no run yet".into());
            out.push_str(&format!(
                "  {:<28} {} of {}  {rate}{}{}\n",
                format!("\"{}\"", s["score"].as_str().unwrap_or("")),
                s["passed"],
                s["scored"],
                match s["at_least"].as_f64() {
                    Some(m) => format!(
                        "  (at least {m}%{})",
                        match (s["met"] == true, s["scored"].as_u64()) {
                            (true, Some(0)) => "",
                            (true, _) => ": held",
                            _ => ": NOT HELD",
                        }
                    ),
                    None => String::new(),
                },
                match s["no_verdict"].as_u64() {
                    Some(n) if n > 0 => format!("  [{n} without a verdict]"),
                    _ => String::new(),
                }
            ));
        }
        let misses = e["misses"].as_array().cloned().unwrap_or_default();
        for m in misses.iter().rev().take(5) {
            out.push_str(&format!(
                "  missed: \"{}\" on {}\n",
                m["score"].as_str().unwrap_or(""),
                m["run"].as_str().unwrap_or("")
            ));
        }
        if misses.len() > 5 {
            out.push_str(&format!(
                "  ({} more misses: `--format json`)\n",
                misses.len() - 5
            ));
        }
        let c = &e["cost"];
        out.push_str(&format!(
            "  the judge: {} turn(s), {} tokens in, {} out{}\n",
            c["judge_turns"],
            c["input_tokens"],
            c["output_tokens"],
            c["money"]
                .as_object()
                .map(|m| m
                    .iter()
                    .map(|(k, v)| format!(", {} {k}", v.as_str().unwrap_or("")))
                    .collect::<String>())
                .unwrap_or_default()
        ));
    }
    out
}
