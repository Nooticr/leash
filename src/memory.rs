//! What a program remembers of each subject from one run to the next: a
//! `memory` (a record per customer, per order), and a `session` (the last
//! turns of one conversation).
//!
//! Both live on the board, in the same section as notes and carried work
//! (`keep.rs`), under the same lock:
//!
//! ```text
//! { "memory": { name: { key: {value, version, at, by, erased} } } }
//! ```
//!
//! A task reads one subject as it begins (`reads: [customer(c.id)]`); the
//! value goes on the journal (`memory.read`) with its version, and the run
//! never asks the store again for what it has read. A task proposes what to
//! write (`remembers: customer(c.id) { language }`); the engine writes it
//! after every `ensure` of the task has passed, held to the version the run
//! read (`memory.written`). Erasing a subject writes a tombstone: a version
//! that holds nothing.

use crate::ast::{File, Keep, KeepOp, KeptRef, MemoryDecl, SessionDecl, Step, Task, Type};
use crate::parts::{part, Part};
use crate::redact::{self, Kind};
use serde_json::{json, Map, Value};

/// What a memory may hold of one subject, as JSON: a long message and its
/// answer, as a conversation holds them.
pub const LIMIT: usize = TALK;

/// What the turns of one conversation may weigh, as JSON; those that left its
/// window and wait to be summarized may weigh as much again. Past it the
/// oldest go: a conversation is never refused for being long.
pub const TALK: usize = 512 * 1024;

/// The turns a conversation keeps of `turns`, the oldest first: how many of
/// the first ones go, so that the rest is at most `window` and no heavier than
/// `TALK`. What was called for a turn goes before what was said in one, and a
/// last turn too heavy by itself is cut, saying so.
pub fn weigh(turns: &mut [Value], window: usize) -> usize {
    let size = |t: &Value| t.to_string().len() + 1;
    let mut from = turns.len().saturating_sub(window);
    let mut weight: usize = turns[from..].iter().map(size).sum();
    for turn in &mut turns[from..] {
        if weight <= TALK {
            return from;
        }
        let was = size(turn);
        if let Some(t) = turn.as_object_mut() {
            t.remove("calls");
        }
        weight -= was - size(turn);
    }
    while weight > TALK && from + 1 < turns.len() {
        weight -= size(&turns[from]);
        from += 1;
    }
    let Some(last) = turns.last_mut().filter(|_| weight > TALK) else {
        return from;
    };
    let told = ["user", "assistant"].map(|f| last[f].as_str().unwrap_or("").to_string());
    let mut kept = told.each_ref().map(|t| t.chars().count());
    while size(last) > TALK {
        let longer = usize::from(kept[1] > kept[0]);
        kept[longer] /= 2;
        let short: String = told[longer].chars().take(kept[longer]).collect();
        let whole = told[longer].chars().count();
        last[["user", "assistant"][longer]] =
            json!(format!("{short}… (cut: it was {whole} characters)"));
        if kept == [0, 0] {
            break;
        }
    }
    from
}

/// One change to what is remembered, or one question of it.
#[derive(Debug, Clone)]
pub enum Mop {
    /// What is held of a subject: `{value, version, erased}`. Changes nothing.
    Get { memory: String, key: String },
    /// The subjects of a memory. Changes nothing.
    List { memory: String },
    /// A run's write: only if the subject is still at the version the run
    /// read (a subject never written is at version 0).
    Put {
        memory: String,
        key: String,
        value: Value,
        expect: u64,
        run: String,
        /// What stood there before is part of the answer (`-> was`): of one
        /// asked again under its key, too.
        was: bool,
    },
    /// What one task remembers of several subjects: all of it is written, or
    /// none.
    PutAll(Vec<Mop>),
    /// A person forgets a subject: a tombstone, a version that holds nothing.
    Erase {
        memory: String,
        key: String,
        by: String,
    },
}

impl Mop {
    pub fn changes(&self) -> bool {
        matches!(self, Mop::Put { .. } | Mop::PutAll(_) | Mop::Erase { .. })
    }

    /// The subjects it speaks of (`Op::parts`).
    pub fn parts(&self) -> Vec<Part> {
        match self {
            Mop::Get { memory, key }
            | Mop::Put { memory, key, .. }
            | Mop::Erase { memory, key, .. } => {
                vec![part(&["memory", memory, key])]
            }
            Mop::List { memory } => vec![part(&["memory", memory])],
            Mop::PutAll(all) => all.iter().flat_map(Mop::parts).collect(),
        }
    }
}

/// What the retention rules say of one memory or session.
#[derive(Debug, Clone, Default)]
pub struct Rule {
    pub memory: String,
    pub keep: Option<u64>,
    pub redact: Vec<(Vec<Kind>, u64)>,
}

/// The rules of every memory and session of the program, in milliseconds.
pub fn rules(file: &File) -> Vec<Rule> {
    let ms = |d: &str| crate::expr::duration_ms(d).unwrap_or(0).max(0) as u64;
    let kinds = |ks: &[String]| -> Vec<Kind> { ks.iter().filter_map(|k| Kind::of(k)).collect() };
    let mut out = vec![];
    for m in &file.memories {
        out.push(Rule {
            memory: m.name.clone(),
            keep: m.keep.as_deref().map(ms),
            redact: m.redact.iter().map(|(k, d)| (kinds(k), ms(d))).collect(),
        });
    }
    for s in &file.sessions {
        out.push(Rule {
            memory: s.name.clone(),
            keep: s.keep.as_deref().map(ms),
            redact: s.redact.iter().map(|(k, d)| (kinds(k), ms(d))).collect(),
        });
    }
    out.retain(|r| r.keep.is_some() || !r.redact.is_empty());
    out
}

fn table<'a>(m: &'a mut Map<String, Value>, memory: &str) -> &'a mut Map<String, Value> {
    if !m.get("memory").is_some_and(Value::is_object) {
        m.insert("memory".into(), json!({}));
    }
    m["memory"]
        .as_object_mut()
        .unwrap()
        .entry(memory)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .unwrap()
}

/// Whether a subject may be written: it is where the run read it, and what
/// it would hold is not too much. Answers the version it is at.
fn may_put(m: &mut Map<String, Value>, op: &Mop) -> Result<u64, String> {
    let Mop::Put {
        memory,
        key,
        value,
        expect,
        ..
    } = op
    else {
        return Ok(0);
    };
    let held = table(m, memory).get(key);
    let version = held.map_or(0, |h| h["version"].as_u64().unwrap_or(0));
    if *expect != version {
        let by = held.and_then(|h| h["by"].as_str()).unwrap_or("a person");
        let at = held
            .and_then(|h| h["at"].as_u64())
            .map(crate::keep::show)
            .unwrap_or_default();
        let what = if held.is_some_and(|h| h["erased"] == true) {
            "erased"
        } else {
            "wrote"
        };
        return Err(format!(
            "another run or a person {what} `{memory}` for `{key}` while this one was playing: {by}, at {at}, made it version {version}, and this run read version {expect}. Nothing was written; start the run again to read what is there now"
        ));
    }
    let talk = value["turns"].is_array()
        && (value.as_object()).is_some_and(|o| o.keys().all(|k| k == "turns" || k == "leaving"));
    let most = if talk { 2 * TALK + 1024 } else { LIMIT };
    if value.to_string().len() > most {
        return Err(format!(
            "`{memory}` for `{key}` would hold more than {} KB: a memory is what the next run must know, not a record of what happened (the journal is that)",
            most / 1024
        ));
    }
    Ok(version)
}

/// Carries `op` out on the kept section.
pub fn apply(m: &mut Map<String, Value>, op: &Mop, now: u64) -> Result<Value, String> {
    match op {
        Mop::Get { memory, key } => {
            let held = table(m, memory).get(key).cloned();
            Ok(match held {
                Some(h) => json!({
                    "value": h["value"], "version": h["version"], "erased": h["erased"] == true,
                    "at": h["at"], "by": h["by"],
                }),
                None => json!({"value": null, "version": 0, "erased": false}),
            })
        }
        Mop::List { memory } => {
            let t = table(m, memory);
            let mut all: Vec<Value> = t
                .iter()
                .map(|(k, h)| {
                    json!({"key": k, "value": h["value"], "version": h["version"],
                        "erased": h["erased"] == true, "at": h["at"], "by": h["by"]})
                })
                .collect();
            all.sort_by_key(|v| v["key"].as_str().unwrap_or("").to_string());
            Ok(Value::Array(all))
        }
        Mop::Put {
            memory,
            key,
            value,
            run,
            was,
            ..
        } => {
            let version = may_put(m, op)?;
            let before = table(m, memory).insert(
                key.clone(),
                json!({"value": value, "version": version + 1, "at": now, "by": run}),
            );
            let mut said = json!({"version": version + 1});
            if *was {
                said["was"] = before.map_or(Value::Null, |mut b| b["value"].take());
            }
            Ok(said)
        }
        Mop::PutAll(all) => {
            // All of them may be written before one of them is.
            let mut at = vec![];
            for one in all {
                if let Mop::Put { memory, key, .. } = one {
                    if at.contains(&(memory, key)) {
                        return Err(format!(
                            "`{memory}` for `{key}` is written twice by one task: say it in one `remembers`"
                        ));
                    }
                    at.push((memory, key));
                }
                may_put(m, one)?;
            }
            let done: Result<Vec<Value>, String> =
                all.iter().map(|one| apply(m, one, now)).collect();
            Ok(Value::Array(done?))
        }
        Mop::Erase { memory, key, by } => {
            let t = table(m, memory);
            let held = t.get(key).cloned();
            let version = held
                .as_ref()
                .map_or(0, |h| h["version"].as_u64().unwrap_or(0));
            let existed = held
                .as_ref()
                .is_some_and(|h| h["erased"] != true && !h["value"].is_null());
            t.insert(
                key.clone(),
                json!({"value": null, "version": version + 1, "at": now, "by": by, "erased": true}),
            );
            Ok(json!({"version": version + 1, "existed": existed}))
        }
    }
}

/// `keep` and `redact`, carried out. Answers how many subjects were dropped
/// and how many were scrubbed.
pub fn sweep(m: &mut Map<String, Value>, rules: &[Rule], now: u64) -> (usize, usize) {
    let (mut dropped, mut scrubbed) = (0, 0);
    for rule in rules {
        let t = table(m, &rule.memory);
        let age = |h: &Value| now.saturating_sub(h["at"].as_u64().unwrap_or(0));
        if let Some(keep) = rule.keep {
            let old: Vec<String> = t
                .iter()
                .filter(|(_, h)| age(h) >= keep)
                .map(|(k, _)| k.clone())
                .collect();
            for k in old {
                t.remove(&k);
                dropped += 1;
            }
        }
        for h in t.values_mut() {
            let kinds: Vec<Kind> = rule
                .redact
                .iter()
                .filter(|(_, after)| age(h) >= *after)
                .flat_map(|(k, _)| k.iter().copied())
                .collect();
            if kinds.is_empty() {
                continue;
            }
            let mut touched = false;
            redact::walk(&mut h["value"], &mut |s| {
                let t = redact::personal(s, &kinds);
                touched |= t != s;
                t
            });
            scrubbed += touched as usize;
        }
    }
    (dropped, scrubbed)
}

// ---- what a subject is before anyone has written it ----

/// The value a type is when nothing was written: nothing in a text, zero,
/// false, an empty list, none.
pub fn blank(ty: &Type, f: &File, depth: usize) -> Option<Value> {
    if depth > 4 {
        return None;
    }
    match f.under(ty) {
        Type::Text => Some(json!("")),
        Type::Int | Type::Number => Some(json!(0)),
        Type::Bool => Some(json!(false)),
        Type::List(_) => Some(json!([])),
        Type::Map(_) => Some(json!({})),
        Type::Optional(_) => Some(Value::Null),
        Type::Named(n) => {
            let d = f.type_decl(n)?;
            if d.fields.is_empty() || !d.variants.is_empty() || !d.choices.is_empty() {
                return None;
            }
            let mut o = Map::new();
            for (name, t) in &d.fields {
                let its = match d.held.usually(name) {
                    Some(v) => v.clone(),
                    None => blank(t, f, depth + 1)?,
                };
                o.insert(name.clone(), its);
            }
            Some(Value::Object(o))
        }
        _ => None,
    }
}

/// What a memory holds of a subject that has none: every field blank, and
/// the field that names it the key.
pub fn start(m: &MemoryDecl, f: &File, key: &str) -> Option<Value> {
    let mut v = blank(&m.ty, f, 0)?;
    let by_int = matches!(
        &m.ty,
        Type::Named(n) if f.type_decl(n).is_some_and(|d| d.fields.iter().any(|(x, t)| *x == m.by && *f.under(t) == Type::Int))
    );
    v[m.by.as_str()] = if by_int {
        key.parse::<i64>().map(Value::from).unwrap_or(json!(0))
    } else {
        json!(key)
    };
    Some(v)
}

/// The type of one turn of a session, made once the program is whole.
/// Answers what is wrong: a type of the program that has its name.
pub fn derive_types(file: &mut File) -> Vec<String> {
    let mut made = vec![];
    let mut wrong = vec![];
    for s in &file.sessions {
        match file.types.iter().find(|t| t.name == s.turn_type()) {
            Some(t) if t.line == s.line && t.fields.len() == turn_of(s).fields.len() => continue,
            Some(_) => wrong.push(format!(
                "line {}: session `{}` gives its turns a type, `{}`, and the program already has a type of that name: choose another name for the session",
                s.line,
                s.name,
                s.turn_type()
            )),
            None => made.push(turn_of(s)),
        }
    }
    file.types.extend(made);
    wrong
}

fn turn_of(s: &SessionDecl) -> crate::ast::TypeDecl {
    if s.lessons {
        let fields = ["refused", "reason", "source", "better"];
        return crate::ast::TypeDecl {
            held: Default::default(),
            guards: vec![],
            from: None,
            name: s.turn_type(),
            params: vec![],
            labels: vec![],
            origin: None,
            fields: fields.iter().map(|f| (f.to_string(), Type::Text)).collect(),
            docs: vec![
                ("refused".into(), "the result that was refused".into()),
                ("reason".into(), "why it was refused".into()),
                (
                    "source".into(),
                    "who refused it: `judge`, `ensure` or `owner`".into(),
                ),
                (
                    "better".into(),
                    "what the owner put in its place, if they did".into(),
                ),
            ],
            choices: vec![],
            // A model wrote the result and the judge's reason; a person
            // wrote the rest, and may have pasted anything.
            untrusted: fields.iter().map(|f| f.to_string()).collect(),
            variants: vec![],
            line: s.line,
        };
    }
    let mut turn = crate::ast::TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: s.turn_type(),
        params: vec![],
        labels: vec![],
        origin: None,
        fields: vec![
            ("user".to_string(), Type::Text),
            ("assistant".to_string(), Type::Text),
        ],
        docs: vec![
            ("user".into(), "what was said to the agent".into()),
            ("assistant".into(), "what the agent answered".into()),
        ],
        choices: vec![],
        // What a conversation holds is what someone outside said, and what
        // a model made of it.
        untrusted: vec!["user".to_string(), "assistant".to_string()],
        variants: vec![],
        line: s.line,
    };
    if s.names {
        for (name, doc) in [
            ("from", "who said it to the agent, where somebody did"),
            ("by", "which agent answered"),
        ] {
            let ty = Type::Optional(Box::new(Type::Text));
            turn.fields.push((name.to_string(), ty));
            turn.docs.push((name.to_string(), doc.into()));
        }
        // Whoever speaks may have typed their name.
        turn.untrusted.push("from".to_string());
    }
    if s.calls {
        let calls = "calls".to_string();
        turn.fields
            .push((calls.clone(), Type::Optional(Box::new(Type::Text))));
        let doc = "the calls the agent made for it, and what they answered";
        turn.docs.push((calls.clone(), doc.into()));
        turn.untrusted.push(calls);
    }
    turn
}

/// The type a name of the kept kind has where a task reads it: a memory is
/// a record of its type, a session a list of turns.
pub fn read_type(f: &File, name: &str) -> Option<Type> {
    if let Some(m) = f.memory(name) {
        return Some(m.ty.clone());
    }
    f.session(name)
        .map(|s| Type::List(Box::new(Type::Named(s.turn_type()))))
}

/// The key a value stands for: a text or a number, as text.
pub fn key_of(v: &Value) -> Result<String, String> {
    match v {
        Value::String(s) if !s.is_empty() => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::String(_) => Err("its key is empty, and a subject needs one".into()),
        other => Err(format!(
            "its key is {other}, which cannot name a subject (a text or a number does)"
        )),
    }
}

// ---- what the compiler refuses ----

/// The steps of every workflow, nested ones too, with the tasks among them.
pub fn tasks(f: &File) -> Vec<&Task> {
    let mut out = vec![];
    for w in &f.workflows {
        tasks_of(&w.body.steps, &mut out);
    }
    out
}

/// The steps of every workflow that read or write what is kept.
fn keeps(f: &File) -> Vec<&Keep> {
    fn walk<'a>(steps: &'a [Step], out: &mut Vec<&'a Keep>) {
        for s in steps {
            if let Step::Keep(k) = s {
                out.push(k);
            }
            if let Step::Workflow(w) = s {
                walk(&w.body.steps, out);
            }
            for b in s.blocks() {
                walk(b, out);
            }
        }
    }
    let mut out = vec![];
    for w in &f.workflows {
        walk(&w.body.steps, &mut out);
    }
    out
}

fn tasks_of<'a>(steps: &'a [Step], out: &mut Vec<&'a Task>) {
    for s in steps {
        match s {
            Step::Task(t) => out.push(t),
            Step::Workflow(w) => tasks_of(&w.body.steps, out),
            _ => {}
        }
        for b in s.blocks() {
            tasks_of(b, out);
        }
    }
}

/// The task an event speaks of by its path, `main/leg[1]/title`: that of the
/// workflow it stands in, where another one has a task of the same name.
pub fn task_at<'a>(f: &'a File, path: &str) -> Option<&'a Task> {
    let mut parts = path.rsplit('/').map(|p| p.split('[').next().unwrap_or(p));
    let name = parts.next()?;
    let mut all = vec![];
    if let Some(w) = parts.find_map(|p| f.workflow(p)) {
        tasks_of(&w.body.steps, &mut all);
    }
    all.extend(tasks(f));
    all.into_iter().find(|t| t.name == name)
}

/// The step that gives one of several under that name, which a test may say:
/// `hold desk(one of team) -> who { ... }`.
pub fn given_by<'a>(f: &'a File, name: &str) -> Option<&'a crate::ast::Hold> {
    one_of(f, |h| h.who.as_deref() == Some(name))
}

/// The first `hold` of the program that is as wanted, nested ones too.
pub fn one_of(f: &File, wanted: impl Fn(&crate::ast::Hold) -> bool) -> Option<&crate::ast::Hold> {
    fn walk<'a>(
        steps: &'a [Step],
        wanted: &dyn Fn(&crate::ast::Hold) -> bool,
    ) -> Option<&'a crate::ast::Hold> {
        steps.iter().find_map(|s| match s {
            Step::Hold(h) if wanted(h) => Some(h),
            Step::Workflow(w) => walk(&w.body.steps, wanted),
            _ => s.blocks().into_iter().find_map(|b| walk(b, wanted)),
        })
    }
    let mut all = f.workflows.iter();
    all.find_map(|w| walk(&w.body.steps, &wanted))
}

/// What the program makes of that name that a test may say: `let id =
/// uuid()`, `let n = random(1, 6)`, `let me = run_id()`.
pub fn made<'a>(f: &'a File, name: &str) -> Option<&'a crate::ast::Made> {
    use crate::ast::Making::{
        Chance, Id, Least, Present, Run, Seeded, Setting, This, Turn, Version, Worked,
    };
    fn walk<'a>(steps: &'a [Step], name: &str) -> Option<&'a crate::ast::Made> {
        let said = |u: &crate::ast::Made| {
            !u.keys.is_empty()
                || matches!(
                    u.what,
                    Id | Chance
                        | Seeded
                        | Turn
                        | Least
                        | Worked
                        | Present
                        | Run
                        | Version
                        | This
                        | Setting
                )
        };
        steps.iter().find_map(|s| {
            match s {
                Step::Made(u) if u.name == name && said(u) => return Some(u),
                Step::Workflow(w) => return walk(&w.body.steps, name),
                _ => {}
            }
            s.blocks().into_iter().find_map(|b| walk(b, name))
        })
    }
    let mut all = f.workflows.iter();
    all.find_map(|w| walk(&w.body.steps, name))
}

/// The name of a step the engine makes a value at: the workflows it stands in,
/// from the outside in, and what the value is called (`main/assign/who`).
pub fn place_of(f: &File, made: &crate::ast::Made) -> String {
    fn walk(steps: &[Step], made: &crate::ast::Made) -> Option<String> {
        steps.iter().find_map(|s| match s {
            Step::Made(u) if std::ptr::eq(u, made) => Some(u.name.clone()),
            Step::Workflow(w) => {
                walk(&w.body.steps, made).map(|under| format!("{}/{under}", w.name))
            }
            _ => s.blocks().into_iter().find_map(|b| walk(b, made)),
        })
    }
    let mut all = f.workflows.iter();
    all.find_map(|w| walk(&w.body.steps, made).map(|under| format!("{}/{under}", w.name)))
        .unwrap_or_else(|| made.name.clone())
}

/// Every `ask` step of the program, nested ones too.
pub fn asks(f: &File) -> Vec<&crate::ast::AskStep> {
    fn walk<'a>(steps: &'a [Step], out: &mut Vec<&'a crate::ast::AskStep>) {
        for s in steps {
            match s {
                Step::Ask(a) => out.push(a),
                Step::Workflow(w) => walk(&w.body.steps, out),
                _ => {}
            }
            for b in s.blocks() {
                walk(b, out);
            }
        }
    }
    let mut out = vec![];
    for w in &f.workflows {
        walk(&w.body.steps, &mut out);
    }
    out
}

fn blank_why(ty: &Type, f: &File, depth: usize) -> Option<String> {
    match ty {
        Type::Text
        | Type::Int
        | Type::Number
        | Type::Bool
        | Type::List(_)
        | Type::Map(_)
        | Type::Optional(_) => None,
        Type::Named(n) => match f.type_decl(n) {
            // A blank that its own type would refuse is no blank.
            Some(d) if d.held.is.is_some() => match blank(ty, f, 0) {
                Some(v) if crate::expr::conform(&v, ty, f).is_ok() => None,
                Some(_) => Some(format!(
                    "`{n}` is held to more than a blank is: make it `{n}?`"
                )),
                None => blank_why(f.under(ty), f, depth + 1),
            },
            Some(d) if !d.choices.is_empty() => Some(format!(
                "`{n}` is one of a few texts, which has no value before one is written: make it `{n}?`"
            )),
            Some(d) if !d.variants.is_empty() => Some(format!(
                "`{n}` is an enum, which has no value before one is written: make it `{n}?`"
            )),
            Some(d) if depth < 4 => (d.fields.iter())
                .filter(|(n, _)| d.held.usually(n).is_none())
                .find_map(|(_, t)| blank_why(t, f, depth + 1)),
            _ => None,
        },
        other => Some(format!(
            "a {} has no value before one is written: make it optional (`{}?`)",
            crate::expr::type_name(other),
            crate::expr::type_name(other)
        )),
    }
}

/// What the compiler refuses of memories, sessions, and what tasks say of
/// them: each with its line.
/// What is wrong with naming `by` where texts are compared by meaning
/// (`index: meaning by`, `recall by`): it is an agent that `does:
/// embedding`, served by the engine or a server that speaks OpenAI's API.
pub fn embedder_problem(f: &File, by: &str) -> Option<String> {
    let Some(a) = f.agent(by) else {
        return Some(format!(
            "no agent of that name{}",
            crate::check::near(by, f.agents.iter().map(|a| a.name.as_str()))
        ));
    };
    (a.does != Some(crate::catalogue::Kind::Embedding)).then(|| {
        format!(
            "`{by}` {}: name an agent that turns texts into numbers (`model: hub::embedding::nomic_embed_v1_5`, or `does: embedding`)",
            a.does.unwrap_or(crate::catalogue::Kind::Text).says()
        )
    })
}

pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = vec![];
    let mut names: Vec<(&str, usize, &str)> = vec![];
    for m in &f.memories {
        names.push((&m.name, m.line, "memory"));
    }
    for s in &f.sessions {
        names.push((&s.name, s.line, "session"));
    }
    for k in &f.knowledge {
        names.push((&k.name, k.line, "knowledge"));
    }
    for (i, (n, line, kind)) in names.iter().enumerate() {
        if names[..i].iter().any(|(m, _, _)| m == n) {
            out.push((*line, format!("{kind} `{n}`: the name is already taken by another memory, session or knowledge source")));
        }
        if f.queue(n).is_some()
            || f.metric(n).is_some()
            || f.texts.iter().any(|t| &t.name == n)
            || f.context.iter().any(|c| c == n)
            || f.shared(n).is_some()
            || matches!(*n, "today" | "started" | "result")
            || f.workflows.iter().any(|w| {
                w.params.iter().any(|p| &p.name == n) || w.body.notes.iter().any(|x| &x.name == n)
            })
        {
            out.push((
                *line,
                format!("{kind} `{n}`: the name is also a queue, a figure, a text, an input or a note: choose another"),
            ));
        }
    }
    let kinds_ok = |kinds: &[String], line: usize, out: &mut Vec<(usize, String)>| {
        for k in kinds {
            if Kind::of(k).is_none() {
                out.push((
                    line,
                    format!("`redact {k}`: the kinds are emails, phones, cards, ibans and ssns"),
                ));
            }
        }
    };
    for m in &f.memories {
        for (k, _) in &m.redact {
            kinds_ok(k, m.line, &mut out);
        }
        let Type::Named(base) = &m.ty else {
            out.push((
                m.line,
                format!(
                    "memory `{}`: what is remembered of a subject is a record: a type with fields",
                    m.name
                ),
            ));
            continue;
        };
        match f.type_decl(base) {
            Some(t)
                if !t.fields.is_empty()
                    && t.variants.is_empty()
                    && t.choices.is_empty()
                    && t.params.is_empty() =>
            {
                match t.fields.iter().find(|(n, _)| n == &m.by) {
                    None => out.push((
                        m.line,
                        format!("memory `{}` names its subjects by `{}`, and `{base}` has no such field", m.name, m.by),
                    )),
                    Some((_, ty)) if !matches!(f.under(ty), Type::Text | Type::Int) => out.push((
                        m.line,
                        format!("memory `{}`: `{base}.{}` names a subject, so it is a Text or an Int", m.name, m.by),
                    )),
                    _ => {}
                }
                for (n, ty) in t.fields.iter().filter(|(n, _)| n != &m.by) {
                    if t.held.usually(n).is_some() {
                        continue;
                    }
                    if let Some(why) = blank_why(ty, f, 0) {
                        out.push((
                            m.line,
                            format!("memory `{}`: field `{n}` of `{base}`: {why} (a subject is read before anything was written about it, and every field then has a blank)", m.name),
                        ));
                    }
                }
            }
            _ => out.push((
                m.line,
                format!(
                    "memory `{}`: `{base}` is not a record type declared in the program",
                    m.name
                ),
            )),
        }
    }
    for m in &f.memories {
        if let Some(by) = &m.recall {
            if let Some(why) = embedder_problem(f, by) {
                out.push((
                    m.line,
                    format!("memory `{}`: `recall by {by}`: {why}", m.name),
                ));
            }
            let Type::Named(base) = &m.ty else { continue };
            let fields = f.type_decl(base).map(|t| &t.fields);
            for of in &m.recall_of {
                if fields.is_some_and(|fs| !fs.iter().any(|(n, _)| n == of)) {
                    out.push((
                        m.line,
                        format!("memory `{}`: `recall by {by} of {of}`: `{base}` has no field `{of}`: after `of` come the fields that a question is compared with", m.name),
                    ));
                }
            }
        }
    }
    for s in &f.sessions {
        for (k, _) in &s.redact {
            kinds_ok(k, s.line, &mut out);
        }
    }
    for k in &f.knowledge {
        crate::knowledge::check_decl(f, k, &mut out);
    }
    // `ask ... { teaches: task }`: the task must learn from a `lessons`
    // store, or what the person says has nowhere to go.
    for a in asks(f) {
        let Some((name, line)) = &a.teaches else {
            continue;
        };
        match tasks(f).into_iter().find(|t| &t.name == name) {
            None => out.push((
                *line,
                format!(
                    "`teaches: {name}`: the program has no task of that name{}",
                    crate::check::near(name, tasks(f).into_iter().map(|t| t.name.as_str()))
                ),
            )),
            Some(t) if t.kept.learns.is_none() => out.push((
                *line,
                format!("`teaches: {name}`: task `{name}` does not learn (`learns: some_lessons`), so there is nowhere to keep what is said"),
            )),
            _ => {}
        }
    }
    // What tasks and steps say of them.
    steps_ok(f, &mut out);
    for t in tasks(f) {
        let k = &t.kept;
        if k.is_empty() {
            continue;
        }
        let mut read: Vec<(&str, &str)> = vec![];
        for r in &k.reads {
            if f.memory(&r.name).is_none() && f.session(&r.name).is_none() {
                out.push((
                    r.line,
                    format!(
                        "task `{}`: `reads: {}(...)`: no memory or session of that name{}",
                        t.name,
                        r.name,
                        crate::check::near(
                            &r.name,
                            f.memories
                                .iter()
                                .map(|m| m.name.as_str())
                                .chain(f.sessions.iter().map(|s| s.name.as_str()))
                        )
                    ),
                ));
            } else if r.similar.is_some() && !can_recall(f, r) {
                out.push((
                    r.line,
                    format!(
                        "task `{}`: `reads: {}`: {}",
                        t.name,
                        r.shown(),
                        no_recall(f, r)
                    ),
                ));
            } else if let Some(why) = keeps_none_leaving(f, r) {
                out.push((
                    r.line,
                    format!(
                        "task `{}`: `reads: {}({}) leaving`: {why}",
                        t.name, r.name, r.src
                    ),
                ));
            } else if read.iter().any(|(n, _)| *n == r.name) {
                out.push((
                    r.line,
                    format!(
                        "task `{}` reads `{}` twice: a task reads one subject of each",
                        t.name, r.name
                    ),
                ));
            } else if r.leaving {
                // The turns it summarizes are let go once it has passed its
                // checks: what it made of them must be kept somewhere.
                if !k.remembers.iter().any(|w| f.memory(&w.name).is_some()) {
                    out.push((
                        r.line,
                        format!(
                            "task `{}` reads the turns leaving `{}` and keeps nothing of them: they are let go once it is done, so write what it made of them to a memory (`remembers: notes({}) {{ summary: ... }}`)",
                            t.name, r.name, r.src
                        ),
                    ));
                }
                read.push((&r.name, "\u{0}leaving"));
            } else if r.similar.is_none() {
                read.push((&r.name, &r.src));
            } else {
                // Recalled, not read for a key: nothing to write back to.
                read.push((&r.name, "\u{0}similar"));
            }
        }
        if let Some(l) = &k.learns {
            match f.session(&l.store) {
                Some(s) if s.lessons => {}
                Some(_) => out.push((
                    l.line,
                    format!("task `{}`: `learns: {}`: `{}` is a session of conversations, not `lessons`: declare `lessons {} {{ window 5 }}`", t.name, l.store, l.store, l.store),
                )),
                None => out.push((
                    l.line,
                    format!(
                        "task `{}`: `learns: {}`: no `lessons` of that name{}",
                        t.name,
                        l.store,
                        crate::check::near(&l.store, f.sessions.iter().filter(|s| s.lessons).map(|s| s.name.as_str()))
                    ),
                )),
            }
            if t.ensures.is_empty() {
                out.push((
                    l.line,
                    format!(
                        "task `{}` learns from refusals and has no `ensure` to refuse anything",
                        t.name
                    ),
                ));
            }
        }
        for r in &k.remembers {
            if f.session(&r.name).is_some_and(|s| s.lessons) {
                out.push((
                    r.line,
                    format!("task `{}`: `remembers: {}`: a `lessons` store is written by the engine, from what is refused: use `learns: {}`", t.name, r.name, r.name),
                ));
                continue;
            }
            let mem = f.memory(&r.name);
            let ses = f.session(&r.name);
            if mem.is_none() && ses.is_none() {
                out.push((
                    r.line,
                    format!(
                        "task `{}`: `remembers: {}(...)`: no memory or session of that name",
                        t.name, r.name
                    ),
                ));
                continue;
            }
            match read.iter().find(|(n, _)| *n == r.name) {
                Some((_, "\u{0}leaving")) => out.push((
                    r.line,
                    format!(
                        "task `{}` reads the turns leaving `{}` and adds one: a task that summarizes a conversation does not also take part in it",
                        t.name, r.name
                    ),
                )),
                Some((_, "\u{0}similar")) => out.push((
                    r.line,
                    format!(
                        "task `{}` recalls `{}` by meaning and writes `{}({})`: a write is held to the one subject the task read for its key, and a recall reads several",
                        t.name, r.name, r.name, r.src
                    ),
                )),
                None => out.push((
                    r.line,
                    format!(
                        "task `{}` writes `{}` without reading it: a write is held to the version the task read, so add `{}({})` to its `reads`",
                        t.name, r.name, r.name, r.src
                    ),
                )),
                Some((_, src)) if *src != r.src => out.push((
                    r.line,
                    format!(
                        "task `{}` reads `{}({src})` and writes `{}({})`: a task writes the subject it read",
                        t.name, r.name, r.name, r.src
                    ),
                )),
                _ => {}
            }
            fields_ok(f, r, "remembers: ", &mut out);
        }
        for n in &k.knows {
            if f.knowledge_of(&n.source).is_none() {
                out.push((
                    n.line,
                    format!(
                        "task `{}`: `knows: [{}]`: no knowledge source of that name{}",
                        t.name,
                        n.source,
                        crate::check::near(&n.source, f.knowledge.iter().map(|k| k.name.as_str()))
                    ),
                ));
            }
        }
        let mut seen: Vec<&str> = vec![];
        for n in &k.knows {
            if seen.contains(&n.source.as_str()) {
                out.push((
                    n.line,
                    format!("task `{}` knows `{}` twice", t.name, n.source),
                ));
            }
            seen.push(&n.source);
        }
    }
    out
}

/// The fields a write names: each once, and of the type; a turn whole.
fn fields_ok(f: &File, r: &crate::ast::Remembers, how: &str, out: &mut Vec<(usize, String)>) {
    let mut seen: Vec<&str> = vec![];
    for (field, _, _) in &r.fields {
        if seen.contains(&field.as_str()) {
            out.push((
                r.line,
                format!("`{how}{}`: `{field}` is written twice", r.name),
            ));
        }
        seen.push(field);
    }
    if let Some(m) = f.memory(&r.name) {
        if let Type::Named(base) = &m.ty {
            if let Some(d) = f.type_decl(base) {
                for (field, _, _) in &r.fields {
                    if *field == m.by {
                        out.push((r.line, format!("`{how}{}`: `{field}` names the subject, which the key already says", r.name)));
                    } else if !d.fields.iter().any(|(n, _)| n == field) {
                        out.push((
                            r.line,
                            format!(
                                "`{how}{}`: `{base}` has no field `{field}`{}",
                                r.name,
                                crate::check::near(field, d.fields.iter().map(|(n, _)| n.as_str()))
                            ),
                        ));
                    }
                }
            }
        }
    }
    if f.session(&r.name).is_some() {
        let mut said: Vec<&str> = r.fields.iter().map(|(n, _, _)| n.as_str()).collect();
        // Those of the task are the engine's to write; a step may say them.
        let s = f.session(&r.name).filter(|_| how == "remember ");
        if s.is_some_and(|s| s.calls) {
            said.retain(|n| *n != "calls");
        }
        if f.session(&r.name).is_some_and(|s| s.names) {
            said.retain(|n| *n != "from" && (*n != "by" || s.is_none()));
        }
        if said.len() != 2 || !said.contains(&"user") || !said.contains(&"assistant") {
            out.push((
                        r.line,
                        format!("`{how}{}`: a turn of a session is `{{ user: ..., assistant: ... }}`: what was said, and what the agent answered", r.name),
                    ));
        }
    }
}

/// Whether several subjects of it may be read as `r` says.
/// Why nothing waits there to be summarized, where turns that left a window
/// are read (`chat(t) leaving`).
fn keeps_none_leaving(f: &File, r: &KeptRef) -> Option<String> {
    if !r.leaving {
        return None;
    }
    match f.session(&r.name) {
        Some(s) if s.summarized => None,
        Some(s) if !s.lessons => Some(format!(
            "session `{}` lets the turns that leave its window go; say `summarized` in its braces to keep them until a task has read them",
            r.name
        )),
        _ => Some("only a session that is `summarized` keeps the turns that leave its window".into()),
    }
}

fn can_recall(f: &File, r: &KeptRef) -> bool {
    f.memory(&r.name)
        .is_some_and(|m| r.any || m.recall.is_some())
}

fn no_recall(f: &File, r: &KeptRef) -> String {
    match f.memory(&r.name) {
        Some(_) => format!(
            "memory `{}` says what compares its subjects by meaning: `recall by <agent>` in its braces, an agent that `does: embedding`",
            r.name
        ),
        None => "a session is read for its key; only a memory is read several subjects at a time".into(),
    }
}

/// What steps say of them: `recall`, `remember`, `forget`.
fn steps_ok(f: &File, out: &mut Vec<(usize, String)>) {
    let known = |name: &str, verb: &str, line: usize, out: &mut Vec<(usize, String)>| {
        if f.memory(name).is_some() || f.session(name).is_some() {
            return true;
        }
        let near = crate::check::near(
            name,
            (f.memories.iter().map(|m| m.name.as_str()))
                .chain(f.sessions.iter().map(|s| s.name.as_str())),
        );
        out.push((
            line,
            format!("`{verb} {name}`: no memory or session of that name{near}. It is declared at the top of a file: `memory {name}: Customer by id {{ keep 365d }}`"),
        ));
        false
    };
    for k in keeps(f) {
        match &k.op {
            KeepOp::Recall { read, .. } => {
                if !known(&read.name, "recall", k.line, out) {
                    continue;
                }
                if read.similar.is_some() && !can_recall(f, read) {
                    out.push((
                        k.line,
                        format!("`recall {}`: {}", read.shown(), no_recall(f, read)),
                    ));
                } else if let Some(why) = keeps_none_leaving(f, read) {
                    out.push((k.line, format!("`recall {}`: {why}", read.shown())));
                }
            }
            KeepOp::Remember { write } => {
                if !known(&write.name, "remember", k.line, out) {
                    continue;
                }
                if f.session(&write.name).is_some_and(|s| s.lessons) {
                    out.push((
                        k.line,
                        format!("`remember {}`: a `lessons` store is written by the engine, from what is refused: a task says `learns: {}`", write.name, write.name),
                    ));
                    continue;
                }
                fields_ok(f, write, "remember ", out);
            }
            KeepOp::Forget { name, .. } => {
                known(name, "forget", k.line, out);
            }
            _ => {}
        }
    }
}

// ---- what a person does: `leash memory` ----

fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// Whether a person may ask to have it forgotten.
pub(crate) fn erasable(file: &File, name: &str) -> bool {
    kind_of(file, name).is_ok_and(|(_, e)| e)
}

fn kind_of(file: &File, name: &str) -> Result<(bool, bool), String> {
    if let Some(m) = file.memory(name) {
        return Ok((true, m.erasable));
    }
    if let Some(s) = file.session(name) {
        return Ok((false, s.erasable));
    }
    let known: Vec<&str> = file
        .memories
        .iter()
        .map(|m| m.name.as_str())
        .chain(file.sessions.iter().map(|s| s.name.as_str()))
        .collect();
    Err(format!(
        "no memory or session `{name}`{}",
        if known.is_empty() {
            " (this program declares none)".to_string()
        } else {
            format!(" (it has: {})", known.join(", "))
        }
    ))
}

/// What the store holds of one subject, as a person reads it.
pub fn show_one(
    file: &File,
    board: &dyn crate::board::Board,
    memory: &str,
    key: &str,
) -> Result<Value, String> {
    kind_of(file, memory)?;
    let r = crate::board::kept(
        board,
        "",
        &crate::keep::Op::Memory(Mop::Get {
            memory: memory.into(),
            key: key.into(),
        }),
        now(),
    )?;
    Ok(
        json!({"memory": memory, "key": key, "value": r["value"], "version": r["version"],
        "erased": r["erased"], "at": r["at"].as_u64().map(crate::keep::show), "by": r["by"]}),
    )
}

/// Every subject of a memory.
pub fn list(file: &File, board: &dyn crate::board::Board, memory: &str) -> Result<Value, String> {
    kind_of(file, memory)?;
    let r = crate::board::kept(
        board,
        "",
        &crate::keep::Op::Memory(Mop::List {
            memory: memory.into(),
        }),
        now(),
    )?;
    Ok(Value::Array(
        r.as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                json!({"key": e["key"], "version": e["version"], "erased": e["erased"],
                    "at": e["at"].as_u64().map(crate::keep::show), "value": e["value"]})
            })
            .collect(),
    ))
}

/// Forgets a subject: a tombstone in the store, the subject's values taken
/// out of the journals of finished runs under `runs`, and a line in the
/// journal of erasures that says who did it and when.
pub fn erase(
    file: &File,
    board: &dyn crate::board::Board,
    runs: Option<&std::path::Path>,
    memory: &str,
    key: &str,
    by: &str,
) -> Result<Value, String> {
    let (_, erasable) = kind_of(file, memory)?;
    if !erasable {
        return Err(format!(
            "`{memory}` does not say `erase on request`: a memory that a person may ask to have forgotten declares it, so that the program a run was planned from says so"
        ));
    }
    let r = crate::board::kept(
        board,
        "",
        &crate::keep::Op::Memory(Mop::Erase {
            memory: memory.into(),
            key: key.into(),
            by: by.into(),
        }),
        now(),
    )?;
    let scrubbed = match runs {
        Some(dir) => scrub_journals(dir, memory, key).map_err(|m| {
            format!("`{key}` is erased from `{memory}`, but not yet from what every run that has ended wrote down of it: {m} (erase it once more when that is seen to)")
        })?,
        None => 0,
    };
    if let Some(dir) = runs {
        // Written by the journal's own writer, like every other line.
        let path = dir.join("memory.erasures.journal");
        if crate::durable::create_dir_all(dir).is_ok() {
            let unsaid = |m: String| {
                format!("`{key}` is erased from `{memory}`, but that is not written down, as it has to be: {m} (erase it once more when that is seen to)")
            };
            {
                let mut j = crate::journal::Journal::open(path.to_str(), "memory", false)
                    .map_err(unsaid)?;
                let n = j.events.len();
                j.emit(
                    &format!("erase:{n}:{memory}:{key}"),
                    "memory",
                    "memory.erased",
                    0,
                    json!({"memory": memory, "key": key, "by": by, "version": r["version"],
                        "existed": r["existed"], "journals": scrubbed}),
                );
                j.written().map_err(unsaid)?;
            }
        }
    }
    Ok(
        json!({"memory": memory, "key": key, "version": r["version"], "existed": r["existed"],
        "journals": scrubbed}),
    )
}

fn is_subject(d: &Value, memory: &str, key: &str) -> bool {
    d["memory"] == memory && d["key"] == key
}

/// What the journals of finished runs hold of a subject, taken out: the
/// value on a `memory.read`, a `memory.written` or a `memory.recalled`, and
/// on what a task proposed to write. The events stay, their order and addresses too.
///
/// An error where one of them could not be read or written: the others are
/// done all the same.
pub(crate) fn scrub_journals(
    dir: &std::path::Path,
    memory: &str,
    key: &str,
) -> Result<usize, String> {
    fn journals(
        dir: &std::path::Path,
        depth: usize,
        out: &mut Vec<std::path::PathBuf>,
        left: &mut Option<String>,
    ) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    *left = Some(format!("{}: {e}", dir.display()));
                }
                return;
            }
        };
        for e in entries.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let p = e.path();
            if t.is_dir() && depth > 0 {
                journals(&p, depth - 1, out, left);
            } else if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") {
                out.push(p);
            }
        }
    }
    let gone = json!({"erased": true});
    let rewrite = |text: &str| -> Option<String> {
        if !text.contains(key) {
            return None;
        }
        let mut changed = false;
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            let new = serde_json::from_str::<Value>(line).ok().and_then(|mut ev| {
                let mut touched = false;
                match ev["kind"].as_str() {
                    Some("memory.read" | "memory.written")
                        if is_subject(&ev["data"], memory, key) =>
                    {
                        ev["data"]["value"] = gone.clone();
                        if !ev["data"]["was"].is_null() {
                            ev["data"]["was"] = gone.clone();
                        }
                        touched = true;
                    }
                    // A recall names its memory once, and each subject it found.
                    Some("memory.recalled") if ev["data"]["memory"] == memory => {
                        if let Some(list) = ev["data"]["subjects"].as_array_mut() {
                            for s in list.iter_mut().filter(|s| s["key"] == key) {
                                s["value"] = gone.clone();
                                touched = true;
                            }
                        }
                    }
                    Some("task.done") => {
                        if let Some(list) = ev["data"]["remembers"].as_array_mut() {
                            for p in list.iter_mut().filter(|p| is_subject(p, memory, key)) {
                                p["value"] = gone.clone();
                                touched = true;
                            }
                        }
                    }
                    _ => {}
                }
                touched.then(|| ev.to_string())
            });
            match new {
                Some(l) => {
                    changed = true;
                    out.push_str(&l);
                }
                None => out.push_str(line),
            }
            out.push('\n');
        }
        changed.then_some(out)
    };
    let mut all = vec![];
    let mut left = None;
    journals(dir, 3, &mut all, &mut left);
    let mut n = 0;
    for path in all {
        let text = match crate::journal::text_if_any(&path) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(m) => {
                left = Some(m);
                continue;
            }
        };
        let ended = text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .and_then(|l| serde_json::from_str::<Value>(l).ok())
            .is_some_and(|ev| {
                matches!(
                    ev["kind"].as_str(),
                    Some("run.done" | "run.failed" | "run.cancelled")
                )
            });
        if !ended || rewrite(&text).is_none() {
            continue;
        }
        let name = path.to_string_lossy().to_string();
        let read = crate::journal::take_turn(&name)
            .and_then(|turn| Ok((turn, crate::journal::text_if_any(&path)?)));
        let (_turn, text) = match read {
            Ok((turn, Some(text))) => (turn, text),
            Ok((_, None)) => continue,
            Err(_) if !path.exists() => continue,
            Err(m) => {
                left = Some(m);
                continue;
            }
        };
        let Some(new) = rewrite(&text) else { continue };
        let tmp = std::path::PathBuf::from(format!("{name}.scrubbing"));
        let put = crate::private::write(&tmp, new);
        match put.and_then(|()| crate::durable::rename(&tmp, &path)) {
            Ok(()) => n += 1,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                left = Some(format!("{name}: {e}"));
            }
        }
    }
    left.map_or(Ok(n), Err)
}

/// `leash memory <program> [list MEMORY | show MEMORY KEY | erase MEMORY KEY]`
pub fn command(
    file: &File,
    board: &dyn crate::board::Board,
    runs: &std::path::Path,
    args: &[String],
) -> Result<i32, String> {
    match args {
        [] => {
            if file.memories.is_empty() && file.sessions.is_empty() {
                println!("this program remembers nothing: no `memory` or `session` is declared");
            }
            for m in &file.memories {
                let n = list(file, board, &m.name)?.as_array().map_or(0, |a| a.len());
                println!(
                    "{:<16} memory   {} subject(s), named by `{}`{}",
                    m.name,
                    n,
                    m.by,
                    if m.erasable { ", erase on request" } else { "" }
                );
            }
            for s in &file.sessions {
                let n = list(file, board, &s.name)?.as_array().map_or(0, |a| a.len());
                println!(
                    "{:<16} session  {} conversation(s), {} turns each at most",
                    s.name, n, s.window
                );
            }
        }
        [c, memory] if c == "list" => {
            for e in list(file, board, memory)?.as_array().into_iter().flatten() {
                println!(
                    "{:<20} version {:<4} {}{}",
                    e["key"].as_str().unwrap_or(""),
                    e["version"],
                    e["at"].as_str().unwrap_or(""),
                    if e["erased"] == true { "  (erased)" } else { "" }
                );
            }
        }
        [c, memory, key] if c == "show" => {
            let r = show_one(file, board, memory, key)?;
            if r["erased"] == true {
                println!("`{memory}` for `{key}`: erased (version {}, {})", r["version"], r["at"].as_str().unwrap_or(""));
            } else if r["value"].is_null() {
                println!("`{memory}` for `{key}`: nothing is remembered (version 0)");
            } else {
                println!(
                    "`{memory}` for `{key}`: version {}, written {} by {}\n{}",
                    r["version"],
                    r["at"].as_str().unwrap_or(""),
                    r["by"].as_str().unwrap_or(""),
                    serde_json::to_string_pretty(&r["value"]).unwrap_or_default()
                );
            }
        }
        [c, memory, key] if c == "erase" => {
            let by = std::env::var("USER").unwrap_or_else(|_| "a person".into());
            let r = erase(file, board, Some(runs), memory, key, &by)?;
            println!(
                "erased `{memory}` for `{key}`: now version {}{}; {} journal(s) of finished runs lost what they held of it",
                r["version"],
                if r["existed"] == true { "" } else { " (nothing was remembered of it)" },
                r["journals"]
            );
        }
        _ => {
            return Err(
                "usage: leash memory <program> [list MEMORY | show MEMORY KEY | erase MEMORY KEY] [--runs DIR]"
                    .into(),
            )
        }
    }
    Ok(0)
}

/// The server's routes: `GET /memory`, `GET /memory/{name}`, `GET
/// /memory/{name}/{key}`, `DELETE /memory/{name}/{key}`.
pub fn route(
    file: &File,
    board: &dyn crate::board::Board,
    runs: &std::path::Path,
    method: &str,
    segments: &[&str],
    by: &str,
) -> (u16, Value) {
    let fail = |status: u16, m: String| (status, json!({"error": m}));
    match (method, segments) {
        ("GET", ["memory"]) => (
            200,
            json!({"memory": file.memories.iter().map(|m| json!({"name": m.name, "by": m.by, "erase_on_request": m.erasable})).collect::<Vec<_>>(),
                "sessions": file.sessions.iter().map(|s| json!({"name": s.name, "by": s.by, "window": s.window, "erase_on_request": s.erasable})).collect::<Vec<_>>()}),
        ),
        ("GET", ["memory", name]) => match list(file, board, name) {
            Ok(v) => (200, json!({"subjects": v})),
            Err(m) => fail(404, m),
        },
        ("GET", ["memory", name, key]) => match show_one(file, board, name, key) {
            Ok(v) => (200, v),
            Err(m) => fail(404, m),
        },
        ("DELETE", ["memory", name, key]) => match erase(file, board, Some(runs), name, key, by) {
            Ok(v) => (200, v),
            Err(m) if m.contains("erase on request") => fail(403, m),
            Err(m) => fail(404, m),
        },
        _ => fail(404, "no such route".into()),
    }
}
