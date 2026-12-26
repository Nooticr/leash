//! `leash steps`: per task, across many finished runs, whether the agent the
//! task is written for holds it alone.
//!
//! Read only. It reads the journals under a runs folder as plain lines (the
//! hash chain and the signatures are fields it does not look at, so chained
//! and signed journals read as any other), and calls no model. For each task
//! of a program it says how many times it ran, how many attempts that took,
//! how often the first attempt passed, which `ensure` refused most, what the
//! judges said, how often the task went up to another agent (`escalate to`)
//! and which agent's result was kept, what it cost per agent and per role,
//! and a verdict.
//!
//! A journal is a run of one version of the program (`versions.rs`). Runs of
//! other versions are never mixed in: by default only the program's own
//! version is counted and the others are said to be skipped; with
//! `all_versions` each version is a table of its own.
//!
//! What it reads of an event is matched defensively, by kind and by the
//! fields that are there: a judge's turn is an `agent.turn` with `judge:
//! true`, its verdict in `verdict`, its reason (when the engine writes one)
//! in `reason`, and the agent that judged in `agent` (when it is written;
//! else the agent that took the attempt).

use crate::Program;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The verdict's thresholds, in percent.
#[derive(Debug, Clone)]
pub struct Thresholds {
    /// First-try pass rate at or above which the small model holds.
    pub holds_first_try: f64,
    /// Escalation rate at or below which the small model holds.
    pub holds_escalation: f64,
    /// Escalation rate at or above which the task is for the big model.
    pub hand_over_escalation: f64,
    /// First-try pass rate below which the task is for the big model.
    pub hand_over_first_try: f64,
    /// Fewer runs of the task than this: no verdict.
    pub min_runs: usize,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            holds_first_try: 80.0,
            holds_escalation: 10.0,
            hand_over_escalation: 50.0,
            hand_over_first_try: 30.0,
            min_runs: 5,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub runs: PathBuf,
    /// Only runs that began within this many milliseconds.
    pub since_ms: Option<u64>,
    pub workflow: Option<String>,
    pub all_versions: bool,
    pub thresholds: Thresholds,
}

/// What one agent did in one role (`producer`, `judge`, `escalation`).
#[derive(Debug, Default, Clone)]
struct Spend {
    turns: u64,
    input: u64,
    output: u64,
    money: BTreeMap<String, i64>,
}

#[derive(Debug, Default)]
struct Step {
    runs: std::collections::BTreeSet<String>,
    /// Attempts of each finished execution.
    attempts: Vec<u64>,
    executions: u64,
    first_try: u64,
    failed: u64,
    open: u64,
    escalated: u64,
    /// ensure text -> (failures, else words)
    ensures: BTreeMap<String, (u64, String)>,
    judge_turns: u64,
    judge_refused: u64,
    judge_undecided: u64,
    /// `sample`: runs of a judged check that were judged, and passed over.
    sampled_judged: u64,
    sampled_skipped: u64,
    /// `best of`: candidates made and dropped, and picks asked.
    candidates: u64,
    dropped: u64,
    picks: u64,
    refusals: BTreeMap<String, u64>,
    accepted_by: BTreeMap<String, u64>,
    spend: BTreeMap<(String, String), Spend>,
    wall_ms: u64,
    busy_ms: u64,
}

#[derive(Default)]
struct Version {
    steps: BTreeMap<String, Step>,
    runs: usize,
}

/// A run's id, as its first line says it.
fn run_id(first: &Value) -> String {
    crate::scoring::run_id(first)
}

/// The plan a run is on now: the last it was migrated to, else its first.
pub(crate) fn plan_of(events: &[Value]) -> String {
    events
        .iter()
        .rev()
        .find(|e| e["kind"] == "run.migrated")
        .and_then(|e| e["data"]["to"].as_str())
        .or_else(|| events.first().and_then(|e| e["plan"].as_str()))
        .unwrap_or("")
        .to_string()
}

/// A task's name as a step: the path of the task without the item of a loop
/// it happens to be in (`main/draft[2]` is the step `main/draft`).
pub(crate) fn step_name(path: &str) -> String {
    path.split('/')
        .map(|seg| match seg.find(['[', '#']) {
            Some(i) => &seg[..i],
            None => seg,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The `else` words of an ensure, read from the reason an attempt failed
/// with: `ensure failed: <src>[ (measure)]: <words>`.
pub(crate) fn else_words(reason: &str, src: &str) -> Option<String> {
    let rest = reason.split(&format!("ensure failed: {src}")).nth(1)?;
    let rest = rest.split("; ensure failed:").next().unwrap_or(rest);
    // After any parenthesised measure (which may itself hold colons and
    // brackets: what a judge said, a value), the words follow a colon.
    let rest = match rest.strip_prefix(" (") {
        Some(inner) => {
            let mut depth = 1usize;
            let mut end = None;
            for (i, c) in inner.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(i + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match end {
                Some(e) => &inner[e..],
                // An unbalanced measure: the words are after its last `): `.
                None => {
                    let w = inner.rsplit_once("): ")?.1.trim();
                    return (!w.is_empty()).then(|| w.to_string());
                }
            }
        }
        None => rest,
    };
    let words = rest.strip_prefix(": ")?.trim();
    (!words.is_empty()).then(|| words.to_string())
}

#[cfg(test)]
#[test]
fn else_words_after_a_measure_with_colons_and_brackets() {
    let r =
        "ensure failed: judge by critic \"no promise\" (avoid the word (best): we cannot prove it)";
    assert_eq!(else_words(r, "judge by critic \"no promise\""), None);
    let r = "ensure failed: note.words >= 3 (note.words is 2): at least three words (a sentence)";
    assert_eq!(
        else_words(r, "note.words >= 3").as_deref(),
        Some("at least three words (a sentence)")
    );
    let r =
        "ensure failed: note.contains(name) (note is \"Hi: x\"): it names them; ensure failed: x";
    assert_eq!(
        else_words(r, "note.contains(name)").as_deref(),
        Some("it names them")
    );
    assert_eq!(
        else_words("ensure failed: a.b: words", "a.b").as_deref(),
        Some("words")
    );
}

pub(crate) fn cut(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= n {
        one
    } else {
        format!("{}...", one.chars().take(n).collect::<String>())
    }
}

/// What one execution of a task (one address) left in its events.
struct Exec<'a> {
    path: &'a str,
    events: Vec<&'a Value>,
}

fn add_money(into: &mut BTreeMap<String, i64>, d: &Value) {
    if let (Some(c), Some(m)) = (
        d["money"]["currency"].as_str(),
        d["money"]["micros"].as_i64(),
    ) {
        *into.entry(c.to_string()).or_default() += m;
    }
}

fn read_exec(step: &mut Step, ex: &Exec, run: &str) {
    let started: Vec<&&Value> = ex
        .events
        .iter()
        .filter(|e| e["kind"] == "task.started")
        .collect();
    if started.is_empty() {
        return;
    }
    let done = ex.events.iter().find(|e| e["kind"] == "task.done");
    let failed = ex.events.iter().any(|e| e["kind"] == "task.failed");
    if done.is_none() && !failed {
        step.open += 1;
        return;
    }
    step.runs.insert(run.to_string());
    step.executions += 1;
    // A task that goes from hand to hand is not tried again by it.
    let of_agent = |e: &Value| e["kind"] == "task.handed" && !crate::desks::by_person(e);
    let handed = ex.events.iter().filter(|e| of_agent(e));
    let attempts = (started.len() - handed.count().min(started.len() - 1)) as u64;
    step.attempts.push(attempts);
    let first = started[0]["data"]["agent"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let mut current = first.clone();
    let (mut changed, mut handed) = (false, false);
    let t0 = started[0]["ts"].as_u64().unwrap_or(0);
    let mut t1 = t0;
    // Judge turns wait for the ensure line that follows them.
    let mut judged: Vec<(Option<bool>, String)> = vec![];
    let mut last_reason = String::new();
    for e in &ex.events {
        let d = &e["data"];
        t1 = t1.max(e["ts"].as_u64().unwrap_or(0));
        match e["kind"].as_str().unwrap_or("") {
            "task.started" => {
                let now = d["agent"].as_str().unwrap_or("").to_string();
                let handed = std::mem::take(&mut handed);
                changed |= now != current && !handed;
                current = now;
            }
            "task.handed" => handed = true,
            "tool.returned" => step.busy_ms += d["ms"].as_u64().unwrap_or(0),
            "judge.sampled" => {
                if d["decision"] == "judged" {
                    step.sampled_judged += 1;
                } else {
                    step.sampled_skipped += 1;
                }
            }
            "task.candidate" => step.candidates += 1,
            "candidate.dropped" => step.dropped += 1,
            "task.attempt_failed" => last_reason = d["reason"].as_str().unwrap_or("").to_string(),
            "agent.turn" => {
                // A pick (`best of`) is a judge's turn that says no yes or no.
                let is_pick =
                    d["pick"].is_u64() || (d["judge"] == true && d["candidates"].is_array());
                let is_judge = d["judge"] == true && !is_pick;
                let who = d["agent"].as_str().unwrap_or(&current).to_string();
                let role = if is_pick {
                    step.picks += 1;
                    "picker"
                } else if is_judge {
                    "judge"
                } else if changed && who != first {
                    "escalation"
                } else {
                    "producer"
                };
                let s = step.spend.entry((who, role.to_string())).or_default();
                s.turns += 1;
                s.input += d["input_tokens"].as_u64().unwrap_or(0);
                s.output += d["output_tokens"].as_u64().unwrap_or(0);
                add_money(&mut s.money, d);
                step.busy_ms += d["ms"].as_u64().unwrap_or(0);
                if is_judge {
                    step.judge_turns += 1;
                    let reason = d["reason"]
                        .as_str()
                        .or(d["why"].as_str())
                        .unwrap_or("")
                        .to_string();
                    judged.push((d["verdict"].as_bool(), reason));
                }
            }
            "ensure.passed" | "ensure.failed" => {
                let passed = e["kind"] == "ensure.passed";
                let src = d["ensure"].as_str().unwrap_or("").to_string();
                let why = d["why"].as_str().unwrap_or("").to_string();
                for (verdict, reason) in std::mem::take(&mut judged) {
                    match verdict {
                        Some(false) => {
                            step.judge_refused += 1;
                            let r = if !reason.is_empty() {
                                reason
                            } else if !why.is_empty() {
                                why.clone()
                            } else {
                                "(no reason journaled)".into()
                            };
                            *step.refusals.entry(cut(&r, 80)).or_default() += 1;
                        }
                        Some(true) => {}
                        None => step.judge_undecided += 1,
                    }
                }
                if !passed {
                    let words = else_words(&last_reason, &src).unwrap_or_default();
                    let slot = step.ensures.entry(src).or_default();
                    slot.0 += 1;
                    if slot.1.is_empty() {
                        slot.1 = words;
                    }
                }
            }
            _ => {}
        }
    }
    // The attempt's reason is written after its ensures: read the else
    // words of the ensures of this execution once more, now it is known.
    for (src, slot) in step.ensures.iter_mut() {
        if slot.1.is_empty() {
            for e in ex
                .events
                .iter()
                .filter(|e| e["kind"] == "task.attempt_failed")
            {
                if let Some(w) = else_words(e["data"]["reason"].as_str().unwrap_or(""), src) {
                    slot.1 = w;
                    break;
                }
            }
        }
    }
    step.wall_ms += t1.saturating_sub(t0);
    if changed {
        step.escalated += 1;
    }
    match done {
        Some(d) => {
            let by = d["data"]["by"].as_str().unwrap_or(&current).to_string();
            *step.accepted_by.entry(by).or_default() += 1;
            if attempts == 1 && !changed {
                step.first_try += 1;
            }
        }
        None => step.failed += 1,
    }
}

fn pct(n: u64, of: u64) -> f64 {
    if of == 0 {
        0.0
    } else {
        100.0 * n as f64 / of as f64
    }
}

fn nearest_rank(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

/// What the numbers say of a step.
pub fn verdict(t: &Thresholds, runs: usize, first_try: f64, escalation: f64) -> &'static str {
    if runs < t.min_runs {
        "too few runs"
    } else if escalation >= t.hand_over_escalation || first_try < t.hand_over_first_try {
        "hand to the big model"
    } else if first_try >= t.holds_first_try && escalation <= t.holds_escalation {
        "small model holds"
    } else {
        "needs the judge"
    }
}

fn micros(m: i64) -> String {
    format!("{}.{:06}", m / 1_000_000, (m % 1_000_000).abs())
}

fn money_json(m: &BTreeMap<String, i64>) -> Value {
    json!(m
        .iter()
        .map(|(c, v)| (c.clone(), json!(micros(*v))))
        .collect::<BTreeMap<_, _>>())
}

fn step_json(name: &str, s: &Step, t: &Thresholds) -> Value {
    let mut att = s.attempts.clone();
    att.sort();
    let mean = if att.is_empty() {
        0.0
    } else {
        att.iter().sum::<u64>() as f64 / att.len() as f64
    };
    let first_try = pct(s.first_try, s.executions);
    let escalation = pct(s.escalated, s.executions);
    let mut ensures: Vec<_> = s.ensures.iter().collect();
    ensures.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
    let mut refusals: Vec<_> = s.refusals.iter().collect();
    refusals.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let mut spend_total: BTreeMap<String, i64> = BTreeMap::new();
    let (mut tin, mut tout) = (0, 0);
    let spend: Vec<Value> = s
        .spend
        .iter()
        .map(|((agent, role), x)| {
            tin += x.input;
            tout += x.output;
            for (c, m) in &x.money {
                *spend_total.entry(c.clone()).or_default() += m;
            }
            json!({"agent": agent, "role": role, "turns": x.turns,
                "input_tokens": x.input, "output_tokens": x.output, "money": money_json(&x.money)})
        })
        .collect();
    json!({
        "step": name,
        "runs": s.runs.len(),
        "executions": s.executions,
        "open": s.open,
        "failed": s.failed,
        "attempts": {"mean": (mean * 100.0).round() / 100.0, "p50": nearest_rank(&att, 50.0), "p90": nearest_rank(&att, 90.0)},
        "first_try_pass": s.first_try,
        "first_try_rate": (first_try * 10.0).round() / 10.0,
        "ensure_failures": ensures.iter().map(|(src, (n, words))| json!({"ensure": src, "else": words, "count": n})).collect::<Vec<_>>(),
        "judge": {
            "turns": s.judge_turns, "refused": s.judge_refused, "undecided": s.judge_undecided,
            "refusal_rate": (pct(s.judge_refused, s.judge_turns) * 10.0).round() / 10.0,
            "reasons": refusals.iter().take(3).map(|(r, n)| json!({"reason": r, "count": n})).collect::<Vec<_>>(),
        },
        "sampling": {"judged": s.sampled_judged, "skipped": s.sampled_skipped},
        "candidates": {"made": s.candidates, "dropped": s.dropped, "picks": s.picks},
        "escalations": s.escalated,
        "escalation_rate": (escalation * 10.0).round() / 10.0,
        "accepted_by": s.accepted_by,
        "spend": spend,
        "tokens": {"input": tin, "output": tout},
        "money": money_json(&spend_total),
        "wall_ms": s.wall_ms,
        "busy_ms": s.busy_ms,
        "verdict": verdict(t, s.executions as usize, first_try, escalation),
    })
}

pub(crate) fn files(runs: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(runs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    files
}

/// The tables, per version of the program.
pub fn report(program: &Program, o: &Options) -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut versions: BTreeMap<String, Version> = BTreeMap::new();
    for f in files(&o.runs) {
        let Ok(text) = std::fs::read_to_string(&f) else {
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
        if let Some(w) = &o.workflow {
            if first["data"]["workflow"].as_str() != Some(w.as_str()) {
                continue;
            }
        }
        if let Some(ms) = o.since_ms {
            if first["ts"].as_u64().unwrap_or(0) < now.saturating_sub(ms) {
                continue;
            }
        }
        let id = run_id(first);
        let v = versions.entry(plan_of(&events)).or_default();
        v.runs += 1;
        // The events of each task execution, by address.
        let mut by_addr: BTreeMap<&str, Exec> = BTreeMap::new();
        for e in &events {
            if !matches!(
                e["kind"].as_str(),
                Some(
                    "task.started"
                        | "task.attempt_failed"
                        | "task.handed"
                        | "task.done"
                        | "task.failed"
                        | "agent.turn"
                        | "tool.returned"
                        | "ensure.passed"
                        | "ensure.failed"
                        | "judge.sampled"
                        | "task.candidate"
                        | "candidate.dropped"
                )
            ) {
                continue;
            }
            let addr = e["addr"].as_str().unwrap_or("");
            let path = e["path"].as_str().unwrap_or("");
            by_addr
                .entry(addr)
                .or_insert(Exec {
                    path,
                    events: vec![],
                })
                .events
                .push(e);
        }
        for ex in by_addr.values() {
            let name = step_name(ex.path);
            read_exec(v.steps.entry(name).or_default(), ex, &id);
        }
    }
    let mut shown = vec![];
    let mut skipped = serde_json::Map::new();
    for (plan, v) in &versions {
        let current = *plan == program.plan;
        if !current && !o.all_versions {
            skipped.insert(plan.clone(), json!(v.runs));
            continue;
        }
        let steps: Vec<Value> = v
            .steps
            .iter()
            .filter(|(_, s)| s.executions > 0)
            .map(|(n, s)| step_json(n, s, &o.thresholds))
            .collect();
        shown.push(json!({"plan": plan, "current": current, "runs": v.runs, "steps": steps}));
    }
    // The program's own version first.
    shown.sort_by_key(|v| v["current"] != true);
    json!({"program": program.plan, "versions": shown, "skipped_versions": skipped})
}

fn short_plan(p: &str) -> String {
    p.chars().take(12).collect()
}

fn money_text(v: &Value) -> String {
    let Some(m) = v.as_object().filter(|m| !m.is_empty()) else {
        return "-".into();
    };
    m.iter()
        .map(|(c, a)| {
            format!(
                "{} {c}",
                a.as_str()
                    .unwrap_or("0")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The report as text: a line per step, then what stands behind it.
pub fn text(r: &Value) -> String {
    let mut out = String::new();
    let versions = r["versions"].as_array().cloned().unwrap_or_default();
    if versions.is_empty() {
        out.push_str("no finished task of this program in these runs\n");
    }
    for v in &versions {
        let tag = if v["current"] == true {
            "this version"
        } else {
            "an earlier version"
        };
        out.push_str(&format!(
            "version {} ({tag}), {} run(s)\n",
            short_plan(v["plan"].as_str().unwrap_or("")),
            v["runs"]
        ));
        let steps = v["steps"].as_array().cloned().unwrap_or_default();
        let w = steps
            .iter()
            .map(|s| s["step"].as_str().unwrap_or("").len())
            .max()
            .unwrap_or(4)
            .max(4);
        out.push_str(&format!(
            "  {:<w$}  {:>4}  {:>16}  {:>9}  {:>5}  {:>5}  {:>12}  {}\n",
            "step", "runs", "attempts m/50/90", "1st-try", "judge", "esc.", "money", "verdict"
        ));
        for s in &steps {
            let a = &s["attempts"];
            let judge = &s["judge"];
            out.push_str(&format!(
                "  {:<w$}  {:>4}  {:>16}  {:>8.0}%  {:>5}  {:>4.0}%  {:>12}  {}\n",
                s["step"].as_str().unwrap_or(""),
                s["executions"],
                format!(
                    "{:.1}/{}/{}",
                    a["mean"].as_f64().unwrap_or(0.0),
                    a["p50"],
                    a["p90"]
                ),
                s["first_try_rate"].as_f64().unwrap_or(0.0),
                if judge["turns"].as_u64().unwrap_or(0) == 0 {
                    "-".to_string()
                } else {
                    format!("{:.0}%no", judge["refusal_rate"].as_f64().unwrap_or(0.0))
                },
                s["escalation_rate"].as_f64().unwrap_or(0.0),
                money_text(&s["money"]),
                s["verdict"].as_str().unwrap_or(""),
            ));
        }
        for s in &steps {
            out.push_str(&format!("\n  {}\n", s["step"].as_str().unwrap_or("")));
            out.push_str(&format!(
                "    {} run(s), {} execution(s): {} first try, {} failed, {} still open; {} escalated\n",
                s["runs"], s["executions"], s["first_try_pass"], s["failed"], s["open"], s["escalations"]
            ));
            for e in s["ensure_failures"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
            {
                let words = e["else"].as_str().unwrap_or("");
                let src = e["ensure"].as_str().unwrap_or("");
                let label = if words.is_empty() {
                    src.to_string()
                } else {
                    format!("{words}  [{src}]")
                };
                out.push_str(&format!("    ensure refused {}x: {label}\n", e["count"]));
            }
            let j = &s["judge"];
            if j["turns"].as_u64().unwrap_or(0) > 0 {
                out.push_str(&format!(
                    "    judge: {} turn(s), {} refused\n",
                    j["turns"], j["refused"]
                ));
                for r in j["reasons"].as_array().into_iter().flatten() {
                    out.push_str(&format!(
                        "      {}x {}\n",
                        r["count"],
                        r["reason"].as_str().unwrap_or("")
                    ));
                }
            }
            let sm = &s["sampling"];
            if sm["judged"].as_u64().unwrap_or(0) + sm["skipped"].as_u64().unwrap_or(0) > 0 {
                out.push_str(&format!(
                    "    sampled judging: {} run(s) judged, {} passed over\n",
                    sm["judged"], sm["skipped"]
                ));
            }
            let c = &s["candidates"];
            if c["made"].as_u64().unwrap_or(0) > 0 {
                out.push_str(&format!(
                    "    best of: {} candidate(s) made, {} dropped by the checks, {} pick(s) asked\n",
                    c["made"], c["dropped"], c["picks"]
                ));
            }
            if let Some(m) = s["accepted_by"].as_object().filter(|m| !m.is_empty()) {
                let by: Vec<String> = m.iter().map(|(a, n)| format!("{a} {n}")).collect();
                out.push_str(&format!("    accepted from: {}\n", by.join(", ")));
            }
            for x in s["spend"].as_array().into_iter().flatten() {
                out.push_str(&format!(
                    "    {:<10} {:<12} {} turn(s)  {} in / {} out tokens  {}\n",
                    x["role"].as_str().unwrap_or(""),
                    x["agent"].as_str().unwrap_or(""),
                    x["turns"],
                    x["input_tokens"],
                    x["output_tokens"],
                    money_text(&x["money"]),
                ));
            }
            out.push_str(&format!(
                "    time: {} ms wall, {} ms in models and tools\n",
                s["wall_ms"], s["busy_ms"]
            ));
        }
        out.push('\n');
    }
    if let Some(sk) = r["skipped_versions"].as_object().filter(|m| !m.is_empty()) {
        let n: u64 = sk.values().filter_map(|v| v.as_u64()).sum();
        out.push_str(&format!(
            "{n} run(s) of {} other version(s) of the program were left out (--all-versions yes counts each version on its own)\n",
            sk.len()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str = r#"
use roles { owner }
agent small { provider: http url: "http://s.invalid" on fail { retry 1 notify owner "x" abort } }
workflow main(n: Text = "a") -> Text {
  agent: small
  note: Text = task draft { goal: "Write" ensure note.words >= 3 else "at least three words" }
  return note
}
"#;

    struct Journal {
        lines: Vec<String>,
        plan: String,
        ts: u64,
        addr: String,
    }

    impl Journal {
        fn new(plan: &str, id: &str, ts: u64) -> Journal {
            let mut j = Journal {
                lines: vec![],
                plan: plan.into(),
                ts,
                addr: "1.1".into(),
            };
            j.at(
                "1",
                "main",
                "run.started",
                json!({"workflow": "main", "id": id}),
            );
            j
        }
        fn at(&mut self, addr: &str, path: &str, kind: &str, data: Value) {
            self.ts += 10;
            // The fields a chained, signed journal adds are there and unread.
            let line = json!({"ts": self.ts, "plan": self.plan, "addr": addr, "path": path,
                "kind": kind, "k": format!("{addr}|{kind}|{}", self.lines.len()),
                "data": data, "prev": "ab", "h": "cd", "sig": "ef"});
            self.lines.push(line.to_string());
        }
        fn ev(&mut self, kind: &str, data: Value) {
            let a = self.addr.clone();
            self.at(&a, "main/draft", kind, data);
        }
        fn start(&mut self, attempt: u32, agent: &str) {
            self.ev("task.started", json!({"attempt": attempt, "agent": agent}));
        }
        fn turn(&mut self, tin: u64, tout: u64, micros: i64) {
            self.ev(
                "agent.turn",
                json!({"turn": 0, "ms": 5, "input_tokens": tin, "output_tokens": tout,
                "money": {"currency": "USD", "micros": micros}}),
            );
        }
        fn judge(&mut self, verdict: Value, extra: Value) {
            let mut d = json!({"judge": true, "text": "polite?", "calls": [], "ms": 3, "verdict": verdict,
                "input_tokens": 50, "output_tokens": 1, "money": {"currency": "USD", "micros": 100}});
            for (k, v) in extra.as_object().cloned().unwrap_or_default() {
                d[k] = v;
            }
            self.ev("agent.turn", d);
        }
        fn fail_words(&mut self, attempt: u32) {
            self.ev(
                "ensure.failed",
                json!({"ensure": "note.words >= 3", "why": "", "credits": 0}),
            );
            self.ev("task.attempt_failed", json!({"attempt": attempt, "kind": "output", "cost": 1,
                "reason": "ensure failed: note.words >= 3 (note.words is 1): at least three words"}));
        }
        fn pass_words(&mut self) {
            self.ev(
                "ensure.passed",
                json!({"ensure": "note.words >= 3", "why": "", "credits": 0}),
            );
        }
        fn done(&mut self, attempt: u32, by: &str) {
            self.ev(
                "task.done",
                json!({"output": "x", "attempt": attempt, "by": by, "cost": 1}),
            );
            self.at("1", "main", "run.done", json!({"output": "x"}));
        }
        fn save(&self, dir: &Path, name: &str) {
            std::fs::write(
                dir.join(format!("{name}.jsonl")),
                self.lines.join("\n") + "\n",
            )
            .unwrap();
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("leash-steps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// Four runs of one task on the program's own version, one of them
    /// first try, one after a retry, one after a judge said no, and one that
    /// went up to `big`; and a fifth on another version.
    fn fixture(dir: &Path, plan: &str) {
        let t = now();
        let mut j = Journal::new(plan, "r1", t);
        j.start(1, "small");
        j.turn(100, 10, 120);
        j.pass_words();
        j.judge(json!(true), json!({}));
        j.ev(
            "ensure.passed",
            json!({"ensure": "judge \"polite?\"", "why": ""}),
        );
        j.done(1, "small");
        j.save(dir, "r1");

        let mut j = Journal::new(plan, "r2", t);
        j.start(1, "small");
        j.turn(100, 10, 120);
        j.fail_words(1);
        j.start(2, "small");
        j.turn(100, 10, 120);
        j.pass_words();
        j.done(2, "small");
        j.save(dir, "r2");

        let mut j = Journal::new(plan, "r3", t);
        j.start(1, "small");
        j.turn(100, 10, 120);
        j.pass_words();
        j.judge(json!(false), json!({"reason": "too curt"}));
        j.ev(
            "ensure.failed",
            json!({"ensure": "judge \"polite?\"", "why": "", "credits": 0}),
        );
        j.ev(
            "task.attempt_failed",
            json!({"attempt": 1, "kind": "output", "cost": 1,
            "reason": "ensure failed: judge \"polite?\""}),
        );
        j.start(2, "small");
        j.turn(100, 10, 120);
        j.pass_words();
        j.judge(json!(true), json!({}));
        j.ev(
            "ensure.passed",
            json!({"ensure": "judge \"polite?\"", "why": ""}),
        );
        j.done(2, "small");
        j.save(dir, "r3");

        let mut j = Journal::new(plan, "r4", t);
        for a in 1..=2 {
            j.start(a, "small");
            j.turn(100, 10, 120);
            j.fail_words(a);
        }
        j.start(3, "big");
        j.turn(100, 10, 1300);
        j.pass_words();
        j.judge(json!(true), json!({"agent": "reviewer"}));
        j.ev(
            "ensure.passed",
            json!({"ensure": "judge \"polite?\"", "why": ""}),
        );
        j.done(3, "big");
        j.save(dir, "r4");

        let mut j = Journal::new("0000other0000", "r5", t);
        j.start(1, "small");
        j.turn(1, 1, 1);
        j.done(1, "small");
        j.save(dir, "r5");
    }

    fn opts(dir: &Path) -> Options {
        Options {
            runs: dir.to_path_buf(),
            thresholds: Thresholds {
                min_runs: 2,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_step_is_counted_over_its_runs() {
        let p = Program::parse(PROGRAM).unwrap();
        let dir = scratch("counts");
        fixture(&dir, &p.plan);
        let r = report(&p, &opts(&dir));
        let v = &r["versions"];
        assert_eq!(v.as_array().unwrap().len(), 1, "{r}");
        let s = &v[0]["steps"][0];
        assert_eq!(s["step"], "main/draft");
        assert_eq!(s["executions"], 4);
        assert_eq!(s["first_try_pass"], 1);
        assert_eq!(s["first_try_rate"], 25.0);
        assert_eq!(s["attempts"], json!({"mean": 2.0, "p50": 2, "p90": 3}));
        assert_eq!(s["escalations"], 1);
        assert_eq!(s["escalation_rate"], 25.0);
        assert_eq!(s["accepted_by"], json!({"big": 1, "small": 3}));
        assert_eq!(s["failed"], 0);
        // The ensure that refused most, by its words.
        assert_eq!(s["ensure_failures"][0]["count"], 3);
        assert_eq!(s["ensure_failures"][0]["else"], "at least three words");
        assert_eq!(s["ensure_failures"][0]["ensure"], "note.words >= 3");
        // Judges: four turns, one no, with its reason; the agent named on
        // a turn is the judge, else the one that took the attempt.
        assert_eq!(s["judge"]["turns"], 4);
        assert_eq!(s["judge"]["refused"], 1);
        assert_eq!(s["judge"]["refusal_rate"], 25.0);
        assert_eq!(
            s["judge"]["reasons"][0],
            json!({"reason": "too curt", "count": 1})
        );
        let spend = s["spend"].as_array().unwrap();
        let find = |agent: &str, role: &str| {
            spend
                .iter()
                .find(|x| x["agent"] == agent && x["role"] == role)
                .cloned()
                .unwrap_or_else(|| panic!("{agent} {role}: {spend:?}"))
        };
        assert_eq!(find("small", "producer")["turns"], 7);
        assert_eq!(find("small", "producer")["input_tokens"], 700);
        assert_eq!(find("small", "judge")["turns"], 3);
        assert_eq!(find("big", "escalation")["money"]["USD"], "0.001300");
        assert_eq!(find("reviewer", "judge")["turns"], 1);
        // 7 * 120 + 1300 + 4 * 100: every turn, judges included.
        assert_eq!(s["money"]["USD"], "0.002540");
        assert!(s["wall_ms"].as_u64().unwrap() > 0);
        assert_eq!(s["busy_ms"], 8 * 5 + 4 * 3);
        // The other version was left out, and said so.
        assert_eq!(r["skipped_versions"]["0000other0000"], 1);
    }

    #[test]
    fn sampled_judging_and_best_of_are_counted() {
        let p = Program::parse(PROGRAM).unwrap();
        let dir = scratch("sampling");
        let t = now();
        // A run that made two candidates, dropped one, had one picked (no
        // judge's turn is counted for it) and was not picked to be judged.
        let mut j = Journal::new(&p.plan, "s1", t);
        j.start(1, "small");
        j.ev("task.candidate", json!({"candidate": 1, "of": 2}));
        j.turn(100, 10, 120);
        j.ev(
            "candidate.dropped",
            json!({"candidate": 1, "reason": "too long"}),
        );
        j.ev("task.candidate", json!({"candidate": 2, "of": 2}));
        j.turn(100, 10, 120);
        j.ev(
            "judge.sampled",
            json!({"ensure": "judge by e \"x\"", "decision": "skipped", "why": "trusted"}),
        );
        j.pass_words();
        j.done(1, "small");
        j.save(&dir, "s1");
        let mut j = Journal::new(&p.plan, "s2", t);
        j.start(1, "small");
        j.turn(100, 10, 120);
        j.ev(
            "judge.sampled",
            json!({"ensure": "judge by e \"x\"", "decision": "judged", "why": "sampled"}),
        );
        j.judge(json!(true), json!({"agent": "e"}));
        j.ev("agent.turn", json!({"judge": true, "pick": 2, "agent": "e", "candidates": [1, 2],
            "input_tokens": 10, "output_tokens": 1, "ms": 1, "money": {"currency": "USD", "micros": 50}}));
        j.pass_words();
        j.done(1, "small");
        j.save(&dir, "s2");
        let r = report(&p, &opts(&dir));
        let s = &r["versions"][0]["steps"][0];
        assert_eq!(s["sampling"], json!({"judged": 1, "skipped": 1}));
        assert_eq!(
            s["candidates"],
            json!({"made": 2, "dropped": 1, "picks": 1})
        );
        // The pick is the picker's turn, not a judge's: one judge turn, one pick.
        assert_eq!(s["judge"]["turns"], 1);
        let spend = s["spend"].as_array().unwrap();
        assert!(
            spend
                .iter()
                .any(|x| x["agent"] == "e" && x["role"] == "picker" && x["turns"] == 1),
            "{spend:?}"
        );
        let said = text(&r);
        assert!(said.contains("1 run(s) judged, 1 passed over"), "{said}");
        assert!(said.contains("2 candidate(s) made, 1 dropped"), "{said}");
    }

    #[test]
    fn versions_are_grouped_when_asked() {
        let p = Program::parse(PROGRAM).unwrap();
        let dir = scratch("versions");
        fixture(&dir, &p.plan);
        let r = report(
            &p,
            &Options {
                all_versions: true,
                ..opts(&dir)
            },
        );
        let v = r["versions"].as_array().unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0]["current"], true);
        assert_eq!(v[1]["plan"], "0000other0000");
        assert_eq!(v[1]["steps"][0]["executions"], 1);
        assert!(text(&r).contains("an earlier version"));
    }

    #[test]
    fn workflow_and_since_narrow_the_runs() {
        let p = Program::parse(PROGRAM).unwrap();
        let dir = scratch("narrow");
        fixture(&dir, &p.plan);
        let r = report(
            &p,
            &Options {
                workflow: Some("other".into()),
                ..opts(&dir)
            },
        );
        assert!(r["versions"].as_array().unwrap().is_empty());
        let mut old = Journal::new(&p.plan, "old", now() - 10 * 86_400_000);
        old.start(1, "small");
        old.done(1, "small");
        old.save(&dir, "old");
        let r = report(
            &p,
            &Options {
                since_ms: Some(86_400_000),
                ..opts(&dir)
            },
        );
        assert_eq!(r["versions"][0]["steps"][0]["executions"], 4);
        let r = report(&p, &opts(&dir));
        assert_eq!(r["versions"][0]["steps"][0]["executions"], 5);
    }

    #[test]
    fn the_verdict_follows_the_thresholds() {
        let t = Thresholds::default();
        assert_eq!(verdict(&t, 20, 90.0, 5.0), "small model holds");
        assert_eq!(verdict(&t, 20, 90.0, 20.0), "needs the judge");
        assert_eq!(verdict(&t, 20, 60.0, 0.0), "needs the judge");
        assert_eq!(verdict(&t, 20, 60.0, 50.0), "hand to the big model");
        assert_eq!(verdict(&t, 20, 10.0, 0.0), "hand to the big model");
        assert_eq!(verdict(&t, 3, 100.0, 0.0), "too few runs");
        let lax = Thresholds {
            holds_first_try: 50.0,
            holds_escalation: 30.0,
            ..Default::default()
        };
        assert_eq!(verdict(&lax, 20, 60.0, 20.0), "small model holds");
    }

    #[test]
    fn a_loop_is_one_step_and_open_or_failed_runs_are_told_apart() {
        assert_eq!(step_name("main/each/draft[3]"), "main/each/draft");
        let p = Program::parse(PROGRAM).unwrap();
        let dir = scratch("open");
        let mut j = Journal::new(&p.plan, "o1", now());
        j.start(1, "small");
        j.save(&dir, "o1");
        let mut j = Journal::new(&p.plan, "o2", now());
        j.start(1, "small");
        j.fail_words(1);
        j.ev("task.failed", json!({"reason": "x", "kind": "output"}));
        j.save(&dir, "o2");
        // Half a line at the end and a journal that is not a run.
        std::fs::write(dir.join("junk.jsonl"), "{\"kind\":\"said\"}\n{").unwrap();
        let r = report(&p, &opts(&dir));
        let s = &r["versions"][0]["steps"][0];
        assert_eq!(
            (
                s["open"].clone(),
                s["failed"].clone(),
                s["executions"].clone()
            ),
            (json!(1), json!(1), json!(1))
        );
        assert_eq!(s["verdict"], "too few runs");
    }

    #[test]
    fn the_text_has_a_line_per_step() {
        let p = Program::parse(PROGRAM).unwrap();
        let dir = scratch("text");
        fixture(&dir, &p.plan);
        let t = text(&report(&p, &opts(&dir)));
        assert!(t.contains("main/draft"), "{t}");
        assert!(t.contains("hand to the big model"), "{t}");
        assert!(t.contains("ensure refused 3x: at least three words"), "{t}");
        assert!(
            t.contains("1 run(s) of 1 other version(s) of the program were left out"),
            "{t}"
        );
    }
}
