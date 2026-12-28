//! A run that happened, written as a `test` of its program: `leash test
//! PROGRAM --from run.jsonl`.
//!
//! The journal of a run says what each agent, each tool and each person
//! answered. The run is played once more from those answers (`Tape`), which
//! tells what every step could read where it stood: a line for one item of a
//! loop is told from another's by it. The test is then written, and played as
//! any test is, before it is given to anybody.

use crate::ast::{Ensure, File, Step, TestStep, Type};
use crate::expr;
use crate::journal::Journal;
use crate::real::Real as _;
use crate::testing::step_name;
use crate::Program;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// A test written from a run.
#[derive(Debug)]
pub struct Written {
    pub name: String,
    /// The `test` block, as it goes in the program.
    pub text: String,
    /// The file it was tried in, and is to be written to.
    pub file: String,
    /// What it says otherwise than the run went, or leaves out.
    pub notes: Vec<String>,
    /// Why it does not pass, when it does not: not to be kept as it is.
    pub failures: Vec<String>,
}

/// What an agent did on one attempt.
#[derive(Debug, Clone, PartialEq, Default)]
struct Try {
    /// Its calls, by the name the model is shown, in order.
    calls: Vec<(String, Value)>,
    /// Where in `calls` those of each turn after the first begin.
    turns: Vec<usize>,
    /// How many of its turns it was given back: those of the attempt before
    /// it, whose model could not be had.
    given: usize,
    /// Its answer never came: another way of a race did first, or a word to
    /// stop.
    lost: bool,
    /// What it had written when it was stopped, or stopped by itself.
    so_far: Option<String>,
    says: Says,
}

impl Try {
    /// What it calls on that turn, the first being 0. None once it has called
    /// all it does.
    fn turn(&self, n: usize) -> Option<&[(String, Value)]> {
        let n = n.checked_sub(self.given)?;
        let from = match n {
            0 => 0,
            n => *self.turns.get(n - 1)?,
        };
        let to = self.turns.get(n).copied().unwrap_or(self.calls.len());
        self.calls.get(from..to).filter(|c| !c.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
enum Says {
    #[default]
    Nothing,
    Returns(Value),
    Fails(String),
    /// It gave the task to another agent: to whom, and why.
    Hands(String, String),
    /// Its words, where another agent leads.
    Words(String),
}

/// Yes or no, why, and whether the judge was sure.
type Verdict = (bool, String, bool);

#[derive(Debug, Clone)]
struct Vote {
    task: String,
    judge: Option<String>,
    pass: bool,
    why: String,
    sure: bool,
    used: bool,
}

/// Something that came from outside the run, in the order it came.
#[derive(Debug, Clone)]
enum Outside {
    /// A person answered the question asked at this address, this time.
    Answer {
        addr: String,
        n: u64,
        name: String,
        data: Value,
    },
    Signal {
        name: String,
        value: Value,
        about: crate::inbox::About,
    },
    /// A wait or a question came to the end of its time.
    Time {
        key: String,
        addr: String,
        kind: String,
        data: Value,
    },
    Cancel {
        role: String,
        why: String,
    },
}

/// Where a task was done: its path, and inside a workflow an agent was given
/// as a tool, or that sums up for it, the address too. Such a workflow may be
/// played many times in one task, always at the same path.
fn place(path: &str, addr: &str) -> String {
    match addr.contains(".tool") {
        true => format!("{path}\u{0}{addr}"),
        false => path.to_string(),
    }
}

/// The path of such a place.
fn own_path(place: &str) -> &str {
    place.split('\u{0}').next().unwrap_or(place)
}

/// The answers of a recorded run, given again.
#[derive(Default)]
pub(crate) struct Tape {
    tasks: HashMap<String, Vec<Try>>,
    /// Tasks whose every try was left behind by a race, or was under way when
    /// the run was told to stop.
    lost: HashSet<String>,
    /// What the model of a task had written when it was stopped.
    so_far: HashMap<String, String>,
    /// By the tool's short name and its arguments.
    tools: Vec<(String, Value, Vec<Says>)>,
    /// How many times each was asked for.
    asked: HashMap<String, usize>,
    /// Which of the tools' lines answered, played again.
    answered: HashSet<String>,
    /// The order in which things side by side ended may have told (`ordered`).
    ordered: bool,
    votes: Vec<Vote>,
    /// What became of each signal that a step waited to see sent: the
    /// `events` block, and why it could not.
    sent: Vec<(String, Option<String>)>,
    picks: Vec<(String, String, usize, String, bool)>,
    outside: Vec<Outside>,
    at: usize,
    /// How many times the time was moved for the same happening.
    pushed: usize,
    /// The lines the outside is written with.
    lines: Vec<String>,
    /// Each task that ran, by its path, with what stood there to be read.
    seen: Vec<(String, String, Value)>,
    pub(crate) problems: Vec<String>,
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn short(full: &str) -> &str {
    full.rsplit('.').next().unwrap_or(full)
}

/// The same value whatever order its fields came in, and with nothing said
/// of what is none.
fn canon(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            let sorted: BTreeMap<&String, Value> = o
                .iter()
                .filter(|(_, x)| !x.is_null())
                .map(|(k, x)| (k, canon(x)))
                .collect();
            Value::Object(sorted.into_iter().map(|(k, x)| (k.clone(), x)).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(canon).collect()),
        other => other.clone(),
    }
}

/// Whether a test says what this tool answers; the engine's own answer for
/// themselves, in a test too.
pub(crate) fn said_for(file: &File, name: &str) -> bool {
    if file.offered_workflow(name).is_some() {
        return false;
    }
    !file
        .full_tool(name)
        .is_some_and(|f| f.starts_with("leash."))
        || crate::files::NAMES.contains(&name)
        || crate::builtin::answers_in_test_as_told(name)
        || crate::code::SCRIPTED.contains(&name)
}

impl Tape {
    fn of(file: &File, events: &[Value]) -> Tape {
        let task_of = |place: &str| crate::memory::task_at(file, own_path(place));
        let mut tape = Tape {
            ordered: ordered(events),
            ..Default::default()
        };
        // Of each task by its path: whether its last try is still open.
        let mut open: HashMap<String, bool> = HashMap::new();
        let mut extra: HashMap<String, usize> = HashMap::new();
        let mut done: HashSet<String> = HashSet::new();
        let mut calling: HashMap<(String, String), Value> = HashMap::new();
        let mut asks: HashMap<String, (String, u64, String)> = HashMap::new();
        let mut limits: HashMap<String, String> = HashMap::new();
        let mut held: HashSet<String> = HashSet::new();
        let began = events.first().and_then(|e| e["ts"].as_u64()).unwrap_or(0);
        let started = events.iter().find(|e| e["kind"] == "run.started");
        let own = started.map_or("", |e| text(&e["data"]["id"]));
        let mut voted: HashSet<String> = HashSet::new();
        let mut sampled: HashSet<String> = HashSet::new();
        let mut signals: HashSet<String> = HashSet::new();
        let mut parked: HashSet<String> = HashSet::new();
        let mut slept: Vec<(usize, Outside)> = vec![];
        // The calls of an attempt that is gone through again, once a person
        // said yes to one of them: those it had made are not others.
        let mut again: HashMap<String, Vec<(String, Value)>> = HashMap::new();
        // The steps whose attempt goes on from the turns of the one before.
        let mut went_on: HashSet<String> = HashSet::new();
        let raced = events.iter().any(|e| match text(&e["kind"]) {
            "branch.stopped" => e["data"]["over"] != true,
            kind => matches!(kind, "race.won" | "race.failed" | "block.left"),
        });
        let stopped = events.iter().any(|e| e["kind"] == "run.cancelled");
        for e in events {
            let (kind, addr) = (text(&e["kind"]), text(&e["addr"]).to_string());
            let name = step_name(text(&e["path"])).to_string();
            let path = place(text(&e["path"]), &addr);
            let d = &e["data"];
            // The attempt is the number in its key: `addr|kind|n|ord`.
            let n: usize = text(&e["k"])
                .rsplit('|')
                .nth(1)
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            match kind {
                "agent.turn" if d["judge"] != true => {
                    let best = task_of(&path).is_some_and(|t| t.best.is_some());
                    let tries = tape.tasks.entry(path.clone()).or_default();
                    let more = extra.get(&path).copied().unwrap_or(0);
                    // A turn is of the try under way, or begins the next; an
                    // attempt that asked no model keeps its place.
                    if !best {
                        while tries.len() + 1 < n + more {
                            tries.push(Try::default());
                        }
                    }
                    if !open.get(&path).copied().unwrap_or(false)
                        || (!best && tries.len() < n + more)
                    {
                        tries.push(Try::default());
                        open.insert(path.clone(), true);
                    }
                    let Some(now) = tries.last_mut() else {
                        continue;
                    };
                    if d["replayed"] == true && went_on.contains(&path) {
                        now.given += 1;
                    }
                    let had = now.calls.len();
                    // A `prompt:` is answered in words.
                    let calls = d["reply"]["calls"].as_array();
                    let worded = task_of(&path).is_some_and(|t| t.exact);
                    if worded && calls.is_none_or(|c| c.is_empty()) {
                        now.says = Says::Returns(text(&d["reply"]["text"]).trim().into());
                    }
                    for c in calls.into_iter().flatten() {
                        let called = text(&c["name"]);
                        if called == crate::desks::TOOL {
                            // Said by the event of its own, once it is done.
                        } else if called == "submit" {
                            now.says = Says::Returns(match task_of(&path) {
                                Some(t) => expr::handed_in(&c["args"], &t.out_name, &t.out_type, file),
                                None => c["args"]
                                    .as_object()
                                    .filter(|o| o.len() == 1)
                                    .and_then(|o| o.values().next().cloned())
                                    .unwrap_or_else(|| c["args"].clone()),
                            });
                        } else {
                            let call = (called.to_string(), c["args"].clone());
                            let made = again.entry(path.clone()).or_default();
                            match made.iter().position(|m| *m == call) {
                                Some(i) => {
                                    made.remove(i);
                                }
                                None => now.calls.push(call),
                            }
                        }
                    }
                    if had > 0 && now.calls.len() > had {
                        now.turns.push(had);
                    }
                }
                // Cut short, with something written.
                "turn.dropped" if d["so_far"].is_string() => {
                    let tries = tape.tasks.entry(path.clone()).or_default();
                    if !open.get(&path).copied().unwrap_or(false) || tries.is_empty() {
                        tries.push(Try::default());
                        open.insert(path.clone(), true);
                    }
                    if let Some(now) = tries.last_mut() {
                        now.so_far = d["so_far"].as_str().map(String::from);
                    }
                    tape.so_far.insert(name, text(&d["so_far"]).to_string());
                }
                "task.attempt_resumed" => {
                    let made = tape.tasks.get(&path).and_then(|t| t.last());
                    let made = made.map(|t| t.calls.clone()).unwrap_or_default();
                    again.insert(path, made);
                }
                "output.taken" => {
                    if let Some(now) = tape.tasks.get_mut(&path).and_then(|t| t.last_mut()) {
                        now.says = Says::Returns(d["output"].clone());
                    }
                }
                "task.candidate" => {
                    open.insert(path, false);
                }
                // The agent was not asked: in the test, where no run came
                // before, it is, and says what the earlier one had.
                "task.reused" => {
                    tape.tasks
                        .entry(path.clone())
                        .or_default()
                        .push(Try::default());
                    open.insert(path.clone(), true);
                    let judged = task_of(&path).into_iter().flat_map(|t| &t.ensures);
                    for en in judged {
                        let Ensure::Judge(_, _, by, _) = en else {
                            continue;
                        };
                        let by = by.as_ref();
                        let rubric = by.and_then(|b| file.rubric(b.rubric.as_ref()?));
                        let mut who: Vec<Option<String>> = by
                            .into_iter()
                            .flat_map(|b| &b.agents)
                            .map(|a| Some(a.name.clone()))
                            .collect();
                        if who.is_empty() {
                            who.push(None);
                        }
                        for _ in 0..rubric.map_or(1, |r| r.criteria.len()) {
                            for judge in &who {
                                tape.votes.push(Vote {
                                    task: name.clone(),
                                    judge: judge.clone(),
                                    pass: true,
                                    why: String::new(),
                                    sure: true,
                                    used: false,
                                });
                            }
                        }
                    }
                }
                "should.asked" => {
                    open.insert(path.clone(), false);
                    *extra.entry(path).or_insert(0) += 1;
                }
                "task.attempt_failed" => {
                    // The model itself failed, and not what it handed in or
                    // one of its tools.
                    let model = d["tool"].is_null()
                        && !text(&d["source"]).is_empty()
                        && d["kind"] != "output";
                    let was = open.insert(path.clone(), false).unwrap_or(false);
                    match d["goes_on"].is_string() {
                        true => went_on.insert(path.clone()),
                        false => went_on.remove(&path),
                    };
                    if model {
                        let why = text(&d["reason"]);
                        let why = why
                            .strip_prefix("agent `")
                            .and_then(|w| w.split_once("`: "))
                            .map(|(_, w)| w)
                            .unwrap_or(why);
                        let more = extra.get(&path).copied().unwrap_or(0);
                        let tries = tape.tasks.entry(path).or_default();
                        while tries.len() + 1 < n + more {
                            tries.push(Try::default());
                        }
                        if !was {
                            tries.push(Try::default());
                        }
                        if let Some(now) = tries.last_mut() {
                            now.says = Says::Fails(why.to_string());
                        }
                    }
                }
                // What a person said there is an answer of theirs.
                "task.handed" if crate::desks::by_person(e) => {}
                "task.handed" => {
                    let tries = tape.tasks.entry(path.clone()).or_default();
                    if open.insert(path, false) != Some(true) {
                        tries.push(Try::default());
                    }
                    if let Some(now) = tries.last_mut() {
                        let last = d["said"].as_array().and_then(|s| s.last());
                        now.says = match d["back"] == true {
                            true => Says::Words(last.map_or("", |s| text(&s["text"])).into()),
                            false => Says::Hands(text(&d["to"]).into(), text(&d["why"]).into()),
                        };
                    }
                }
                "task.done" => {
                    let best = task_of(&path).is_some_and(|t| t.best.is_some());
                    if open.insert(path.clone(), false) == Some(true) && !best {
                        if let Some(now) = tape.tasks.get_mut(&path).and_then(|t| t.last_mut()) {
                            now.says = Says::Returns(d["output"].clone());
                        }
                    }
                    done.insert(path);
                }
                "task.failed" => {
                    done.insert(path);
                }
                "task.started" if raced || stopped => {
                    tape.tasks.entry(path).or_default();
                }
                "tool.called" if d["by"].is_null() || d["by"] == "ensure" => {
                    calling.insert((addr, text(&d["tool"]).to_string()), d["args"].clone());
                }
                "tool.returned" if d["by"].is_null() || d["by"] == "ensure" => {
                    let full = text(&d["tool"]);
                    let Some(args) = calling.remove(&(addr, full.to_string())) else {
                        continue;
                    };
                    if !said_for(file, short(full)) {
                        continue;
                    }
                    let says = tape.answered(file, short(full), d);
                    let args = canon(&args);
                    let slot = tape
                        .tools
                        .iter_mut()
                        .find(|(t, a, _)| t == short(full) && *a == args);
                    match slot {
                        Some((_, _, all)) => all.push(says),
                        None => tape.tools.push((short(full).to_string(), args, vec![says])),
                    }
                }
                "signal.sent" | "signal.unsent" => {
                    let to = d["to"].as_array().into_iter().flatten();
                    tape.sent.extend(to.map(|b| (text(b).to_string(), None)));
                    if let Some(why) = d["why"].as_str() {
                        tape.sent
                            .push((text(&d["source"]).to_string(), Some(why.into())));
                    }
                }
                "judge.voted" => {
                    voted.insert(format!("{addr}|{n}|{}", text(&d["ensure"])));
                    // Of a rubric, each criterion was put to the judges.
                    let each = d["criteria"].as_array().into_iter().flatten();
                    let each = each.map(|c| &c["votes"]).chain([&d["votes"]]);
                    for v in each.filter_map(Value::as_array).flatten() {
                        if let Some(pass) = v["verdict"].as_bool() {
                            tape.votes.push(Vote {
                                task: name.clone(),
                                judge: v["judge"].as_str().map(String::from),
                                pass,
                                why: text(&v["why"]).to_string(),
                                sure: v["sure"] != false,
                                used: false,
                            });
                        }
                    }
                }
                "judge.sampled" if d["decision"] != "judged" => {
                    sampled.insert(format!("{addr}|{}", text(&d["ensure"])));
                }
                // The agent that did the task judged it too.
                "ensure.passed" | "ensure.failed"
                    if text(&d["ensure"]).starts_with("judge \"")
                        && !voted.contains(&format!("{addr}|{n}|{}", text(&d["ensure"])))
                        && !sampled.contains(&format!("{addr}|{}", text(&d["ensure"]))) =>
                {
                    tape.votes.push(Vote {
                        task: name,
                        judge: None,
                        pass: kind == "ensure.passed",
                        why: text(&d["why"]).to_string(),
                        sure: true,
                        used: false,
                    });
                }
                "candidate.picked" => {
                    let passed = d["passed"].as_array().cloned().unwrap_or_default();
                    if let Some(at) = passed.iter().position(|k| *k == d["choice"]) {
                        tape.picks.push((
                            name,
                            text(&d["picker"]).to_string(),
                            at + 1,
                            text(&d["why"]).to_string(),
                            false,
                        ));
                    }
                }
                "ask.waiting" => {
                    let n = d["n"].as_u64().unwrap_or(0);
                    if let Some(limit) = d["context"]["timeout_ms"].as_u64() {
                        limits.insert(text(&d["id"]).to_string(), duration(limit));
                    }
                    asks.insert(text(&d["id"]).to_string(), (addr, n, name));
                }
                "ask.answered" => {
                    let id = text(&d["id"]);
                    let (asked, n, name) =
                        asks.get(id).cloned().unwrap_or((addr.clone(), 0, name));
                    // Nobody answered in its time, which is a no.
                    if d["by"] == "timeout" {
                        tape.outside.push(Outside::Time {
                            key: text(&e["k"]).to_string(),
                            addr,
                            kind: kind.to_string(),
                            data: json!({"after": limits.get(id)}),
                        });
                        continue;
                    }
                    let addr = asked;
                    tape.outside.push(Outside::Answer {
                        addr,
                        n,
                        name,
                        data: d.clone(),
                    });
                }
                "signal.received" if signals.insert(text(&d["id"]).to_string()) => {
                    tape.outside.push(Outside::Signal {
                        name: text(&d["signal"]).to_string(),
                        value: d["value"].clone(),
                        about: crate::inbox::About::read(d),
                    });
                }
                "wait.started" if d["parked"] == true => {
                    parked.insert(addr);
                }
                // One slept through goes by at once in a test that says nothing
                // of time, and so it does in one that says nothing else of it.
                "wait.done" if !raced && !parked.contains(&addr) => {
                    if d["why"] != "retry" {
                        let time = Outside::Time {
                            key: text(&e["k"]).to_string(),
                            addr,
                            kind: kind.to_string(),
                            data: d.clone(),
                        };
                        slept.push((tape.outside.len(), time));
                    }
                }
                // A loop that was given more items is over: no time went by.
                "signal.timeout" if d["over"] == true => {}
                // A step of the program did it, and does it again.
                "ask.moved" if d["step"] == true => {}
                "wait.done" | "signal.timeout" | "ask.timeout" | "ask.escalated"
                | "ask.moved"
                | "lock.timeout" | "until.timeout" => {
                    tape.outside.push(Outside::Time {
                        key: text(&e["k"]).to_string(),
                        addr,
                        kind: kind.to_string(),
                        data: d.clone(),
                    });
                }
                "lock.waiting" if !others(e, own).is_empty() => {
                    held.insert(addr);
                }
                // Another run let go of it: so long after this one began.
                "lock.taken" if held.contains(&addr) => {
                    let after = e["ts"].as_u64().unwrap_or(0).saturating_sub(began);
                    tape.outside.push(Outside::Time {
                        key: text(&e["k"]).to_string(),
                        addr,
                        kind: kind.to_string(),
                        data: json!({"after": duration(after)}),
                    });
                }
                "run.cancelled" => {
                    tape.outside.push(Outside::Cancel {
                        role: text(&d["by"]).to_string(),
                        why: text(&d["reason"]).to_string(),
                    });
                }
                "call.queued" | "tool.queued" => tape.problem(format!(
                    "the calls the run queued ({}) are runs of their own: the test does not answer them (`answer queued ...` does)",
                    text(&d["tool"])
                )),
                "memory.recalled" if !d["query"].is_null() => tape.problem(
                    "what the run recalled from a memory by likeness is not in the test".into(),
                ),
                _ => {}
            }
        }
        // Where the test says how time goes by, it says it of every wait.
        if tape.timed() {
            for (at, time) in slept.into_iter().rev() {
                tape.outside.insert(at, time);
            }
        }
        // What a race left behind never answered, nor what was under way
        // when the run was told to stop.
        if raced || stopped {
            let why = match (raced, stopped) {
                (true, true) => "nobody waited for it",
                (true, false) => "another way of the race came first",
                (false, _) => "the run was told to stop first",
            };
            let left: Vec<String> = tape
                .tasks
                .iter()
                .filter(|(p, _)| !done.contains(*p))
                .map(|(p, _)| p.clone())
                .collect();
            for p in left {
                let all = tape.tasks.entry(p.clone()).or_default();
                if all.last().is_none_or(|t| t.says == Says::Nothing) {
                    if all.is_empty() {
                        all.push(Try::default());
                    }
                    if let Some(last) = all.last_mut() {
                        last.lost = true;
                        last.says = Says::Fails(why.into());
                    }
                    tape.lost.insert(step_name(own_path(&p)).to_string());
                }
            }
        }
        tape
    }

    /// Whether something came to the end of its time: the test has a `later`.
    pub(crate) fn timed(&self) -> bool {
        let mut all = self.outside.iter();
        all.any(|o| matches!(o, Outside::Time { .. }))
    }

    fn problem(&mut self, m: String) {
        if !self.problems.contains(&m) {
            self.problems.push(m);
        }
    }

    /// What a `tool.returned` line says the tool answered.
    fn answered(&mut self, file: &File, name: &str, d: &Value) -> Says {
        if d["ok"] != true {
            // What it said itself, when its agent was told less.
            let said = d["contract"].as_str().unwrap_or(text(&d["result"]));
            // The words a kind of failure is read from; the number its
            // server gave goes before them, when they do not say it.
            let status = d["status"].as_u64().map(|s| s as u16);
            return Says::Fails(match status {
                Some(s) if crate::failure::classify(said, &[]).1 != Some(s) => {
                    format!("{s} {said}")
                }
                _ => said.to_string(),
            });
        }
        let whole = ["whole", "answer"].iter().find_map(|k| d[*k].as_str());
        let said = match whole {
            Some(t) => t.to_string(),
            None => {
                let cut = d["result"].as_str().map(String::from);
                let cut = cut.unwrap_or_else(|| d["result"].to_string());
                if cut.chars().count() >= 400 {
                    self.problem(format!(
                        "the journal holds the beginning only of what `{name}` answered"
                    ));
                }
                cut
            }
        };
        // A tool that answers with a record says it as one.
        if let Some(ty) = file.contract(name).and_then(|c| c.output.as_ref()) {
            if *file.under(ty) != Type::Text {
                if let Ok(v) = expr::conform_answer(&Value::String(said.clone()), ty, file) {
                    return Says::Returns(v);
                }
            }
        }
        Says::Returns(Value::String(said))
    }

    /// Which time something is asked for, from 0.
    fn nth(&mut self, key: String) -> usize {
        let n = self.asked.entry(key).or_insert(0);
        *n += 1;
        *n - 1
    }

    /// What the agent of a task did on this try of the recorded run.
    pub(crate) fn turn(
        &mut self,
        req: &crate::host::TurnRequest,
        nth: usize,
    ) -> Result<crate::host::Turn, String> {
        use crate::host::{ToolCall, Turn};
        // (Its key: the run, the address, the attempt, the turn.)
        let at = req.key.rsplit(':').nth(2).unwrap_or_default();
        let at = place(req.path, at);
        if !self.seen.iter().any(|(p, _, _)| *p == at) {
            self.seen
                .push((at.clone(), req.task.to_string(), req.scope.clone()));
        }
        // The candidates of a task are counted over all of its items.
        let Some(tries) = self.tasks.get(&at).filter(|t| !t.is_empty()) else {
            let m = format!(
                "task `{}` did not run there in the recorded run ({})",
                req.task, req.path
            );
            self.problem(m.clone());
            return Err(m);
        };
        let this = &tries[nth.min(tries.len() - 1)];
        if let Some(of) = this.turn(req.turn as usize) {
            let calls = of.iter().enumerate().map(|(i, (name, args))| ToolCall {
                id: crate::testing::call_id(req.turn, i),
                name: name.clone(),
                args: args.clone(),
            });
            return Ok(Turn {
                calls: calls.collect(),
                ..Default::default()
            });
        }
        match &this.says {
            Says::Nothing => Ok(Turn {
                text: String::new(),
                ..Default::default()
            }),
            Says::Hands(to, why) => Ok(Turn {
                calls: vec![ToolCall {
                    id: crate::testing::call_id(req.turn, 0),
                    name: crate::desks::TOOL.into(),
                    args: json!({"to": to, "why": why}),
                }],
                ..Default::default()
            }),
            Says::Words(words) => Ok(Turn {
                text: words.clone(),
                ..Default::default()
            }),
            Says::Fails(why) => {
                if let Some(cut) = &this.so_far {
                    req.wrote(cut);
                }
                Err(why.clone())
            }
            Says::Returns(v) if !req.tools.iter().any(|t| t.name == "submit") => Ok(Turn {
                text: v.as_str().unwrap_or_default().to_string(),
                ..Default::default()
            }),
            Says::Returns(v) => {
                let out = req
                    .tools
                    .iter()
                    .find(|t| t.name == "submit")
                    .and_then(|t| t.schema["required"][0].as_str())
                    .unwrap_or("result");
                Ok(Turn {
                    calls: vec![ToolCall {
                        id: "submit".into(),
                        name: "submit".into(),
                        args: json!({ out: v }),
                    }],
                    ..Default::default()
                })
            }
        }
    }

    pub(crate) fn takes(&self, task: &str) -> u64 {
        match self.lost.contains(task) {
            true => 3_600_000,
            false => 0,
        }
    }

    pub(crate) fn so_far(&self, task: &str) -> Option<String> {
        self.so_far.get(task).cloned()
    }

    pub(crate) fn answers_for(&self, name: &str) -> bool {
        self.tools.iter().any(|(t, _, _)| t == name)
    }

    pub(crate) fn tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let args = canon(args);
        let nth = self.nth(format!("{name}\u{0}{args}"));
        let mine: Vec<&(String, Value, Vec<Says>)> =
            self.tools.iter().filter(|(t, _, _)| t == name).collect();
        // With another branch first, a call may be made with what the
        // recorded run had not come to: the last line of a test answers it.
        let other = match self.ordered {
            true => mine.last(),
            false => mine.first().filter(|_| mine.len() == 1),
        };
        let hit = mine.iter().find(|(_, a, _)| *a == args).or(other);
        if let Some((_, a, _)) = hit {
            self.answered.insert(format!("{name}\u{0}{a}"));
        }
        match hit.map(|(_, _, says)| &says[nth.min(says.len() - 1)]) {
            Some(Says::Returns(v)) => Ok(v.clone()),
            Some(Says::Fails(why)) => Err(why.clone()),
            _ => {
                let m = format!(
                    "the recorded run never called `{name}` with {}",
                    expr::one_line(&args.to_string())
                );
                self.problem(m.clone());
                Err(m)
            }
        }
    }

    pub(crate) fn hands_over(&mut self, block: &str) -> Result<(), String> {
        let nth = self.nth(format!("events\u{0}{block}"));
        let mut all = self.sent.iter().filter(|(b, _)| b == block);
        match all.nth(nth) {
            Some((_, Some(why))) => Err(why.clone()),
            _ => Ok(()),
        }
    }

    pub(crate) fn judge(&mut self, judge: &str, task: &str) -> Option<(bool, String, bool)> {
        let next = self
            .votes
            .iter_mut()
            .find(|v| !v.used && v.task == task && v.judge.as_deref().is_none_or(|j| j == judge))?;
        next.used = true;
        Some((next.pass, next.why.clone(), next.sure))
    }

    pub(crate) fn pick(&mut self, picker: &str, task: &str) -> Option<(usize, String)> {
        let next = self
            .picks
            .iter_mut()
            .find(|(t, by, _, _, used)| !used && t == task && by == picker)?;
        next.4 = true;
        Some((next.2, next.3.clone()))
    }

    /// What came next from outside, as the lines of a test say it, now that
    /// the run played again waits: the answers to the questions open, a
    /// signal, or the time that went by.
    pub(crate) fn next(&mut self, file: &File, journal: &Journal, now: u64) -> Vec<TestStep> {
        let pending = {
            let mut p = journal.pending();
            p.sort_by_key(|a| crate::testing::plan_order(text(&a["addr"])));
            p
        };
        while let Some(next) = self.outside.get(self.at).cloned() {
            match next {
                Outside::Answer { .. } => {
                    // All that is answered before anything else happens: a
                    // test gives them in the order of the plan.
                    let until = self.outside[self.at..]
                        .iter()
                        .position(|o| !matches!(o, Outside::Answer { .. }))
                        .map_or(self.outside.len(), |i| self.at + i);
                    let mut steps = vec![];
                    let mut taken = vec![];
                    for ask in &pending {
                        let hit = (self.at..until).find(|i| {
                            !taken.contains(i)
                                && matches!(&self.outside[*i], Outside::Answer { addr, n, .. }
                                    if *addr == text(&ask["addr"]) && *n == ask["data"]["n"].as_u64().unwrap_or(0))
                        });
                        let Some(i) = hit else { continue };
                        let Outside::Answer { name, data, .. } = &self.outside[i] else {
                            continue;
                        };
                        match answer_line(file, name, data, ask) {
                            Ok((line, step)) => {
                                self.lines.push(line);
                                steps.push(step);
                            }
                            Err(m) => self.problems.push(m),
                        }
                        taken.push(i);
                    }
                    if taken.is_empty() {
                        // Asked of nobody this time: what is after it counts.
                        self.at += 1;
                        continue;
                    }
                    taken.sort_unstable();
                    for i in taken.into_iter().rev() {
                        self.outside.remove(i);
                    }
                    return steps;
                }
                Outside::Signal { name, value, about } => {
                    self.at += 1;
                    let ty = file.signal(&name).map(|s| s.ty.clone());
                    match lit(&value, ty.as_ref(), file, 2) {
                        Ok(v) => self
                            .lines
                            .push(format!("signal {name}({v}){}", about.shown())),
                        Err(m) => self.problem(format!("signal `{name}`: {m}")),
                    }
                    return vec![TestStep::Signal(crate::ast::Emit {
                        signal: name,
                        value: crate::ast::Expr::Lit(value),
                        said: about.again(),
                        sent: None,
                        line: 0,
                        num: 0,
                        def: 0,
                    })];
                }
                Outside::Time {
                    key,
                    addr,
                    kind,
                    data,
                } => {
                    let been = journal.events.iter().any(|e| e["k"] == key.as_str());
                    let due = if been || self.pushed > 2 {
                        None
                    } else {
                        due(journal, &kind, &addr, &data)
                    };
                    let Some(due) = due else {
                        self.at += 1;
                        self.pushed = 0;
                        continue;
                    };
                    self.pushed += 1;
                    let long = duration(due.saturating_sub(now));
                    self.lines.push(format!("later {long}"));
                    return vec![TestStep::Later(long)];
                }
                Outside::Cancel { role, why } => {
                    self.at += 1;
                    self.lines
                        .push(format!("cancel as {role} {}", quoted(&why)));
                    return vec![TestStep::Cancel(role, why)];
                }
            }
        }
        vec![]
    }
}

/// When what the run waits for comes to the end of its time, by the clock
/// it is played with.
fn due(journal: &Journal, kind: &str, addr: &str, data: &Value) -> Option<u64> {
    let last = |what: &str| {
        journal
            .events
            .iter()
            .rev()
            .find(|e| e["kind"] == what && e["addr"] == addr)
    };
    let since = || {
        let ask = last("ask.waiting")?;
        let at = ask["data"]["at"].as_u64().or(ask["ts"].as_u64())?;
        Some(at + expr::duration_ms(text(&data["after"]))? as u64)
    };
    match kind {
        "wait.done" => last("wait.started")?["data"]["until"].as_u64(),
        "signal.timeout" => last("signal.waiting")?["data"]["until"].as_u64(),
        "lock.timeout" => last("lock.waiting")?["data"]["until"].as_u64(),
        "until.timeout" => last("until.waiting")?["data"]["until"].as_u64(),
        "lock.taken" => {
            let began = journal.events.first()?["ts"].as_u64()?;
            Some(began + expr::duration_ms(text(&data["after"]))? as u64)
        }
        _ => since(),
    }
}

/// The other runs a step found holding what it wanted. Another branch of the
/// run `own` is none: it holds and lets go when the run is played again too.
/// In a workspace a run is named after its member (`desk/<run>`).
fn others<'a>(e: &'a Value, own: &str) -> Vec<&'a Value> {
    let its_own = |h: &Value| {
        let run = text(&h["run"]);
        !own.is_empty() && run.rsplit('/').next() == Some(own)
    };
    let by = e["data"]["by"].as_array().into_iter().flatten();
    by.filter(|h| !its_own(h)).collect()
}

/// `48h`, `20m`, `95s`: at least so long, in the largest unit that says it.
pub(crate) fn duration(ms: u64) -> String {
    let s = ms.div_ceil(1000).max(1);
    let m = s.div_ceil(60);
    let h = m.div_ceil(60);
    // To the next minute past ten minutes, to the next hour past two days.
    if s < 600 && !s.is_multiple_of(60) {
        format!("{s}s")
    } else if !m.is_multiple_of(60) && m < 2880 {
        format!("{m}m")
    } else if !h.is_multiple_of(24) {
        format!("{h}h")
    } else {
        format!("{}d", h / 24)
    }
}

/// The other runs this one looked at, stopped or spoke to, each as it found
/// it: `given account("ana") running shows State { ... }`. One it began has
/// the id it went by, and those are in the order they were begun.
fn runs_met(file: &File, events: &[Value], w: &mut Writer) -> Vec<String> {
    let began = events.first().and_then(|e| e["ts"].as_u64()).unwrap_or(0);
    let mut met: Vec<(String, Value, Vec<&Value>)> = vec![];
    for e in events {
        let d = &e["data"];
        // A wait that read how they stood (`wait until !kept.status(id).alive`).
        if matches!(text(&e["kind"]), "until.held" | "until.timeout") {
            for r in d["runs"].as_array().into_iter().flatten() {
                let (workflow, which) = (text(&r["workflow"]), &r["which"]);
                match (met.iter_mut()).find(|(m, x, _)| m == workflow && x == which) {
                    Some((_, _, all)) => all.push(e),
                    None => met.push((workflow.to_string(), which.clone(), vec![e])),
                }
            }
            continue;
        }
        let workflow = text(&d["workflow"]);
        let which = match text(&e["kind"]) {
            "run.looked" | "run.stopped" | "run.spoken" => d["which"].clone(),
            "run.spawned" => {
                let wf = file.workflow(workflow);
                let of = wf.and_then(|w| crate::others::subject(file, w, &d["inputs"]).ok()?);
                // Of nothing, it goes by its id: the next of them that a
                // `spawn` is given.
                of.unwrap_or_else(|| d["child"].clone())
            }
            _ => continue,
        };
        match met
            .iter_mut()
            .find(|(m, x, _)| m == workflow && *x == which)
        {
            Some((_, _, all)) => all.push(e),
            None => met.push((workflow.to_string(), which, vec![e])),
        }
    }
    // One that a `spawn` found alive was there before this run.
    let looked = |all: &[&Value]| {
        (all.iter()).any(|e| e["kind"] != "run.spawned" || e["data"]["lives"] == true)
    };
    let asked: HashSet<String> = met
        .iter()
        .filter(|(_, _, all)| looked(all))
        .map(|(m, _, _)| m.clone())
        .collect();
    let mut out = vec![];
    for (workflow, which, all) in met {
        let Some(wf) = file
            .workflow(&workflow)
            .filter(|_| asked.contains(&workflow))
        else {
            continue;
        };
        let of = match lit(&which, None, file, 2) {
            Ok(v) => format!("{workflow}({v})"),
            Err(m) => {
                w.notes
                    .push(format!("`given {workflow}(...)` is left out: {m}"));
                continue;
            }
        };
        let looks: Vec<(u64, &Value)> = all
            .iter()
            .filter_map(|e| {
                let d = &e["data"];
                let its = |r: &&Value| r["workflow"] == workflow.as_str() && r["which"] == which;
                let stood = match text(&e["kind"]) {
                    "run.looked" => &d["status"],
                    _ => d["runs"].as_array()?.iter().find(its)?,
                };
                Some((e["ts"].as_u64().unwrap_or(0), stood))
            })
            .collect();
        let over = |s: &Value| matches!(text(&s["state"]), "done" | "failed" | "cancelled");
        let last_alive = looks.iter().rev().find(|(_, s)| s["alive"] == true);
        let stopped = all
            .iter()
            .find(|e| e["kind"] == "run.stopped" && e["data"]["heard"] == true)
            .and_then(|e| e["ts"].as_u64());
        // Stopped by this one, it was going on until then.
        let end = looks
            .iter()
            .find(|(at, s)| over(s) && stopped.is_none_or(|t| *at < t));
        let heard = all.iter().any(|e| e["data"]["heard"] == true);
        // The first of something that this run began is not there before it.
        let own = wf.body.one_per.is_some();
        let begun = (all.iter())
            .any(|e| e["kind"] == "run.spawned" && (!own || e["data"]["lives"] == true));
        // One that this run began itself, and only saw going on: so it does
        // in a test that says nothing of it.
        let its_own = own
            && all[0]["kind"] == "run.spawned"
            && all[0]["data"]["lives"] != true
            && end.is_none()
            && !heard
            && looks.iter().all(|(_, s)| {
                matches!(text(&s["state"]), "starting" | "running") && s["shown"].is_null()
            });
        if its_own {
            continue;
        }
        let said = match (end, last_alive) {
            (Some((at, s)), before) => {
                // A wait says that it is over; what it gave is read after.
                let whole =
                    |s: &&&Value| over(s) && !(s["result"].is_null() && s["error"].is_null());
                let s = looks.iter().map(|(_, s)| s).find(whole).unwrap_or(s);
                let mut line = text(&s["state"]).to_string();
                if let Some((t, _)) = before.filter(|(t, _)| t < at) {
                    let half = (t + at) / 2;
                    line.push_str(&format!(" after {}", duration(half.saturating_sub(began))));
                }
                let mut and = |word: &str, v: &Value, ty: Option<&Type>| match lit(v, ty, file, 2) {
                    _ if v.is_null() => {}
                    Ok(v) => line.push_str(&format!(" {word}{v}")),
                    Err(m) => w.notes.push(format!("what `{of}` gave is left out: {m}")),
                };
                and("", &s["error"], None);
                and(
                    "shows ",
                    &s["shown"],
                    wf.body.shows.as_ref().map(|(t, _)| t),
                );
                and("returns ", &s["result"], Some(&wf.out_type));
                line
            }
            (None, Some((_, s))) => {
                let mut line = match text(&s["state"]) {
                    "waiting" => "waiting",
                    _ => "running",
                }
                .to_string();
                let ty = wf.body.shows.as_ref().map(|(t, _)| t);
                match lit(&s["shown"], ty, file, 2) {
                    _ if s["shown"].is_null() => {}
                    Ok(v) => line.push_str(&format!(" shows {v}")),
                    Err(m) => w.notes.push(format!("what `{of}` shows is left out: {m}")),
                }
                line
            }
            (None, None) if heard || begun => "running".to_string(),
            // There was none.
            (None, None) => continue,
        };
        out.push(format!("given {of} {said}"));
    }
    out
}

/// The `answer` line of a question answered in the recorded run.
fn answer_line(
    file: &File,
    name: &str,
    data: &Value,
    ask: &Value,
) -> Result<(String, TestStep), String> {
    let choice = text(&data["answer"]).to_string();
    let first = text(&ask["data"]["roles"][0]);
    let role = text(&data["by"]);
    let who = text(&data["who"]);
    if data["edits"].as_object().is_some_and(|e| !e.is_empty()) {
        return Err(format!(
            "the answer to `{name}` changed the call it let through: the test gives a plain yes"
        ));
    }
    if data["value"]["always"] == true {
        let line = format!("answer {name} with {choice} always");
        return Ok((line, TestStep::Always(name.into(), choice, false, None, 0)));
    }
    if data["value"]["always"] == "run" {
        let when = data["value"]["entry"]["when"].as_str();
        let said = when.map(|w| format!(" when {w}")).unwrap_or_default();
        let line = format!("answer {name} with {choice} always this run{said}");
        let when = when.map(String::from);
        return Ok((line, TestStep::Always(name.into(), choice, true, when, 0)));
    }
    // Who answered, where it is not the first role that may, with no name.
    let by = (!who.is_empty() || !(role == first || role.is_empty())).then(|| crate::ast::By {
        role: Some(role.to_string()),
        who: match who {
            "" => role.to_string(),
            w => w.to_string(),
        },
        refused: None,
        fresh: false,
    });
    let named = match (&by, who) {
        (None, _) => String::new(),
        (_, "") => format!(" as {role}"),
        (_, w) => format!(" as {role} who {}", person(w)),
    };
    let (said, value) = if choice == "provide" {
        let wants = ask["data"]["context"]["wants"].as_str();
        let ty = wants
            .and_then(|w| crate::parser::parse_type(w).ok())
            .or_else(|| {
                let tasks = crate::memory::tasks(file);
                let task = tasks.into_iter().find(|t| t.name == name)?;
                Some(task.out_type.clone())
            });
        let v = lit(&data["value"], ty.as_ref(), file, 2)
            .map_err(|m| format!("the answer to `{name}`: {m}"))?;
        (format!(" {v}"), Some(data["value"].clone()))
    } else if let (true, Some(words)) = (data["answer"] != "reject", data["value"].as_str()) {
        // Whom a person who leads a talk picked, and what they said to them.
        (format!(" {}", quoted(words)), Some(json!(words)))
    } else if let Some(why) = crate::journal::why_not(data) {
        // A no with its reason, which an agent may have heard.
        (format!(" {}", quoted(why)), Some(json!(why)))
    } else {
        (String::new(), None)
    };
    Ok((
        format!("answer {name} with {choice}{said}{named}"),
        TestStep::Answer(
            name.into(),
            choice,
            value.map(crate::ast::Expr::Lit),
            None,
            by,
        ),
    ))
}

fn person(who: &str) -> String {
    match plain_name(who) {
        true => who.to_string(),
        false => quoted(who),
    }
}

fn plain_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A text as the language writes it.
pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// How long a line of a test is let be before a value is laid out over
/// several.
const WIDE: usize = 88;

/// A value as the language writes it, of this type when it is known: over
/// several lines, set in by `indent`, when it is long.
pub(crate) fn lit(
    v: &Value,
    ty: Option<&Type>,
    file: &File,
    indent: usize,
) -> Result<String, String> {
    let list = |open: &str, items: Vec<String>, close: &str| {
        let flat = format!("{open}{}{close}", items.join(", "));
        if items.is_empty() || (flat.chars().count() + indent <= WIDE && !flat.contains('\n')) {
            return flat;
        }
        let (inner, outer) = (" ".repeat(indent + 2), " ".repeat(indent));
        format!(
            "{}\n{inner}{}\n{outer}{}",
            open.trim_end(),
            items.join(&format!(",\n{inner}")),
            close.trim_start()
        )
    };
    let ty = ty.map(|t| file.under(t));
    match (ty, v) {
        (_, Value::Null) => Ok("none".into()),
        (Some(Type::Optional(inner)), v) => lit(v, Some(inner), file, indent),
        (Some(Type::Agent), v) => {
            let (agent, given) = expr::agent_given(v, file)?;
            if given.is_empty() {
                return Ok(agent.name.clone());
            }
            let mut parts = vec![];
            for (k, x) in &given {
                let of = agent.params.iter().find(|p| p.name == *k).map(|p| &p.ty);
                parts.push(format!("{k}: {}", lit(x, of, file, indent + 2)?));
            }
            Ok(list(&format!("{}(", agent.name), parts, ")"))
        }
        (_, Value::Bool(b)) => Ok(b.to_string()),
        (_, Value::Number(_)) => Ok(crate::number::Num::read(v)
            .map(|n| n.to_string())
            .unwrap_or_else(|_| v.to_string())),
        (_, Value::String(s)) => Ok(quoted(s)),
        (Some(Type::Tuple(types)), Value::Array(a)) => {
            let mut parts = vec![];
            for (x, t) in a.iter().zip(types) {
                parts.push(lit(x, Some(t), file, indent + 2)?);
            }
            Ok(list("(", parts, ")"))
        }
        (ty, Value::Array(a)) => {
            let of = match ty {
                Some(Type::List(inner)) => Some(&**inner),
                _ => None,
            };
            let mut parts = vec![];
            for x in a {
                parts.push(lit(x, of, file, indent + 2)?);
            }
            Ok(list("[", parts, "]"))
        }
        (_, Value::Object(o))
            if o.len() == 2 && o.contains_key("money") && crate::money::Money::read(v).is_ok() =>
        {
            crate::money::Money::read(v).map(|m| m.to_string())
        }
        (Some(Type::Map(inner)), Value::Object(o)) => {
            let mut parts = vec![];
            for (k, x) in o {
                parts.push(format!(
                    "{}: {}",
                    quoted(k),
                    lit(x, Some(inner), file, indent + 2)?
                ));
            }
            Ok(list("Map { ", parts, " }"))
        }
        (ty, Value::Object(o)) => {
            let decl = match ty {
                Some(Type::Named(n)) => file.type_decl(n),
                _ => None,
            };
            // One shape of an `enum`: by its name, with what it carries.
            if let Some(shape) = decl.and_then(|d| file.variant_of(d, v)) {
                let mut parts = vec![];
                for (k, t) in &shape.fields {
                    let x = o.get(k).unwrap_or(&Value::Null);
                    parts.push(format!("{k}: {}", lit(x, Some(t), file, indent + 2)?));
                }
                return Ok(match parts.is_empty() {
                    true => shape.name.clone(),
                    false => list(&format!("{}(", shape.name), parts, ")"),
                });
            }
            let own = |k: &String| decl.is_some_and(|d| d.fields.iter().any(|(n, _)| n == k));
            if let Some(k) = o.keys().find(|k| !plain_name(k) && !own(k)) {
                if o.values().all(Value::is_object) || o.values().all(|x| !x.is_object()) {
                    return lit(v, Some(&Type::Map(Box::new(Type::nothing()))), file, indent);
                }
                return Err(format!(
                    "a record with a field {k:?} cannot be written in a program"
                ));
            }
            let mut parts = vec![];
            for (k, x) in o {
                let of = decl.and_then(|d| d.fields.iter().find(|(n, _)| n == k));
                let k = match plain_name(k) {
                    true => k.clone(),
                    false => quoted(k),
                };
                parts.push(format!(
                    "{k}: {}",
                    lit(x, of.map(|(_, t)| t), file, indent + 2)?
                ));
            }
            Ok(list("{ ", parts, " }"))
        }
    }
}

/// The names the loops of a program give their items, which tell one time a
/// step runs from another best.
fn loop_names(file: &File) -> HashSet<String> {
    fn walk(steps: &[Step], out: &mut HashSet<String>) {
        for s in steps {
            if let Step::For(f) = s {
                out.insert(f.var.clone());
            }
            if let Step::Workflow(w) = s {
                walk(&w.body.steps, out);
            }
            for b in s.blocks() {
                walk(b, out);
            }
        }
    }
    let mut out = HashSet::from(["round".to_string()]);
    for w in &file.workflows {
        walk(&w.body.steps, &mut out);
    }
    out
}

/// Of each group, what holds in each of its places and in none of the
/// others', as a condition; `None` when nothing that is read there tells.
fn told_apart(groups: &[Vec<&Value>], loops: &HashSet<String>) -> Option<Vec<String>> {
    fn plain(v: &Value) -> bool {
        match v {
            Value::String(s) => s.chars().count() <= 120 && !s.contains('\n'),
            Value::Number(_) | Value::Bool(_) => true,
            // The arguments of a program, the words of a search.
            Value::Array(items) => {
                let short = |x: &Value| x.as_str().is_some_and(|s| !s.contains('\n'));
                items.iter().all(short) && v.to_string().chars().count() <= 160
            }
            _ => false,
        }
    }
    // What can be asked: a name, or a field of it.
    let mut ways: Vec<(String, Option<String>)> = vec![];
    for scope in groups.iter().flatten() {
        for (name, v) in scope.as_object().into_iter().flatten() {
            if !plain_name(name) {
                continue;
            }
            if plain(v) {
                ways.push((name.clone(), None));
            }
            for (f, x) in v.as_object().into_iter().flatten() {
                if plain(x) && plain_name(f) {
                    ways.push((name.clone(), Some(f.clone())));
                }
            }
        }
    }
    let mut seen = HashSet::new();
    ways.retain(|w| seen.insert(w.clone()));
    let read = |scope: &Value, (name, field): &(String, Option<String>)| -> Option<Value> {
        let v = scope.get(name)?;
        let v = match field {
            Some(f) => v.get(f)?,
            None => v,
        };
        plain(v).then(|| v.clone())
    };
    // Those that say something everywhere, and not the same everywhere.
    ways.retain(|w| {
        let all: Option<Vec<Value>> = groups.iter().flatten().map(|s| read(s, w)).collect();
        all.is_some_and(|a| a.iter().any(|x| *x != a[0]))
    });
    ways.sort_by_key(|w| {
        let long: usize = groups
            .iter()
            .flatten()
            .filter_map(|s| read(s, w))
            .map(|v| v.to_string().len())
            .sum();
        // What names a thing before what it holds: `o.id`, not `o.cents`.
        let last = w.1.as_deref().unwrap_or(&w.0).to_lowercase();
        let first = groups.iter().flatten().find_map(|s| read(s, w));
        let kind = match first {
            _ if ["id", "key", "name"].iter().any(|k| last.ends_with(k)) => 0,
            Some(Value::String(s)) if s.chars().count() <= 40 => 1,
            Some(Value::Number(_) | Value::Bool(_)) => 2,
            _ => 3,
        };
        (!loops.contains(&w.0), kind, w.1.is_some(), long, w.clone())
    });
    let shown = |(name, field): &(String, Option<String>)| match field {
        Some(f) => format!("{name}.{f}"),
        None => name.clone(),
    };
    let written = |v: &Value| match v {
        Value::String(s) => quoted(s),
        Value::Array(items) => {
            let each = items.iter().filter_map(Value::as_str).map(quoted);
            format!("[{}]", each.collect::<Vec<_>>().join(", "))
        }
        other => other.to_string(),
    };
    let apart = |sets: &[Vec<Vec<Value>>]| {
        sets.iter().enumerate().all(|(i, a)| {
            sets[i + 1..]
                .iter()
                .all(|b| a.iter().all(|x| !b.contains(x)))
        })
    };
    let values = |with: &[&(String, Option<String>)]| -> Vec<Vec<Vec<Value>>> {
        groups
            .iter()
            .map(|g| {
                let mut out: Vec<Vec<Value>> = vec![];
                for s in g {
                    let row: Vec<Value> = with.iter().filter_map(|w| read(s, w)).collect();
                    if !out.contains(&row) {
                        out.push(row);
                    }
                }
                out
            })
            .collect()
    };
    for w in &ways {
        let sets = values(&[w]);
        if apart(&sets) {
            let say = |set: &Vec<Vec<Value>>| match set.as_slice() {
                [one] => format!("{} == {}", shown(w), written(&one[0])),
                many => format!(
                    "[{}].contains({})",
                    many.iter()
                        .map(|r| written(&r[0]))
                        .collect::<Vec<_>>()
                        .join(", "),
                    shown(w)
                ),
            };
            return Some(sets.iter().map(say).collect());
        }
    }
    // Two of them together: the item of a loop inside another's.
    for (i, a) in ways.iter().take(12).enumerate() {
        for b in ways.iter().take(12).skip(i + 1) {
            let sets = values(&[a, b]);
            if apart(&sets) {
                let one = |r: &Vec<Value>| {
                    format!(
                        "{} == {} && {} == {}",
                        shown(a),
                        written(&r[0]),
                        shown(b),
                        written(&r[1])
                    )
                };
                let say = |set: &Vec<Vec<Value>>| match set.as_slice() {
                    [r] => one(r),
                    many => many
                        .iter()
                        .map(|r| format!("({})", one(r)))
                        .collect::<Vec<_>>()
                        .join(" || "),
                };
                return Some(sets.iter().map(say).collect());
            }
        }
    }
    a_line_of(groups)
}

/// Where only longer texts tell the times apart: a line of one that stands in
/// each of a group's and in none of the others', `said.contains("...")`.
fn a_line_of(groups: &[Vec<&Value>]) -> Option<Vec<String>> {
    // The longest line that is written out, and how many are tried.
    const LONG: usize = 100;
    const TRIED: usize = 200;
    let first = groups.first()?.first()?.as_object()?;
    let names = first.iter().filter(|(n, v)| v.is_string() && plain_name(n));
    names.take(8).find_map(|(name, _)| {
        let of = |g: &Vec<&Value>| -> Option<Vec<String>> {
            let all = g
                .iter()
                .map(|s| s[name.as_str()].as_str().map(String::from));
            all.collect()
        };
        let texts: Vec<Vec<String>> = groups.iter().map(of).collect::<Option<_>>()?;
        let only = |(i, own): (usize, &Vec<String>)| {
            let lines = own.first()?.lines().map(str::trim).filter(|l| l.len() > 3);
            let mut tried = lines.take(TRIED).map(|l| match l.char_indices().nth(LONG) {
                Some((cut, _)) => &l[..cut],
                None => l,
            });
            let others = || texts.iter().enumerate().filter(|(j, _)| *j != i);
            let line = tried.find(|l| {
                own.iter().all(|t| t.contains(l))
                    && !others().any(|(_, g)| g.iter().any(|t| t.contains(l)))
            })?;
            Some(format!("{name}.contains({})", quoted(line)))
        };
        texts.iter().enumerate().map(only).collect()
    })
}

/// The last answer stands from then on: said once.
fn once_over<T: PartialEq>(all: &mut Vec<T>) {
    while all.len() > 1 && all[all.len() - 1] == all[all.len() - 2] {
        all.pop();
    }
}

/// Lines for one thing that ran in several places: those that went the same
/// way share one; the most common needs no `when`.
fn by_place<T: PartialEq + Clone>(
    places: &[(&Value, T)],
    loops: &HashSet<String>,
) -> Option<Vec<(Option<String>, T)>> {
    let mut groups: Vec<(T, Vec<&Value>)> = vec![];
    for (scope, went) in places {
        match groups.iter_mut().find(|(t, _)| t == went) {
            Some((_, g)) => g.push(scope),
            None => groups.push((went.clone(), vec![scope])),
        }
    }
    if groups.len() < 2 {
        return Some(groups.into_iter().map(|(t, _)| (None, t)).collect());
    }
    // The rest: the way most places went, the last of them when as many did.
    let most = groups.iter().map(|(_, g)| g.len()).max().unwrap_or(0);
    let rest = groups.iter().rposition(|(_, g)| g.len() == most)?;
    let common = groups.remove(rest);
    groups.push(common);
    let sets: Vec<Vec<&Value>> = groups.iter().map(|(_, g)| g.clone()).collect();
    let when = told_apart(&sets, loops)?;
    let last = groups.len() - 1;
    Some(
        groups
            .into_iter()
            .zip(when)
            .enumerate()
            .map(|(i, ((t, _), w))| ((i != last).then_some(w), t))
            .collect(),
    )
}

/// `head` and what it is followed by, on one line when they fit.
fn laid(head: String, parts: Vec<String>) -> String {
    let flat = format!("{head} {}", parts.join(" "));
    if parts.len() == 1 || (flat.chars().count() <= WIDE + 10 && !flat.contains('\n')) {
        flat
    } else {
        format!("{head}\n    {}", parts.join("\n    "))
    }
}

struct Writer<'a> {
    file: &'a File,
    loops: HashSet<String>,
    notes: Vec<String>,
}

impl Writer<'_> {
    fn says(&mut self, s: &Says, ty: Option<&Type>, what: &str) -> Option<String> {
        match s {
            Says::Nothing => None,
            Says::Fails(why) => Some(format!("fails {}", quoted(why))),
            Says::Hands(to, why) => Some(format!("hands over to {to} {}", quoted(why))),
            Says::Words(words) => Some(format!("says {}", quoted(words))),
            Says::Returns(v) => match lit(v, ty, self.file, 4) {
                Ok(t) => Some(format!("returns {t}")),
                Err(m) => {
                    self.notes.push(format!("{what}: {m}"));
                    None
                }
            },
        }
    }

    fn attempt(&mut self, t: &Try, name: &str, ty: Option<&Type>, first: bool) -> String {
        let mut parts = vec![];
        for (i, (tool, args)) in t.calls.iter().enumerate() {
            // By its name in the program, whatever the model is shown.
            let known = self
                .file
                .tools
                .iter()
                .flat_map(|e| &e.names)
                .find(|n| crate::offered::to_model(self.file, n, false) == *tool)
                .cloned()
                .unwrap_or_else(|| tool.clone());
            if !plain_name(&known.replace("::", "_")) {
                self.notes.push(format!(
                    "task `{name}`: its agent called `{known}`, which no tool is named"
                ));
                continue;
            }
            let contract = self.file.contract(&known);
            let mut given = vec![];
            for (k, v) in args.as_object().into_iter().flatten() {
                let ty = contract
                    .and_then(|c| c.inputs.iter().find(|(n, _)| n == k))
                    .map(|(_, t)| t);
                match lit(v, ty, self.file, 6) {
                    Ok(x) if plain_name(k) => given.push(format!("{k}: {x}")),
                    Ok(_) => self.notes.push(format!(
                        "task `{name}`: the argument {k:?} of `{known}` is left out"
                    )),
                    Err(m) => self.notes.push(format!("task `{name}`, `{known}`: {m}")),
                }
            }
            let then = if t.turns.contains(&i) && !parts.is_empty() {
                "then "
            } else {
                ""
            };
            parts.push(format!("{then}calls {known}({})", given.join(", ")));
        }
        if t.lost {
            parts.push("takes 1h".into());
        }
        if let Some(cut) = &t.so_far {
            parts.push(format!("so_far {}", quoted(cut)));
        }
        parts.extend(self.says(&t.says, ty, &format!("task `{name}`")));
        let then = if first { "" } else { "then " };
        format!("{then}{}", parts.join(" "))
    }

    fn tasks(&mut self, tape: &Tape, out: &mut Vec<String>) {
        let mut names: Vec<&String> = vec![];
        for (_, name, _) in &tape.seen {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        // Those a race stopped before their model was asked.
        for name in &tape.lost {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        for name in names {
            let path = tape.seen.iter().find(|(_, n, _)| n == name);
            let decl =
                crate::memory::task_at(self.file, path.map_or(name, |(p, _, _)| own_path(p)));
            let ty = decl.map(|t| &t.out_type);
            let mut places: Vec<(&Value, Vec<Try>)> = vec![];
            for (path, _, scope) in tape.seen.iter().filter(|(_, n, _)| n == name) {
                let mut tries = tape.tasks.get(path).cloned().unwrap_or_default();
                once_over(&mut tries);
                places.push((scope, tries));
            }
            let nothing = Value::Null;
            if places.is_empty() {
                let lost = Try {
                    lost: true,
                    so_far: tape.so_far.get(name).cloned(),
                    says: Says::Fails("another way of the race came first".into()),
                    ..Try::default()
                };
                places.push((&nothing, vec![lost]));
            }
            // The candidates of a task take its lines one after the other,
            // whichever item they are for.
            if decl.is_some_and(|t| t.best.is_some()) {
                let mut all: Vec<Try> = places.iter().flat_map(|(_, t)| t.clone()).collect();
                once_over(&mut all);
                places = vec![(&nothing, all)];
            }
            let Some(lines) = by_place(&places, &self.loops) else {
                self.notes.push(format!(
                    "task `{name}` ran {} times and did not always answer the same: nothing it reads tells one time from another, so the test cannot say which",
                    places.len()
                ));
                continue;
            };
            for (when, tries) in lines {
                let head = match when {
                    Some(w) => format!("task {name} when {w}"),
                    None => format!("task {name}"),
                };
                let parts: Vec<String> = tries
                    .iter()
                    .enumerate()
                    .map(|(i, t)| self.attempt(t, name, ty, i == 0))
                    .collect();
                out.push(laid(head, parts));
            }
        }
    }

    fn tools(&mut self, tape: &Tape, out: &mut Vec<String>) {
        let mut names: Vec<&String> = vec![];
        for (name, _, _) in &tape.tools {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        for name in names {
            let ty = self.file.contract(name).and_then(|c| c.output.clone());
            // All that a program gave back stands in the run as JSON.
            let whole = self.file.asked.contains(crate::reply::REPLY)
                && crate::reply::ends(
                    self.file,
                    &self.file.full_tool(name).unwrap_or_else(|| name.clone()),
                );
            let places: Vec<(&Value, Vec<Says>)> = tape
                .tools
                .iter()
                .filter(|(n, _, _)| n == name)
                .map(|(_, args, says)| {
                    let mut says = says.clone();
                    for s in says.iter_mut().filter(|_| whole) {
                        if let Says::Returns(v) = s {
                            *v = crate::reply::kept(v).unwrap_or(v.take());
                        }
                    }
                    once_over(&mut says);
                    (args, says)
                })
                .collect();
            let Some(lines) = by_place(&places, &HashSet::new()) else {
                self.notes.push(format!(
                    "`{name}` was called with {} different inputs, and none of them is short enough to tell one answer from another",
                    places.len()
                ));
                continue;
            };
            for (when, says) in lines {
                let head = match when {
                    Some(w) => format!("tool {name} when {w}"),
                    None => format!("tool {name}"),
                };
                let what = format!("tool `{name}`");
                let parts: Vec<String> = says
                    .iter()
                    .filter_map(|s| match s {
                        Says::Returns(v) if whole && v.is_object() => {
                            let reply = Type::Named(crate::reply::REPLY.into());
                            let said = lit(v, Some(&reply), self.file, 4).ok()?;
                            Some(format!("returns {} {said}", crate::reply::REPLY))
                        }
                        s => self.says(s, ty.as_ref(), &what),
                    })
                    .enumerate()
                    .map(|(i, s)| match i {
                        0 => s,
                        _ => format!("then {s}"),
                    })
                    .collect();
                if !parts.is_empty() {
                    out.push(laid(head, parts));
                }
            }
        }
    }

    /// `events shop fails "503" then sends`.
    fn sent(&mut self, tape: &Tape, out: &mut Vec<String>) {
        let mut done: Vec<&str> = vec![];
        for (block, _) in tape.sent.iter().filter(|(_, why)| why.is_some()) {
            if done.contains(&block.as_str()) {
                continue;
            }
            done.push(block);
            let of = tape.sent.iter().filter(|(b, _)| b == block);
            let mut all: Vec<String> = of
                .map(|(_, why)| match why {
                    None => "sends".into(),
                    Some(why) => format!("fails {}", quoted(why)),
                })
                .collect();
            once_over(&mut all);
            out.push(format!("events {block} {}", all.join(" then ")));
        }
    }

    fn judges(&mut self, tape: &Tape, out: &mut Vec<String>) {
        let mut by: Vec<(String, Option<String>, Vec<Verdict>)> = vec![];
        for v in tape.votes.iter().filter(|v| v.used) {
            let said = (v.pass, v.why.clone(), v.sure);
            match by
                .iter_mut()
                .find(|(t, j, _)| *t == v.task && *j == v.judge)
            {
                Some((_, _, all)) => all.push(said),
                None => by.push((v.task.clone(), v.judge.clone(), vec![said])),
            }
        }
        for (task, judge, mut said) in by {
            once_over(&mut said);
            let head = match judge {
                Some(j) => format!("judge {task} by {j}"),
                None => format!("judge {task}"),
            };
            for (pass, why, sure) in said {
                let unsure = if sure { "" } else { " unsure" };
                let why = match why.is_empty() || pass {
                    true => String::new(),
                    false => format!(" {}", quoted(&why)),
                };
                out.push(format!("{head} returns {pass}{unsure}{why}"));
            }
        }
        for (task, picker, nth, why, _) in tape.picks.iter().filter(|p| p.4) {
            out.push(format!(
                "judge {task} by {picker} picks {nth} {}",
                quoted(why)
            ));
        }
    }
}

/// The lines that say what stood before the run: how it was begun, whose it
/// is, its clock, and what it found.
fn beginning(file: &File, events: &[Value], w: &mut Writer) -> Result<Vec<String>, String> {
    let first = events
        .iter()
        .find(|e| e["kind"] == "run.started")
        .ok_or("the journal holds no run: it has no `run.started`")?;
    let d = &first["data"];
    let wf = file.workflow(text(&d["workflow"])).ok_or_else(|| {
        format!(
            "the run is of workflow `{}`, which the program does not have",
            text(&d["workflow"])
        )
    })?;
    let mut args = vec![];
    for p in &wf.params {
        if let Some(v) = d["inputs"].get(&p.name) {
            let v = lit(v, Some(&p.ty), file, 4).map_err(|m| format!("input `{}`: {m}", p.name))?;
            args.push(format!("{}: {v}", p.name));
        }
    }
    let flat = format!("run {}({})", wf.name, args.join(", "));
    let mut run = match flat.chars().count() <= WIDE && !flat.contains('\n') {
        true => flat,
        false => format!("run {}(\n    {}\n  )", wf.name, args.join(",\n    ")),
    };
    // One that a signal began, which said more than its value.
    let begun = match d["origin"]["signals"].as_array().map(Vec::as_slice) {
        Some([one]) if d["fork"].is_null() => Some(crate::inbox::About::read(one)),
        _ => None,
    };
    let said = begun.filter(|a| !a.none()).zip(wf.body.listens.first());
    let by_signal = match (said, wf.params.first()) {
        (Some((about, l)), Some(p)) if l.gather.is_none() => {
            let v = lit(&d["inputs"][&p.name], Some(&p.ty), file, 4)?;
            run = format!(
                "run {} from signal {}({v}){}",
                wf.name,
                l.signal,
                about.shown()
            );
            true
        }
        _ => false,
    };
    if let Some(role) = d["by"].as_str().filter(|r| !r.is_empty() && !by_signal) {
        run.push_str(&format!(" as {role}"));
    }
    if let Some(who) = d["who"].as_str().filter(|w| !w.is_empty()) {
        run.push_str(&format!(" who {}", person(who)));
    }
    let mut out = vec![run];
    if let (Some(t), Some(id)) = (&file.tenant, d["tenant"].as_str()) {
        let profile = lit(&d["profile"], Some(&Type::Named(t.name.clone())), file, 2)?;
        out.push(format!("tenant {} = {profile}", person(id)));
    }
    if let Some(at) = first["ts"]
        .as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
    {
        out.push(format!("clock \"{}\"", at.format("%Y-%m-%dT%H:%M:%SZ")));
    }
    // The agent each trial gave it, where it is not the program's own.
    for t in &file.trials {
        let took = text(&d["trials"][&t.name]["agent"]);
        if t.tries.iter().any(|(a, _)| a == took) {
            out.push(format!("trial {} takes {took}", t.name));
        }
    }
    let others_met = runs_met(file, events, w);
    let mut given = |name: String, v: &Value, ty: Option<&Type>| match lit(v, ty, file, 2) {
        Ok(v) => out.push(format!("given {name} = {v}")),
        Err(m) => w.notes.push(format!("`given {name}` is left out: {m}")),
    };
    for name in &file.context {
        if let Some(v) = d["context"].get(name) {
            given(name.clone(), v, file.context_type(name));
        }
    }
    for m in file.team.iter().flat_map(|t| &t.metrics) {
        if let Some(v) = d["board"].get(&m.name).filter(|v| **v != m.start) {
            given(m.name.clone(), v, Some(&m.ty));
        }
    }
    let start = |e| crate::testing::eval_in(file, e, &Value::Null).unwrap_or(Value::Null);
    // A note is on record with the version of it the run read.
    let note = |v: Option<&Value>| v.map(|v| v.get("value").unwrap_or(v).clone());
    for n in &wf.body.notes {
        let v = note(d["notes"].get(&n.name));
        if let Some(v) = v.filter(|v| *v != start(&n.default)) {
            given(n.name.clone(), &v, Some(&n.ty));
        }
    }
    for set in &file.shared_notes {
        for n in &set.notes {
            let v = note(d["shared"].get(&set.name).and_then(|s| s.get(&n.name)));
            if let Some(v) = v.filter(|v| *v != start(&n.default)) {
                given(format!("{}.{}", set.name, n.name), &v, Some(&n.ty));
            }
        }
    }
    // The ids it made and the numbers it drew, by the name each `let` gave them, in order: a test
    // makes others, and what its tools were called with would not be the same.
    let mut ids: Vec<(&str, Vec<&Value>)> = vec![];
    let made = |e: &&Value| {
        matches!(
            e["kind"].as_str(),
            Some(
                "uuid.made"
                    | "random.drawn"
                    | "turn.given"
                    | "least.given"
                    | "run.named"
                    | "version.read"
                    | "env.read"
                    | "text.sealed"
                    | "text.unsealed"
                    | "text.signed"
                    | "mark.checked"
            )
        )
    };
    // Which of several a `hold` gave: of one that went without, none.
    let lent = |e: &Value| {
        let had = e["kind"] == "lock.taken" || e["kind"] == "lock.timeout";
        let def = e["data"]["def"].as_u64().filter(|_| had);
        def.and_then(|d| crate::memory::one_of(file, |h| u64::from(h.def) == d))
            .and_then(|h| h.who.as_deref())
    };
    for e in events {
        let (name, value) = match lent(e) {
            Some(who) => (who, &e["data"]["one"]),
            None if made(&e) => {
                let step = e["path"].as_str().unwrap_or("").rsplit('/').next();
                let name = step.unwrap_or("").split('[').next().unwrap_or("");
                (name, &e["data"]["value"])
            }
            None => continue,
        };
        match ids.iter_mut().find(|(n, _)| *n == name) {
            Some((_, all)) => all.push(value),
            None => ids.push((name, vec![value])),
        }
    }
    ids.retain(|(_, all)| all.iter().any(|v| !v.is_null()));
    for (name, all) in ids {
        let taken =
            file.context.iter().any(|c| c == name) || wf.body.notes.iter().any(|n| n.name == name);
        let there = crate::memory::made(file, name).is_some()
            || crate::memory::given_by(file, name).is_some();
        if !taken && there {
            match all[..] {
                [id] => given(name.to_string(), id, None),
                _ => given(name.to_string(), &json!(all), None),
            }
        }
    }
    let mut kept = HashSet::new();
    // What another run held, and for how long, when this one wanted it.
    let mut held: Vec<String> = others_met;
    for (i, e) in events.iter().enumerate() {
        // One it would not wait for at all says so at once.
        let at_once = e["kind"] == "lock.timeout"
            && !events[..i]
                .iter()
                .any(|x| x["addr"] == e["addr"] && x["kind"] == "lock.waiting");
        let by = others(e, text(&d["id"]));
        if e["kind"] != "lock.waiting" && !at_once || by.is_empty() {
            continue;
        }
        let end = events[i..].iter().find(|x| {
            x["addr"] == e["addr"] && (x["kind"] == "lock.taken" || x["kind"] == "lock.timeout")
        });
        let long = match end.filter(|x| x["kind"] == "lock.taken") {
            Some(x) => {
                let ms = x["ts"].as_u64().unwrap_or(0);
                let ms = ms.saturating_sub(first["ts"].as_u64().unwrap_or(0));
                format!(" for {}", duration(ms))
            }
            None => String::new(),
        };
        let lines: Vec<String> = by
            .iter()
            .map(|h| format!("given {} held{long}", text(&h["lock"])))
            .collect();
        if !lines.first().is_some_and(|l| held.contains(l)) {
            held.extend(lines);
        }
    }
    let mut trusted: Vec<String> = vec![];
    let mut left_out: Vec<String> = vec![];
    let mut rules: Vec<String> = vec![];
    let mut queues: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    // What a memory held of each, by its version, as this run last knew it.
    let mut versions: HashMap<(String, String), u64> = HashMap::new();
    let mut changed: Vec<String> = vec![];
    for e in events {
        let d = &e["data"];
        let own = e["kind"] == "memory.written";
        if own || e["kind"] == "memory.read" || e["kind"] == "memory.recalled" {
            let name = text(&d["memory"]);
            let one = [d.clone()];
            let all = d["subjects"].as_array().map_or(&one[..], |a| &a[..]);
            for s in all {
                let (key, now) = (text(&s["key"]), s["version"].as_u64().unwrap_or(0));
                let had = versions.insert((name.into(), key.into()), now);
                let said = format!("`{name}({})`", quoted(key));
                if !own && had.is_some_and(|had| now > had) && !changed.contains(&said) {
                    changed.push(said);
                }
            }
        }
        match text(&e["kind"]) {
            // What a memory held of someone when it was first read.
            "memory.read" if d["cached"] != true => {
                let (name, key) = (text(&d["memory"]), text(&d["key"]));
                let first = kept.insert(format!("{name}\u{0}{key}"));
                if !first || d["version"].as_u64().unwrap_or(0) == 0 {
                    continue;
                }
                let ty = crate::memory::read_type(file, name);
                let v = match d["kind"] == "session" {
                    true => &d["value"]["turns"],
                    false => &d["value"],
                };
                given(format!("{name}({})", quoted(key)), v, ty.as_ref());
            }
            // What a memory held of those a `where` found, the last written
            // first: the test writes them in their order.
            "memory.recalled" => {
                let name = text(&d["memory"]);
                let ty = crate::memory::read_type(file, name);
                for s in d["subjects"].as_array().into_iter().flatten().rev() {
                    let key = text(&s["key"]);
                    // Its own, or read already.
                    if s["value"]["erased"] != true && kept.insert(format!("{name}\u{0}{key}")) {
                        given(format!("{name}({})", quoted(key)), &s["value"], ty.as_ref());
                    }
                }
            }
            "memory.written" => {
                kept.insert(format!("{}\u{0}{}", text(&d["memory"]), text(&d["key"])));
            }
            // Done earlier in this very run, the test does it too.
            "once.found" if !d["input"].is_null() && d["run"] != first["data"]["id"] => {
                let name = short(text(&d["tool"])).to_string();
                let key = text(&d["value"]);
                if kept.insert(format!("{name}\u{0}{key}")) {
                    given(format!("{name}({})", quoted(key)), &d["answer"], None);
                }
            }
            "queue.taken" => {
                let all = queues.entry(text(&d["queue"]).to_string()).or_default();
                for it in d["items"].as_array().into_iter().flatten() {
                    if kept.insert(format!("{}\u{0}{}", text(&d["queue"]), it["id"])) {
                        all.push(it.clone());
                    }
                }
            }
            "judge.sampled" if d["decision"] == "skipped" => {
                let step = step_name(text(&e["path"]));
                let since = match d["since"].as_u64().unwrap_or(0) {
                    0 => String::new(),
                    n => format!(" since {n}"),
                };
                if !trusted.iter().any(|t| t.split(' ').nth(1) == Some(step)) {
                    trusted.push(format!("trusted {step}{since}"));
                }
            }
            // What a person had set of the policy before the run.
            "rule.applied"
                if d["from"] == "override"
                    && d["set_at"].as_u64().unwrap_or(0) <= first["ts"].as_u64().unwrap_or(0) =>
            {
                // Held to its bounds, the level that was asked for is in
                // the words said of it.
                let asked = text(&d["note"]).strip_prefix("set to `");
                let level = asked
                    .and_then(|n| n.split('`').next())
                    .unwrap_or(text(&d["level"]));
                let on = match text(&d["scope"]) {
                    "" | "every call" => String::new(),
                    s => format!(" for {s}"),
                };
                let when = match d["when"].as_str().filter(|w| !w.is_empty()) {
                    Some(w) => format!(" when {w}"),
                    None => String::new(),
                };
                let line = format!(
                    "rule {} set {level}{on} as {}{when}",
                    text(&d["rule"]),
                    text(&d["set_by"])
                );
                if !rules.contains(&line) {
                    rules.push(line);
                }
            }
            // An item the run put there itself was not there before it.
            "queue.put" if d["created"] == true => {
                kept.insert(format!("{}\u{0}{}", text(&d["queue"]), d["id"]));
            }
            // One it found there, of which it read no more than its key.
            "queue.put" | "queue.looked" | "queue.marked" | "queue.handed" | "queue.refused"
            | "queue.closed" => {
                let there = d["status"]["state"] != "none";
                let name = text(&d["queue"]);
                if kept.insert(format!("{name}\u{0}{}", d["id"])) && there {
                    let mut it = match d["status"].is_object() {
                        true => d["status"].clone(),
                        false => json!({}),
                    };
                    it["id"] = d["id"].clone();
                    it["value"] = d["value"].clone();
                    queues.entry(name.to_string()).or_default().push(it);
                }
            }
            "queue.counted" => left_out.push(format!(
                "how many items queue `{}` held is not told by the items the run read: add those it counted",
                text(&d["queue"])
            )),
            _ => {}
        }
    }
    if !changed.is_empty() {
        left_out.push(format!(
            "another run changed {} while this one went on: the test has it as this one read it first",
            changed.join(", ")
        ));
    }
    w.notes.extend(left_out);
    out.extend(held);
    out.extend(trusted);
    out.extend(rules);
    for (name, items) in queues {
        let Some(q) = file.queue(&name) else { continue };
        let own: Vec<(String, Type)> = match &q.ty {
            Type::Named(n) => file.type_decl(n).map(|t| t.fields.clone()),
            _ => None,
        }
        .unwrap_or_default();
        let mut parts = vec![];
        for it in &items {
            let held = if it["value"].is_object() {
                &it["value"]
            } else {
                it
            };
            let mut fields: Map<String, Value> = own
                .iter()
                .filter_map(|(f, _)| Some((f.clone(), held.get(f)?.clone())))
                .collect();
            if !fields.contains_key(&q.by) {
                fields.insert(q.by.clone(), it["id"].clone());
            }
            let blank: Vec<String> = own
                .iter()
                .filter(|(f, t)| {
                    let q = match &q.ty {
                        Type::Named(n) => w.file.type_decl(n),
                        _ => None,
                    };
                    !fields.contains_key(f) && !q.is_some_and(|q| q.may_leave(f, t))
                })
                .map(|(f, _)| f.clone())
                .collect();
            if !blank.is_empty() {
                w.notes.push(format!(
                    "the run never read {} of item {} of queue `{name}`: left empty",
                    blank
                        .iter()
                        .map(|f| format!("`{f}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    it["id"]
                ));
                for (f, t) in own.iter().filter(|(f, _)| blank.contains(f)) {
                    fields.insert(f.clone(), empty(file.under(t)));
                }
            }
            for k in ["priority", "stage", "next"] {
                let said = it[k].as_str().filter(|v| !v.is_empty() && *v != "normal");
                if let (Some(v), false) = (said, own.iter().any(|(f, _)| f == k)) {
                    fields.insert(k.into(), json!(v));
                }
            }
            parts.push(lit(&Value::Object(fields), Some(&q.ty), file, 4)?);
        }
        if !parts.is_empty() {
            out.push(format!(
                "given queue {name} has [\n    {}\n  ]",
                parts.join(",\n    ")
            ));
        }
    }
    Ok(out)
}

/// A value of this type that says nothing.
fn empty(ty: &Type) -> Value {
    match ty {
        Type::Text | Type::Url => json!(""),
        Type::Int => json!(0),
        Type::Bool => json!(false),
        Type::List(_) => json!([]),
        Type::Map(_) => json!({}),
        _ => Value::Null,
    }
}

/// How the recorded run ended, and with what.
fn ending(events: &[Value]) -> (&'static str, Value) {
    for e in events.iter().rev() {
        match text(&e["kind"]) {
            "run.done" => return ("done", e["data"]["output"].clone()),
            "run.failed" => return ("failed", Value::Null),
            "run.cancelled" => return ("cancelled", Value::Null),
            _ => {}
        }
    }
    ("waiting", Value::Null)
}

/// The lines that say what must be true of the run at its end.
/// `given`: those that say what was there before it.
fn expected(
    file: &File,
    events: &[Value],
    played: &[Value],
    given: &[String],
    w: &mut Writer,
) -> Vec<String> {
    let (state, result) = ending(events);
    let (_, again) = ending(played);
    let mut out = vec![format!("expect {state}")];
    let ty = events
        .iter()
        .find(|e| e["kind"] == "run.started")
        .and_then(|e| file.workflow(text(&e["data"]["workflow"])))
        .map(|wf| wf.out_type.clone());
    if state == "done" && !result.is_null() {
        let mut same = |name: &str, v: &Value, ty: Option<&Type>| match lit(v, ty, file, 2) {
            Ok(t) => out.push(format!("expect {name} == {t}")),
            Err(m) => w.notes.push(format!("`expect {name}` is left out: {m}")),
        };
        if result == again {
            same("result", &result, ty.as_ref());
        } else if let (Value::Object(was), Value::Object(now)) = (&result, &again) {
            // An id made for the run, a moment it read: another each time.
            let decl = match &ty {
                Some(Type::Named(n)) => file.type_decl(n),
                _ => None,
            };
            let mut other = vec![];
            for (k, v) in was {
                let of = decl.and_then(|d| d.fields.iter().find(|(n, _)| n == k));
                match now.get(k) == Some(v) && plain_name(k) {
                    true => same(&format!("result.{k}"), v, of.map(|(_, t)| t)),
                    false => other.push(format!("`{k}`")),
                }
            }
            w.notes.push(format!(
                "{} of the result is not the same when the run is played again: the test does not hold it",
                other.join(", ")
            ));
        } else {
            w.notes.push(
                "the result is not the same when the run is played again: the test does not hold it"
                    .into(),
            );
        }
    }
    let mut events_said = happened(file, events, given);
    if ordered(events) {
        let again = happened(file, played, given);
        events_said.retain(|line| {
            let so = again.contains(line);
            if !so {
                w.notes.push(format!(
                    "`{line}` is left out: it comes of the order in which what goes side by side ended"
                ));
            }
            so
        });
    }
    out.extend(events_said);
    out
}

/// Whether what the run did may hang on which of the things side by side ended
/// first, with no race: a branch that begins after some of the others, a loop
/// given more items while it is played. A test has them end in the order of
/// the plan.
fn ordered(events: &[Value]) -> bool {
    events.iter().any(|e| {
        let some = e["data"]["after"].as_array().map(Vec::len);
        match text(&e["kind"]) {
            "branch.begun" => some.map(|n| n as u64 + 1) < e["data"]["of"].as_u64(),
            kind => ["loop.grew", "loop.closed", "branch.stopped", "stop.said"].contains(&kind),
        }
    })
}

/// What happened on the way that a reader looks for, as a test says it.
fn happened(file: &File, events: &[Value], given: &[String]) -> Vec<String> {
    let mut events_said: Vec<String> = vec![];
    for e in events {
        let kind = text(&e["kind"]);
        let step = step_name(text(&e["path"]));
        let line = match kind {
            "ensure.failed"
            | "task.attempt_failed"
            | "task.handed"
            | "task.failed"
            | "tool.denied"
            | "gate.blocked"
                if plain_name(step) =>
            {
                format!("expect event {kind} in {step}")
            }
            "ask.timeout" | "signal.timeout" | "race.won" | "context.trimmed"
            | "context.summed" => {
                format!("expect event {kind}")
            }
            "run.spawned" => {
                // Given to the test as there already, it is not begun.
                let d = &e["data"];
                let name = text(&d["workflow"]);
                let one = file.workflow(name).filter(|w| w.body.one_per.is_some());
                let of = one.and_then(|w| crate::others::subject(file, w, &d["inputs"]).ok()?);
                let there = of.and_then(|of| lit(&of, None, file, 2).ok());
                let there = there.map(|of| format!("given {name}({of}) "));
                if there.is_some_and(|g| given.iter().any(|l| l.starts_with(&g))) {
                    continue;
                }
                format!("expect begun {name}")
            }
            "signal.emitted" => format!("expect emitted {}", text(&e["data"]["signal"])),
            "when.began" if e["data"]["run"].is_string() => {
                format!("expect begun {}", text(&e["data"]["workflow"]))
            }
            "handler.called" => format!("expect called {}", text(&e["data"]["handler"])),
            "run.stopped" | "run.spoken" if e["data"]["heard"] == true => {
                let d = &e["data"];
                let Ok(which) = lit(&d["which"], None, file, 2) else {
                    continue;
                };
                let (verb, words) = match kind {
                    "run.stopped" => ("cancelled", text(&d["reason"])),
                    _ => ("told", text(&d["text"])),
                };
                let of = format!("expect {verb} {}({which})", text(&d["workflow"]));
                match words.is_empty() {
                    true => of,
                    false => format!("{of} {}", quoted(words)),
                }
            }
            _ => continue,
        };
        // An attempt that failed on a check is said by the check.
        let by_check = kind == "task.attempt_failed"
            && events_said.contains(&format!("expect event ensure.failed in {step}"));
        if !by_check && !events_said.contains(&line) && !line.ends_with(' ') {
            events_said.push(line);
        }
    }
    events_said
}

fn block(name: &str, lines: &[String]) -> String {
    format!("test {} {{\n  {}\n}}\n", quoted(name), lines.join("\n  "))
}

/// What a file of the program holds: as it is open in an editor, or on disk.
fn held(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The program with this test at the end of one of its files.
fn with_test(path: &str, file: &Path, before: &str, test: &str) -> Result<Program, Vec<String>> {
    crate::overlay(file, Some(format!("{}\n\n{test}", before.trim_end())));
    let got = Program::load(path);
    crate::overlay(file, None);
    got
}

/// Writes the recorded run as a test of the program at `path`, to go at the
/// end of `into` (the program's first file when not said), and plays it.
pub fn written(
    path: &str,
    events: &[Value],
    name: Option<&str>,
    into: Option<&str>,
) -> Result<Written, String> {
    let program = Program::load(path).map_err(|e| e.join("\n"))?;
    let mended = crate::tried_again::mended(events);
    let events = mended.as_deref().unwrap_or(events);
    let first = events
        .iter()
        .find(|e| e["kind"] == "run.started")
        .ok_or("the journal holds no run: it has no `run.started`")?;
    // With the tools the run was begun with, where a server says which.
    let spelled = crate::whole::of_run(&program.file, Some(first));
    let file = spelled.as_ref().unwrap_or(&program.file);
    let target = match into {
        None => program.files.first().cloned().unwrap_or_default(),
        Some(want) => {
            let there = |p: &Path| p.real().ok();
            let asked = [program.root.join(want), Path::new(want).to_path_buf()];
            program
                .files
                .iter()
                .find(|f| asked.iter().any(|a| there(a).is_some() && there(a) == there(Path::new(f))))
                .cloned()
                .ok_or_else(|| {
                    format!("{want} is not a file of the program: write it, and import it in the program's first file (`import \"{want}\"`), or a test there is never played")
                })?
        }
    };
    let name = match name {
        Some(n) => n.to_string(),
        None => {
            let day = first["ts"]
                .as_i64()
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| t.format(" on %Y-%m-%d at %H:%M").to_string())
                .unwrap_or_default();
            format!("{} as it went{day}", text(&first["data"]["workflow"]))
        }
    };
    if file.tests.iter().any(|t| t.name == name) {
        return Err(format!(
            "the program has a test {name:?} already: give this one another name (`--name \"...\"`)"
        ));
    }
    let at = Path::new(&target).to_path_buf();
    let before = held(&at)?;
    let mut w = Writer {
        file,
        loops: loop_names(file),
        notes: vec![],
    };
    let plan = text(&first["plan"]);
    if !plan.is_empty() && plan != program.plan {
        w.notes.push(
            "the program has changed since this run: the test plays it as the program is now"
                .into(),
        );
    }
    if mended.is_some() {
        w.notes.push(
            "the run goes on from what failed in another: the test plays it as it would have gone had nothing failed"
                .into(),
        );
    }
    if ending(events).0 == "waiting" {
        let last = events.last().map_or("", |e| text(&e["kind"]));
        w.notes.push(format!(
            "the run had not ended when it was read: its last line is `{last}`"
        ));
    }
    let begin = beginning(file, events, &mut w)?;

    // Played once from the recorded answers: what each step could read.
    let tape = std::sync::Arc::new(std::sync::Mutex::new(Tape::of(file, events)));
    let opening = block(
        &name,
        &[begin.clone(), vec![format!("expect {}", ending(events).0)]].concat(),
    );
    let trial = with_test(path, &at, &before, &opening).map_err(|e| {
        format!(
            "the beginning of the run cannot be written as a test:\n{}\n{opening}",
            e.join("\n")
        )
    })?;
    let Some(test) = trial.file.tests.iter().find(|t| t.name == name) else {
        return Err("the test was lost on the way".into());
    };
    let spelled = crate::whole::of_run(&trial.file, Some(first));
    let on = spelled.as_ref().unwrap_or(&trial.file);
    let played = crate::testing::run_recorded(on, &trial.plan, test, tape.clone());
    let mut tape = std::mem::take(&mut *tape.lock().unwrap_or_else(|e| e.into_inner()));
    // Side by side, tasks run in another order each time: said in the order
    // of the plan.
    tape.seen.sort_by_cached_key(|(path, _, _)| {
        events
            .iter()
            .find(|e| {
                e["kind"] == "task.started" && place(text(&e["path"]), text(&e["addr"])) == *path
            })
            .map(|e| crate::testing::plan_order(text(&e["addr"])))
    });

    if ordered(events) {
        let answered = std::mem::take(&mut tape.answered);
        tape.tools.retain(|(name, args, _)| {
            let again = answered.contains(&format!("{name}\u{0}{args}"));
            if !again {
                w.notes.push(format!(
                    "the call of `{name}` with {} is left out: it comes of the order in which what goes side by side ended",
                    expr::one_line(&args.to_string())
                ));
            }
            again
        });
    }

    let mut lines = begin.clone();
    let mut said = vec![];
    w.tools(&tape, &mut said);
    w.tasks(&tape, &mut said);
    w.judges(&tape, &mut said);
    w.sent(&tape, &mut said);
    lines.extend(said);
    lines.extend(tape.lines.iter().cloned());
    lines.extend(expected(file, events, &played.journal, &begin, &mut w));
    let test = block(&name, &lines);
    let test = crate::format::format(&test).unwrap_or(test);

    // Then played as it is written, as `leash test` will.
    let mut failures = vec![];
    match with_test(path, &at, &before, &test) {
        Err(e) => failures.extend(e),
        Ok(p) => match p.file.tests.iter().find(|t| t.name == name) {
            Some(t) => {
                let report = crate::testing::run_test(&p.file, &p.plan, t);
                failures.extend(report.failures);
            }
            None => failures.push("the test was lost on the way".into()),
        },
    }
    let mut notes = w.notes;
    for p in tape.problems {
        if !notes.contains(&p) {
            notes.push(p);
        }
    }
    Ok(Written {
        name,
        text: test,
        file: target,
        notes,
        failures,
    })
}
