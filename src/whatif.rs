//! What a policy would have done to runs that already happened.
//!
//! Replay calls nothing: every call a run made, and every answer it was
//! given, is in its journal. So a changed policy can be put to the journals
//! of real runs, and say, call by call, which it would now have refused,
//! asked a person about, let through and told someone of, against what
//! happened. No model is asked and no tool is called: the journals are read,
//! and the program's `approve`, `gate`, `limit` and `rule` lines are weighed
//! as the engine weighs them (`runtime.rs`), in the same order.
//!
//! What it cannot know is said, not guessed: a call whose arguments were
//! not written down (a refusal from before arguments were), a gate that
//! reads what the journal does not hold.

use crate::ast::*;
use crate::expr::{self, Env};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// What became of a call, strictest last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fate {
    Through,
    Notified,
    Asked,
    Refused,
}

impl Fate {
    pub fn word(self) -> &'static str {
        match self {
            Fate::Through => "let through",
            Fate::Notified => "notified",
            Fate::Asked => "asked",
            Fate::Refused => "refused",
        }
    }
}

/// What the policy does, or did, with one call.
#[derive(Debug, Clone)]
pub struct Verdict {
    pub fate: Fate,
    /// What decided it, in words.
    pub why: String,
    /// What could not be told from the journal, if anything.
    pub unknown: Option<String>,
}

impl Verdict {
    fn json(&self) -> Value {
        json!({"fate": self.fate.word(), "why": self.why, "unknown": self.unknown})
    }
}

/// A call a run made, or was refused, as its journal has it.
#[derive(Debug, Clone)]
struct Past {
    /// Place in the journal, from 1.
    event: usize,
    addr: String,
    tool: String,
    args: Option<Value>,
    key: Option<String>,
    then: Verdict,
}

#[derive(Debug, Clone)]
pub struct Call {
    pub event: usize,
    pub addr: String,
    pub tool: String,
    pub args: Option<Value>,
    pub then: Verdict,
    pub now: Verdict,
    /// After the point the policy's run limits would have stopped the run.
    pub reached: bool,
    /// Not a call: a task, and what its `autonomy` did (`tool` is `task
    /// <path>`).
    pub task: bool,
}

impl Call {
    pub fn changed(&self) -> bool {
        self.reached
            && self.now.unknown.is_none()
            && self.then.unknown.is_none()
            && self.then.fate != self.now.fate
    }
}

#[derive(Debug, Clone)]
pub struct RunReport {
    pub path: String,
    pub id: String,
    pub workflow: String,
    pub plan: String,
    pub calls: Vec<Call>,
    /// The tasks it began, and what their `autonomy` did and would do.
    pub tasks: Vec<Call>,
    /// Where a limit on the whole run would have stopped it: the place in
    /// the journal of the model turn it would not have taken, and why.
    pub stopped: Option<(usize, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub program: String,
    pub plan: String,
    /// Where the rules' settings were read from.
    pub settings: String,
    pub runs: Vec<RunReport>,
    pub skipped: Vec<(String, String)>,
    /// Lines of the policy this does not replay, and why.
    pub not_replayed: Vec<String>,
}

impl Report {
    pub fn calls(&self) -> impl Iterator<Item = &Call> {
        self.runs.iter().flat_map(|r| r.calls.iter())
    }
    /// The tasks of every run, with their `autonomy` then and now.
    pub fn tasks(&self) -> impl Iterator<Item = &Call> {
        self.runs.iter().flat_map(|r| r.tasks.iter())
    }
    /// What is replayed: the calls, then the tasks.
    fn all(&self) -> impl Iterator<Item = &Call> {
        self.calls().chain(self.tasks())
    }
    pub fn changed(&self) -> usize {
        self.all().filter(|c| c.changed()).count()
    }
    pub fn unknown(&self) -> usize {
        self.all()
            .filter(|c| c.reached && (c.now.unknown.is_some() || c.then.unknown.is_some()))
            .count()
    }
    /// Runs the policy's limits would have stopped.
    pub fn stopped(&self) -> usize {
        self.runs.iter().filter(|r| r.stopped.is_some()).count()
    }

    /// How many calls went from one fate to another, strictest last.
    fn moves(&self) -> Vec<(Fate, Fate, usize)> {
        let mut m: HashMap<(Fate, Fate), usize> = HashMap::new();
        for c in self.all().filter(|c| c.changed()) {
            *m.entry((c.then.fate, c.now.fate)).or_default() += 1;
        }
        let mut v: Vec<_> = m.into_iter().map(|((a, b), n)| (a, b, n)).collect();
        v.sort();
        v
    }

    pub fn json(&self) -> Value {
        let runs: Vec<Value> = self
            .runs
            .iter()
            .map(|r| {
                json!({
                    "run": r.path, "id": r.id, "workflow": r.workflow, "plan": r.plan,
                    "stopped": r.stopped.as_ref().map(|(at, why)| json!({"event": at, "why": why})),
                    "calls": r.calls.iter().map(|c| json!({
                        "event": c.event, "addr": c.addr, "tool": c.tool, "args": c.args,
                        "then": c.then.json(), "now": c.now.json(),
                        "reached": c.reached, "changed": c.changed(),
                    })).collect::<Vec<_>>(),
                    "tasks": r.tasks.iter().map(|c| json!({
                        "event": c.event, "addr": c.addr,
                        "task": c.tool.strip_prefix("task ").unwrap_or(&c.tool),
                        "then": c.then.json(), "now": c.now.json(),
                        "reached": c.reached, "changed": c.changed(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let total = self.all().count();
        let mut doc = json!({
            "program": self.program, "plan": self.plan, "settings": self.settings,
            "summary": {
                "runs": self.runs.len(), "calls": total,
                "unchanged": total - self.changed() - self.unknown(),
                "changed": self.changed(), "could_not_tell": self.unknown(),
                "runs_stopped_by_limits": self.stopped(),
                "moves": self.moves().iter().map(|(a, b, n)| json!({
                    "from": a.word(), "to": b.word(), "calls": n})).collect::<Vec<_>>(),
            },
            "runs": runs,
            "not_replayed": self.not_replayed,
        });
        doc["skipped"] = json!(self
            .skipped
            .iter()
            .map(|(p, why)| json!({"journal": p, "why": why}))
            .collect::<Vec<_>>());
        doc
    }

    /// The report, as `leash policy check` prints it.
    pub fn text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "policy check of {} (plan {}) against {} run(s)\n",
            self.program,
            self.plan.get(..12).unwrap_or(&self.plan),
            self.runs.len()
        ));
        out.push_str(&format!("rules' settings: {}\n", self.settings));
        let line = |what: &str, items: Vec<&Call>| {
            let total = items.len();
            let changed = items.iter().filter(|c| c.changed()).count();
            let unknown = items
                .iter()
                .filter(|c| c.reached && (c.now.unknown.is_some() || c.then.unknown.is_some()))
                .count();
            format!(
                "{total} {what} replayed: {} the same, {changed} changed{}\n",
                total - changed - unknown,
                if unknown > 0 {
                    format!(", {unknown} that the journal cannot settle")
                } else {
                    String::new()
                }
            )
        };
        out.push_str(&line("call(s)", self.calls().collect()));
        // `autonomy`, said only of a program or a journal that has tasks.
        if self.tasks().next().is_some() {
            out.push_str(&line("task(s)", self.tasks().collect()));
        }
        let moves = self.moves();
        if !moves.is_empty() {
            out.push_str("\nwhat happened -> what would happen now\n");
            for (a, b, n) in &moves {
                out.push_str(&format!("  {:<12} -> {:<12} {n}\n", a.word(), b.word()));
            }
        }
        let changed: Vec<(&RunReport, &Call)> = self
            .runs
            .iter()
            .flat_map(|r| r.calls.iter().chain(&r.tasks).map(move |c| (r, c)))
            .filter(|(_, c)| c.changed())
            .collect();
        if !changed.is_empty() {
            out.push_str("\nchanged calls and tasks\n");
            for (r, c) in changed {
                let args = c
                    .args
                    .as_ref()
                    .map(|a| expr::short(a, 70))
                    .unwrap_or_else(|| "(arguments not on record)".to_string());
                let what = if c.task {
                    c.tool.clone()
                } else {
                    format!("{}({args})", c.tool)
                };
                out.push_str(&format!(
                    "  {} #{}  {}  {what}\n    then: {}\n    now:  {}\n",
                    r.path,
                    c.event,
                    c.addr,
                    said(&c.then),
                    said(&c.now)
                ));
            }
        }
        let unknown: Vec<(&RunReport, &Call)> = self
            .runs
            .iter()
            .flat_map(|r| r.calls.iter().chain(&r.tasks).map(move |c| (r, c)))
            .filter(|(_, c)| c.reached && (c.now.unknown.is_some() || c.then.unknown.is_some()))
            .collect();
        if !unknown.is_empty() {
            out.push_str("\nnot settled by the journal\n");
            for (r, c) in unknown {
                out.push_str(&format!(
                    "  {} #{}  {}: {}\n",
                    r.path,
                    c.event,
                    c.tool,
                    c.now
                        .unknown
                        .as_deref()
                        .or(c.then.unknown.as_deref())
                        .unwrap_or("")
                ));
            }
        }
        for r in &self.runs {
            if let Some((at, why)) = &r.stopped {
                let after = r.calls.iter().filter(|c| !c.reached).count();
                out.push_str(&format!(
                    "\n{} would have stopped before the model turn at #{at}: {why}{}\n",
                    r.path,
                    if after > 0 {
                        format!(" ({after} call(s) after it would not have been made)")
                    } else {
                        String::new()
                    }
                ));
            }
        }
        if !self.skipped.is_empty() {
            out.push('\n');
            for (p, why) in &self.skipped {
                out.push_str(&format!("skipped {p}: {why}\n"));
            }
        }
        for n in &self.not_replayed {
            out.push_str(&format!("not replayed: {n}\n"));
        }
        if self.changed() == 0 && self.stopped() == 0 {
            out.push_str("\nno call would be treated differently.\n");
        }
        out
    }
}

fn said(v: &Verdict) -> String {
    format!(
        "{}{}",
        v.fate.word(),
        if v.why.is_empty() {
            String::new()
        } else {
            format!(" ({})", v.why)
        }
    )
}

/// The journals a `--against` names: files, or folders holding them.
pub fn journals(against: &str) -> Vec<std::path::PathBuf> {
    let mut all = vec![];
    for part in against.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let p = std::path::Path::new(part);
        if p.is_dir() {
            let mut found = vec![];
            crate::retention::journals(p, 3, &mut found);
            found.sort();
            all.extend(found);
        } else {
            all.push(p.to_path_buf());
        }
    }
    all
}

/// Where the rules' settings are: the board of the first folder that has one.
pub fn board_of(against: &str) -> Option<std::path::PathBuf> {
    against
        .split(',')
        .map(str::trim)
        .map(|p| std::path::Path::new(p).join("board.json"))
        .find(|b| b.is_file())
}

/// Puts the journals to the program's policy. `stored` is what the owner
/// has set on the rules (`autonomy::stored`), or `{}` for the code alone.
pub fn check(
    file: &File,
    program: &str,
    plan: &str,
    paths: &[std::path::PathBuf],
    stored: &Value,
    settings: &str,
) -> Report {
    let mut report = Report {
        program: program.to_string(),
        plan: plan.to_string(),
        settings: settings.to_string(),
        ..Default::default()
    };
    let mut loaded: Vec<(String, Vec<Value>)> = vec![];
    for path in paths {
        let name = path.to_string_lossy().to_string();
        let Ok(text) = std::fs::read_to_string(path) else {
            report.skipped.push((name, "cannot be read".into()));
            continue;
        };
        let events: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|e| e.is_object() && e["kind"].is_string())
            .collect();
        if events.first().is_none_or(|e| e["kind"] != "run.started") {
            report
                .skipped
                .push((name, "not the journal of a run".into()));
            continue;
        }
        loaded.push((name, events));
    }
    let daily = file
        .policy
        .iter()
        .any(|p| matches!(p, Policy::LimitMoney(_, _, _, true, _)));
    if daily && !loaded.is_empty() {
        report.not_replayed.push(
            "`limit money … per day` is replayed over the runs given, day by day (UTC): what runs \
             outside them spent on those days is not counted"
                .to_string(),
        );
    }
    let runs: Vec<&[Value]> = loaded.iter().map(|(_, e)| e.as_slice()).collect();
    let stops = stops(file, &runs);
    for ((name, events), stop) in loaded.iter().zip(stops) {
        report.runs.push(replay(file, name, events, stored, stop));
    }
    report
}

/// Where the policy's limits on model turns and money would have stopped
/// each run: the place in its journal of the turn it would not have taken,
/// and why. Turns and money per run are counted in each run; `limit money
/// … per day` over every run given, in the order their turns were taken,
/// each day (UTC) on its own. A run stopped spends nothing after it.
fn stops(file: &File, runs: &[&[Value]]) -> Vec<Option<(usize, String)>> {
    let mut turns: Vec<(u64, usize, usize)> = vec![];
    for (r, events) in runs.iter().enumerate() {
        for (i, e) in events.iter().enumerate() {
            if e["kind"] == "agent.turn" && e["data"]["replayed"] != true {
                turns.push((e["ts"].as_u64().unwrap_or(0), r, i));
            }
        }
    }
    // The same moment keeps each journal's own order.
    turns.sort();
    let mut out: Vec<Option<(usize, String)>> = vec![None; runs.len()];
    let mut taken = vec![0i64; runs.len()];
    let mut spent: Vec<HashMap<String, i64>> = vec![HashMap::new(); runs.len()];
    let mut daily: HashMap<(String, i64), i64> = HashMap::new();
    for (ts, r, i) in turns {
        if out[r].is_some() {
            continue;
        }
        let day = (ts / 86_400_000) as i64;
        let mut stop: Option<String> = None;
        for p in &file.policy {
            stop = match p {
                Policy::LimitTurns(most, _) if taken[r] >= *most => {
                    Some(format!("the policy allows {most} model turn(s) per run"))
                }
                Policy::LimitMoney(most, cur, text, false, _)
                    if spent[r].get(cur).copied().unwrap_or(0) >= *most =>
                {
                    Some(format!("the policy allows {text} {cur} per run"))
                }
                Policy::LimitMoney(most, cur, text, true, _)
                    if daily.get(&(cur.clone(), day)).copied().unwrap_or(0) >= *most =>
                {
                    Some(format!(
                        "the policy allows {text} {cur} per day, for every run of the program together"
                    ))
                }
                _ => None,
            };
            if stop.is_some() {
                break;
            }
        }
        if let Some(why) = stop {
            out[r] = Some((i + 1, why));
            continue;
        }
        taken[r] += 1;
        let e = &runs[r][i];
        if let Some(c) = e["data"]["money"]["currency"].as_str() {
            let m = e["data"]["money"]["micros"].as_i64().unwrap_or(0);
            *spent[r].entry(c.to_string()).or_default() += m;
            *daily.entry((c.to_string(), day)).or_default() += m;
        }
    }
    out
}

/// What a journal says of how a call came out.
fn past_calls(events: &[Value]) -> Vec<Past> {
    // The questions put about calls, and how they were answered.
    let mut asks: Vec<(usize, &Value)> = vec![];
    let mut answers: HashMap<&str, &Value> = HashMap::new();
    let mut rules: HashMap<&str, &Value> = HashMap::new();
    for (i, e) in events.iter().enumerate() {
        match e["kind"].as_str() {
            Some("ask.waiting") if e["data"]["context"]["tool"].is_string() => asks.push((i, e)),
            Some("ask.answered") => {
                if let Some(id) = e["data"]["id"].as_str() {
                    answers.entry(id).or_insert(&e["data"]);
                }
            }
            Some("rule.applied") => {
                if let Some(k) = e["data"]["key"].as_str() {
                    rules.entry(k).or_insert(&e["data"]);
                }
            }
            _ => {}
        }
    }
    let mut used: HashSet<usize> = HashSet::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out: Vec<Past> = vec![];
    for (i, e) in events.iter().enumerate() {
        let d = &e["data"];
        match e["kind"].as_str() {
            Some("tool.called") if d["by"].is_null() => {
                let key = d["key"].as_str().unwrap_or("");
                if !key.is_empty() && !seen.insert(key) {
                    continue;
                }
                let addr = e["addr"].as_str().unwrap_or("");
                let tool = d["tool"].as_str().unwrap_or("");
                // The questions asked about this very call: their ids carry
                // the start of its key.
                let mut said: Vec<String> = vec![];
                let mut asked = false;
                for (j, ask) in &asks {
                    let id = ask["data"]["id"].as_str().unwrap_or("");
                    let Some((a, rest)) = id.split_once('!') else {
                        continue;
                    };
                    let k8 = rest.split('~').next().unwrap_or("");
                    if a == addr && !k8.is_empty() && key.starts_with(k8) {
                        used.insert(*j);
                        asked = true;
                        let roles = list(&ask["data"]["roles"]);
                        said.push(match answers.get(id) {
                            Some(a) if a["answer"] == "approve" => {
                                format!("{roles} approved ({})", a["by"].as_str().unwrap_or(""))
                            }
                            Some(a) => format!("{roles}: {}", a["answer"].as_str().unwrap_or("")),
                            None => format!("{roles} asked"),
                        });
                    }
                }
                let rule = rules.get(key);
                let notified = rule.is_some_and(|r| r["level"] == "notify");
                if let Some(r) = rule {
                    said.push(format!(
                        "rule `{}`: {}",
                        r["rule"].as_str().unwrap_or(""),
                        r["level"].as_str().unwrap_or("")
                    ));
                }
                out.push(Past {
                    event: i + 1,
                    addr: addr.to_string(),
                    tool: tool.to_string(),
                    args: Some(d["args"].clone()),
                    key: (!key.is_empty()).then(|| key.to_string()),
                    then: Verdict {
                        fate: if asked {
                            Fate::Asked
                        } else if notified {
                            Fate::Notified
                        } else {
                            Fate::Through
                        },
                        why: said.join("; "),
                        unknown: None,
                    },
                });
            }
            // Queued for a person's approval: asked, by a run of its own.
            Some("approval.queued") => {
                out.push(Past {
                    event: i + 1,
                    addr: e["addr"].as_str().unwrap_or("").to_string(),
                    tool: d["tool"].as_str().unwrap_or("").to_string(),
                    args: Some(d["args"].clone()),
                    key: d["key"].as_str().map(String::from),
                    then: Verdict {
                        fate: Fate::Asked,
                        why: format!(
                            "{} asked, queued (run {})",
                            d["roles"].as_str().unwrap_or(""),
                            d["child"].as_str().unwrap_or("")
                        ),
                        unknown: None,
                    },
                });
            }
            Some("gate.blocked") if d["tool"].is_string() => {
                out.push(Past {
                    event: i + 1,
                    addr: e["addr"].as_str().unwrap_or("").to_string(),
                    tool: d["tool"].as_str().unwrap_or("").to_string(),
                    args: d.get("args").filter(|a| !a.is_null()).cloned(),
                    key: d["key"].as_str().map(String::from),
                    then: Verdict {
                        fate: Fate::Refused,
                        why: d["require"].as_str().unwrap_or("").to_string(),
                        unknown: None,
                    },
                });
            }
            _ => {}
        }
    }
    // A question a person answered no to, or nobody answered: the call was
    // never made, so no `tool.called` took it up.
    for (j, ask) in &asks {
        if used.contains(j) {
            continue;
        }
        let d = &ask["data"];
        let id = d["id"].as_str().unwrap_or("");
        let roles = list(&d["roles"]);
        let what = match answers.get(id) {
            Some(a) if a["by"] == "timeout" => format!("{roles}: nobody answered in time"),
            Some(a) => format!("{roles}: {}", a["answer"].as_str().unwrap_or("")),
            None => format!("{roles}: still waiting"),
        };
        out.push(Past {
            event: j + 1,
            addr: ask["addr"].as_str().unwrap_or("").to_string(),
            tool: d["context"]["tool"].as_str().unwrap_or("").to_string(),
            args: Some(d["context"]["args"].clone()),
            key: None,
            then: Verdict {
                fate: Fate::Asked,
                why: what,
                unknown: None,
            },
        });
    }
    out.sort_by_key(|p| p.event);
    out
}

fn list(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

/// The values a policy's gates may read, as the run had them: the texts the
/// program imports, the context the run was given, the team's figures when it
/// began and as its own `post`s changed them, what it had kept.
fn globals_of(file: &File, first: &Value) -> HashMap<String, Value> {
    let mut g: HashMap<String, Value> = file
        .texts
        .iter()
        .map(|t| (t.name.clone(), Value::String(t.content.clone())))
        .collect();
    let d = &first["data"];
    for name in &file.context {
        if let Some(v) = d["context"].get(name) {
            g.insert(name.clone(), v.clone());
        }
    }
    for (name, n) in d["notes"].as_object().into_iter().flatten() {
        g.insert(name.clone(), n["value"].clone());
    }
    for (name, v) in d["board"].as_object().into_iter().flatten() {
        g.insert(name.clone(), v.clone());
    }
    g
}

fn replay(
    file: &File,
    path: &str,
    events: &[Value],
    stored: &Value,
    stop: Option<(usize, String)>,
) -> RunReport {
    let first = &events[0];
    let mut report = RunReport {
        path: path.to_string(),
        id: first["data"]["id"].as_str().unwrap_or("").to_string(),
        workflow: first["data"]["workflow"].as_str().unwrap_or("").to_string(),
        plan: first["plan"].as_str().unwrap_or("").to_string(),
        calls: vec![],
        tasks: vec![],
        stopped: None,
    };
    let past = past_calls(events);
    let mut globals = globals_of(file, first);
    // Each team figure as the run had it at each place.
    let mut figures_at: Vec<(usize, String, Value)> = vec![];
    for (i, e) in events.iter().enumerate() {
        if e["kind"] == "metric.posted" {
            if let Some(name) = e["data"]["metric"].as_str() {
                figures_at.push((i + 1, name.to_string(), e["data"]["now"].clone()));
            }
        }
    }
    report.stopped = stop.clone();
    // What the run's own calls had added up to, under the new policy: a
    // call it would not have made is not counted.
    let mut through: Vec<(String, String, Option<Value>)> = vec![];
    let mut counted: HashSet<String> = HashSet::new();
    let mut figure = 0;
    for p in past {
        while figure < figures_at.len() && figures_at[figure].0 < p.event {
            globals.insert(figures_at[figure].1.clone(), figures_at[figure].2.clone());
            figure += 1;
        }
        let reached = stop.as_ref().is_none_or(|(at, _)| p.event < *at);
        let now = weigh(file, &p, &globals, &through, stored);
        if now.fate != Fate::Refused {
            let key = p.key.clone().unwrap_or_else(|| format!("#{}", p.event));
            if counted.insert(key.clone()) {
                through.push((key, p.tool.clone(), p.args.clone()));
            }
        }
        report.calls.push(Call {
            event: p.event,
            addr: p.addr,
            tool: p.tool,
            args: p.args,
            then: p.then,
            now,
            reached,
            task: false,
        });
    }
    report.tasks = tasks(file, events, &stop);
    report
}

/// Each task the run began, with what its `autonomy` did then (a question
/// before it ran, a word to those who decide once it was done) and what the
/// program's `autonomy` would do now: the task's own, else its workflows',
/// innermost first.
fn tasks(file: &File, events: &[Value], stop: &Option<(usize, String)>) -> Vec<Call> {
    let mut out = vec![];
    let mut seen: HashSet<&str> = HashSet::new();
    for (i, e) in events.iter().enumerate() {
        // A task asked about before it ran, and refused, never started.
        let before = e["kind"] == "ask.waiting"
            && e["data"]["id"]
                .as_str()
                .is_some_and(|id| id.ends_with("#approve"));
        if e["kind"] != "task.started" && !before {
            continue;
        }
        let (Some(addr), Some(path)) = (e["addr"].as_str(), e["path"].as_str()) else {
            continue;
        };
        if !seen.insert(addr) {
            continue;
        }
        let approve = format!("{addr}#approve");
        let asked = events.iter().find(|x| {
            x["kind"] == "ask.waiting" && x["data"]["id"].as_str() == Some(approve.as_str())
        });
        let answered = events.iter().find(|x| {
            x["kind"] == "ask.answered" && x["data"]["id"].as_str() == Some(approve.as_str())
        });
        let notified = events.iter().any(|x| {
            x["kind"] == "notify.sent"
                && x["addr"].as_str() == Some(addr)
                && x["data"]["message"]
                    .as_str()
                    .is_some_and(|m| m.ends_with("\" is done"))
        });
        let then = match asked {
            Some(q) => Verdict {
                fate: Fate::Asked,
                why: format!(
                    "`autonomy: ask`: {} {}",
                    list(&q["data"]["roles"]),
                    answered
                        .and_then(|a| a["data"]["answer"].as_str())
                        .map(|a| format!("answered {a}"))
                        .unwrap_or_else(|| "asked".into())
                ),
                unknown: None,
            },
            None if notified => Verdict {
                fate: Fate::Notified,
                why: "`autonomy: notify`".into(),
                unknown: None,
            },
            None => Verdict {
                fate: Fate::Through,
                why: String::new(),
                unknown: None,
            },
        };
        let now = match autonomy_at(file, path) {
            Some((level, from)) => Verdict {
                fate: match level {
                    Autonomy::Auto => Fate::Through,
                    Autonomy::Notify => Fate::Notified,
                    Autonomy::Ask => Fate::Asked,
                },
                why: match level {
                    Autonomy::Auto => String::new(),
                    l => format!("`autonomy: {}` ({from})", l.name()),
                },
                unknown: None,
            },
            None => Verdict {
                fate: Fate::Through,
                why: String::new(),
                unknown: Some(format!(
                    "the task `{path}` is not in the program as it is now"
                )),
            },
        };
        out.push(Call {
            event: i + 1,
            addr: addr.to_string(),
            tool: format!("task {path}"),
            args: None,
            then,
            now,
            reached: stop.as_ref().is_none_or(|(at, _)| i + 1 < *at),
            task: true,
        });
    }
    out
}

/// The `autonomy` the program gives the task a journal's path names
/// (`main/review/draft[2]`), and where it is said: the task's own, else that
/// of the workflows around it, innermost first. `None`: the path names no
/// task of the program.
fn autonomy_at(file: &File, path: &str) -> Option<(Autonomy, String)> {
    let name = |seg: &str| seg.split('[').next().unwrap_or(seg).to_string();
    let segs: Vec<String> = path.split('/').map(name).collect();
    let (last, middle) = segs.split_last()?;
    let first = file.workflow(middle.first()?)?;
    let mut level = (Autonomy::Auto, String::new());
    let mut take = |b: &Body, of: &str| {
        if let Some(a) = b.autonomy {
            level = (a, format!("workflow `{of}`"));
        }
    };
    take(&first.body, &first.name);
    let mut steps: &[Step] = &first.body.steps;
    for seg in &middle[1..] {
        let w: &Workflow = match find(steps, &|s| matches!(s, Step::Workflow(w) if w.name == *seg))
        {
            Some(Step::Workflow(w)) => w,
            _ => file.workflow(seg)?,
        };
        take(&w.body, &w.name);
        steps = &w.body.steps;
    }
    let Some(Step::Task(t)) = find(steps, &|s| matches!(s, Step::Task(t) if t.name == *last))
    else {
        return None;
    };
    if let Some(a) = t.autonomy {
        level = (a, format!("task `{}`", t.name));
    }
    Some(level)
}

/// The first step that `is` finds among these steps and the blocks they
/// hold, not inside a workflow of their own.
fn find<'f>(steps: &'f [Step], is: &dyn Fn(&Step) -> bool) -> Option<&'f Step> {
    for s in steps {
        if is(s) {
            return Some(s);
        }
        if matches!(s, Step::Workflow(_)) {
            continue;
        }
        for b in s.blocks() {
            if let Some(found) = find(b, is) {
                return Some(found);
            }
        }
    }
    None
}

/// What the policy says of one call, as the engine weighs it: the gates,
/// then the limits on calls, then who must say yes, then the rules.
fn weigh(
    file: &File,
    call: &Past,
    globals: &HashMap<String, Value>,
    through: &[(String, String, Option<Value>)],
    stored: &Value,
) -> Verdict {
    let full = call.tool.as_str();
    let mut unknown: Option<String> = None;
    let refused = |why: String, unknown: Option<String>| Verdict {
        fate: Fate::Refused,
        why,
        unknown,
    };
    // `gate`: a condition, everywhere. It reads the context and the team's
    // figures, as the journal has them.
    for h in &file.policy_gates {
        let Hook::Gate(pattern, cond, src) = h else {
            continue;
        };
        if !tool_matches(pattern, full) {
            continue;
        }
        let env = Env {
            file,
            globals,
            scopes: &[],
            agents: &[],
        };
        match expr::eval(cond, &env, &[], &mut crate::host::NoHost) {
            Ok(Value::Bool(true)) => {}
            Ok(_) => return refused(format!("gate `{src}` does not hold"), unknown),
            Err(e) => {
                unknown.get_or_insert(format!(
                    "the gate `{src}` reads something the journal does not hold ({e})"
                ));
            }
        }
    }
    // `limit`: what the run had made before, under the new policy.
    let others = || {
        through
            .iter()
            .filter(|(k, ..)| Some(k) != call.key.as_ref())
    };
    for rule in &file.policy {
        match rule {
            Policy::LimitTotal(tool, input, most, _, money) if tool == full => {
                use crate::policy_scope::{adds_up, amount};
                let Some(args) = &call.args else {
                    unknown.get_or_insert("the arguments of this call are not on record".into());
                    continue;
                };
                let now = adds_up(&args[input.as_str()], money);
                let so_far: i64 = others()
                    .filter(|(_, t, _)| t == full)
                    .map(|(_, _, a)| a.as_ref().map_or(0, |a| adds_up(&a[input.as_str()], money)))
                    .sum();
                if so_far.saturating_add(now) > *most && (now != 0 || money.is_none()) {
                    return refused(
                        format!(
                            "the policy allows {} in all for `{input}` of {tool} per run: {} is spent, and this call asks {}",
                            amount(*most, money),
                            amount(so_far, money),
                            amount(now, money)
                        ),
                        unknown,
                    );
                }
            }
            Policy::LimitCalls(pattern, most, _) if tool_matches(pattern, full) => {
                let made = others()
                    .filter(|(_, t, _)| tool_matches(pattern, t))
                    .count() as i64;
                if made >= *most {
                    return refused(
                        format!("the policy allows {most} call(s) to {pattern} per run"),
                        unknown,
                    );
                }
            }
            _ => {}
        }
    }
    // `approve`: the first line that speaks of this tool.
    let mut asked: Option<String> = file.policy.iter().find_map(|r| match r {
        Policy::Approve(pattern, role, _, _) if tool_matches(pattern, full) => Some(role.clone()),
        _ => None,
    });
    let queued_line = crate::policy_scope::needs(file, None, full)
        .first()
        .is_some_and(|n| n.queued);
    let mut why: Vec<String> = asked
        .iter()
        .map(|r| {
            if queued_line {
                format!("`approve` asks {r}, queued")
            } else {
                format!("`approve` asks {r}")
            }
        })
        .collect();
    // `rule`: how far an agent may go alone, call by call.
    let mut notified = false;
    if !crate::autonomy::rules_for(file, full).is_empty() {
        match &call.args {
            None => {
                unknown.get_or_insert("the arguments of this call are not on record".into());
            }
            Some(args) => {
                if let Some(d) = crate::autonomy::decide_all(file, full, args, stored) {
                    let said = format!("rule `{}`, arm `{}`", d.rule, d.arm);
                    match d.level {
                        Level::Auto => why.push(format!("{said}: auto")),
                        Level::Notify => {
                            notified = true;
                            why.push(format!("{said}: notify"));
                        }
                        Level::Ask(role) => {
                            asked.get_or_insert(role.clone());
                            let queued = d
                                .arm_at
                                .and_then(|i| {
                                    crate::autonomy::rule(file, &d.rule)
                                        .ok()
                                        .and_then(|r| r.arms.get(i))
                                })
                                .is_some_and(|a| a.queued);
                            why.push(if queued {
                                format!("{said}: ask {role}, queued")
                            } else {
                                format!("{said}: ask {role}")
                            });
                        }
                        Level::Never => {
                            return refused(format!("{said}: never"), unknown);
                        }
                    }
                }
            }
        }
    }
    let fate = if asked.is_some() {
        Fate::Asked
    } else if notified {
        Fate::Notified
    } else {
        Fate::Through
    };
    Verdict {
        fate,
        why: why.join("; "),
        unknown,
    }
}

/// The `{}` stored settings of a board file, as the rules read them.
pub fn settings_of(board: &std::path::Path) -> Value {
    crate::autonomy::stored(&crate::board::FileBoard(board.to_path_buf()))
}

/// A map of rule names to what is set, for tests that give settings inline.
pub fn no_settings() -> Value {
    Value::Object(Map::new())
}
