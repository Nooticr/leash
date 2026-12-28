//! `trial shorter_letters { agent: writer  tries: shorter 20%  by: customer }`:
//! a share of the real runs have another agent in the place of one, and what
//! each gave is compared.
//!
//! Which agent a run has is settled as it begins, by a hash of the trial's
//! name and of what `by:` reads of the run's inputs (the run's own id, unsaid),
//! and written on its first line: a run played again, resumed or audited has
//! the one it began with. The agent keeps its name whichever does its work: a
//! policy, a limit, an approval or a test that names it holds for both. What a
//! variant could do that the agent may not is refused before anything runs:
//! the whole program is checked once more with each variant in its place
//! (`verified`).
//!
//! `report` reads the journals, calls no model and changes nothing.

use crate::ast::{AgentDecl, Expr, File, Trial, Type};
use crate::Program;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Which agent each trial gives a run that begins.
#[derive(Debug, Clone)]
pub enum Take {
    /// Drawn, each with its share: a real run.
    Drawn,
    /// As said here, by trial, and the program's own agent for the others:
    /// a test, an eval, a run started by hand with `--trial`.
    Said(BTreeMap<String, String>),
}

impl Default for Take {
    fn default() -> Self {
        Take::Said(BTreeMap::new())
    }
}

impl Take {
    /// `--trial name=agent`, or several with commas between them.
    pub fn read(file: &File, said: &str) -> Result<Take, String> {
        let mut all = BTreeMap::new();
        for one in said.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (name, agent) = one.split_once('=').ok_or_else(|| {
                format!("--trial says which agent a trial takes, `--trial name=agent`, not `{one}`")
            })?;
            let (name, agent) = (name.trim(), agent.trim());
            takes(file, name, agent).map_err(|m| format!("--trial: {m}"))?;
            all.insert(name.to_string(), agent.to_string());
        }
        Ok(Take::Said(all))
    }
}

/// Whether this trial is one of the program's, and this agent one of its.
pub fn takes(file: &File, name: &str, agent: &str) -> Result<(), String> {
    let Some(t) = file.trials.iter().find(|t| t.name == name) else {
        return Err(format!(
            "there is no trial `{name}`{}",
            crate::check::near(name, file.trials.iter().map(|t| t.name.as_str()))
        ));
    };
    if t.agent != agent && !t.tries.iter().any(|(a, _)| a == agent) {
        return Err(format!(
            "trial `{name}` takes {}, not `{agent}`",
            t.agents()
                .map(|a| format!("`{a}`"))
                .collect::<Vec<_>>()
                .join(" or ")
        ));
    }
    Ok(())
}

impl Trial {
    /// The agent it is about, then those tried in its place.
    pub fn agents(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.agent.as_str()).chain(self.tries.iter().map(|(a, _)| a.as_str()))
    }

    /// The share of the runs that keep the agent itself, in percent.
    pub fn rest(&self) -> f64 {
        100.0 - self.tries.iter().map(|(_, s)| s).sum::<f64>()
    }

    /// Whose turn it is, for what the run is told apart by. The first
    /// variant has the beginning of the scale, the next what follows: a
    /// share made larger keeps those it had.
    pub fn draw(&self, key: &str) -> &str {
        let h = Sha256::digest(format!("leash-trial\n{}\n{key}", self.name).as_bytes());
        let n = u64::from_be_bytes(h[..8].try_into().expect("eight bytes"));
        let at = n as f64 / 18446744073709551616.0 * 100.0;
        let mut upto = 0.0;
        for (agent, share) in &self.tries {
            upto += share;
            if at < upto {
                return agent;
            }
        }
        &self.agent
    }

    /// What its agents say, in short: results of other words are not
    /// compared with those of these.
    pub fn print(&self, file: &File) -> String {
        let of = |a: &AgentDecl| {
            let voice: Vec<&str> = a.house.persona.iter().map(|p| p.src.as_str()).collect();
            let mut all = json!([
                a.name,
                crate::reuse::print_of(a),
                format!("{:?}", a.system_parts),
                a.max_turns,
                voice
            ]);
            // What it brings, where it brings any: a trial begun before
            // agents did reads as it was.
            if !a.tools.is_empty() || !a.knows.is_empty() {
                let knows = a.knows.iter().map(|k| format!("{} {}", k.source, k.top));
                all.as_array_mut().into_iter().for_each(|x| {
                    x.push(json!([a.tools, knows.clone().collect::<Vec<_>>()]));
                });
            }
            for (what, c) in crate::condense::of(a) {
                all.as_array_mut().into_iter().for_each(|x| {
                    x.push(c.print(what));
                });
            }
            all
        };
        let all: Vec<Value> = self
            .agents()
            .filter_map(|n| file.agents.iter().find(|a| a.name == n))
            .map(of)
            .collect();
        short(&json!(all).to_string())
    }
}

fn short(s: &str) -> String {
    let h = Sha256::digest(s.as_bytes());
    h[..6].iter().map(|b| format!("{b:02x}")).collect()
}

/// What a run's first line says of the program's trials. `read` works out
/// what `by:` names among the run's inputs; `kept` are the agents its tenant
/// chose a model for, which no trial changes.
pub fn settled(
    file: &File,
    take: &Take,
    run: &str,
    kept: &Value,
    mut read: impl FnMut(&Expr) -> Option<Value>,
) -> Map<String, Value> {
    let mut out = Map::new();
    for t in &file.trials {
        match take {
            Take::Said(all) => {
                if let Some(agent) = all.get(&t.name) {
                    out.insert(t.name.clone(), json!({"agent": agent, "said": true}));
                }
            }
            Take::Drawn => {
                if kept[&t.agent].is_object() {
                    continue;
                }
                let by =
                    t.by.as_ref()
                        .and_then(&mut read)
                        .filter(|v| !v.is_null())
                        .map(|v| crate::expr::text(&v))
                        .filter(|s| !s.is_empty());
                let key = by.as_deref().unwrap_or(run);
                let mut one = json!({"agent": t.draw(key), "print": t.print(file)});
                if by.is_some() {
                    one["by"] = json!(short(key));
                }
                out.insert(t.name.clone(), one);
            }
        }
    }
    out
}

/// The agent that does the work of this one in a run, as its first line
/// says. One that is not in the program any more has left its place.
pub fn stands_in<'f>(file: &'f File, agent: &'f AgentDecl, trials: &Value) -> &'f AgentDecl {
    file.trials
        .iter()
        .filter(|t| t.agent == agent.name)
        .find_map(|t| {
            let took = trials[&t.name]["agent"].as_str()?;
            file.agents.iter().find(|a| a.name == took)
        })
        .unwrap_or(agent)
}

/// The variant under the name of the agent whose place it takes.
fn under(variant: &AgentDecl, agent: &AgentDecl) -> AgentDecl {
    let mut a = variant.clone();
    a.name = agent.name.clone();
    // A policy for the agent this one starts from is found by its base.
    a.base = agent.base.clone();
    a
}

/// The same, once its inputs are settled.
pub(crate) fn renamed(mut variant: AgentDecl, agent: &AgentDecl) -> AgentDecl {
    variant.name = agent.name.clone();
    variant.base = agent.base.clone();
    variant
}

/// What is wrong with the trials of a program, before anything is played.
pub fn check(f: &File) -> Vec<String> {
    let mut errs = vec![];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    // Each agent a trial is about, or tries, and the trial.
    let mut taken: BTreeMap<&str, &str> = BTreeMap::new();
    for t in &f.trials {
        let mut say = |m: String| errs.push(format!("line {}: trial `{}`: {m}", t.line, t.name));
        if !seen.insert(&t.name) {
            say("is declared twice".into());
            continue;
        }
        let find = |n: &str| f.agents.iter().find(|a| a.name == n);
        let near = |n: &str| crate::check::near(n, f.agents.iter().map(|a| a.name.as_str()));
        let mut whole = true;
        for (i, name) in t.agents().enumerate() {
            if find(name).is_none() {
                whole = false;
                say(format!("there is no agent `{name}`{}", near(name)));
            } else if t.agents().take(i).any(|n| n == name) {
                whole = false;
                say(if name == t.agent {
                    format!("tries `{name}` in its own place")
                } else {
                    format!("tries `{name}` twice")
                });
            } else if let Some(other) = taken.get(name) {
                say(format!(
                    "`{name}` is in the trial `{other}` too: what one gives would be put down to the other. End one before the next begins"
                ));
            }
        }
        for name in t.agents() {
            taken.entry(name).or_insert(&t.name);
        }
        if t.rest() <= 0.0 {
            say(format!(
                "leaves `{}` no run to be compared with: its variants have {}% of them",
                t.agent,
                figure(100.0 - t.rest())
            ));
        }
        if whole {
            let agent = find(&t.agent).expect("found");
            for (name, _) in &t.tries {
                let v = find(name).expect("found");
                let takes = |a: &AgentDecl| -> Vec<(String, String)> {
                    a.params
                        .iter()
                        .map(|p| (p.name.clone(), format!("{:?}", p.ty)))
                        .collect()
                };
                if takes(agent) != takes(v) {
                    say(format!(
                        "`{name}` is given other inputs than `{}` (`{}`, `{}`): it cannot take its place",
                        t.agent,
                        v.signature(),
                        agent.signature()
                    ));
                }
                if f.agent_policies.iter().any(|p| &p.agent == name) {
                    say(format!(
                        "`policy for {name}` holds for nothing it does in the place of `{}`, whose policy it is held to: write what both may not do in `policy for {}`",
                        t.agent, t.agent
                    ));
                }
                // These are written into the tasks when the program is read:
                // they are the same whichever agent does them.
                let rules = |a: &AgentDecl| -> BTreeSet<String> {
                    let h = &a.house;
                    h.checks
                        .iter()
                        .map(|c| c.ensure.src().to_string())
                        .chain(h.fixes.iter().map(|x| x.src.clone()))
                        .chain(h.disclose.iter().map(|d| format!("{d:?}")))
                        .collect()
                };
                if rules(agent) != rules(v) {
                    say(format!(
                        "`{name}` holds its tasks to other rules than `{}` (`ensure`, `forbid`, `fix`, `disclose`, `rules`): the tasks are checked the same whichever does them. Write it `agent {name} from {} {{ ... }}`, and the rules in the task",
                        t.agent, t.agent
                    ));
                }
            }
        }
        if let Some(by) = &t.by {
            if let Err(m) = told_apart(f, by) {
                say(m);
            }
        }
    }
    errs
}

/// `by: customer.id` reads an input of a workflow that can be started.
fn told_apart(f: &File, by: &Expr) -> Result<(), String> {
    let mut path = vec![];
    let mut at = by;
    let root = loop {
        match at {
            Expr::Field(of, name) => {
                path.push(name.as_str());
                at = of;
            }
            Expr::Var(n) => break n,
            _ => {
                return Err("`by:` names an input of the runs, or a field of one (`by: customer`, `by: order.customer`)".into())
            }
        }
    };
    path.reverse();
    let started = f.workflows.iter().filter(|w| w.not_startable().is_none());
    let inputs: Vec<(&str, &Type)> = started
        .flat_map(|w| w.params.iter().map(|p| (p.name.as_str(), &p.ty)))
        .collect();
    let mut found = false;
    for (_, ty) in inputs.iter().filter(|(n, _)| n == root) {
        found = true;
        let mut ty = (*ty).clone();
        for field in &path {
            while let Type::Optional(inner) = ty {
                ty = *inner;
            }
            let Type::Named(name) = &ty else {
                return Err(format!(
                    "`by:` reads `{field}` of `{root}`, which has no fields"
                ));
            };
            let decl = f.types.iter().find(|t| &t.name == name);
            let next = decl.and_then(|d| d.fields.iter().find(|x| x.0 == *field));
            match next {
                Some(x) => ty = x.1.clone(),
                None => {
                    return Err(format!(
                        "`by:` reads `{field}` of `{root}`, and `{name}` has none{}",
                        crate::check::near(
                            field,
                            decl.iter()
                                .flat_map(|d| d.fields.iter().map(|x| x.0.as_str()))
                        )
                    ))
                }
            }
        }
    }
    if !found {
        return Err(format!(
            "`by:` names `{root}`, and no workflow that can be started has an input of that name{}",
            crate::check::near(root, inputs.iter().map(|(n, _)| *n))
        ));
    }
    Ok(())
}

/// The program with each variant in the place of its agent, checked as it
/// would be if it were written so.
pub fn verified(before: &File, verify: impl Fn(&mut File) -> Vec<String>) -> Vec<String> {
    let mut errs: Vec<String> = vec![];
    for t in &before.trials {
        let Some(at) = before.agents.iter().position(|a| a.name == t.agent) else {
            continue;
        };
        for (name, _) in &t.tries {
            let Some(v) = before.agents.iter().find(|a| &a.name == name) else {
                continue;
            };
            let mut with = before.clone();
            with.agents[at] = under(v, &before.agents[at]);
            for e in verify(&mut with) {
                let how = format!(
                    "trial `{}`, with `{name}` in the place of `{}`: ",
                    t.name, t.agent
                );
                // The line first, which says the file too.
                let e = match e.strip_prefix("line ").and_then(|r| r.split_once(": ")) {
                    Some((n, rest)) => format!("line {n}: {how}{rest}"),
                    None => format!("line {}: {how}{e}", t.line),
                };
                if !errs.contains(&e) {
                    errs.push(e);
                }
            }
        }
    }
    errs
}

// ---- what each gave ----

/// Of so many runs, so many that did; by subject when `by:` says one.
#[derive(Debug, Default, Clone)]
struct Share {
    of: BTreeMap<String, (u64, u64)>,
}

impl Share {
    fn add(&mut self, subject: &str, held: bool) {
        let s = self.of.entry(subject.to_string()).or_default();
        s.0 += held as u64;
        s.1 += 1;
    }
    fn held(&self) -> (u64, u64) {
        self.of.values().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }
    /// The rate and its variance, one run that held and one that did not
    /// added (Agresti and Caffo), so that a few runs are never sure. The runs
    /// of one subject are alike: they are counted together, not each as if it
    /// said something new.
    fn rate(&self) -> (f64, f64) {
        let mut all: Vec<(f64, f64)> = self
            .of
            .values()
            .map(|(x, n)| (*x as f64, *n as f64))
            .collect();
        all.extend([(1.0, 1.0), (0.0, 1.0)]);
        let n: f64 = all.iter().map(|a| a.1).sum();
        let p = all.iter().map(|a| a.0).sum::<f64>() / n;
        let v = all.iter().map(|(x, m)| (x - p * m).powi(2)).sum::<f64>() / (n * n);
        (p, v)
    }
}

/// Fewer subjects than this say nothing of the others.
const SUBJECTS: usize = 10;

/// What is known of the difference between two shares, in points: the
/// difference seen, and between what and what it lies, 19 times in 20.
fn difference(base: &Share, other: &Share, by_subject: bool) -> Value {
    let ((x, n), (y, m)) = (base.held(), other.held());
    if n == 0 || m == 0 {
        return json!({"says": "no run to compare"});
    }
    let seen = (y as f64 / m as f64 - x as f64 / n as f64) * 100.0;
    if by_subject && (base.of.len() < SUBJECTS || other.of.len() < SUBJECTS) {
        return json!({"points": tenth(seen), "says": "too few subjects to tell"});
    }
    let ((p, v), (q, w)) = (base.rate(), other.rate());
    let wide = 1.96 * (v + w).sqrt();
    let (low, high) = ((q - p - wide) * 100.0, (q - p + wide) * 100.0);
    let says = if low > 0.0 {
        "higher"
    } else if high < 0.0 {
        "lower"
    } else {
        "may be chance"
    };
    json!({"points": tenth(seen), "from": tenth(low.max(-100.0)), "to": tenth(high.min(100.0)), "says": says})
}

fn tenth(n: f64) -> f64 {
    let r = (n * 10.0).round() / 10.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

#[derive(Default)]
struct Arm {
    runs: u64,
    going: u64,
    idle: u64,
    subjects: BTreeSet<String>,
    /// Each thing that is counted, by its name.
    shares: BTreeMap<String, Share>,
    refused: u64,
    turns: u64,
    input: u64,
    output: u64,
    ms: u64,
    money: BTreeMap<String, i64>,
}

const DONE: &str = "ended done";
const FIRST: &str = "right at the first try";
const YES: &str = "nobody said no";

/// The verdicts of the program's `eval live`, by run and by score.
fn verdicts(program: &Program, runs: &Path) -> BTreeMap<String, Vec<(String, bool)>> {
    let mut out: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for ev in &program.file.live_evals {
        for f in crate::steps::files(&crate::scoring::folder(runs, &ev.name)) {
            let events = events_of(&f);
            if !events.iter().any(|e| e["kind"] == "score.done") {
                continue;
            }
            let run = events
                .first()
                .and_then(|e| e["data"]["run"].as_str())
                .unwrap_or("");
            for e in events.iter().filter(|e| e["kind"] == "score.recorded") {
                if let (Some(s), Some(pass)) =
                    (e["data"]["score"].as_str(), e["data"]["pass"].as_bool())
                {
                    out.entry(run.to_string())
                        .or_default()
                        .push((s.to_string(), pass));
                }
            }
        }
    }
    out
}

fn events_of(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e.is_object() && e["kind"].is_string())
        .collect()
}

/// What each agent of each trial gave, over the runs of a folder.
pub fn report(program: &Program, runs: &Path, only: Option<&str>, since: Option<u64>) -> Value {
    let judged = verdicts(program, runs);
    let trials: Vec<&Trial> = program
        .file
        .trials
        .iter()
        .filter(|t| only.is_none_or(|o| o == t.name))
        .collect();
    let mut arms: Vec<BTreeMap<String, Arm>> = trials.iter().map(|_| BTreeMap::new()).collect();
    let mut others = vec![0u64; trials.len()];
    let prints: Vec<String> = trials.iter().map(|t| t.print(&program.file)).collect();
    for f in crate::steps::files(runs) {
        let events = events_of(&f);
        let Some(first) = events.first().filter(|e| e["kind"] == "run.started") else {
            continue;
        };
        if since.is_some_and(|s| first["ts"].as_u64().unwrap_or(0) < s) {
            continue;
        }
        for (i, t) in trials.iter().enumerate() {
            let took = &first["data"]["trials"][&t.name];
            // One said by hand was not drawn: it stands for nobody.
            let (Some(agent), true) = (took["agent"].as_str(), took["said"] != true) else {
                continue;
            };
            if took["print"].as_str() != Some(&prints[i]) || !t.agents().any(|a| a == agent) {
                others[i] += 1;
                continue;
            }
            let id = crate::scoring::run_id(first);
            let arm = arms[i].entry(agent.to_string()).or_default();
            read_run(arm, t, &events, &id, took["by"].as_str(), judged.get(&id));
        }
    }
    let list: Vec<Value> = trials
        .iter()
        .zip(&arms)
        .zip(&others)
        .map(|((t, arms), others)| shown(t, arms, *others))
        .collect();
    json!({ "trials": list })
}

fn read_run(
    arm: &mut Arm,
    t: &Trial,
    events: &[Value],
    id: &str,
    by: Option<&str>,
    judged: Option<&Vec<(String, bool)>>,
) {
    // The tasks the agent began, and what became of each.
    let mut tasks: BTreeMap<&str, (bool, u64)> = BTreeMap::new();
    for e in events.iter().filter(|e| e["kind"] == "task.started") {
        if e["data"]["agent"] == t.agent.as_str()
            && e["data"]["resting"] != true
            && e["data"]["few"] != true
        {
            tasks
                .entry(e["addr"].as_str().unwrap_or(""))
                .or_insert((false, 0));
        }
    }
    if tasks.is_empty() {
        arm.idle += 1;
        return;
    }
    let kind = |k: &str| events.iter().any(|e| e["kind"] == k);
    let (mut asked, mut no) = (false, false);
    for e in events {
        let k = e["kind"].as_str().unwrap_or("");
        match k {
            "ask.done" => asked = true,
            "ask.rejected" => (asked, no) = (true, true),
            _ => {}
        }
        let Some(task) = tasks.get_mut(e["addr"].as_str().unwrap_or("")) else {
            continue;
        };
        match k {
            "task.done" => task.0 = true,
            "task.attempt_failed" => task.1 += 1,
            "agent.turn" => {
                let d = &e["data"];
                arm.turns += u64::from(d["replayed"] != true);
                arm.input += d["input_tokens"].as_u64().unwrap_or(0);
                arm.output += d["output_tokens"].as_u64().unwrap_or(0);
                arm.ms += d["ms"].as_u64().unwrap_or(0);
                if let Some(c) = d["money"]["currency"].as_str() {
                    *arm.money.entry(c.to_string()).or_default() +=
                        d["money"]["micros"].as_i64().unwrap_or(0);
                }
            }
            _ => {}
        }
    }
    arm.runs += 1;
    let subject = by.unwrap_or(id);
    arm.subjects.insert(subject.to_string());
    arm.refused += tasks.values().map(|t| t.1).sum::<u64>();
    let mut add = |what: &str, held: bool| {
        arm.shares
            .entry(what.to_string())
            .or_default()
            .add(subject, held)
    };
    if kind("run.done") || kind("run.failed") {
        add(DONE, kind("run.done"));
        add(
            FIRST,
            tasks.values().all(|(done, refused)| *done && *refused == 0),
        );
        if asked {
            add(YES, !no);
        }
        for (score, pass) in judged.into_iter().flatten() {
            add(&format!("\"{score}\""), *pass);
        }
    } else if !kind("run.cancelled") {
        arm.going += 1;
    }
}

fn shown(t: &Trial, arms: &BTreeMap<String, Arm>, others: u64) -> Value {
    let none = Arm::default();
    let of = |a: &str| arms.get(a).unwrap_or(&none);
    let base = of(&t.agent);
    let mut what: Vec<String> = vec![];
    for name in t.agents() {
        for w in of(name).shares.keys() {
            if !what.contains(w) {
                what.push(w.clone());
            }
        }
    }
    let first = |w: &String| [DONE, FIRST, YES].iter().position(|k| k == w).unwrap_or(3);
    what.sort_by(|a, b| first(a).cmp(&first(b)).then(a.cmp(b)));
    let list: Vec<Value> = t
        .agents()
        .enumerate()
        .map(|(i, name)| {
            let arm = of(name);
            let each = |n: u64| (arm.runs > 0).then(|| n as f64 / arm.runs as f64);
            let share = match i {
                0 => t.rest(),
                _ => t.tries[i - 1].1,
            };
            let mut shares = Map::new();
            for w in &what {
                let (x, n) = arm.shares.get(w).map(Share::held).unwrap_or_default();
                let mut one = json!({"held": x, "of": n,
                    "percent": (n > 0).then(|| tenth(x as f64 / n as f64 * 100.0))});
                if i > 0 {
                    let no = Share::default();
                    one["against"] = difference(
                        base.shares.get(w).unwrap_or(&no),
                        arm.shares.get(w).unwrap_or(&no),
                        t.by.is_some(),
                    );
                }
                shares.insert(w.clone(), one);
            }
            let money: Map<String, Value> = arm
                .money
                .iter()
                .filter(|_| arm.runs > 0)
                .map(|(c, m)| {
                    let each = (*m as f64 / arm.runs as f64).round() as i64;
                    let text = format!("{}.{:06}", each / 1_000_000, each % 1_000_000);
                    (c.clone(), json!(text))
                })
                .collect();
            json!({
                "agent": name, "share": share, "runs": arm.runs, "subjects": arm.subjects.len(),
                "going": arm.going, "idle": arm.idle, "shares": shares,
                "a_run": {
                    "refused": each(arm.refused), "turns": each(arm.turns),
                    "input_tokens": each(arm.input), "output_tokens": each(arm.output),
                    "ms": each(arm.ms), "money": money,
                },
            })
        })
        .collect();
    json!({"trial": t.name, "agent": t.agent, "by": t.by_src, "arms": list, "of_other_words": others})
}

/// A number without the zeros it does not need.
fn figure(n: f64) -> String {
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The report as `leash trial` prints it.
pub fn text(r: &Value) -> String {
    let list = r["trials"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return "no `trial` in this program\n".to_string();
    }
    let mut out = String::new();
    for (i, t) in list.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let arms = t["arms"].as_array().cloned().unwrap_or_default();
        out.push_str(&format!(
            "trial {}: {}\n",
            s(&t["trial"]),
            match t["by"].as_str() {
                Some(by) => format!("one `{by}`, always the same agent"),
                None => "each run draws its agent".to_string(),
            }
        ));
        let mut rows: Vec<Vec<String>> = vec![];
        let mut row = |name: &str, of: &dyn Fn(&Value) -> String| {
            rows.push(
                std::iter::once(name.to_string())
                    .chain(arms.iter().map(of))
                    .collect(),
            );
        };
        row("", &|a| {
            format!(
                "{} {}%",
                s(&a["agent"]),
                figure(a["share"].as_f64().unwrap_or(0.0))
            )
        });
        row("runs", &|a| a["runs"].to_string());
        if t["by"].is_string() {
            row("subjects", &|a| a["subjects"].to_string());
        }
        let what: Vec<String> = arms
            .first()
            .and_then(|a| a["shares"].as_object())
            .into_iter()
            .flat_map(|m| m.keys().cloned())
            .collect();
        let what: Vec<String> = {
            let known = [DONE, FIRST, YES].map(String::from);
            known
                .iter()
                .filter(|k| what.contains(k))
                .cloned()
                .chain(what.iter().filter(|w| !known.contains(w)).cloned())
                .collect()
        };
        for w in &what {
            row(w, &|a| {
                let one = &a["shares"][w];
                match one["percent"].as_f64() {
                    Some(p) => format!("{p:.1}% ({}/{})", one["held"], one["of"]),
                    None => "-".into(),
                }
            });
        }
        let each = |a: &Value, k: &str, d: usize| match a["a_run"][k].as_f64() {
            Some(n) => format!("{n:.d$}"),
            None => "-".into(),
        };
        row("refused, a run", &|a| each(a, "refused", 2));
        if arms.iter().any(|a| {
            a["a_run"]["money"]
                .as_object()
                .is_some_and(|m| !m.is_empty())
        }) {
            row("cost, a run", &|a| {
                let m = a["a_run"]["money"].as_object().cloned().unwrap_or_default();
                if m.is_empty() {
                    return "-".into();
                }
                m.iter()
                    .map(|(c, v)| format!("{} {c}", s(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            });
        }
        row("tokens in / out", &|a| {
            format!(
                "{} / {}",
                each(a, "input_tokens", 0),
                each(a, "output_tokens", 0)
            )
        });
        row("in the model", &|a| match a["a_run"]["ms"].as_f64() {
            Some(n) => format!("{:.1} s", n / 1000.0),
            None => "-".into(),
        });
        let columns = arms.len() + 1;
        let wide: Vec<usize> = (0..columns)
            .map(|c| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0))
            .collect();
        for r in &rows {
            let mut line = String::from(" ");
            for (c, cell) in r.iter().enumerate() {
                let fill = wide[c].saturating_sub(cell.chars().count());
                line.push_str(&format!(" {cell}{} ", " ".repeat(fill)));
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        for a in arms.iter().skip(1) {
            if what.is_empty() {
                continue;
            }
            out.push_str(&format!("{} against {}\n", s(&a["agent"]), s(&t["agent"])));
            for w in &what {
                let d = &a["shares"][w]["against"];
                let signed = |v: &Value| format!("{:+.1}", v.as_f64().unwrap_or(0.0));
                let says = s(&d["says"]);
                out.push_str(&match (d["points"].is_number(), d["from"].is_number()) {
                    (true, true) => format!(
                        "  {w}: {} points, between {} and {}: {}\n",
                        signed(&d["points"]),
                        signed(&d["from"]),
                        signed(&d["to"]),
                        match says.as_str() {
                            "may be chance" => says,
                            _ => format!("{says}, and chance alone would seldom do it"),
                        }
                    ),
                    (true, false) => format!("  {w}: {} points: {says}\n", signed(&d["points"])),
                    _ => format!("  {w}: {says}\n"),
                });
            }
        }
        let sum = |k: &str| arms.iter().filter_map(|a| a[k].as_u64()).sum::<u64>();
        for (n, why) in [
            (sum("going"), "not ended yet, and in no share"),
            (
                sum("idle"),
                "in which the agent had nothing to do, not counted",
            ),
            (
                t["of_other_words"].as_u64().unwrap_or(0),
                "from before these agents were written as they are, not counted",
            ),
        ] {
            if n > 0 {
                out.push_str(&format!("({n} run(s) {why})\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial(tries: &[(&str, f64)]) -> Trial {
        Trial {
            name: "t".into(),
            agent: "a".into(),
            tries: tries.iter().map(|(n, s)| (n.to_string(), *s)).collect(),
            by: None,
            by_src: None,
            line: 1,
        }
    }

    #[test]
    fn each_has_its_share_and_one_made_larger_keeps_those_it_had() {
        let (small, large) = (trial(&[("b", 20.0)]), trial(&[("b", 45.0), ("c", 10.0)]));
        let mut n = BTreeMap::new();
        for i in 0..20_000 {
            let key = format!("customer {i}");
            let took = small.draw(&key);
            assert_eq!(took, small.draw(&key));
            *n.entry(took.to_string()).or_insert(0) += 1;
            let then = large.draw(&key);
            if took == "b" {
                assert_eq!(then, "b");
            }
            *n.entry(format!("then {then}")).or_insert(0) += 1;
        }
        let near = |k: &str, of: f64| {
            let got = n[k] as f64 / 20_000.0;
            assert!((got - of).abs() < 0.015, "{k}: {got} for {of}");
        };
        near("b", 0.20);
        near("a", 0.80);
        near("then b", 0.45);
        near("then c", 0.10);
        near("then a", 0.45);
    }

    fn share(x: u64, n: u64) -> Share {
        let mut s = Share::default();
        for i in 0..n {
            s.add(&i.to_string(), i < x);
        }
        s
    }

    #[test]
    fn a_few_runs_say_nothing_and_many_do() {
        let says = |a: &Share, b: &Share, by| difference(a, b, by)["says"].clone();
        assert_eq!(says(&share(1, 2), &share(2, 2), false), "may be chance");
        assert_eq!(
            says(&share(140, 200), &share(144, 200), false),
            "may be chance"
        );
        assert_eq!(says(&share(140, 200), &share(176, 200), false), "higher");
        assert_eq!(says(&share(176, 200), &share(140, 200), false), "lower");
        assert_eq!(says(&share(0, 0), &share(3, 3), false), "no run to compare");
        // Two hundred runs of three customers are three customers.
        let mut few = Share::default();
        for i in 0..200 {
            few.add(&(i % 3).to_string(), i % 3 == 0);
        }
        assert_eq!(
            says(&few, &share(176, 200), true),
            "too few subjects to tell"
        );
        // And those of twenty say less than two hundred of as many.
        let mut twenty = Share::default();
        for i in 0..200u64 {
            twenty.add(&(i % 20).to_string(), i % 20 < 14);
        }
        assert_eq!(twenty.held(), (140, 200));
        assert_eq!(says(&twenty, &share(170, 200), true), "may be chance");
        assert_eq!(says(&share(140, 200), &share(170, 200), true), "higher");
    }

    /// How often two agents that are the same are said to differ.
    #[test]
    fn two_that_are_the_same_are_seldom_told_apart() {
        let mut seed = 7u64;
        let mut roll = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut wrong = 0;
        for _ in 0..2000 {
            let mut arm = |n: u64| {
                let mut s = Share::default();
                for i in 0..n {
                    s.add(&i.to_string(), roll() < 0.8);
                }
                s
            };
            let (a, b) = (arm(120), arm(40));
            wrong += (difference(&a, &b, false)["says"] != "may be chance") as u32;
        }
        assert!(
            (40..=140).contains(&wrong),
            "{wrong} of 2000, for one in 20"
        );
    }
}
