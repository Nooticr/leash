//! `leash learn`: what keeps being refused, and what the owner could change
//! so that it is not.
//!
//! Read only on the journals, and no model call: for each task of the
//! program it collects what its checks and judges refused (`ensure.failed`,
//! a judge's reason, the `ask owner` that rejected or rewrote a result),
//! groups the reasons that come back with a fixed set of rules (a length, a
//! word that must not be there, a term that is missing, a field that is
//! empty, else words that mean the same), and for each group that comes back
//! at least `--min` times proposes ONE concrete change:
//!
//! * an `ensure` the runtime computes itself, when the reason can be
//!   checked mechanically (a bound on `.words`, `!x.lower.contains("w")`,
//!   `x.lower.contains("t")`, a field that must not be empty);
//! * else one more criterion for the rubric the task is judged by, or, with
//!   no rubric, one more `ensure judge` line.
//!
//! A proposal is a line of text and the place it goes. It is written to
//! `<runs>/learn/proposals.jsonl`, an append-only log (proposed, approved,
//! rejected, applied) that the owner reads with `leash learn <p> list`. The
//! program is never touched by a proposal: `approve` says the owner agrees,
//! and only `apply` of an approved one edits the program's file, proves that
//! it still compiles, and keeps the result as a new version of the program.

use crate::steps::{cut, else_words, files, plan_of, step_name};
use crate::Program;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Which journals are read.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub runs: PathBuf,
    /// Only runs that began within this many milliseconds.
    pub since_ms: Option<u64>,
    pub workflow: Option<String>,
    pub all_versions: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub scan: Scan,
    /// A reason must come back this many times to be proposed.
    pub min: usize,
}

pub(crate) struct RunLog {
    pub id: String,
    pub events: Vec<Value>,
}

/// The finished and unfinished runs under a folder that match, and how many
/// of other versions of the program were left out.
pub(crate) fn read_runs(program: &Program, s: &Scan) -> (Vec<RunLog>, usize) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let (mut out, mut skipped) = (vec![], 0);
    for f in files(&s.runs) {
        let Ok(text) = crate::journal::text(&f) else {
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
        if let Some(w) = &s.workflow {
            if first["data"]["workflow"].as_str() != Some(w.as_str()) {
                continue;
            }
        }
        if let Some(ms) = s.since_ms {
            if first["ts"].as_u64().unwrap_or(0) < now.saturating_sub(ms) {
                continue;
            }
        }
        if !s.all_versions && plan_of(&events) != program.plan {
            skipped += 1;
            continue;
        }
        out.push(RunLog {
            id: crate::scoring::run_id(first),
            events,
        });
    }
    (out, skipped)
}

// ---- what the journals say ----------------------------------------------

/// What the owner decided of a result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Decision {
    Approved,
    /// Said no, or wrote something else in its place.
    Rejected,
}

#[derive(Debug, Clone)]
pub(crate) struct Vote {
    pub judge: String,
    /// What it was asked: the question, or the criterion of a rubric.
    pub criterion: String,
    pub verdict: bool,
}

/// What was said of one result by judges, and then by the owner.
#[derive(Debug, Clone)]
pub(crate) struct Ruling {
    #[allow(dead_code)]
    pub task: String,
    pub votes: Vec<Vote>,
    pub decision: Decision,
}

#[derive(Debug, Clone)]
pub(crate) struct Refusal {
    pub task: String,
    pub step: String,
    /// `ensure`, `judge` or `owner`.
    pub source: &'static str,
    pub reason: String,
    /// The `ensure` that refused it, as written.
    pub ensure: String,
    pub criterion: String,
    pub output: String,
    /// What the owner put in its place.
    pub better: String,
    pub run: String,
}

#[derive(Debug, Default)]
pub(crate) struct Facts {
    pub refusals: Vec<Refusal>,
    /// task, step, output
    pub accepted: Vec<(String, String, String)>,
    pub rulings: Vec<Ruling>,
}

fn task_of(path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path);
    match last.find(['[', '#']) {
        Some(i) => last[..i].to_string(),
        None => last.to_string(),
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `ensure failed: <src> (<measure>): words` -> (measure, words).
fn measure_and_words(reason: &str, src: &str) -> (String, String) {
    let words = else_words(reason, src).unwrap_or_default();
    let measure = reason
        .split(&format!("ensure failed: {src}"))
        .nth(1)
        .map(|r| r.split("; ensure failed:").next().unwrap_or(r))
        .and_then(|r| r.trim_start().strip_prefix('('))
        .and_then(|r| r.split_once(')'))
        .map(|(m, _)| m.to_string())
        .unwrap_or_default();
    (measure, words)
}

fn is_judge(src: &str) -> bool {
    src.starts_with("judge ") || src.contains(": judge ")
}

/// Everything one run says of what was refused, accepted and ruled on.
pub(crate) fn facts(run: &RunLog, into: &mut Facts) {
    // The events of each task, by address, in order.
    let mut order: Vec<&str> = vec![];
    let mut by_addr: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for e in &run.events {
        let addr = e["addr"].as_str().unwrap_or("");
        if !by_addr.contains_key(addr) {
            order.push(addr);
        }
        by_addr.entry(addr).or_default().push(e);
    }
    // Per task execution: the accepted output, and what the judges said of
    // it; and its last refused attempt, with what the judges said of that.
    struct Exec {
        task: String,
        step: String,
        accepted: Option<(String, Vec<Vote>)>,
        last_refused: Option<(String, Vec<Vote>)>,
        /// Position of the last event, to tell what came before an `ask`.
        done_at: Option<usize>,
    }
    let mut execs: BTreeMap<&str, Exec> = BTreeMap::new();
    for addr in &order {
        let evs = &by_addr[addr];
        if !evs.iter().any(|e| e["kind"] == "task.started") {
            continue;
        }
        let path = evs[0]["path"].as_str().unwrap_or("");
        let task = task_of(path);
        let step = step_name(path);
        let reasons: Vec<String> = evs
            .iter()
            .filter(|e| e["kind"] == "task.attempt_failed")
            .map(|e| e["data"]["reason"].as_str().unwrap_or("").to_string())
            .collect();
        let mut turns: Vec<Vote> = vec![];
        let mut whys: Vec<(String, String)> = vec![];
        let mut attempt: Vec<Vote> = vec![];
        let mut ex = Exec {
            task: task.clone(),
            step: step.clone(),
            accepted: None,
            last_refused: None,
            done_at: None,
        };
        for e in evs {
            let d = &e["data"];
            match e["kind"].as_str().unwrap_or("") {
                "task.started" => {
                    turns.clear();
                    whys.clear();
                    attempt.clear();
                }
                "agent.turn" if d["judge"] == true => {
                    if let Some(v) = d["verdict"].as_bool() {
                        turns.push(Vote {
                            judge: d["agent"].as_str().unwrap_or("").to_string(),
                            criterion: d["text"].as_str().unwrap_or("").to_string(),
                            verdict: v,
                        });
                        whys.push((
                            d["agent"].as_str().unwrap_or("").to_string(),
                            d["why"]
                                .as_str()
                                .or(d["reason"].as_str())
                                .unwrap_or("")
                                .to_string(),
                        ));
                    }
                }
                "ensure.passed" | "ensure.failed" => {
                    let passed = e["kind"] == "ensure.passed";
                    let src = d["ensure"].as_str().unwrap_or("").to_string();
                    let output = d["output"].as_str().unwrap_or("").to_string();
                    if is_judge(&src) {
                        let votes = std::mem::take(&mut turns);
                        let said = std::mem::take(&mut whys);
                        attempt.extend(votes.iter().cloned());
                        if !passed {
                            let refusing: Vec<usize> =
                                (0..votes.len()).filter(|i| !votes[*i].verdict).collect();
                            if refusing.is_empty() {
                                into.refusals.push(Refusal {
                                    task: task.clone(),
                                    step: step.clone(),
                                    source: "judge",
                                    reason: d["why"].as_str().unwrap_or("").to_string(),
                                    ensure: src.clone(),
                                    criterion: src.clone(),
                                    output: output.clone(),
                                    better: String::new(),
                                    run: run.id.clone(),
                                });
                            }
                            for i in refusing {
                                into.refusals.push(Refusal {
                                    task: task.clone(),
                                    step: step.clone(),
                                    source: "judge",
                                    reason: said[i].1.clone(),
                                    ensure: src.clone(),
                                    criterion: votes[i].criterion.clone(),
                                    output: output.clone(),
                                    better: String::new(),
                                    run: run.id.clone(),
                                });
                            }
                        }
                    } else if !passed {
                        let (measure, words) = reasons
                            .iter()
                            .find(|r| r.contains(&format!("ensure failed: {src}")))
                            .map(|r| measure_and_words(r, &src))
                            .unwrap_or_default();
                        into.refusals.push(Refusal {
                            task: task.clone(),
                            step: step.clone(),
                            source: "ensure",
                            reason: if words.is_empty() {
                                format!("{src} {measure}").trim().to_string()
                            } else {
                                words
                            },
                            ensure: src.clone(),
                            criterion: measure,
                            output: output.clone(),
                            better: String::new(),
                            run: run.id.clone(),
                        });
                    }
                    if !passed {
                        ex.last_refused = Some((output.clone(), attempt.clone()));
                    }
                }
                "task.done" => {
                    ex.accepted = Some((text_of(&d["output"]), attempt.clone()));
                }
                _ => {}
            }
        }
        if let Some((out, _)) = &ex.accepted {
            into.accepted
                .push((task.clone(), step.clone(), out.clone()));
        }
        ex.done_at = evs
            .iter()
            .rposition(|e| e["kind"] == "task.done")
            .map(|_| 0);
        execs.insert(addr, ex);
    }
    // What the owner said, step by step: the questions and their answers.
    let mut answers: BTreeMap<String, &Value> = BTreeMap::new();
    for e in &run.events {
        if e["kind"] == "ask.answered" {
            if let Some(id) = e["data"]["id"].as_str() {
                answers.entry(id.to_string()).or_insert(&e["data"]);
            }
        }
    }
    let mut done_so_far: Vec<(String, String, String, String)> = vec![]; // addr, task, step, output
    for e in &run.events {
        match e["kind"].as_str().unwrap_or("") {
            "task.done" => {
                let addr = e["addr"].as_str().unwrap_or("").to_string();
                if let Some(x) = execs.get(addr.as_str()) {
                    done_so_far.push((
                        addr,
                        x.task.clone(),
                        x.step.clone(),
                        text_of(&e["data"]["output"]),
                    ));
                }
            }
            "ask.waiting" => {
                let d = &e["data"];
                let id = d["id"].as_str().unwrap_or("");
                let Some(ans) = answers.get(id) else { continue };
                let choice = ans["answer"].as_str().unwrap_or("");
                let value = text_of(&ans["value"]);
                let addr = e["addr"].as_str().unwrap_or("");
                // `on fail { ask owner { retry | provide | abort } }`: the
                // task that gave up, and what the owner wrote for it.
                if let Some(x) = execs.get(addr).filter(|_| d["context"]["task"].is_string()) {
                    if choice == "provide" {
                        let refused = x.last_refused.clone().unwrap_or_default();
                        let same = !refused.0.is_empty() && refused.0.trim() == value.trim();
                        into.refusals.push(Refusal {
                            task: x.task.clone(),
                            step: x.step.clone(),
                            source: "owner",
                            reason: "the owner wrote it after the task gave up".into(),
                            ensure: String::new(),
                            criterion: String::new(),
                            output: refused.0.clone(),
                            better: value.clone(),
                            run: run.id.clone(),
                        });
                        if !refused.1.is_empty() {
                            into.rulings.push(Ruling {
                                task: x.task.clone(),
                                votes: refused.1,
                                decision: if same {
                                    Decision::Approved
                                } else {
                                    Decision::Rejected
                                },
                            });
                        }
                    }
                    continue;
                }
                // A question about a result: the `show` value matches the
                // output of a task that finished before it.
                let show = text_of(crate::people::looked_at(&d["context"]));
                if show.trim().is_empty() {
                    continue;
                }
                let Some((addr, task, step, out)) =
                    done_so_far.iter().rev().find(|(_, _, _, out)| {
                        let o = out.trim();
                        !o.is_empty() && (show.trim() == o || show.contains(o))
                    })
                else {
                    continue;
                };
                let decision = match choice {
                    "approve" => Some(Decision::Approved),
                    "reject" => Some(Decision::Rejected),
                    // Wrote something in its place, or the same.
                    "provide" => Some(if value.trim() == out.trim() {
                        Decision::Approved
                    } else {
                        Decision::Rejected
                    }),
                    _ => None,
                };
                let Some(decision) = decision else { continue };
                if decision == Decision::Rejected {
                    into.refusals.push(Refusal {
                        task: task.clone(),
                        step: step.clone(),
                        source: "owner",
                        reason: if choice == "provide" {
                            "the owner changed it".into()
                        } else {
                            "the owner rejected it".into()
                        },
                        ensure: String::new(),
                        criterion: String::new(),
                        output: out.clone(),
                        better: if choice == "provide" {
                            value.clone()
                        } else {
                            String::new()
                        },
                        run: run.id.clone(),
                    });
                }
                if let Some((_, votes)) = execs.get(addr.as_str()).and_then(|x| x.accepted.as_ref())
                {
                    if !votes.is_empty() {
                        into.rulings.push(Ruling {
                            task: task.clone(),
                            votes: votes.clone(),
                            decision,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

// ---- grouping ------------------------------------------------------------

const STOP: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "are", "was", "has", "have", "its", "not", "but",
    "too", "very", "more", "than", "from", "you", "your", "our", "can", "should", "would", "could",
    "reply", "text", "result", "answer", "ensure", "failed", "which", "when", "does", "did",
    "make", "made", "into", "any", "all", "one", "out", "set",
];

fn tokens(s: &str) -> BTreeSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            w.chars().count() >= 3 && !STOP.contains(w) && !w.chars().all(|c| c.is_ascii_digit())
        })
        .map(|w| {
            w.strip_suffix('s')
                .filter(|x| x.len() >= 3)
                .unwrap_or(w)
                .to_string()
        })
        .collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(b).count() as f64 / a.union(b).count() as f64
}

/// What a reason is about, when a rule can tell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cat {
    /// Too long, perhaps by how much it said.
    Length(Option<usize>),
    /// A word or phrase that must not be there.
    Forbidden(String),
    /// A term that is missing.
    Missing(String),
    /// A field of the result that is empty (its name).
    Empty(String),
    Other,
}

fn quoted(s: &str) -> Vec<String> {
    let mut out = vec![];
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if matches!(cs[i], '"' | '\'' | '`' | '\u{2018}' | '\u{201c}') {
            let open = cs[i];
            let close = match open {
                '\u{2018}' => '\u{2019}',
                '\u{201c}' => '\u{201d}',
                c => c,
            };
            // An apostrophe inside a word is no quote.
            if open == '\'' && i > 0 && cs[i - 1].is_alphanumeric() {
                i += 1;
                continue;
            }
            if let Some(j) = (i + 1..cs.len()).find(|j| cs[*j] == close) {
                let w: String = cs[i + 1..j].iter().collect();
                if !w.trim().is_empty() {
                    out.push(w.trim().to_string());
                }
                i = j;
            }
        }
        i += 1;
    }
    out
}

fn safe_term(t: &str) -> bool {
    let t = t.trim();
    t.chars().count() >= 3
        && t.chars().count() <= 40
        && !t
            .chars()
            .any(|c| matches!(c, '"' | '\\' | '{' | '}' | '\n'))
}

/// The number written before `words` or `characters` in a reason, if any.
fn bound_in(reason: &str) -> Option<usize> {
    let l = reason.to_lowercase();
    let ws: Vec<&str> = l
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in ws.iter().enumerate() {
        if let Ok(n) = w.parse::<usize>() {
            if ws.get(i + 1).is_some_and(|x| x.starts_with("word")) && n >= 1 {
                return Some(n);
            }
        }
    }
    None
}

pub(crate) fn classify(reason: &str, fields: &[String]) -> Cat {
    let l = reason.to_lowercase();
    let long = [
        "too long",
        "too many words",
        "too wordy",
        "too lengthy",
        "shorter",
        "more concise",
        "be concise",
        "too verbose",
        "exceeds",
        "at most",
        "no more than",
        "fewer words",
        "trim",
        "shorten",
        "too much text",
        "too big",
    ];
    if long.iter().any(|k| l.contains(k)) && !l.contains("at least") {
        return Cat::Length(bound_in(reason));
    }
    let q = quoted(reason);
    let ban = [
        "avoid",
        "do not use",
        "don't use",
        "never use",
        "remove",
        "drop ",
        "replace",
        "forbidden",
        "banned",
        "prohibited",
        "not allowed",
        "should not say",
        "should not use",
        "should not contain",
        "should not include",
        "should not mention",
        "must not",
        "uses the word",
        "uses the phrase",
        "contains the word",
        "contains the phrase",
        "mentions the word",
        "says the word",
        "the word",
        "the phrase",
    ];
    if ban.iter().any(|k| l.contains(k)) {
        if let Some(w) = q.iter().find(|w| safe_term(w)) {
            return Cat::Forbidden(w.to_lowercase());
        }
    }
    let miss = [
        "missing",
        "lacks",
        "omits",
        "without",
        "does not mention",
        "doesn't mention",
        "does not include",
        "doesn't include",
        "does not say",
        "doesn't say",
        "does not state",
        "does not contain",
        "no mention of",
        "never mentions",
        "forgot",
    ];
    if miss.iter().any(|k| l.contains(k)) {
        if let Some(w) = q.iter().find(|w| safe_term(w)) {
            return Cat::Missing(w.to_lowercase());
        }
        for f in fields {
            if l.contains(&f.to_lowercase()) {
                return Cat::Empty(f.clone());
            }
        }
    }
    if ["empty", "blank", "is none", "has no value"]
        .iter()
        .any(|k| l.contains(k))
    {
        for f in fields {
            if l.contains(&f.to_lowercase()) {
                return Cat::Empty(f.clone());
            }
        }
    }
    Cat::Other
}

/// A group of reasons that mean the same, for one task.
#[derive(Debug, Clone)]
pub struct Group {
    pub task: String,
    pub step: String,
    pub cat: Cat,
    /// The reason said most often in it.
    pub reason: String,
    pub count: usize,
    pub runs: usize,
    pub by_source: BTreeMap<String, usize>,
    /// The `ensure` the reasons come from, if all from one.
    pub ensures: BTreeSet<String>,
    /// The rubric criteria that refused, if a rubric did.
    pub criteria: BTreeSet<String>,
    /// Outputs that were refused for it.
    pub refused: Vec<String>,
    /// What the owner wrote in their place.
    pub better: Vec<String>,
}

fn cat_key(c: &Cat) -> String {
    match c {
        Cat::Length(_) => "length".into(),
        Cat::Forbidden(w) => format!("forbidden:{w}"),
        Cat::Missing(w) => format!("missing:{w}"),
        Cat::Empty(f) => format!("empty:{f}"),
        Cat::Other => "other".into(),
    }
}

/// A group with the tasks, the counts by field and the reasons it gathered.
type Gathered = (
    Group,
    BTreeSet<String>,
    BTreeMap<String, usize>,
    BTreeSet<String>,
);

fn group(program: &Program, refusals: &[Refusal]) -> Vec<Group> {
    let mut groups: Vec<Gathered> = vec![];
    for r in refusals {
        // A computed `ensure` is enforced by the program already: it is
        // counted, and shown, and no new check is proposed against it.
        let fields = out_fields(program, &r.task);
        let mut cat = if r.reason.trim().is_empty() {
            Cat::Other
        } else {
            classify(&r.reason, &fields)
        };
        // An owner who rewrites a result much shorter says it was too long.
        if r.source == "owner"
            && cat == Cat::Other
            && !r.better.is_empty()
            && words_of(&r.better) * 10 <= words_of(&r.output) * 7
        {
            cat = Cat::Length(None);
        }
        let toks = tokens(&r.reason);
        let at = groups.iter().position(|(g, t, _, _)| {
            g.task == r.task
                && match (&g.cat, &cat) {
                    (Cat::Other, Cat::Other) => {
                        jaccard(t, &toks) >= 0.5
                            || (r.source == "owner"
                                && g.by_source.contains_key("owner")
                                && g.reason == r.reason)
                    }
                    (a, b) => cat_key(a) == cat_key(b),
                }
        });
        let i = match at {
            Some(i) => i,
            None => {
                groups.push((
                    Group {
                        task: r.task.clone(),
                        step: r.step.clone(),
                        cat: cat.clone(),
                        reason: r.reason.clone(),
                        count: 0,
                        runs: 0,
                        by_source: BTreeMap::new(),
                        ensures: BTreeSet::new(),
                        criteria: BTreeSet::new(),
                        refused: vec![],
                        better: vec![],
                    },
                    toks.clone(),
                    BTreeMap::new(),
                    BTreeSet::new(),
                ));
                groups.len() - 1
            }
        };
        let (g, t, said, runs) = &mut groups[i];
        g.count += 1;
        *g.by_source.entry(r.source.to_string()).or_default() += 1;
        if !r.ensure.is_empty() {
            g.ensures.insert(r.ensure.clone());
        }
        if r.source == "judge" && r.ensure.contains("rubric ") && !r.criterion.is_empty() {
            g.criteria.insert(r.criterion.clone());
        }
        if !r.output.is_empty() && g.refused.len() < 50 {
            g.refused.push(r.output.clone());
        }
        if !r.better.is_empty() && g.better.len() < 50 {
            g.better.push(r.better.clone());
        }
        t.extend(toks);
        *said.entry(r.reason.clone()).or_default() += 1;
        runs.insert(r.run.clone());
        g.runs = runs.len();
        // The reason said most often stands for the group.
        if let Some((best, _)) = said
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.len().cmp(&a.0.len())))
        {
            g.reason = best.clone();
        }
    }
    let mut out: Vec<Group> = groups.into_iter().map(|(g, _, _, _)| g).collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.task.cmp(&b.task)));
    out
}

/// Words the owner took out of results they rewrote, that were in the result
/// and not in what they wrote, and that several rewrites took out.
fn removed_words(refusals: &[Refusal], task: &str) -> BTreeMap<String, usize> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for r in refusals.iter().filter(|r| {
        r.task == task && r.source == "owner" && !r.better.is_empty() && !r.output.is_empty()
    }) {
        let after = tokens(&r.better);
        for w in tokens(&r.output).difference(&after) {
            // A word of the shop's own is not one to forbid.
            *seen.entry(w.clone()).or_default() += 1;
        }
    }
    seen
}

fn words_of(s: &str) -> usize {
    s.split_whitespace().count()
}

fn round_up5(n: usize) -> usize {
    n.div_ceil(5) * 5
}

// ---- the program -----------------------------------------------------------

/// The fields of what a task hands in, when it is a record.
fn out_fields(program: &Program, task: &str) -> Vec<String> {
    let Some(t) = crate::memory::tasks(&program.file)
        .into_iter()
        .find(|t| t.name == task)
    else {
        return vec![];
    };
    match &t.out_type {
        crate::ast::Type::Named(n) => program
            .file
            .type_decl(n)
            .map(|d| d.fields.iter().map(|(n, _)| n.clone()).collect())
            .unwrap_or_default(),
        _ => vec![],
    }
}

/// The name a task's result goes by, and whether it is a text.
fn out_of(program: &Program, task: &str) -> Option<(String, bool)> {
    let t = crate::memory::tasks(&program.file)
        .into_iter()
        .find(|t| t.name == task)?;
    Some((t.out_name.clone(), t.out_type == crate::ast::Type::Text))
}

/// The rubric a task is judged by, and the words bound it already has.
fn task_ensures(program: &Program, task: &str) -> (Option<String>, Option<usize>, bool) {
    let Some(t) = crate::memory::tasks(&program.file)
        .into_iter()
        .find(|t| t.name == task)
    else {
        return (None, None, false);
    };
    let mut rubric = None;
    let mut bound: Option<usize> = None;
    let mut judged = false;
    for en in &t.ensures {
        match en {
            crate::ast::Ensure::Judge(_, _, by, _) => {
                judged = true;
                if let Some(r) = by.as_ref().and_then(|b| b.rubric.clone()) {
                    rubric.get_or_insert(r);
                }
            }
            crate::ast::Ensure::Expr(_, src, _) | crate::ast::Ensure::Should(_, src, _) => {
                if let Some(rest) = src.split(".words <=").nth(1) {
                    if let Ok(n) = rest
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .parse::<usize>()
                    {
                        bound = Some(bound.map_or(n, |b| b.min(n)));
                    }
                }
            }
        }
    }
    (rubric, bound, judged)
}

// ---- proposals -----------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: String,
    pub task: String,
    /// `ensure`, `criterion` or `wording` (`leash tune`).
    pub kind: &'static str,
    /// The line to add, as it is written in the program; for a wording, the
    /// text that takes the place of `was`.
    pub line: String,
    /// For a wording: whose text it is (`task`, `agent`), and the text it was
    /// measured against, as it is written in the program.
    pub was: Option<(String, String)>,
    /// The rubric it goes into (a criterion), when the task has one.
    pub rubric: Option<String>,
    pub because: String,
    pub count: usize,
    pub runs: usize,
    pub evidence: Vec<String>,
}

impl Proposal {
    pub fn json(&self) -> Value {
        let mut j = json!({"id": self.id, "task": self.task, "kind": self.kind, "line": self.line, "rubric": self.rubric,
            "because": self.because, "count": self.count, "runs": self.runs, "evidence": self.evidence});
        if let Some((what, was)) = &self.was {
            j["what"] = json!(what);
            j["was"] = json!(was);
        }
        j
    }
}

fn id_of(task: &str, line: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("{task}\u{0}{line}").as_bytes());
    h.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// Other words for the `goal` of a task or the `system` of an agent, and what
/// was measured with them.
pub(crate) fn wording(
    what: &str,
    name: &str,
    line: &str,
    was: &str,
    because: String,
    runs: usize,
) -> Proposal {
    Proposal {
        id: id_of(name, line),
        task: name.to_string(),
        kind: "wording",
        line: line.to_string(),
        was: Some((what.to_string(), was.to_string())),
        rubric: None,
        because,
        count: runs,
        runs,
        evidence: vec![],
    }
}

fn criterion_text(reason: &str) -> String {
    let one: String = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let one = one
        .trim()
        .trim_end_matches('.')
        .replace(['"', '\\', '{', '}'], "'");
    let mut cs = one.chars();
    let first = cs
        .next()
        .map(|c| c.to_lowercase().collect::<String>())
        .unwrap_or_default();
    cut(&format!("{first}{}", cs.as_str()), 160)
}

/// What to propose for one group, if a change would be concrete.
fn propose(
    program: &Program,
    g: &Group,
    all: &[Refusal],
    accepted: &[(String, String, String)],
) -> Option<Proposal> {
    // What the program already enforces is not proposed again.
    if g.by_source.len() == 1 && g.by_source.contains_key("ensure") {
        return None;
    }
    let (rubric, bound, judged) = task_ensures(program, &g.task);
    let (out, is_text) = out_of(program, &g.task)?;
    let mut ensure: Option<(String, String)> = None; // line, because
    match &g.cat {
        Cat::Length(said) if is_text => {
            let acc: Vec<usize> = accepted
                .iter()
                .filter(|(t, _, _)| *t == g.task)
                .map(|(_, _, o)| words_of(o))
                .collect();
            let refused: Vec<usize> = g.refused.iter().map(|o| words_of(o)).collect();
            let owner_edits: Vec<usize> = g.better.iter().map(|o| words_of(o)).collect();
            let n = if let Some(n) = said {
                Some((*n, format!("the reason says {n} words")))
            } else if !owner_edits.is_empty() {
                let m = *owner_edits.iter().max().unwrap();
                Some((
                    round_up5(m),
                    format!("the owner's rewrites are at most {m} words"),
                ))
            } else if !acc.is_empty() {
                let top = *acc.iter().max().unwrap();
                let low = refused.iter().min().copied();
                match low {
                    Some(l) if top < l => Some((
                        round_up5(top).min(l - 1),
                        format!(
                            "accepted results are at most {top} words, refused ones at least {l}"
                        ),
                    )),
                    _ => {
                        let mut a = acc.clone();
                        a.sort();
                        let med = a[a.len() / 2];
                        Some((
                            round_up5(med),
                            format!("the median accepted result is {med} words"),
                        ))
                    }
                }
            } else {
                None
            };
            if let Some((n, why)) = n {
                if n >= 1 && bound.is_none_or(|b| n < b) {
                    ensure = Some((format!("ensure {out}.words <= {n}"), why));
                }
            }
        }
        Cat::Forbidden(w) if is_text && safe_term(w) => {
            ensure = Some((
                format!("ensure !{out}.lower.contains(\"{w}\")"),
                format!("it is refused for saying \"{w}\""),
            ));
        }
        Cat::Missing(w) if is_text && safe_term(w) => {
            ensure = Some((
                format!("ensure {out}.lower.contains(\"{w}\")"),
                format!("it is refused for not saying \"{w}\""),
            ));
        }
        Cat::Empty(f) => {
            if let Some(t) = crate::memory::tasks(&program.file)
                .into_iter()
                .find(|t| t.name == g.task)
            {
                if let crate::ast::Type::Named(n) = &t.out_type {
                    let text_field = program.file.type_decl(n).is_some_and(|d| {
                        d.fields
                            .iter()
                            .any(|(fname, ty)| fname == f && *ty == crate::ast::Type::Text)
                    });
                    if text_field {
                        ensure = Some((
                            format!("ensure {out}.{f}.words >= 1"),
                            format!("`{f}` keeps coming back empty"),
                        ));
                    }
                }
            }
        }
        _ => {}
    }
    // Words the owner keeps taking out of what they rewrite.
    if ensure.is_none() && is_text && g.by_source.contains_key("owner") {
        let removed = removed_words(all, &g.task);
        // The most often removed word, if enough rewrites took it out.
        if let Some((w, n)) = removed
            .iter()
            .filter(|(w, _)| safe_term(w))
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        {
            if *n >= 3 && *n * 2 >= g.better.len() {
                ensure = Some((
                    format!("ensure !{out}.lower.contains(\"{w}\")"),
                    format!("the owner took \"{w}\" out of {n} rewrites"),
                ));
            }
        }
    }
    let evidence: Vec<String> = g.refused.iter().take(2).map(|o| cut(o, 140)).collect();
    if let Some((line, because)) = ensure {
        return Some(Proposal {
            id: id_of(&g.task, &line),
            task: g.task.clone(),
            kind: "ensure",
            line,
            was: None,
            rubric: None,
            because: format!(
                "{} (\"{}\", {}x in {} run(s)); {because}",
                g.task,
                cut(&g.reason, 80),
                g.count,
                g.runs
            ),
            count: g.count,
            runs: g.runs,
            evidence,
        });
    }
    // A criterion a rubric already holds is judged already: no new line.
    if !g.criteria.is_empty() || g.reason.trim().is_empty() {
        return None;
    }
    // An owner who says no and no more has given nothing to write down.
    if g.by_source.contains_key("judge") {
        let text = criterion_text(&g.reason);
        if text.is_empty() {
            return None;
        }
        let draft = format!("is free of this fault: {text}");
        let (line, rubric) = match (&rubric, judged) {
            (Some(r), _) => (format!("should \"{draft}\""), Some(r.clone())),
            (None, _) => (format!("ensure judge \"the result {draft}\""), None),
        };
        // The rubric already says it.
        if let Some(r) = rubric.as_ref().and_then(|r| program.file.rubric(r)) {
            if r.criteria
                .iter()
                .any(|c| c.text.to_lowercase() == text.to_lowercase())
            {
                return None;
            }
        }
        return Some(Proposal {
            id: id_of(&g.task, &line),
            task: g.task.clone(),
            kind: "criterion",
            line,
            was: None,
            rubric,
            because: format!(
                "{} (\"{}\", {}x in {} run(s))",
                g.task,
                cut(&g.reason, 80),
                g.count,
                g.runs
            ),
            count: g.count,
            runs: g.runs,
            evidence,
        });
    }
    None
}

// ---- the report ------------------------------------------------------------

pub struct Report {
    pub groups: Vec<(Group, Option<Proposal>)>,
    pub runs: usize,
    pub skipped: usize,
    pub min: usize,
}

pub fn analyze(program: &Program, o: &Options) -> Report {
    let (runs, skipped) = read_runs(program, &o.scan);
    let mut facts_all = Facts::default();
    for r in &runs {
        facts(r, &mut facts_all);
    }
    let min = o.min.max(1);
    let mut groups: Vec<(Group, Option<Proposal>)> = group(program, &facts_all.refusals)
        .into_iter()
        .filter(|g| g.count >= min)
        .map(|g| {
            let p = propose(program, &g, &facts_all.refusals, &facts_all.accepted);
            (g, p)
        })
        .collect();
    // Two groups can come to the same line: one proposal of it.
    let mut seen = BTreeSet::new();
    for (_, p) in groups.iter_mut() {
        if let Some(x) = p {
            if !seen.insert(x.id.clone()) {
                *p = None;
            }
        }
    }
    // A proposal that would not compile is no proposal.
    for (_, p) in groups.iter_mut() {
        if let Some(x) = p {
            if let Err(m) = patched(program, x) {
                let _ = m;
                *p = None;
            }
        }
    }
    Report {
        groups,
        runs: runs.len(),
        skipped,
        min,
    }
}

pub fn text(r: &Report, log: &[Value]) -> String {
    let mut s = String::new();
    if r.groups.is_empty() {
        s.push_str(&format!(
            "{} run(s) read: nothing was refused {} times or more for the same reason\n",
            r.runs, r.min
        ));
    }
    for (g, p) in &r.groups {
        let by: Vec<String> = g
            .by_source
            .iter()
            .map(|(k, n)| format!("{n} by {k}"))
            .collect();
        s.push_str(&format!(
            "{}: \"{}\"  {}x in {} run(s) ({})\n",
            g.task,
            cut(&g.reason, 100),
            g.count,
            g.runs,
            by.join(", ")
        ));
        for c in &g.criteria {
            s.push_str(&format!("    criterion: {}\n", cut(c, 100)));
        }
        match p {
            Some(p) => {
                let state = status_of(log, &p.id);
                s.push_str(&format!("    proposal {} [{}]: {}\n", p.id, state, p.line));
                if let Some(r) = &p.rubric {
                    s.push_str(&format!("      goes into rubric `{r}`\n"));
                } else {
                    s.push_str(&format!("      goes into task `{}`\n", p.task));
                }
                s.push_str(&format!("      because {}\n", p.because));
            }
            None => s.push_str("    no change to propose (already checked by the program, already a criterion, or not concrete)\n"),
        }
    }
    if r.skipped > 0 {
        s.push_str(&format!(
            "{} run(s) of other versions of the program were left out (--all-versions yes)\n",
            r.skipped
        ));
    }
    s
}

// ---- the log of proposals ----------------------------------------------------

pub fn log_path(runs: &Path) -> PathBuf {
    runs.join("learn").join("proposals.jsonl")
}

pub fn read_log(runs: &Path) -> Vec<Value> {
    crate::journal::text(log_path(runs))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn append(runs: &Path, event: Value) -> Result<(), String> {
    use std::io::Write;
    let p = log_path(runs);
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .map_err(|e| format!("{}: {e}", p.display()))?;
    writeln!(f, "{event}").map_err(|e| e.to_string())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// proposed | approved | rejected | applied
pub fn status_of(log: &[Value], id: &str) -> &'static str {
    let mut s = "new";
    for e in log.iter().filter(|e| e["id"] == id) {
        s = match e["event"].as_str().unwrap_or("") {
            "proposed" => "proposed",
            "approved" => "approved",
            "rejected" => "rejected",
            "applied" => "applied",
            _ => s,
        };
    }
    s
}

/// Writes what is new to the log: a proposal already on it, or one the
/// owner rejected, is not written again.
pub fn record(r: &Report, runs: &Path, plan: &str) -> Result<usize, String> {
    let mut n = 0;
    for p in r.groups.iter().filter_map(|(_, p)| p.as_ref()) {
        n += record_one(p, runs, plan)? as usize;
    }
    Ok(n)
}

/// Writes one, unless the log has it.
pub(crate) fn record_one(p: &Proposal, runs: &Path, plan: &str) -> Result<bool, String> {
    if status_of(&read_log(runs), &p.id) != "new" {
        return Ok(false);
    }
    let mut e = p.json();
    e["event"] = json!("proposed");
    e["at"] = json!(now_ms());
    e["version"] = json!(plan);
    append(runs, e)?;
    Ok(true)
}

/// What the log holds, one line each, proposals only.
pub fn list(runs: &Path) -> Vec<Value> {
    let log = read_log(runs);
    let mut ids: Vec<String> = vec![];
    for e in &log {
        if e["event"] == "proposed" {
            if let Some(id) = e["id"].as_str() {
                if !ids.contains(&id.to_string()) {
                    ids.push(id.to_string());
                }
            }
        }
    }
    ids.iter()
        .filter_map(|id| {
            let mut p = log
                .iter()
                .find(|e| e["event"] == "proposed" && e["id"] == id.as_str())?
                .clone();
            p["status"] = json!(status_of(&log, id));
            Some(p)
        })
        .collect()
}

pub fn decide(runs: &Path, id: &str, approve: bool, who: &str) -> Result<(), String> {
    let log = read_log(runs);
    let status = status_of(&log, id);
    if status == "new" {
        return Err(format!("no proposal `{id}` (leash learn <program> list)"));
    }
    if status == "applied" {
        return Err(format!("proposal {id} is applied already"));
    }
    append(
        runs,
        json!({"event": if approve { "approved" } else { "rejected" }, "id": id, "by": who, "at": now_ms()}),
    )
}

// ---- applying one ------------------------------------------------------------

/// Where in which file a proposal goes, and the file as it would be.
fn patched(program: &Program, p: &Proposal) -> Result<(String, String, String), String> {
    for f in &program.files {
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        if let Some(new) = insert(&src, p) {
            // It must still be a program, and a better one: the same
            // checks as any change.
            // A folder of its own: two checks at once (two threads, two
            // proposals with one id) must not share one.
            static PROBES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let probe = std::env::temp_dir().join(format!(
                "leash-learn-{}-{}-{n}",
                std::process::id(),
                p.id
            ));
            let _ = std::fs::remove_dir_all(&probe);
            let ok = (|| -> Result<(), String> {
                copy_tree(&program.root, &probe)?;
                // The file and the root are each as the command named them,
                // one relative and the other absolute at times: compared as
                // the paths they are on disk.
                let whole = |p: &Path| crate::real::path(p).unwrap_or_else(|_| p.to_path_buf());
                let file = whole(Path::new(f));
                let root = whole(&program.root);
                let rel = file.strip_prefix(&root).map_err(|e| format!("{f}: {e}"))?;
                std::fs::write(probe.join(rel), &new).map_err(|e| e.to_string())?;
                Program::load(&probe.to_string_lossy())
                    .map(|_| ())
                    .map_err(|e| e.join("; "))
            })();
            let _ = std::fs::remove_dir_all(&probe);
            return ok.map(|_| (f.clone(), src, new));
        }
    }
    if let Some((what, _)) = &p.was {
        return Err(format!(
            "the words of {what} `{}` are no longer those this was measured against: `leash tune` measures it anew",
            p.task
        ));
    }
    Err(format!(
        "the program has no place for it: no task `{}`{}",
        p.task,
        p.rubric
            .as_ref()
            .map(|r| format!(" or rubric `{r}`"))
            .unwrap_or_default()
    ))
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(from)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let p = e.path();
        let name = e.file_name();
        let n = name.to_string_lossy();
        if n.starts_with('.') || n == "target" || n == "node_modules" || n == "runs" {
            continue;
        }
        let dest = to.join(&name);
        if p.is_dir() {
            copy_tree(&p, &dest)?;
        } else {
            std::fs::copy(&p, &dest).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The index of the `}` that closes the `{` at `open`, with strings and
/// comments left alone.
fn closing(src: &str, open: usize) -> Option<usize> {
    let b = src.as_bytes();
    let (mut depth, mut i) = (0i32, open);
    let (mut in_str, mut in_line) = (false, false);
    while i < b.len() {
        let c = b[i];
        if in_line {
            if c == b'\n' {
                in_line = false;
            }
        } else if in_str {
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            in_line = true;
        } else if c == b'{' {
            depth += 1;
        } else if c == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Where a word that begins a declaration stands, outside strings and comments.
fn find_decl(src: &str, head: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = src[from..].find(head) {
        let at = from + i;
        let before_ok = at == 0
            || !src.as_bytes()[at - 1].is_ascii_alphanumeric() && src.as_bytes()[at - 1] != b'_';
        let after = src[at + head.len()..].chars().next();
        let after_ok = after.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let line_start = src[..at].rfind('\n').map(|n| n + 1).unwrap_or(0);
        let in_comment = src[line_start..at].contains("//");
        if before_ok && after_ok && !in_comment {
            return Some(at);
        }
        from = at + head.len();
    }
    None
}

/// The source with the proposal's line put in, or None if this file has no
/// place for it.
fn insert(src: &str, p: &Proposal) -> Option<String> {
    if let Some((what, was)) = &p.was {
        return crate::tune::replaced(src, what, &p.task, was, &p.line);
    }
    let (head, anchor_criterion) = match &p.rubric {
        Some(r) => (format!("rubric {r}"), true),
        None => (format!("task {}", p.task), false),
    };
    let at = find_decl(src, &head)?;
    let open = at + src[at..].find('{')?;
    let close = closing(src, open)?;
    let body = &src[open + 1..close];
    let line_of = |i: usize| src[..i].rfind('\n').map(|n| n + 1).unwrap_or(0);
    let indent_of = |from: usize| -> String {
        src[from..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect()
    };
    let at_idx;
    let indent;
    if anchor_criterion {
        // Before the closing brace, in the indentation of the last criterion.
        let last_line = body.trim_end().rsplit('\n').next().unwrap_or("");
        indent = last_line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect::<String>();
        let ls = line_of(close);
        at_idx = if src[ls..close].trim().is_empty() {
            ls
        } else {
            close
        };
    } else {
        // Before the first `ensure` of the task: a check the runtime computes
        // is asked before one that costs a model turn.
        let mut found = None;
        let mut off = open + 1;
        for l in body.split_inclusive('\n') {
            if l.trim_start().starts_with("ensure ") {
                found = Some(off);
                break;
            }
            off += l.len();
        }
        match found {
            Some(i) => {
                indent = indent_of(i);
                at_idx = i;
            }
            None => {
                let ls = line_of(close);
                indent = format!("{}  ", indent_of(ls));
                at_idx = if src[ls..close].trim().is_empty() {
                    ls
                } else {
                    close
                };
            }
        }
    }
    let mut out = String::with_capacity(src.len() + p.line.len() + 8);
    out.push_str(&src[..at_idx]);
    if at_idx == close {
        out.push('\n');
    }
    out.push_str(&indent);
    out.push_str(&p.line);
    out.push('\n');
    out.push_str(&src[at_idx..]);
    Some(out)
}

/// A proposal as a unified-diff-like patch, for a person to read.
pub fn patch_text(program: &Program, p: &Proposal) -> Result<String, String> {
    let (file, old, new) = patched(program, p)?;
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let at = (0..a.len()).find(|i| a.get(*i) != b.get(*i)).unwrap_or(0);
    let name = Path::new(&file)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or(file.clone());
    let mut s = format!(
        "--- {name}\n+++ {name} (proposal {})\n@@ line {} @@\n",
        p.id,
        at + 1
    );
    // The lines both end with: what stands between them and `at` changed.
    let most = a.len().min(b.len()) - at;
    let tail = (0..most)
        .take_while(|i| a[a.len() - 1 - i] == b[b.len() - 1 - i])
        .count();
    for l in &b[at.saturating_sub(2)..at] {
        s.push_str(&format!(" {l}\n"));
    }
    for l in &a[at..a.len() - tail] {
        s.push_str(&format!("-{l}\n"));
    }
    for l in &b[at..b.len() - tail] {
        s.push_str(&format!("+{l}\n"));
    }
    for l in b[b.len() - tail..].iter().take(2) {
        s.push_str(&format!(" {l}\n"));
    }
    Ok(s)
}

/// A proposal as the log holds it.
pub fn proposal(runs: &Path, id: &str) -> Option<Proposal> {
    let log = read_log(runs);
    let e = log
        .iter()
        .find(|e| e["event"] == "proposed" && e["id"] == id)?;
    Some(Proposal {
        id: id.to_string(),
        task: e["task"].as_str().unwrap_or("").to_string(),
        kind: match e["kind"].as_str() {
            Some("ensure") => "ensure",
            Some("wording") => "wording",
            _ => "criterion",
        },
        line: e["line"].as_str().unwrap_or("").to_string(),
        was: match (e["what"].as_str(), e["was"].as_str()) {
            (Some(what), Some(was)) => Some((what.to_string(), was.to_string())),
            _ => None,
        },
        rubric: e["rubric"].as_str().map(String::from),
        because: e["because"].as_str().unwrap_or("").to_string(),
        count: e["count"].as_u64().unwrap_or(0) as usize,
        runs: e["runs"].as_u64().unwrap_or(0) as usize,
        evidence: vec![],
    })
}

/// Edits the program with an approved proposal and keeps the result as a
/// version of its own. Answers the old and the new plan.
pub fn apply(program: &Program, runs: &Path, id: &str) -> Result<(String, String, String), String> {
    let log = read_log(runs);
    match status_of(&log, id) {
        "approved" => {}
        "new" => return Err(format!("no proposal `{id}` (leash learn <program> list)")),
        other => return Err(format!("proposal {id} is {other}: only an approved one is applied (leash learn <program> approve {id})")),
    }
    let p = proposal(runs, id).ok_or_else(|| format!("no proposal `{id}`"))?;
    let (file, _, new) = patched(program, &p)?;
    crate::durable::rewrite(Path::new(&file), new.as_bytes())
        .map_err(|e| format!("{file}: {e}"))?;
    let reloaded = Program::load(&program.root.to_string_lossy()).map_err(|e| e.join("; "))?;
    // The new version is kept beside the journals, so that runs begun on it
    // finish on it.
    let probe = runs.join("learn.keep.jsonl");
    let kept = crate::versions::keep(&reloaded, &probe.to_string_lossy());
    let _ = std::fs::remove_file(&probe);
    kept?;
    append(
        runs,
        json!({"event": "applied", "id": id, "file": file, "from": program.plan, "to": reloaded.plan, "at": now_ms()}),
    )?;
    Ok((file, program.plan.clone(), reloaded.plan))
}

/// Asks an agent of the program to word a criterion. The question and the
/// answer go on the log: a model is called, and it is on record. The judge
/// is asked yes or no whether the draft states the reason, and says why when
/// it does not: that sentence is the criterion.
pub fn phrase(
    host: &mut dyn crate::host::Host,
    program: &Program,
    runs: &Path,
    report: &mut Report,
    agent: &str,
) -> Result<usize, String> {
    let decl = program
        .file
        .agent(agent)
        .ok_or_else(|| format!("`--judge {agent}`: the program has no agent of that name"))?
        .clone();
    let mut n = 0;
    for (g, p) in report.groups.iter_mut() {
        let Some(p) = p else { continue };
        if p.kind != "criterion" {
            continue;
        }
        let draft = p.line.clone();
        let q = format!(
            "A shop keeps getting this result refused for the same reason: \"{}\". Is this a fair, short criterion for it: {draft}? If not, say in one sentence the criterion should be, starting with a verb.",
            g.reason
        );
        let evidence = g.refused.first().cloned().unwrap_or_default();
        let said = host.judge_why(&decl, &g.task, &q, &Value::String(evidence));
        let (verdict, why) = match said {
            Some((v, w)) => (Some(v), w),
            None => (None, String::new()),
        };
        let mut phrased = None;
        if verdict == Some(false) && !why.trim().is_empty() {
            let text = criterion_text(&why);
            if !text.is_empty() {
                let line = match &p.rubric {
                    Some(_) => format!("should \"{text}\""),
                    None => format!("ensure judge \"the result {text}\""),
                };
                phrased = Some(line);
            }
        }
        append(
            runs,
            json!({"event": "phrased", "id": p.id, "agent": agent, "question": q, "verdict": verdict, "why": why,
                "line": phrased, "at": now_ms()}),
        )?;
        if let Some(line) = phrased {
            p.line = line;
            p.id = id_of(&p.task, &p.line);
            n += 1;
        }
    }
    Ok(n)
}
