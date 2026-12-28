//! What a program does once, and what it may do twice.
//!
//! **Once by an input.** A tool said to be done `once by order` (in its
//! contract, or `once: [refund by order]` in its set) is called once for
//! each value of that input, whichever run asks. What was done is kept on
//! the board, in a section of its own beside the notes:
//!
//! ```text
//! { "once": { "care.refund": { "A-17": {state, key, run, at, updated,
//!     version, args, answer, reason, tries} } } }
//! ```
//!
//! `state` is `sent` (claimed by a run and sent, its answer not yet in),
//! `done` (answered: the answer is given back to whoever asks again) or
//! `failed` (the tool said it failed: it may have done its work, so the next
//! ask sends the same call again, under the same key). The key of such a
//! call is made from the first run that asked, the tool and the value, and
//! kept with it, so a service that honours `Idempotency-Key` sees the same
//! key from every run.
//!
//! **What may be done twice.** `leash check` says where a task that can be
//! tried again (by an `on fail`, or played again after a crash) is offered a
//! tool that acts and is not `once`; under `retries idempotent only` in the
//! policy, the compiler refuses it.

use crate::ast::{Action, Choice, File, Hook, Policy, Step, Task, Workflow, EVERY};
use crate::board::Board;
use crate::parts::{part, Part};
use serde_json::{json, Map, Value};

fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// The value an input names a thing by, as the text it is kept under:
/// none for a value that is not there.
pub fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        other => Some(other.to_string()),
    }
}

/// That of a call's inputs, by the name of the one it is done once by:
/// `order`, or a field of it (`bill.number`).
pub fn value_by(args: &Value, by: &str) -> Option<String> {
    let at = by.split('.').fold(args, |v, name| &v[name]);
    value_text(at)
}

/// What a run finds when it asks to do a thing once.
#[derive(Debug, Clone)]
pub enum Taken {
    /// Done already: the record, with its answer.
    Found(Value),
    /// Under way in another run, its answer not yet in.
    Busy(Value),
    /// This run sends it, under this key; the record is at this version.
    Go { key: String, version: u64 },
}

fn section(doc: &mut Value) -> &mut Map<String, Value> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let m = doc.as_object_mut().expect("an object");
    m.entry("once").or_insert_with(|| json!({}));
    m["once"].as_object_mut().expect("an object")
}

/// The part of the board one thing is kept in.
fn this(tool: &str, value: &str) -> Option<Vec<Part>> {
    Some(vec![part(&["once", tool, value])])
}

/// What is kept of one thing, without changing anything.
pub fn peek(board: &dyn Board, tool: &str, value: &str) -> Result<Option<Value>, String> {
    board
        .keep_at(&|_| this(tool, value), &mut |doc| {
            let mut copy = doc.clone();
            Ok(section(&mut copy)
                .get(tool)
                .and_then(|t| t.get(value))
                .cloned()
                .unwrap_or(Value::Null))
        })
        .map(|v| (!v.is_null()).then_some(v))
}

/// Claims the thing for this run, or finds it done or under way: one
/// transaction on the board. `void` is the version of a record that says
/// done and is not to be believed: the database it is of has no word of it.
#[allow(clippy::too_many_arguments)]
pub fn take(
    board: &dyn Board,
    tool: &str,
    by: &str,
    value: &str,
    run: &str,
    key: &str,
    args: &Value,
    with: Option<&str>,
    void: Option<u64>,
) -> Result<Taken, String> {
    let at = now();
    let out = board.keep_at(&|_| this(tool, value), &mut |doc| {
        let m = section(doc);
        let t = m
            .entry(tool)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("an object");
        let Some(r) = t.get_mut(value) else {
            t.insert(
                value.to_string(),
                json!({"state": "sent", "key": key, "run": run, "by": by, "args": args,
                    "at": at, "updated": at, "version": 1, "tries": 1}),
            );
            if let Some(with) = with {
                t[value]["with"] = json!(with);
            }
            return Ok(json!({"go": key, "version": 1}));
        };
        match r["state"].as_str() {
            Some("done") if void.is_none() || r["version"].as_u64() != void => {
                Ok(json!({"found": r.clone()}))
            }
            Some("sent") if r["run"] != run => Ok(json!({"busy": r.clone()})),
            // This run's own, cut before its answer came: the same call again.
            Some("sent") => Ok(json!({"go": r["key"], "version": r["version"]})),
            // Failed: it may have done its work. Sent again under its key, as
            // is what another database than this one was given.
            _ => {
                let version = r["version"].as_u64().unwrap_or(0) + 1;
                r["state"] = json!("sent");
                r["run"] = json!(run);
                r["updated"] = json!(at);
                r["version"] = json!(version);
                r["tries"] = json!(r["tries"].as_u64().unwrap_or(0) + 1);
                if let Some(with) = with {
                    r["with"] = json!(with);
                }
                Ok(json!({"go": r["key"], "version": version}))
            }
        }
    })?;
    Ok(if let Some(f) = out.get("found") {
        Taken::Found(f.clone())
    } else if let Some(b) = out.get("busy") {
        Taken::Busy(b.clone())
    } else {
        Taken::Go {
            key: out["go"].as_str().unwrap_or(key).to_string(),
            version: out["version"].as_u64().unwrap_or(1),
        }
    })
}

/// What the call answered: `Ok(answer)` (`fit` false when the answer was not
/// what its contract allows), or `Err(reason)`. Only the run that holds the
/// thing settles it. The version it is at afterwards.
pub fn settle(
    board: &dyn Board,
    tool: &str,
    value: &str,
    run: &str,
    answer: Result<(&str, bool), &str>,
) -> Result<u64, String> {
    let at = now();
    let v = board.keep_at(&|_| this(tool, value), &mut |doc| {
        let m = section(doc);
        let Some(r) = m.get_mut(tool).and_then(|t| t.get_mut(value)) else {
            return Ok(json!(0));
        };
        if r["state"] != "sent" || r["run"] != run {
            return Ok(r["version"].clone());
        }
        let version = r["version"].as_u64().unwrap_or(0) + 1;
        match answer {
            Ok((text, fit)) => {
                r["state"] = json!("done");
                r["answer"] = json!(text.chars().take(20_000).collect::<String>());
                r["fit"] = json!(fit);
                r["reason"] = Value::Null;
            }
            Err(why) => {
                r["state"] = json!("failed");
                r["reason"] = json!(why.chars().take(400).collect::<String>());
            }
        }
        r["updated"] = json!(at);
        r["version"] = json!(version);
        Ok(json!(version))
    })?;
    Ok(v.as_u64().unwrap_or(0))
}

/// Sets down that a thing is done, with its answer: what a test gives
/// (`given refund("A-17") = "refunded"`), and a person who did it by hand.
pub fn record(
    board: &dyn Board,
    tool: &str,
    value: &str,
    answer: &str,
    by: &str,
) -> Result<u64, String> {
    let at = now();
    let v = board.keep_at(&|_| this(tool, value), &mut |doc| {
        let m = section(doc);
        let t = m
            .entry(tool)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("an object");
        let version = t
            .get(value)
            .and_then(|r| r["version"].as_u64())
            .unwrap_or(0)
            + 1;
        t.insert(
            value.to_string(),
            json!({"state": "done", "key": "", "run": by, "answer": answer, "fit": true,
                "at": at, "updated": at, "version": version, "tries": 0}),
        );
        Ok(json!(version))
    })?;
    Ok(v.as_u64().unwrap_or(0))
}

/// What is kept, for one tool or for all: `[{tool, value, state, ...}]`.
pub fn list(board: &dyn Board, tool: Option<&str>) -> Result<Vec<Value>, String> {
    let all = board.keep_at(&|_| Some(vec![part(&["once"])]), &mut |doc| {
        let mut copy = doc.clone();
        Ok(Value::Object(section(&mut copy).clone()))
    })?;
    let mut out = vec![];
    for (t, things) in all.as_object().into_iter().flatten() {
        if tool.is_some_and(|w| w != t) {
            continue;
        }
        for (value, r) in things.as_object().into_iter().flatten() {
            let mut r = r.clone();
            r["tool"] = json!(t);
            r["value"] = json!(value);
            out.push(r);
        }
    }
    Ok(out)
}

/// Forgets what is kept of one thing, or of every thing of a tool: the next
/// run that asks does it again. How many were forgotten.
pub fn clear(board: &dyn Board, tool: &str, value: Option<&str>) -> Result<usize, String> {
    let n = board.keep_at(&|_| Some(vec![part(&["once", tool])]), &mut |doc| {
        let m = section(doc);
        let Some(t) = m.get_mut(tool).and_then(Value::as_object_mut) else {
            return Ok(json!(0));
        };
        let n = match value {
            Some(v) => usize::from(t.remove(v).is_some()),
            None => {
                let n = t.len();
                t.clear();
                n
            }
        };
        if t.is_empty() {
            m.remove(tool);
        }
        Ok(json!(n))
    })?;
    board.settle()?;
    Ok(n.as_u64().unwrap_or(0) as usize)
}

/// A tool's name as kept: the program's full name, from either.
fn full_name(file: &File, tool: &str) -> Result<String, String> {
    let full = if tool.contains('.') {
        tool.to_string()
    } else {
        file.full_tool(tool)
            .ok_or_else(|| format!("no tool `{tool}`"))?
    };
    match file.once_of(&full) {
        Some(Some(_)) => Ok(full),
        _ => Err(format!(
            "`{tool}` is not done `once by` an input: nothing of it is kept between runs"
        )),
    }
}

fn show(ms: &Value) -> String {
    ms.as_u64().map(crate::keep::show).unwrap_or_default()
}

/// `leash once <program> [tool] | clear <tool> [value]`
pub fn command(file: &File, board: &dyn Board, args: &[String]) -> Result<i32, String> {
    match args {
        [] | [_] if args.first().is_none_or(|a| a != "clear") => {
            let tool = args.first().map(|t| full_name(file, t)).transpose()?;
            let all = list(board, tool.as_deref())?;
            if all.is_empty() {
                println!("nothing is kept of what was done once");
            }
            for r in all {
                println!(
                    "{:<28} {:<16} {:<7} version {}  {} by {}{}",
                    r["tool"].as_str().unwrap_or(""),
                    r["value"].as_str().unwrap_or(""),
                    r["state"].as_str().unwrap_or(""),
                    r["version"],
                    show(&r["updated"]),
                    r["run"].as_str().unwrap_or(""),
                    match (
                        r["state"].as_str(),
                        r["answer"].as_str(),
                        r["reason"].as_str()
                    ) {
                        (Some("done"), Some(a), _) => format!(
                            "\n    answered: {}",
                            crate::expr::short(&Value::from(a), 120)
                        ),
                        (Some("failed"), _, Some(why)) => format!("\n    failed: {why}"),
                        _ => String::new(),
                    }
                );
            }
            Ok(0)
        }
        [word, tool, rest @ ..] if word == "clear" && rest.len() <= 1 => {
            let full = full_name(file, tool)?;
            let n = clear(board, &full, rest.first().map(String::as_str))?;
            println!("cleared {n} record(s) of `{full}`: the next run that asks does it again");
            Ok(0)
        }
        _ => Err("usage: leash once <program> [tool] | clear <tool> [value]".into()),
    }
}

/// The server's routes: `GET /once`, `GET /once/{tool}`, `DELETE
/// /once/{tool}` and `DELETE /once/{tool}/{value}`.
pub fn route(file: &File, board: &dyn Board, method: &str, segments: &[&str]) -> (u16, Value) {
    let failed = |m: String| (400, json!({"error": m}));
    match (method, segments) {
        ("GET", ["once"]) => match list(board, None) {
            Ok(l) => (200, json!({"once": l})),
            Err(m) => failed(m),
        },
        ("GET", ["once", tool]) => {
            match full_name(file, tool).and_then(|t| list(board, Some(&t))) {
                Ok(l) => (200, json!({"once": l})),
                Err(m) => failed(m),
            }
        }
        ("DELETE", ["once", tool, rest @ ..]) if rest.len() <= 1 => {
            match full_name(file, tool).and_then(|t| clear(board, &t, rest.first().copied())) {
                Ok(n) => (200, json!({"cleared": n})),
                Err(m) => failed(m),
            }
        }
        _ => (
            404,
            json!({"error": "no such route: GET /once[/{tool}], DELETE /once/{tool}[/{value}]"}),
        ),
    }
}

// ------------------------------------------------- what may be done twice

/// One task that can be tried again and is offered tools that act and are
/// not `once`.
struct Exposed {
    line: usize,
    task: String,
    why: String,
    /// (full name, how to say it is once)
    tools: Vec<(String, String)>,
    /// Tools nothing describes: whether they act is not known.
    unknown: Vec<(String, String)>,
}

/// Why the task can be tried again: what its `on fail`, its agent's, or a
/// workflow's around it says, nearest first.
fn retried_by(f: &File, t: &Task, around: &[&Workflow]) -> String {
    let tries = |acts: &[Action]| -> u32 {
        acts.iter()
            .map(|a| match a {
                Action::Retry(n) => *n,
                Action::Escalate(_) => 1,
                Action::Ask(_, _, c) if c.contains(&Choice::Retry) => 1,
                _ => 0,
            })
            .sum()
    };
    let said = |acts: &[Action], whose: String| -> String {
        let n: u32 = acts
            .iter()
            .map(|a| if let Action::Retry(n) = a { *n } else { 0 })
            .sum();
        if tries(acts) == 0 {
            format!("{whose} tries it no more, but a run resumed after a crash plays the attempt it cut again")
        } else if n > 0 {
            format!("{whose} tries it again (`retry {n}`)")
        } else {
            format!("{whose} tries it again (a person's `retry`, or `escalate to`)")
        }
    };
    if let Some(acts) = &t.on_fail {
        return said(acts, "its own `on fail`".into());
    }
    let agent = t.by.as_ref().map(|b| b.name.clone()).or_else(|| {
        around
            .last()
            .and_then(|w| w.body.agents.first())
            .map(|a| a.name.clone())
    });
    if let Some((name, acts)) = agent
        .as_ref()
        .and_then(|a| f.agent_policy(a).map(|acts| (a, acts)))
    {
        return said(acts, format!("the `on fail` of agent `{name}`"));
    }
    for w in around.iter().rev() {
        for h in &w.body.hooks {
            if let Hook::OnFail(acts, line) = h {
                return said(
                    acts,
                    format!("the `on fail` of workflow `{}` (line {line})", w.name),
                );
            }
        }
    }
    if around.first().is_some_and(|w| w.from_task) {
        return "it takes its `on fail` from the workflow that runs it, and with none the engine tries it three times".into();
    }
    "no `on fail` says otherwise, so the engine tries it three times".into()
}

fn walk<'f>(
    f: &'f File,
    steps: &'f [Step],
    around: &mut Vec<&'f Workflow>,
    out: &mut Vec<Exposed>,
) {
    for s in steps {
        match s {
            Step::Task(t) => {
                let mut tools = vec![];
                let mut unknown = vec![];
                for name in &t.tools {
                    let Some(full) = f.full_tool(name) else {
                        continue;
                    };
                    // A workflow offered as a tool that ended is read back by a
                    // later attempt, never begun again: it is done once.
                    if full.starts_with(&format!("{}.", crate::builtin::SET))
                        || full.starts_with(&format!("{}.", crate::offered::SET))
                        || f.is_once(&full)
                    {
                        continue;
                    }
                    let set = full.split('.').next().unwrap_or("").to_string();
                    if let Some(c) = f.contract(&full) {
                        if crate::taint::acts(c) {
                            let how = format!(
                                "write `once` in the contract of `{full}` (line {})",
                                c.line
                            );
                            tools.push((full, how));
                        }
                    } else if let Some((acts, _)) = f.short_contract(&full) {
                        if acts {
                            tools.push((full, String::new()));
                        }
                    } else {
                        let whole = name == EVERY;
                        let (it, acts) = match whole {
                            true => ("they only read", "they act"),
                            false => ("it only reads", "it acts"),
                        };
                        let list = crate::whole::list(std::slice::from_ref(name));
                        unknown.push((
                            full,
                            format!("tools `{set}` says nothing of it: write `reads: {list}` in tools `{set}` if {it}, or `once: {list}` if {acts}"),
                        ));
                    }
                }
                if !tools.is_empty() || !unknown.is_empty() {
                    out.push(Exposed {
                        line: t.line,
                        task: t.name.clone(),
                        why: retried_by(f, t, around),
                        tools,
                        unknown,
                    });
                }
            }
            Step::Workflow(w) => {
                around.push(w);
                walk(f, &w.body.steps, around, out);
                around.pop();
            }
            other => {
                for b in other.blocks() {
                    walk(f, b, around, out);
                }
            }
        }
    }
}

fn exposed(f: &File) -> Vec<Exposed> {
    let mut out = vec![];
    for w in &f.workflows {
        let mut around = vec![w];
        walk(f, &w.body.steps, &mut around, &mut out);
    }
    out
}

fn said(e: &Exposed, tools: &[(String, String)]) -> String {
    let names: Vec<String> = tools.iter().map(|(t, _)| format!("`{t}`")).collect();
    // The tools of one set are named in one `once:`.
    let mut sets: Vec<(String, Vec<String>)> = vec![];
    let mut how: Vec<String> = vec![];
    for (full, h) in tools {
        if h.is_empty() {
            let (set, name) = full.split_once('.').unwrap_or(("", full));
            match sets.iter_mut().find(|(s, _)| s == set) {
                Some((_, names)) => names.push(name.to_string()),
                None => sets.push((set.to_string(), vec![name.to_string()])),
            }
        } else {
            how.push(h.clone());
        }
    }
    for (set, names) in sets {
        how.push(format!(
            "write `once: {}` in tools `{set}`",
            crate::whole::list(&names)
        ));
    }
    format!(
        "task `{}` can be tried again: {}. It is offered {}, which {} and {} not `once`: a second attempt can do again what the first did. To do it once, {}; `once by <input>` keeps it done across runs too",
        e.task,
        e.why,
        names.join(", "),
        if tools.len() == 1 { "acts" } else { "act" },
        if tools.len() == 1 { "is" } else { "are" },
        how.join("; ")
    )
}

/// The calls that each try of a piece of work does anew (`try { ... } on
/// fail { retry 2 }`, a `run` with one): they act, are not `once`, no `undo`
/// right after them puts them right, and a step after them may fail.
fn anew(f: &File) -> Vec<(usize, String)> {
    struct Met<'f> {
        call: &'f crate::ast::CallStep,
        full: String,
        undone: bool,
        looped: bool,
        /// How many steps that may fail were met before it.
        nth: usize,
    }
    struct Walk<'f> {
        f: &'f File,
        met: Vec<Met<'f>>,
        steps: usize,
        within: Vec<&'f str>,
    }
    impl<'f> Walk<'f> {
        fn steps(&mut self, list: &'f [Step], looped: bool) {
            for (i, s) in list.iter().enumerate() {
                match s {
                    Step::Task(_) | Step::Ask(_) | Step::Ensure(..) | Step::Fail(_) => {
                        self.steps += 1
                    }
                    Step::Call(c) => {
                        self.steps += 1;
                        let Some(full) = self.f.full_tool(&c.tool) else {
                            continue;
                        };
                        let acts = match self.f.contract(&full) {
                            Some(c) => crate::taint::acts(c),
                            None => self.f.short_contract(&full).is_some_and(|(acts, _)| acts),
                        };
                        if acts && !self.f.is_once(&full) {
                            self.met.push(Met {
                                call: c,
                                full,
                                undone: matches!(list.get(i + 1), Some(Step::Undo(_))),
                                looped,
                                nth: self.steps,
                            });
                        }
                    }
                    Step::Run(r) if !r.background => {
                        let of = self.f.workflow(&r.target);
                        let of = of.filter(|w| !self.within.contains(&w.name.as_str()));
                        if let Some(w) = of {
                            self.within.push(&w.name);
                            self.steps(&w.body.steps, looped);
                            self.within.pop();
                        }
                    }
                    Step::Undo(_) | Step::Workflow(_) => {}
                    s => {
                        let again =
                            matches!(s, Step::Repeat(_) | Step::Listen(_) | Step::Stages(_))
                                || matches!(s, Step::For(f) if f.again.is_none());
                        for b in s.blocks() {
                            self.steps(b, looped || again);
                        }
                    }
                }
            }
        }
    }
    fn look<'f>(f: &'f File, list: &'f [Step], out: &mut Vec<(usize, String)>) {
        for s in list {
            if let Step::For(p) = s {
                let tries = |a: &Action| matches!(a, Action::Retry(n) if *n > 0);
                let again = p.again.as_ref().filter(|a| {
                    let of = |acts: &[Action]| acts.iter().any(tries);
                    of(&a.acts) || crate::failure::sections(&a.acts).iter().any(|s| of(s.acts))
                });
                if again.is_some() {
                    let mut w = Walk {
                        f,
                        met: vec![],
                        steps: 0,
                        within: vec![],
                    };
                    w.steps(&p.steps, false);
                    let steps = w.steps;
                    for m in w.met {
                        if m.undone || !(m.looped || m.nth < steps) {
                            continue;
                        }
                        let (what, line) = match p.held_run() {
                            Some(r) => (format!("`run {}`", r.target), p.line),
                            None => ("this `try`".to_string(), m.call.line),
                        };
                        out.push((line, format!(
                            "{what} is played again when it fails (`retry`), and each try that comes to `call {}` does it anew: `{}` acts. What puts it right stands right after it, `undo {{ ... }}`; or write `once` in its contract, and a later try is given what it answered",
                            m.call.tool, m.full
                        )));
                    }
                }
            }
            s.blocks().into_iter().for_each(|b| look(f, b, out));
        }
    }
    let mut out = vec![];
    for w in &f.workflows {
        look(f, &w.body.steps, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

/// `retries idempotent only`: what the compiler refuses.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let Some(at) = f.policy.iter().find_map(|p| match p {
        Policy::IdempotentRetries(l) => Some(*l),
        _ => None,
    }) else {
        return vec![];
    };
    let mut out = vec![];
    for (line, why) in anew(f) {
        out.push((
            line,
            format!("{why} (the policy says `retries idempotent only`, line {at})"),
        ));
    }
    for e in exposed(f) {
        if !e.tools.is_empty() {
            out.push((
                e.line,
                format!(
                    "{} (the policy says `retries idempotent only`, line {at})",
                    said(&e, &e.tools)
                ),
            ));
        }
        for (t, how) in &e.unknown {
            out.push((
                e.line,
                format!(
                    "task `{}` can be tried again, and is offered `{t}`, which may act: the policy says `retries idempotent only` (line {at}), and {how}",
                    e.task
                ),
            ));
        }
    }
    out
}

/// What `leash check` warns of, where the policy does not refuse it: each
/// task that can be tried again and is offered a tool that acts and is not
/// `once`. A tool nothing describes is not counted: whether it acts is not
/// known.
pub fn warnings(f: &File) -> Vec<(usize, String)> {
    if f.policy
        .iter()
        .any(|p| matches!(p, Policy::IdempotentRetries(_)))
    {
        return vec![];
    }
    exposed(f)
        .into_iter()
        .filter(|e| !e.tools.is_empty())
        .map(|e| (e.line, said(&e, &e.tools)))
        .chain(anew(f))
        .collect()
}
