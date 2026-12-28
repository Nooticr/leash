//! `work(triage)`: what the agent of a task did, for the steps that follow
//! it. Its result is what the task handed in; this is the rest: the calls
//! it made and what they answered, and how far its answer had got when the
//! task was stopped (another way of its `race` came in). Of a `call` that
//! may be gone on without (`on fail { skip }`), it says why it failed.
//!
//! It is read from the journal, at the place of the task, once the step the
//! task is in has ended: a run played again reads the same.

use crate::ast::{File, Step, Type, TypeDecl, Workflow};
use crate::expr;
use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

/// The type of `work(task)`, and of each of its `calls`.
pub const WORK: &str = "TaskWork";
pub const CALL: &str = "TaskCall";

/// The most of one tool's answer that `log` writes out: the whole of it is
/// in `calls`.
const SHOWN: usize = 4_000;

/// Of a call left behind when the task was stopped: nothing failed.
const STOPPED: &str = "stopped before it answered";

pub fn ty() -> Type {
    Type::Named(WORK.to_string())
}

/// What `work(answer)` gives, of a question that was answered.
pub const ANSWER: &str = "AskAnswer";

pub fn answered() -> Type {
    Type::Named(ANSWER.to_string())
}

/// A task, a call or a question that has ended.
pub struct Ended<'s> {
    pub name: &'s str,
    pub num: usize,
    /// What its place adds to that of the step it is in: `[1]` in the second
    /// way of a `race`.
    pub way: String,
    pub asked: bool,
}

impl Ended<'_> {
    pub fn ty(&self) -> Type {
        match self.asked {
            true => answered(),
            false => ty(),
        }
    }
}

/// The tasks, the calls and the questions that have ended once this step has.
/// Those of a loop are many, and those of a workflow inside this one are its
/// own.
pub fn tasks_of(step: &Step) -> Vec<Ended<'_>> {
    fn walk<'s>(s: &'s Step, at: &str, out: &mut Vec<Ended<'s>>) {
        let one = |name: &'s str, num, asked| Ended {
            name,
            num,
            way: at.to_string(),
            asked,
        };
        match s {
            Step::Task(t) => out.push(one(&t.name, t.num, false)),
            Step::Call(c) => out.push(one(&c.out_name, c.num, false)),
            Step::Ask(a) => out.push(one(&a.out_name, a.num, true)),
            Step::Race(r) => {
                for (k, way) in r.ways.iter().enumerate() {
                    let at = format!("{at}[{k}]");
                    way.iter().for_each(|s| walk(s, &at, out));
                }
            }
            Step::Branches(b) => {
                for (k, one) in b.list.iter().enumerate() {
                    let at = format!("{at}[{k}]");
                    one.steps.iter().for_each(|s| walk(s, &at, out));
                }
            }
            Step::If(_) | Step::Parallel(..) | Step::Seq(_) | Step::Hold(_) => {
                for b in s.blocks() {
                    b.iter().for_each(|s| walk(s, at, out));
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    walk(step, "", &mut out);
    out
}

/// The workflow of this name, one inside another too.
fn called<'f>(file: &'f File, name: &str) -> Option<&'f Workflow> {
    fn find<'f>(steps: &'f [Step], name: &str) -> Option<&'f Workflow> {
        steps.iter().find_map(|s| match s {
            Step::Workflow(w) if w.name == name => Some(w),
            Step::Workflow(w) => find(&w.body.steps, name),
            _ => s.blocks().into_iter().find_map(|b| find(b, name)),
        })
    }
    let mut tops = file.workflows.iter();
    let top = tops.find(|w| w.name == name);
    top.or_else(|| {
        file.workflows
            .iter()
            .find_map(|w| find(&w.body.steps, name))
    })
}

/// Why `work(name)` cannot be read where it stands. `steps`: those of the
/// workflow it is in.
pub fn refused(file: &File, workflow: &str, name: &str) -> String {
    fn find(steps: &[Step], name: &str, looped: bool) -> Option<bool> {
        steps.iter().find_map(|s| match s {
            Step::Task(t) => (t.name == name).then_some(looped),
            Step::Call(c) => (c.out_name == name).then_some(looped),
            Step::Ask(a) => (a.out_name == name).then_some(looped),
            _ => {
                let rounds = matches!(
                    s,
                    Step::For(_) | Step::Repeat(_) | Step::Listen(_) | Step::Stages(_)
                );
                let looped = looped || rounds;
                s.blocks().iter().find_map(|b| find(b, name, looped))
            }
        })
    }
    fn a_run(steps: &[Step], name: &str) -> bool {
        steps.iter().any(|s| match s {
            Step::Run(r) => r.out_name == name,
            s => s.blocks().into_iter().any(|b| a_run(b, name)),
        })
    }
    let said =
        format!("`work({name})` is what was done for `{name}`, a task, a call or a question");
    let here = called(file, workflow);
    match here.and_then(|w| find(&w.body.steps, name, false)) {
        Some(true) => format!(
            "{said}: it is in a loop, and has been done several times. Read it in the loop, after that step, and `yield` what is wanted of it"
        ),
        Some(false) => format!(
            "{said}: it is read in the steps after that one, and not before, beside or inside it"
        ),
        None if here.is_some_and(|w| a_run(&w.body.steps, name)) => format!(
            "`work({name})` says how a `run` went where the `run` says what is done when it fails: `run ...(...) -> {name} {{ on fail {{ skip }} }}`. Without one, a workflow that fails ends this one too, and nothing below it is played"
        ),
        None => {
            let mut names = vec![];
            if let Some(w) = here {
                fn gather<'s>(steps: &'s [Step], out: &mut Vec<&'s str>) {
                    for s in steps {
                        match s {
                            Step::Task(t) => out.push(&t.name),
                            Step::Call(c) => out.push(&c.out_name),
                            Step::Ask(a) => out.push(&a.out_name),
                            _ => {}
                        }
                        s.blocks().into_iter().for_each(|b| gather(b, out));
                    }
                }
                gather(&w.body.steps, &mut names);
            }
            format!(
                "`work({name})`: this workflow has no task `{name}`, nor a call or a question that gives `{name}`{}",
                crate::check::near(name, names.into_iter())
            )
        }
    }
}

/// The two types it is made of, once the program is whole.
pub fn derive_types(file: &mut File) -> Vec<String> {
    // Named by the program (`calls: List<TaskCall>`), and read of no task:
    // they may be types of its own.
    let ours = [
        WORK,
        CALL,
        ANSWER,
        crate::failure::FAILURE,
        crate::failure::KIND,
        crate::failure::ASKED,
    ];
    let own = |t: &TypeDecl| ours.contains(&t.name.as_str()) && t.line > 0;
    let theirs = |t: &&String| **t != crate::staff::WORKED;
    let mut asked = file.asked.iter().filter(theirs).peekable();
    let none = asked.peek().is_none();
    let read = asked.any(|t| !ours.contains(&&**t));
    if none || !read && file.types.iter().any(own) {
        return vec![];
    }
    let mut wrong = vec![];
    let field = |n: &str, t: Type| (n.to_string(), t);
    let doc = |n: &str, d: &str| (n.to_string(), d.to_string());
    let mut made = [
        (
            WORK,
            vec![
                field("so_far", Type::Text),
                field("calls", Type::List(Box::new(Type::Named(CALL.into())))),
                field("called", Type::Optional(Box::new(Type::Text))),
                field("log", Type::Text),
                field("failed", Type::Optional(Box::new(Type::Text))),
                field("attempts", Type::Int),
                field("turns", Type::Int),
                field("tokens_in", Type::Int),
                field("tokens_out", Type::Int),
                field("by", Type::Optional(Box::new(Type::Agent))),
                field("conversation", Type::Optional(Box::new(Type::Text))),
            ],
            vec![
                doc(
                    "so_far",
                    "its answer: whole, or as far as it had been written when the task was stopped",
                ),
                doc("calls", "the calls its agent made, in order"),
                doc(
                    "called",
                    "the same calls and their answers, one line each, as a session with `calls` keeps them; none when it made none",
                ),
                doc(
                    "log",
                    "what it said, what it called and what was answered, in order, as a text",
                ),
                doc(
                    "failed",
                    "why it gave nothing, in the words of its last failure; none when it gave its result",
                ),
                doc("attempts", "how many times it was tried"),
                doc("turns", "how many times its model answered, over all its attempts"),
                doc("tokens_in", "how many tokens its model was sent, over all its turns, those it had kept included"),
                doc("tokens_out", "how many tokens its model wrote, over all its turns"),
                doc("by", "the agent that did it, or was the last to try: the one it was handed up to, if it was; none where a person gave the result, and for a call"),
                doc("conversation", "the conversation a remote agent did it in, by the name that agent gave it: `conversation:` of another task goes on there; none of an agent of this program"),
            ],
        ),
        (
            CALL,
            vec![
                field("tool", Type::Text),
                field("input", Type::Text),
                field("answer", Type::Text),
                field("ok", Type::Bool),
                field("failed", Type::Optional(Box::new(Type::Text))),
            ],
            vec![
                doc("tool", "the tool, as the policy names it: `crm.find`"),
                doc("input", "what it was given, as JSON"),
                doc("answer", "what the agent was answered"),
                doc("ok", "whether the tool did what it was asked"),
                doc(
                    "failed",
                    "why it did not, in full, for the program: its agent may have been told less; none when it did",
                ),
            ],
        ),
        (
            ANSWER,
            vec![
                field("who", Type::Text),
                field("role", Type::Text),
                field("at", Type::Text),
                field("reason", Type::Optional(Box::new(Type::Text))),
                field("asked", Type::Int),
            ],
            vec![
                doc("who", "who answered it, by name; their role where they gave none. Of one taken back unanswered, who had it in hand; empty where nobody had"),
                doc("role", "their role"),
                doc("at", "when, as a moment: 2027-01-04T09:00:00Z; empty where nobody answered"),
                doc("reason", "the words they gave with a no; none without"),
                doc("asked", "how many times it was asked: again where the answer did not hold"),
            ],
        ),
    ];
    // A program with a `Failure` of its own reads why in words.
    let known = |t: &TypeDecl| t.name == crate::failure::FAILURE && t.line == 0;
    if file.types.iter().any(known) {
        let its = Type::Optional(Box::new(Type::Named(crate::failure::FAILURE.into())));
        made[0].1.push(field("failure", its));
        made[0].2.push(doc(
            "failure",
            "the same failure in its parts: its kind, its words, the status and the code the service gave; none when it gave its result",
        ));
    }
    wrong.extend(declare(file, made.into(), "work(...)"));
    wrong
}

/// A type the program reads and does not write, unless it has it by now.
#[allow(clippy::type_complexity)]
pub fn declare(
    file: &mut File,
    made: Vec<(&str, Vec<(String, Type)>, Vec<(String, String)>)>,
    what: &str,
) -> Vec<String> {
    let mut wrong = vec![];
    for (name, fields, docs) in made {
        match file.types.iter().find(|t| t.name == name) {
            Some(t) if t.line == 0 => continue,
            Some(t) => wrong.push(format!(
                "line {}: `{name}` is the type of what `{what}` gives, and this program has a type of that name: choose another",
                t.line
            )),
            None => file.types.push(TypeDecl {
                held: Default::default(),
                guards: vec![],
                from: None,
                name: name.to_string(),
                params: vec![],
                labels: vec![],
                origin: None,
                fields,
                docs,
                choices: vec![],
                untrusted: vec![],
                variants: vec![],
                line: 0,
            }),
        }
    }
    wrong
}

/// What is on record of the question at `at`: its last answer; of one taken
/// back before anybody gave one, who had it in hand.
pub fn answer(j: &crate::journal::Journal, at: &str) -> Value {
    let given: Vec<&Value> = j.at(at).filter(|e| e["kind"] == "ask.answered").collect();
    let none = Value::Null;
    let last = given.last().copied().unwrap_or(&none);
    let d = &last["data"];
    let mut open = match last.is_null() {
        true => j.at(at).rev().find(|e| e["kind"] == "ask.waiting").cloned(),
        false => None,
    };
    let had = open.as_mut().map(|q| {
        crate::people::in_hand(&crate::people::hands(j), q);
        q["data"]["claimed"].take()
    });
    let whose = had.as_ref().unwrap_or(d);
    let at = last["ts"].as_u64().unwrap_or(0);
    json!({
        "who": crate::people::Person::of(whose).name(),
        "role": whose["by"].as_str().unwrap_or(""),
        "at": match at {
            0 => String::new(),
            at => crate::keep::stamp(at),
        },
        "reason": crate::journal::why_not(d),
        "asked": given.len(),
    })
}

/// What is on record of the task at `at`.
pub fn of(j: &crate::journal::Journal, at: &str) -> Value {
    let mut work = whole(j, at);
    for c in work["calls"].as_array_mut().into_iter().flatten() {
        without(c, ["told"].into_iter());
    }
    work
}

fn whole(j: &crate::journal::Journal, at: &str) -> Value {
    // In a test, an answer that was still on its way when the task was
    // stopped: its wait has no end.
    let begun = j.at(at).rev().find(|e| e["kind"] == "task.started");
    let attempt = begun.and_then(|e| e["data"]["attempt"].as_u64());
    let attempt = attempt.unwrap_or(1);
    let wait = format!("{at}#answer{attempt}");
    let cut = j
        .recorded(&wait, "wait.started", 0)
        .filter(|_| j.recorded(&wait, "wait.done", 0).is_none())
        .map(|e| json!({"kind": "turn.dropped", "data": e["data"]}));
    // Or a tool its agent had called.
    let called = j.at(at).rev().find(|e| e["kind"] == "tool.called");
    let left = called.and_then(|e| {
        let d = &e["data"];
        let wait = format!("{at}#answer.{}", d["key"].as_str()?);
        j.recorded(&wait, "wait.started", 0)?;
        let still = j.recorded(&wait, "wait.done", 0).is_none();
        still.then(|| json!({"kind": "tool.returned", "data": {"tool": d["tool"], "stopped": true, "result": STOPPED}}))
    });
    read_whole(j.at(at).chain(&cut).chain(&left))
}

/// The most one answer, and the calls of one turn together, say in the
/// conversation kept of them.
const KEPT_ANSWER: usize = 1_000;
const KEPT_CALLS: usize = 8_000;

/// The calls made for a task, one line each, as a `session` that keeps them
/// (`calls`) does. None: it made none.
pub fn calls(j: &crate::journal::Journal, at: &str) -> Option<String> {
    let work = whole(j, at);
    work["called"].as_str().map(String::from)
}

/// The same, of the calls themselves: what the program gave a tool by itself
/// is not said.
fn called_as_kept(calls: &[Value]) -> Option<String> {
    let mut lines: Vec<String> = vec![];
    for c in calls {
        let said = |k: &str| c[k].as_str().unwrap_or("");
        let how = match c["ok"] == true {
            true => "answered",
            false => "failed,",
        };
        lines.push(format!(
            "- {} with {}: {how} {}",
            said("tool"),
            expr::one_line(&expr::short(&json!(said("told")), KEPT_ANSWER)),
            // Between quotes, whatever stands in it: an answer of several
            // lines cannot say that another call was made.
            json!(expr::short(&json!(said("answer")), KEPT_ANSWER))
        ));
    }
    let mut out = 0;
    while lines[out..].iter().map(String::len).sum::<usize>() > KEPT_CALLS {
        out += 1;
    }
    let mut kept = lines.split_off(out);
    if out > 0 {
        kept.insert(0, format!("- ({out} before these are left out)"));
    }
    (!kept.is_empty()).then(|| kept.join("\n"))
}

/// Those calls, read back from what is kept of them, and how many before them
/// were left out. None where it is not written as above: a program may put
/// what it likes in its place.
pub fn calls_kept(said: &str) -> Option<(usize, Vec<crate::host::EarlierCall>)> {
    let mut left_out = 0;
    let mut calls = vec![];
    for line in said.lines() {
        let line = line.strip_prefix("- ")?;
        if let Some(n) = line.strip_suffix(" before these are left out)") {
            left_out = n.strip_prefix('(')?.parse().ok()?;
            continue;
        }
        let (tool, rest) = line.split_once(" with ")?;
        let mut read = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let args = read.next()?.ok().filter(Value::is_object)?;
        let rest = rest.get(read.byte_offset()..)?.strip_prefix(": ")?;
        let (how, answer) = rest.split_once(' ')?;
        let failed = match how {
            "answered" => false,
            "failed," => true,
            _ => return None,
        };
        calls.push(crate::host::EarlierCall {
            tool: tool.to_string(),
            args,
            answer: serde_json::from_str(answer).ok()?,
            failed,
        });
    }
    (!calls.is_empty()).then_some((left_out, calls))
}

/// The arguments of a call, but for those of these names.
pub fn without<'n>(args: &mut Value, names: impl Iterator<Item = &'n str>) {
    if let Some(args) = args.as_object_mut() {
        names.for_each(|n| {
            args.remove(n);
        });
    }
}

/// What is on record of a task, from the events of its place.
pub fn read<'e>(events: impl IntoIterator<Item = &'e Value>) -> Value {
    let mut work = read_whole(events);
    for c in work["calls"].as_array_mut().into_iter().flatten() {
        without(c, ["told"].into_iter());
    }
    work
}

/// The same, with each call's arguments as its agent knows them (`told`)
/// beside all it was made with: what the program gave a tool itself is for
/// the program to read, and is never told to an agent.
fn read_whole<'e>(events: impl IntoIterator<Item = &'e Value>) -> Value {
    let mut calls: Vec<Value> = vec![];
    // Those that wait for their answer, each by its key: by tool, the first
    // first.
    let mut open: Vec<(usize, Value)> = vec![];
    let mut log: Vec<String> = vec![];
    let mut heard = HashSet::new();
    let mut so_far = String::new();
    let mut attempt = 1;
    // How often it was tried, and what the last try fell on.
    let mut tried = 0;
    // How often it went to another agent: that is no try.
    let mut handed_on = 0;
    let mut passed_on = false;
    let mut turns = 0;
    let (mut tokens_in, mut tokens_out) = (0, 0);
    let mut failed = Value::Null;
    // The same in its parts.
    let mut failure = Value::Null;
    let mut by = Value::Null;
    let mut conversation = Value::Null;
    // Attempts a process that died cut short: the next one is the same one,
    // read back from the record as far as it had come. Nothing of it is told
    // twice, and a program that asks never knows.
    let mut cut = 0;
    let mut made: HashMap<String, usize> = HashMap::new();
    let mut read_back = HashSet::new();
    let words = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => expr::text(v),
    };
    for e in events {
        let whole = crate::journal::as_it_was(e);
        let d = &whole["data"];
        match e["kind"].as_str().unwrap_or("") {
            "task.attempt_interrupted" if d["failed"] != true => cut += 1,
            // An attempt taken up again goes on where it was.
            "task.started" => {
                by = named(d);
                let n = d["attempt"].as_u64().unwrap_or(1);
                let n = n.saturating_sub(cut).max(1);
                tried = tried.max(n);
                if n > attempt {
                    if !passed_on {
                        log.push(format!("(attempt {})", n - handed_on));
                    }
                    passed_on = false;
                    so_far.clear();
                    conversation = Value::Null;
                    attempt = n;
                }
            }
            "agent.turn" if d["replayed"] == true => {}
            "agent.turn" => {
                turns += 1;
                let of = |k: &str| d[k].as_u64().unwrap_or(0);
                tokens_in += of("input_tokens") + of("cache_read") + of("cache_write");
                tokens_out += of("output_tokens");
                let raw = &d["reply"]["raw"];
                if raw["a2a"].is_string() || raw["oci"].is_string() {
                    conversation = raw["context"].clone();
                }
                let said = d["reply"]["text"].as_str().or(d["text"].as_str());
                let said = said.unwrap_or("").trim();
                if !said.is_empty() {
                    log.push(said.to_string());
                    so_far = said.to_string();
                }
                for c in d["reply"]["calls"].as_array().into_iter().flatten() {
                    if c["name"] == "submit" {
                        so_far = handed(&c["args"]);
                    }
                }
            }
            // Written again as a run that waited in it goes on: one call.
            "tool.called" if open.iter().any(|(_, k)| k.is_string() && *k == d["key"]) => {}
            "tool.called" if d["replayed"] == true && made.contains_key(&words(&d["key"])) => {
                let at = made[&words(&d["key"])];
                open.push((at, d["key"].clone()));
                read_back.insert(at);
            }
            "tool.called" => {
                open.push((calls.len(), d["key"].clone()));
                made.insert(words(&d["key"]), calls.len());
                let mut told = d["args"].clone();
                let own = d["own"].as_array().into_iter().flatten();
                without(&mut told, own.filter_map(Value::as_str));
                calls.push(json!({
                    "tool": d["tool"],
                    "input": d["args"].to_string(),
                    "told": told.to_string(),
                    "answer": "",
                    "ok": false,
                    "failed": null,
                }));
            }
            "tool.returned" | "tool.denied" => {
                let tool = d["tool"].as_str().unwrap_or("");
                let told = ["whole", "answer", "result", "why", "reason"];
                let told = told.iter().map(|k| &d[*k]).find(|v| !v.is_null());
                let mut answer = told.map(words).unwrap_or_default();
                // Said for people, where the agent was not shown it.
                let why = d["contract"].as_str().map(String::from);
                let why = why.unwrap_or_else(|| answer.clone());
                // The journal keeps no more of one answer.
                if answer.chars().count() >= crate::runtime::WHOLE_CHARS {
                    answer.push('…');
                }
                let ok = d["ok"].as_bool().unwrap_or(false);
                let at = match open.iter().position(|(i, _)| calls[*i]["tool"] == tool) {
                    Some(n) => open.remove(n).0,
                    // One that was refused before it was made.
                    None => {
                        let input = d["args"].to_string();
                        calls.push(json!({"tool": tool, "input": input, "told": input}));
                        calls.len() - 1
                    }
                };
                if read_back.remove(&at) {
                    continue;
                }
                let input = calls[at]["input"].as_str().unwrap_or("");
                let left = d["stopped"] == true || answer == crate::quiet::LOST;
                log.push(match left {
                    true => format!("called {tool} with {input}: {STOPPED}"),
                    false => format!(
                        "called {tool} with {input}: {} {}",
                        if ok { "answered" } else { "failed," },
                        expr::short(&json!(answer), SHOWN)
                    ),
                });
                calls[at]["answer"] = json!(answer);
                calls[at]["ok"] = json!(ok);
                calls[at]["failed"] = match ok {
                    true => Value::Null,
                    false => json!(why),
                };
            }
            "turn.dropped" => {
                let cut = d["so_far"].as_str().unwrap_or("").trim_end();
                if !cut.is_empty() {
                    log.push(format!("{cut} (stopped here)"));
                    so_far = cut.to_string();
                }
            }
            // What a person told it while it worked: once, though each
            // attempt reads it anew.
            "task.told" => {
                if heard.insert(d["n"].as_u64()) {
                    let (who, role) = (words(&d["who"]), words(&d["by"]));
                    let who = match who.is_empty() {
                        true => role,
                        false => format!("{who}, {role}"),
                    };
                    log.push(format!("({who}) {}", words(&d["text"]).trim()));
                }
            }
            // What a person said on the floor, or as they gave it.
            "task.handed" if crate::desks::by_person(e) => log.push(crate::desks::line(d)),
            "task.handed" => {
                handed_on += 1;
                passed_on = true;
                let from = words(&d["from"]);
                match (d["back"] == true, log.last_mut()) {
                    // Its words, on the floor it was given.
                    (true, Some(said)) => *said = format!("({from}) {said}"),
                    (true, None) => {}
                    _ => {
                        let (to, why) = (words(&d["to"]), words(&d["why"]));
                        log.push(format!("({from}, to {to}) {why}"));
                    }
                }
            }
            "task.attempt_failed" | "task.failed" | "call.failed" => {
                failed = json!(words(&d["reason"]));
                failure = crate::failure::of_a_step(d, e, &failure);
                if e["kind"] == "call.failed" {
                    tried = tried.max(d["attempt"].as_u64().unwrap_or(1));
                }
            }
            // Gone on without: it ended, and gave nothing.
            "task.done" | "call.done" if d["skipped"].is_string() => {
                failed = d["skipped"].clone();
                failure["reason"] = failed.clone();
            }
            "task.done" | "task.reused" | "call.done" => {
                failed = Value::Null;
                failure = Value::Null;
                // Made by an agent in an earlier run; or a person gave it in
                // the agent's place.
                if e["kind"] == "task.reused" {
                    by = named(d);
                } else if d["by"].as_str() != by["agent"].as_str().or(by.as_str()) {
                    by = Value::Null;
                }
                if e["kind"] == "call.done" {
                    tried += 1;
                }
                if !d["output"].is_null() {
                    so_far = words(&d["output"]);
                }
            }
            _ => {}
        }
    }
    let called = called_as_kept(&calls);
    json!({"so_far": so_far, "calls": calls, "called": called, "log": log.join("\n"),
        "failed": failed, "failure": failure, "attempts": tried.saturating_sub(handed_on), "turns": turns,
        "tokens_in": tokens_in, "tokens_out": tokens_out, "by": by,
        "conversation": conversation})
}

/// The same of a piece of work of several steps (a `run`, a `try`) that was
/// tried so often: `failed`, what the last try failed on, if it did.
pub fn of_a_piece(tries: u32, failed: Option<&Value>) -> Value {
    let mut work = read_whole([]);
    work["attempts"] = json!(tries);
    if let Some(f) = failed {
        work["failed"] = f["reason"].clone();
        work["failure"] = crate::failure::as_value(f);
    }
    work
}

/// The agent an event names, as a value: with what it was given, if anything.
fn named(d: &Value) -> Value {
    match &d["given"] {
        Value::Object(given) => json!({"agent": d["agent"], "given": given}),
        _ => d["agent"].clone(),
    }
}

/// What a task hands in, as a text: the one value it is given under its own
/// name, or all of it.
fn handed(args: &Value) -> String {
    match args.as_object() {
        Some(m) if m.len() == 1 => m.values().next().map(expr::text).unwrap_or_default(),
        _ => args.to_string(),
    }
}

/// What a model had sent of a turn that was cut short.
#[derive(Debug, Default, Clone)]
pub struct Partial {
    /// Its words.
    pub text: String,
    /// What it had written of the result it was handing in, as JSON.
    pub submitted: String,
}

impl Partial {
    pub fn said(&self) -> String {
        match self.submitted.trim().is_empty() {
            // Some models think aloud first, between two marks.
            true => match self.text.split_once("</think>") {
                Some((_, said)) => said.trim_start().to_string(),
                None if self.text.trim_start().starts_with("<think>") => String::new(),
                None => self.text.clone(),
            },
            false => begun_text(&self.submitted).unwrap_or_else(|| self.submitted.clone()),
        }
    }
}

/// The text of `{"reply": "Once upon a ti`: a JSON object of one text, cut
/// anywhere. None where its value is not a text.
fn begun_text(cut: &str) -> Option<String> {
    if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(cut) {
        let m: Map<String, Value> = m;
        return Some(handed(&Value::Object(m)));
    }
    // As much of the value as is a text: an escape cut in two is let go of.
    let body = opened(cut)?.trim_end_matches('\n');
    (0..=12)
        .filter_map(|n| body.len().checked_sub(n))
        .filter(|n| body.is_char_boundary(*n))
        .find_map(|n| serde_json::from_str::<String>(&format!("\"{}\"", &body[..n])).ok())
}

/// What a result handed in as JSON says so far, cut anywhere: the fields and
/// items that are whole, and as much of a text as has come. None before its
/// first brace.
pub fn begun_value(cut: &str) -> Option<Value> {
    let v = Cut {
        rest: cut.trim_start(),
    }
    .value(0)?
    .0;
    // A server with no tool calls of its own: `{"tool": "submit", "args": {`.
    match v.get("tool") {
        Some(Value::String(t)) if t == "submit" => v.get("args").cloned(),
        Some(Value::String(_)) if v.as_object().is_some_and(|m| m.len() == 1) => None,
        _ => v.is_object().then_some(v),
    }
}

/// Whether the value at `path` of a result being handed in as JSON is whole:
/// its closing quote, bracket or brace has come.
pub fn begun_whole(cut: &str, out: &str, path: &[&str]) -> bool {
    let at = |before: &[&str]| {
        let mut c = Cut {
            rest: cut.trim_start(),
        };
        c.at(&[before, path].concat())
    };
    // `{"answer": ...}`, the same in a call written out, or the bare record.
    [&[out][..], &["args", out], &["args"], &[]]
        .into_iter()
        .find_map(at)
        .unwrap_or(false)
}

/// JSON read from its beginning as far as it goes.
struct Cut<'a> {
    rest: &'a str,
}

impl Cut<'_> {
    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        let Some(rest) = self.rest.strip_prefix(c) else {
            return false;
        };
        self.rest = rest.trim_start();
        true
    }

    /// A text, and whether its closing quote is there.
    fn text(&mut self) -> Option<(String, bool)> {
        let body = self.rest.strip_prefix('"')?;
        let mut from = 0;
        let end = loop {
            match body[from..].find(['"', '\\']) {
                Some(i) if body.as_bytes()[from + i] == b'"' => break Some(from + i),
                Some(i) if from + i + 1 < body.len() => {
                    let next = body[from + i + 1..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
                    from += i + 1 + next;
                }
                _ => break None,
            }
        };
        if let Some(i) = end {
            self.rest = &body[i + 1..];
            let whole = serde_json::from_str(&format!("\"{}\"", &body[..i])).ok()?;
            return Some((whole, true));
        }
        self.rest = "";
        // An escape cut in two is let go of.
        let so_far = (0..=12)
            .filter_map(|n| body.len().checked_sub(n))
            .filter(|n| body.is_char_boundary(*n))
            .find_map(|n| serde_json::from_str(&format!("\"{}\"", &body[..n])).ok())?;
        Some((so_far, false))
    }

    /// Whether the value at `path` is whole, if it has begun.
    fn at(&mut self, path: &[&str]) -> Option<bool> {
        let Some((first, rest)) = path.split_first() else {
            return self.value(0).map(|(_, whole)| whole);
        };
        if !self.eat('{') {
            return None;
        }
        while let Some((name, true)) = self.text() {
            if !self.eat(':') {
                return None;
            }
            if name == *first {
                return self.at(rest);
            }
            if !self.value(0)?.1 {
                return None;
            }
            self.eat(',');
        }
        None
    }

    /// A value, and whether it is whole.
    fn value(&mut self, deep: u8) -> Option<(Value, bool)> {
        if deep > 64 {
            return None;
        }
        match self.rest.chars().next()? {
            '"' => self.text().map(|(t, whole)| (Value::String(t), whole)),
            '{' => {
                self.eat('{');
                let mut m = Map::new();
                loop {
                    if self.eat('}') {
                        return Some((Value::Object(m), true));
                    }
                    let Some((name, true)) = self.text() else {
                        return Some((Value::Object(m), false));
                    };
                    if !self.eat(':') {
                        return Some((Value::Object(m), false));
                    }
                    let Some((v, whole)) = self.value(deep + 1) else {
                        return Some((Value::Object(m), false));
                    };
                    m.insert(name, v);
                    if !whole {
                        return Some((Value::Object(m), false));
                    }
                    self.eat(',');
                }
            }
            '[' => {
                self.eat('[');
                let mut all = vec![];
                loop {
                    if self.eat(']') {
                        return Some((Value::Array(all), true));
                    }
                    let Some((v, whole)) = self.value(deep + 1) else {
                        return Some((Value::Array(all), false));
                    };
                    all.push(v);
                    if !whole {
                        return Some((Value::Array(all), false));
                    }
                    self.eat(',');
                }
            }
            // A number that may go on, half a `true`: not before what
            // follows it is there.
            _ => {
                let end = self.rest.find([',', '}', ']', ' ', '\n', '\r', '\t'])?;
                let v = serde_json::from_str(&self.rest[..end]).ok()?;
                self.rest = self.rest[end..].trim_start();
                Some((v, true))
            }
        }
    }
}

/// What follows the opening quote of the text a result is.
fn opened(cut: &str) -> Option<&str> {
    let rest = cut.trim_start().strip_prefix('{')?.trim_start();
    let named = |rest| -> Option<(String, &str)> {
        let mut names = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let name = names.next()?.ok()?;
        let rest = rest[names.byte_offset()..].trim_start().strip_prefix(':')?;
        Some((name, rest.trim_start()))
    };
    let (name, rest) = named(rest)?;
    // A server with no tool calls of its own: `{"tool": "submit", "args": {`.
    if name == "tool" {
        let (_, args) = rest.strip_prefix("\"submit\"")?.split_once("\"args\"")?;
        return opened(args.trim_start().strip_prefix(':')?);
    }
    rest.strip_prefix('"')
}

/// The words of a result that is a text, read out of the JSON it is handed
/// in as while that comes, piece by piece.
#[derive(Default)]
pub struct Handing {
    /// What came before the text began; then what is not yet a whole
    /// character of it (`\u00`).
    held: String,
    open: bool,
    closed: bool,
    /// What the model says is no JSON: words like any.
    plain: bool,
}

impl Handing {
    /// Whether the text has begun.
    pub fn began(&self) -> bool {
        self.open
    }

    /// The words of what a model says, which may be the result as JSON: some
    /// are asked for it so.
    pub fn spoken(&mut self, piece: &str) -> String {
        if !self.plain && !self.open {
            let so_far = self.held.trim_start().chars().next();
            let first = so_far.or(piece.trim_start().chars().next());
            self.plain = first.is_some_and(|c| c != '{') || self.closed;
        }
        match self.plain {
            true => std::mem::take(&mut self.held) + piece,
            false => self.more(piece),
        }
    }

    /// It is over: what was held back and turned out to be no result.
    pub fn left(&mut self) -> String {
        match self.open {
            true => String::new(),
            false => std::mem::take(&mut self.held),
        }
    }

    /// The words that `piece` brings.
    pub fn more(&mut self, piece: &str) -> String {
        let mut out = String::new();
        if self.closed {
            return out;
        }
        self.held.push_str(piece);
        if !self.open {
            let Some(rest) = opened(&self.held).map(str::to_string) else {
                // A result that is no text is not looked through for ever.
                self.closed = self.held.len() > 4096;
                return out;
            };
            (self.open, self.held) = (true, rest);
        }
        let mut done = 0;
        while let Some(c) = self.held[done..].chars().next() {
            let rest = &self.held[done..];
            let took = match c {
                '"' => {
                    self.closed = true;
                    break;
                }
                '\\' => {
                    // One escape, or the two halves of one character.
                    let whole = |n: usize| {
                        let text = format!("\"{}\"", rest.get(..n)?);
                        Some((n, serde_json::from_str::<String>(&text).ok()?))
                    };
                    match [2, 6, 12].into_iter().find_map(whole) {
                        Some((n, text)) => {
                            out.push_str(&text);
                            n
                        }
                        // Cut in the middle: with what comes next.
                        None if rest.len() < 12 => break,
                        // No character at all: let go of.
                        None => 6,
                    }
                }
                c => {
                    out.push(c);
                    c.len_utf8()
                }
            };
            done += took;
        }
        self.held.drain(..done.min(self.held.len()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_read_out_of_its_json_as_it_comes() {
        let text = "Il était \"une\" fois\n😀 \\ fin";
        let escaped = r#"{ "reply" : "Il \u00e9tait \"une\" fois\n\ud83d\ude00 \\ fin"}"#;
        let plain = json!({ "reply": text }).to_string();
        let by_hand = format!(r#"{{"tool": "submit", "args": {plain}}}"#);
        for whole in [escaped, &plain, &by_hand] {
            for size in 1..9 {
                let mut h = Handing::default();
                let all: Vec<char> = whole.chars().collect();
                let said = |c: &[char]| h.more(&c.iter().collect::<String>());
                assert_eq!(all.chunks(size).map(said).collect::<String>(), text);
            }
        }
        for other in [
            r#"{"n": 12, "why": "x"}"#,
            r#"{"tool": "search", "args": {"q": "x"}}"#,
        ] {
            assert_eq!(Handing::default().more(other), "");
        }
    }

    #[test]
    fn a_record_cut_anywhere_is_what_has_come_of_it() {
        let whole = json!({"name": "É \"x\" \n😀", "n": -12.5, "ok": true, "of": [{"a": [1, 2]}, {"b": null}], "last": "end"});
        for text in [
            whole.to_string(),
            serde_json::to_string_pretty(&whole).unwrap(),
        ] {
            let by_hand = format!(r#"{{"tool": "submit", "args": {text}}}"#);
            assert_eq!(begun_value(&by_hand), Some(whole.clone()));
            assert_eq!(begun_value(&text), Some(whole.clone()));
            for n in (1..text.len()).filter(|n| text.is_char_boundary(*n)) {
                let v = begun_value(&text[..n]).unwrap_or_else(|| panic!("{}", &text[..n]));
                // Nothing in it that the whole does not have.
                for (k, had) in v.as_object().unwrap() {
                    match (had, &whole[k]) {
                        (Value::String(a), Value::String(b)) => assert!(b.starts_with(a), "{a}"),
                        (Value::Array(a), Value::Array(b)) => assert!(a.len() <= b.len()),
                        (a, b) => assert_eq!(a, b),
                    }
                }
            }
        }
        let cut = r#"{"whales": [{"name": "Blue", "m": 29}, {"name": "Fi"#;
        let so_far = json!({"whales": [{"name": "Blue", "m": 29}, {"name": "Fi"}]});
        assert_eq!(begun_value(cut), Some(so_far));
        assert_eq!(begun_value(r#"{"tool": "search"}"#), None);
        assert_eq!(begun_value("Well, "), None);
        assert_eq!(begun_value(&"[".repeat(500)), None);
    }

    #[test]
    fn an_answer_cut_anywhere_is_read_as_far_as_it_goes() {
        let whole = r#"{"reply": "Il était \"une\" fois\n\ud83d\ude00 fin"}"#;
        let text = "Il était \"une\" fois\n😀 fin";
        assert_eq!(begun_text(whole).as_deref(), Some(text));
        let mut last = 0;
        for n in whole.find(": \"").unwrap() + 3..whole.len() - 1 {
            if !whole.is_char_boundary(n) {
                continue;
            }
            let got = begun_text(&whole[..n]).unwrap_or_else(|| panic!("{}", &whole[..n]));
            assert!(text.starts_with(&got), "{got:?} of {:?}", &whole[..n]);
            assert!(got.len() >= last, "{got:?}");
            last = got.len();
        }
        assert_eq!(last, text.len());
        assert_eq!(begun_text("{\"rep"), None);
        assert_eq!(begun_text("{\"n\": 12"), None);
    }
}
