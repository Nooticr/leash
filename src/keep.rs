//! What a program keeps from one run to the next: notes a workflow reads at
//! its start and writes by name, and work carried in queues.
//!
//! Both live on the board (`board::Board::keep`), in a section of its own,
//! under the same lock as the team's figures. Every change is one
//! transaction on that section and is named by the run and the step that
//! makes it: a step played again after a crash finds its answer already
//! there and changes nothing. A run's journal holds what each step answered,
//! so a run played again from its journal does not reach the store at all.
//!
//! The section:
//!
//! ```text
//! { "notes":   { workflow: { name: {value, version, at, by} } },
//!   "queues":  { queue: { "next": n, "items": { id: item } } },
//!   "results": [ [key, answer], ... ] }
//! ```
//!
//! An item: `{id, seq, value, state, until, attempts, reason, taken_by,
//! created, updated, history}`. `state` is `ready`, `deferred`, `taken`,
//! `done` or `blocked`.

use crate::ast::{File, QueueDecl, TypeDecl};
use crate::redact::{self, Kind};
use serde_json::{json, Map, Value};

/// The most a note may hold, written as JSON.
pub const NOTE_LIMIT: usize = 64 * 1024;
/// Lines of history an item keeps: the oldest go first.
const HISTORY: usize = 40;
/// How many answers the store remembers having given.
const RESULTS: usize = 20_000;

/// The type of an item taken from a queue: the fields of its type, and
/// what the queue knows of it (`attempts`, `reason`). Made once the whole
/// program is read, since the type may be written anywhere.
pub fn item_types(file: &mut File) {
    let mut made = vec![];
    for q in &file.queues {
        let crate::ast::Type::Named(base) = &q.ty else {
            continue;
        };
        let Some(t) = file.types.iter().find(|t| &t.name == base) else {
            continue;
        };
        if t.fields.is_empty() || !t.variants.is_empty() || !t.choices.is_empty() {
            continue;
        }
        made.push(item_of(q, t));
    }
    // What `q.status(key)` answers, where the program carries work.
    if !file.queues.is_empty() && file.type_decl(crate::ast::ITEM_STATUS).is_none() {
        made.extend(status_types());
    }
    // What the name of shared notes reads as: a record of its notes.
    for s in &file.shared_notes {
        made.push(TypeDecl {
            name: s.type_name(),
            params: vec![],
            origin: None,
            fields: s.notes.iter().map(|n| (n.name.clone(), n.ty.clone())).collect(),
            docs: vec![],
            choices: vec![],
            untrusted: s.notes.iter().filter(|n| n.untrusted).map(|n| n.name.clone()).collect(),
            labels: vec![],
            variants: vec![],
            line: s.line,
        });
    }
    // Read once whichever way the program came: a type already made is not
    // made again.
    made.retain(|t| file.type_decl(&t.name).is_none());
    file.types.extend(made);
    shared_uses(file);
}

/// `Carried { state: CarriedState, by: Text, reason: Text, attempts: Int }`
/// and `CarriedState = "none" | "ready" | ...`.
fn status_types() -> Vec<TypeDecl> {
    use crate::ast::Type;
    let blank = |name: &str| TypeDecl {
        name: name.into(),
        params: vec![],
        origin: None,
        fields: vec![],
        docs: vec![],
        choices: vec![],
        untrusted: vec![],
        labels: vec![],
        variants: vec![],
        line: 0,
    };
    let mut state = blank(crate::ast::ITEM_STATE);
    state.choices = crate::ast::ITEM_STATES.iter().map(|s| s.to_string()).collect();
    let mut status = blank(crate::ast::ITEM_STATUS);
    status.fields = vec![
        ("state".into(), Type::Named(crate::ast::ITEM_STATE.into())),
        ("by".into(), Type::Text),
        ("owner".into(), Type::Text),
        ("reason".into(), Type::Text),
        ("attempts".into(), Type::Int),
    ];
    vec![state, status]
}

/// Which shared notes each workflow reads or writes: the sets whose name it
/// reads as a value, or whose notes it writes, in its own steps and in the
/// workflows nested in them. A run reads those as it begins.
fn shared_uses(file: &mut File) {
    use crate::ast::{Expr, KeepOp, Step};
    let names: Vec<String> = file.shared_notes.iter().map(|s| s.name.clone()).collect();
    if names.is_empty() {
        return;
    }
    fn expr(e: &Expr, names: &[String], out: &mut Vec<String>) {
        if let Expr::Var(v) = e {
            if names.contains(v) && !out.contains(v) {
                out.push(v.clone());
            }
        }
        for (inner, bound) in e.inner() {
            if let Expr::Var(v) = inner {
                if bound.contains(v) {
                    continue;
                }
            }
            expr(inner, names, out);
        }
    }
    fn steps(list: &mut [Step], names: &[String], out: &mut Vec<String>) {
        for s in list {
            if let Step::Keep(k) = s {
                if let KeepOp::Note { set: Some(set), .. } = &k.op {
                    if !out.contains(set) {
                        out.push(set.clone());
                    }
                }
            }
            for e in s.exprs_mut() {
                expr(e, names, out);
            }
            if let Step::Workflow(inner) = s {
                for e in inner.body.exprs_mut() {
                    expr(e, names, out);
                }
                steps(&mut inner.body.steps, names, out);
            }
            for b in s.blocks_mut() {
                steps(b, names, out);
            }
        }
    }
    for w in &mut file.workflows {
        let mut out = vec![];
        for e in w.body.exprs_mut() {
            expr(e, &names, &mut out);
        }
        steps(&mut w.body.steps, &names, &mut out);
        out.sort();
        w.body.shared = out;
    }
}

fn item_of(q: &QueueDecl, t: &TypeDecl) -> TypeDecl {
    let mut fields = t.fields.clone();
    for (name, ty) in [
        ("attempts", crate::ast::Type::Int),
        ("reason", crate::ast::Type::Text),
    ] {
        if !fields.iter().any(|(n, _)| n == name) {
            fields.push((name.to_string(), ty));
        }
    }
    TypeDecl {
        name: q.item_type(),
        params: vec![],
        origin: None,
        fields,
        docs: t.docs.clone(),
        choices: vec![],
        untrusted: t.untrusted.clone(),
        labels: t.labels.clone(),
        variants: vec![],
        line: q.line,
    }
}

/// What identifies an item: the field the queue says, as a text.
pub fn identity(item: &Value, by: &str) -> Result<String, String> {
    match item.get(by) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(other) => Err(format!(
            "its `{by}` is {other}, which cannot name an item (a text or a number does)"
        )),
        None => Err(format!("it has no `{by}`, which names an item")),
    }
}

/// How a moment reads in a message.
pub fn show(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Utc
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M:%SZ").to_string())
        .unwrap_or_else(|| ms.to_string())
}

/// A date or a moment, written as a text, in milliseconds.
pub fn moment(text: &str) -> Option<u64> {
    use chrono::{NaiveDate, NaiveDateTime, TimeZone};
    let t = text.trim();
    let utc = |n: NaiveDateTime| chrono::Utc.from_utc_datetime(&n).timestamp_millis();
    let ms = if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        utc(d.and_hms_opt(0, 0, 0)?)
    } else if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) {
        d.timestamp_millis()
    } else if let Ok(d) = NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S") {
        utc(d)
    } else {
        return None;
    };
    u64::try_from(ms).ok()
}

/// One change to what is kept, or one question of it.
#[derive(Debug, Clone)]
pub enum Op {
    /// The notes of a workflow: `{name: {value, version}}`. Changes nothing.
    Notes { workflow: String },
    /// `note name = value` (or `+=`). `expect` is the version of the note
    /// the run last saw; `None` (`anyway`) writes over whatever is there.
    /// `start` is what the note is before anyone has written it.
    Write {
        workflow: String,
        name: String,
        value: Value,
        add: bool,
        expect: Option<u64>,
        start: Value,
        run: String,
    },
    /// The items of a queue, in the order they were first carried.
    Items { queue: String },
    /// `add` and `defer`. `until` is `null`, `{"at": ms}` or `{"rule":
    /// name, "args": [...]}`.
    Put {
        queue: String,
        id: String,
        value: Value,
        until: Value,
        reason: String,
        run: String,
        /// The workflow of the run, or `a person`: who the item was last
        /// handled by, which `q.status(key)` tells.
        by: String,
    },
    /// What a run takes: these items, if they are still as the run saw
    /// them (`(id, until)`), the first `limit` of them.
    Take {
        queue: String,
        ids: Vec<(String, Value)>,
        limit: Option<usize>,
        run: String,
        by: String,
    },
    Close {
        queue: String,
        id: String,
        done: bool,
        reason: String,
        run: String,
        by: String,
    },
    /// What state the item of that id is in, without taking it: `{state,
    /// by, reason, attempts}`, `none` for an item the queue does not hold.
    Status { queue: String, id: String },
    /// A run is over: what it still holds is let go.
    Release { run: String, why: String },
    /// What a person does with a note or an item (`leash notes`, `leash
    /// carried`, and the server's routes).
    NoteSet {
        workflow: String,
        name: String,
        value: Value,
    },
    NoteClear {
        workflow: String,
        name: Option<String>,
    },
    ItemRelease { queue: String, id: String },
    ItemReady { queue: String, id: String },
    ItemClose {
        queue: String,
        id: String,
        done: bool,
        reason: String,
    },
    ItemDrop { queue: String, id: String },
    /// `keep notes`, `keep carried` and `redact`, carried out; and what each
    /// memory and session says of how long it is kept.
    Sweep {
        notes_after: Option<u64>,
        carried_after: Option<u64>,
        redact: Vec<(Vec<Kind>, u64)>,
        memory: Vec<crate::memory::Rule>,
    },
    /// What a program remembers of each subject (`memory.rs`).
    Memory(crate::memory::Mop),
}

impl Op {
    fn changes(&self) -> bool {
        match self {
            Op::Memory(m) => m.changes(),
            Op::Notes { .. } | Op::Items { .. } | Op::Status { .. } => false,
            _ => true,
        }
    }
}

fn section(doc: &mut Value) -> &mut Map<String, Value> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let m = doc.as_object_mut().unwrap();
    for k in ["notes", "queues", "memory"] {
        m.entry(k).or_insert_with(|| json!({}));
    }
    m.entry("results").or_insert_with(|| json!([]));
    m
}

/// Carries `op` out on the section. `key` names the step that asks: the same
/// key twice answers what it answered the first time and changes nothing.
pub fn apply(doc: &mut Value, key: &str, op: &Op, now: u64) -> Result<Value, String> {
    // What only asks leaves the section as it found it.
    if !op.changes() {
        let mut copy = doc.clone();
        return run(section(&mut copy), op, now);
    }
    let m = section(doc);
    if !key.is_empty() {
        if let Some(done) = m["results"]
            .as_array()
            .and_then(|r| r.iter().find(|p| p[0] == key))
        {
            return Ok(done[1].clone());
        }
    }
    let out = run(m, op, now)?;
    if !key.is_empty() {
        let r = m["results"].as_array_mut().unwrap();
        r.push(json!([key, out]));
        if r.len() > RESULTS {
            let extra = r.len() - RESULTS;
            r.drain(..extra);
        }
    }
    Ok(out)
}

fn items<'a>(m: &'a mut Map<String, Value>, queue: &str) -> &'a mut Map<String, Value> {
    let q = m["queues"]
        .as_object_mut()
        .unwrap()
        .entry(queue)
        .or_insert_with(|| json!({"next": 1, "items": {}}));
    q["items"].as_object_mut().unwrap()
}

fn next_seq(m: &mut Map<String, Value>, queue: &str) -> u64 {
    let _ = items(m, queue);
    let q = &mut m["queues"][queue];
    let n = q["next"].as_u64().unwrap_or(1);
    q["next"] = json!(n + 1);
    n
}

fn log(item: &mut Value, now: u64, run: &str, event: &str, reason: &str) {
    if !reason.is_empty() {
        item["reason"] = json!(reason);
    }
    item["updated"] = json!(now);
    let h = item["history"].as_array_mut().unwrap();
    h.push(json!({"at": now, "run": run, "event": event, "reason": reason}));
    if h.len() > HISTORY {
        let extra = h.len() - HISTORY;
        h.drain(..extra);
    }
}

/// What a run is given of an item.
pub fn view(item: &Value) -> Value {
    let mut v = item["value"].clone();
    if let Some(o) = v.as_object_mut() {
        o.insert("attempts".into(), item["attempts"].clone());
        o.insert("reason".into(), item["reason"].clone());
    }
    v
}

fn run(m: &mut Map<String, Value>, op: &Op, now: u64) -> Result<Value, String> {
    match op {
        Op::Notes { workflow } => Ok(m["notes"].get(workflow).cloned().unwrap_or_else(|| json!({}))),
        Op::Write {
            workflow,
            name,
            value,
            add,
            expect,
            start,
            run,
        } => {
            let notes = m["notes"]
                .as_object_mut()
                .unwrap()
                .entry(workflow)
                .or_insert_with(|| json!({}));
            let held = notes.get(name).cloned();
            let version = held.as_ref().map_or(0, |h| h["version"].as_u64().unwrap_or(0));
            if let (false, Some(seen)) = (*add, expect) {
                if *seen != version {
                    let by = held
                        .as_ref()
                        .and_then(|h| h["by"].as_str())
                        .unwrap_or("a person");
                    let at = held
                        .as_ref()
                        .and_then(|h| h["at"].as_u64())
                        .map(show)
                        .unwrap_or_default();
                    return Err(format!(
                        "another run wrote `{name}` while this one was playing: {by}, at {at}, made it version {version}, and this run read version {seen}. It was not written over; start the run again to read what the other wrote (or write `note {name} = ... anyway`, or use `+=` where writes may be added together)"
                    ));
                }
            }
            let now_value = if *add {
                let base = held.as_ref().map(|h| &h["value"]).unwrap_or(start);
                added(base, value)?
            } else {
                value.clone()
            };
            if now_value.to_string().len() > NOTE_LIMIT {
                return Err(format!(
                    "note `{name}` would hold more than {} KB: a note is what the next run needs to know, not a record of what happened (the journal is that)",
                    NOTE_LIMIT / 1024
                ));
            }
            notes[name] = json!({"value": now_value, "version": version + 1, "at": now, "by": run});
            Ok(json!({"value": now_value, "version": version + 1}))
        }
        Op::Items { queue } => {
            let mut all: Vec<Value> = items(m, queue).values().cloned().collect();
            all.sort_by_key(|i| i["seq"].as_u64().unwrap_or(0));
            Ok(Value::Array(all))
        }
        Op::Put {
            queue,
            id,
            value,
            until,
            reason,
            run,
            by,
        } => {
            let state = if until.is_null() { "ready" } else { "deferred" };
            let event = if until.is_null() { "added" } else { "deferred" };
            let held = items(m, queue).get(id).cloned();
            match held {
                Some(mut it) => {
                    let st = it["state"].as_str().unwrap_or("").to_string();
                    let mine = it["taken_by"] == run.as_str();
                    let reopens = st == "done" || st == "blocked";
                    if st == "taken" && !mine {
                        return Ok(json!({"id": id, "state": st, "created": false, "changed": false}));
                    }
                    if !(mine || reopens) {
                        // Found again, not carried twice.
                        return Ok(json!({"id": id, "state": st, "created": false, "changed": false}));
                    }
                    it["value"] = value.clone();
                    it["state"] = json!(state);
                    it["until"] = until.clone();
                    it["taken_by"] = Value::Null;
                    it["by"] = json!(by);
                    let what = if reopens {
                        it["attempts"] = json!(0);
                        "reopened"
                    } else {
                        event
                    };
                    log(&mut it, now, run, what, reason);
                    items(m, queue).insert(id.clone(), it);
                    Ok(json!({"id": id, "state": state, "created": false, "changed": true}))
                }
                None => {
                    let seq = next_seq(m, queue);
                    let mut it = json!({
                        "id": id, "seq": seq, "value": value, "state": state, "until": until,
                        "attempts": 0, "reason": "", "taken_by": null, "by": by, "created": now,
                        "updated": now, "history": []
                    });
                    log(&mut it, now, run, event, reason);
                    items(m, queue).insert(id.clone(), it);
                    Ok(json!({"id": id, "state": state, "created": true, "changed": true}))
                }
            }
        }
        Op::Take {
            queue,
            ids,
            limit,
            run,
            by,
        } => {
            let mut out = vec![];
            for (id, until) in ids {
                if limit.is_some_and(|l| out.len() >= l) {
                    break;
                }
                let Some(it) = items(m, queue).get_mut(id) else {
                    continue;
                };
                let st = it["state"].as_str().unwrap_or("");
                if !(st == "ready" || st == "deferred") || it["until"] != *until {
                    continue;
                }
                it["state"] = json!("taken");
                it["taken_by"] = json!(run);
                it["by"] = json!(by);
                it["attempts"] = json!(it["attempts"].as_u64().unwrap_or(0) + 1);
                log(it, now, run, "taken", "");
                out.push(json!({"id": id, "value": view(it), "attempts": it["attempts"], "reason": it["reason"]}));
            }
            Ok(Value::Array(out))
        }
        Op::Status { queue, id } => Ok(match items(m, queue).get(id) {
            None => json!({"state": "none", "by": "", "reason": "", "attempts": 0}),
            Some(it) => json!({"state": it["state"], "by": it["by"].as_str().unwrap_or(""),
                "reason": it["reason"].as_str().unwrap_or(""), "attempts": it["attempts"].as_u64().unwrap_or(0)}),
        }),
        Op::Close {
            queue,
            id,
            done,
            reason,
            run,
            by,
        } => {
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}` to close"));
            };
            let st = it["state"].as_str().unwrap_or("").to_string();
            if st == "taken" && it["taken_by"] != run.as_str() {
                return Err(format!(
                    "item `{id}` of `{queue}` is held by another run ({}): it is not this run's to close",
                    it["taken_by"].as_str().unwrap_or("")
                ));
            }
            let to = if *done { "done" } else { "blocked" };
            it["state"] = json!(to);
            it["taken_by"] = Value::Null;
            it["by"] = json!(by);
            it["until"] = Value::Null;
            log(it, now, run, to, reason);
            Ok(json!({"id": id, "state": to}))
        }
        Op::Release { run, why } => {
            let mut n = 0;
            let queues: Vec<String> = m["queues"].as_object().unwrap().keys().cloned().collect();
            for q in queues {
                for it in items(m, &q).values_mut() {
                    if it["state"] == "taken" && it["taken_by"] == run.as_str() {
                        it["state"] = json!("ready");
                        it["taken_by"] = Value::Null;
                        it["until"] = Value::Null;
                        log(it, now, run, "released", why);
                        n += 1;
                    }
                }
            }
            Ok(json!({"released": n}))
        }
        Op::NoteSet {
            workflow,
            name,
            value,
        } => {
            let notes = m["notes"]
                .as_object_mut()
                .unwrap()
                .entry(workflow)
                .or_insert_with(|| json!({}));
            let version = notes
                .get(name)
                .and_then(|h| h["version"].as_u64())
                .unwrap_or(0);
            notes[name] = json!({"value": value, "version": version + 1, "at": now, "by": "a person"});
            Ok(json!({"version": version + 1}))
        }
        Op::NoteClear { workflow, name } => {
            let Some(notes) = m["notes"].get_mut(workflow).and_then(|n| n.as_object_mut()) else {
                return Ok(json!({"cleared": 0}));
            };
            let n = match name {
                Some(name) => notes.remove(name).is_some() as usize,
                None => {
                    let n = notes.len();
                    notes.clear();
                    n
                }
            };
            Ok(json!({"cleared": n}))
        }
        Op::ItemRelease { queue, id } | Op::ItemReady { queue, id } => {
            let ready = matches!(op, Op::ItemReady { .. });
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}`"));
            };
            let was = it["state"].as_str().unwrap_or("").to_string();
            if !ready && was != "taken" {
                return Err(format!("item `{id}` is {was}, not held by a run"));
            }
            it["state"] = json!("ready");
            it["taken_by"] = Value::Null;
            it["until"] = Value::Null;
            log(
                it,
                now,
                "a person",
                if ready { "made ready" } else { "released" },
                "",
            );
            Ok(json!({"id": id, "state": "ready"}))
        }
        Op::ItemClose {
            queue,
            id,
            done,
            reason,
        } => {
            let Some(it) = items(m, queue).get_mut(id) else {
                return Err(format!("`{queue}` has no item `{id}`"));
            };
            let to = if *done { "done" } else { "blocked" };
            it["state"] = json!(to);
            it["taken_by"] = Value::Null;
            it["by"] = json!("a person");
            it["until"] = Value::Null;
            log(it, now, "a person", to, reason);
            Ok(json!({"id": id, "state": to}))
        }
        Op::ItemDrop { queue, id } => {
            let had = items(m, queue).remove(id).is_some();
            Ok(json!({"dropped": had as usize}))
        }
        Op::Memory(op) => crate::memory::apply(m, op, now),
        Op::Sweep {
            notes_after,
            carried_after,
            redact,
            memory,
        } => {
            let (mut dropped, mut scrubbed) = crate::memory::sweep(m, memory, now);
            let age = |at: u64| now.saturating_sub(at);
            let kinds_for = |at: u64| -> Vec<Kind> {
                redact
                    .iter()
                    .filter(|(_, after)| age(at) >= *after)
                    .flat_map(|(k, _)| k.iter().copied())
                    .collect()
            };
            let scrub = |v: &mut Value, kinds: &[Kind]| -> bool {
                if kinds.is_empty() {
                    return false;
                }
                let mut touched = false;
                redact::walk(v, &mut |s| {
                    let t = redact::personal(s, kinds);
                    touched |= t != s;
                    t
                });
                touched
            };
            for (_, notes) in m["notes"].as_object_mut().unwrap().iter_mut() {
                let notes = notes.as_object_mut().unwrap();
                let old: Vec<String> = notes
                    .iter()
                    .filter(|(_, n)| {
                        notes_after.is_some_and(|d| age(n["at"].as_u64().unwrap_or(0)) >= d)
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in old {
                    notes.remove(&k);
                    dropped += 1;
                }
                for n in notes.values_mut() {
                    let kinds = kinds_for(n["at"].as_u64().unwrap_or(0));
                    scrubbed += scrub(&mut n["value"], &kinds) as usize;
                }
            }
            let queues: Vec<String> = m["queues"].as_object().unwrap().keys().cloned().collect();
            for q in queues {
                let its = items(m, &q);
                let old: Vec<String> = its
                    .iter()
                    .filter(|(_, i)| {
                        closed(i)
                            && carried_after.is_some_and(|d| age(i["updated"].as_u64().unwrap_or(0)) >= d)
                    })
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in old {
                    its.remove(&k);
                    dropped += 1;
                }
                // What is still open is the work itself: it is not scrubbed.
                for i in its.values_mut().filter(|i| closed(i)) {
                    let kinds = kinds_for(i["updated"].as_u64().unwrap_or(0));
                    let mut touched = scrub(&mut i["value"], &kinds);
                    touched |= scrub(&mut i["history"], &kinds);
                    touched |= scrub(&mut i["reason"], &kinds);
                    scrubbed += touched as usize;
                }
            }
            Ok(json!({"dropped": dropped, "scrubbed": scrubbed}))
        }
    }
}

fn closed(item: &Value) -> bool {
    matches!(item["state"].as_str(), Some("done" | "blocked"))
}

/// `+=`: a number is added to, a list is added to (an item, or the items of
/// a list).
fn added(base: &Value, by: &Value) -> Result<Value, String> {
    match (base, by) {
        (Value::Number(a), Value::Number(b)) => a
            .as_i64()
            .zip(b.as_i64())
            .and_then(|(a, b)| a.checked_add(b))
            .map(Value::from)
            .ok_or_else(|| "the note is too large to add to".to_string()),
        (Value::Array(a), Value::Array(b)) => {
            let mut a = a.clone();
            a.extend(b.iter().cloned());
            Ok(Value::Array(a))
        }
        (Value::Array(a), one) => {
            let mut a = a.clone();
            a.push(one.clone());
            Ok(Value::Array(a))
        }
        (base, _) => Err(format!(
            "`+=` adds to a number or a list, and the note holds {base}"
        )),
    }
}

/// Whether an item whose `until` is this one is ready now, when it needs no
/// rule asked. `None`: a rule decides.
pub fn due(until: &Value, now: u64) -> Option<bool> {
    if until.is_null() {
        return Some(true);
    }
    until["at"].as_u64().map(|at| at <= now)
}

/// What the compiler refuses of notes and queues: each with its line.
pub fn check(f: &File) -> Vec<(usize, String)> {
    use crate::ast::{Body, KeepOp, Step, Type, Until};
    let mut out: Vec<(usize, String)> = vec![];
    let mut seen = std::collections::HashSet::new();
    for q in &f.queues {
        if !seen.insert(&q.name) {
            out.push((q.line, format!("queue `{}` is declared twice", q.name)));
        }
        let Type::Named(base) = &q.ty else {
            out.push((
                q.line,
                format!("queue `{}`: an item is a record: a type with fields", q.name),
            ));
            continue;
        };
        match f.types.iter().find(|t| &t.name == base) {
            Some(t) if !t.fields.is_empty() && t.variants.is_empty() && t.choices.is_empty() => {
                match t.fields.iter().find(|(n, _)| n == &q.by) {
                    None => out.push((
                        q.line,
                        format!(
                            "queue `{}` names its items by `{}`, and `{base}` has no such field",
                            q.name, q.by
                        ),
                    )),
                    Some((_, ty)) if !matches!(ty, Type::Text | Type::Int) => out.push((
                        q.line,
                        format!(
                            "queue `{}`: `{base}.{}` names an item, so it is a Text or an Int",
                            q.name, q.by
                        ),
                    )),
                    _ => {}
                }
                for (name, want) in [("attempts", Type::Int), ("reason", Type::Text)] {
                    if t.fields.iter().any(|(n, ty)| n == name && ty != &want) {
                        out.push((
                            q.line,
                            format!(
                                "queue `{}`: the queue fills `{name}` of what it hands out (how many times, and why last); in `{base}` it is a {}",
                                q.name,
                                crate::expr::type_name(&want)
                            ),
                        ));
                    }
                }
            }
            _ => out.push((
                q.line,
                format!(
                    "queue `{}`: `{base}` is not a record type declared in the program",
                    q.name
                ),
            )),
        }
    }
    fn walk(
        f: &File,
        w: &str,
        agents: &[String],
        notes: &[String],
        steps: &[Step],
        out: &mut Vec<(usize, String)>,
    ) {
        for s in steps {
            // Taking and closing the items of a queue that has an owner is
            // for the workflows its agent works in; handing work over is
            // for anyone.
            if let Step::Keep(k) = s {
                let (queue, what) = match &k.op {
                    KeepOp::Take { queue, .. } => (Some(queue), "takes"),
                    KeepOp::Close { queue, .. } => (Some(queue), "closes"),
                    _ => (None, ""),
                };
                if let Some(owner) = queue.and_then(|q| f.queue(q)).and_then(|q| q.owner.as_ref()) {
                    if !agents.contains(owner) && f.agent(owner).is_some() {
                        out.push((
                            k.line,
                            format!(
                                "`{}` {what} the items of `{}`, which `{owner}` owns, and workflow `{w}` is {}: hand the work over with `add` or `defer`, and let `{owner}` take it, or read where it stands with `let s = {}.status(key)`",
                                k.label(),
                                queue.unwrap(),
                                if agents.is_empty() {
                                    "run by no agent".to_string()
                                } else {
                                    format!("run by {}", agents.join(", "))
                                },
                                queue.unwrap()
                            ),
                        ));
                    }
                }
            }
            match s {
                Step::Keep(k) => match &k.op {
                    KeepOp::Note {
                        set: Some(set),
                        name,
                        add,
                        ..
                    } => match f.shared(set) {
                        None => out.push((
                            k.line,
                            format!(
                                "`note {set}.{name}`: no shared notes `{set}` (they are declared at the top of a file: `notes {set} {{ {name}: Text = \"\" }}`){}",
                                crate::check::near(set, f.shared_notes.iter().map(|s| s.name.as_str()))
                            ),
                        )),
                        Some(sh) => match sh.notes.iter().find(|n| &n.name == name) {
                            None => out.push((
                                k.line,
                                format!(
                                    "`note {set}.{name}`: `{set}` keeps no such note (it declares {})",
                                    sh.notes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ")
                                ),
                            )),
                            Some(d) if *add && !matches!(d.ty, Type::Int | Type::List(_)) => out.push((
                                k.line,
                                format!("`note {set}.{name} += ...`: only a number or a list can be added to"),
                            )),
                            _ => {}
                        },
                    },
                    KeepOp::Look { queue, .. } if f.queue(queue).is_none() => out.push((
                        k.line,
                        format!("`{queue}.status(...)`: no queue of that name"),
                    )),
                    KeepOp::Note { name, add, .. } => {
                        if !notes.contains(name) {
                            out.push((
                                k.line,
                                format!(
                                    "`note {name}`: workflow `{w}` keeps no such note (its `notes {{ }}` block declares {})",
                                    if notes.is_empty() {
                                        "none".to_string()
                                    } else {
                                        notes.join(", ")
                                    }
                                ),
                            ));
                        } else if *add {
                            if let Some(d) = f
                                .workflow(w)
                                .and_then(|wf| wf.body.notes.iter().find(|n| &n.name == name))
                            {
                                if !matches!(d.ty, Type::Int | Type::List(_)) {
                                    out.push((
                                        k.line,
                                        format!("`note {name} += ...`: only a number or a list can be added to"),
                                    ));
                                }
                            }
                        }
                    }
                    KeepOp::Put { queue, .. } | KeepOp::Close { queue, .. }
                        if f.queue(queue).is_none() =>
                    {
                        out.push((
                            k.line,
                            format!(
                                "`{}`: no queue of that name{}",
                                k.label(),
                                crate::check::near(queue, f.queues.iter().map(|q| q.name.as_str()))
                            ),
                        ));
                    }
                    KeepOp::Put {
                        until: Some(Until::Rule(rule, args)),
                        ..
                    } => match f.rule(rule) {
                        Some(r) if r.params.len() != args.len() => out.push((
                            k.line,
                            format!(
                                "`until {rule}(...)`: the rule takes {} value(s), and {} are given",
                                r.params.len(),
                                args.len()
                            ),
                        )),
                        _ => {}
                    },
                    KeepOp::Take { queue, .. } if f.queue(queue).is_none() => out.push((
                        k.line,
                        format!("`for ... in {queue}.ready`: no queue of that name"),
                    )),
                    _ => {}
                },
                Step::Workflow(inner) => {
                    for n in &inner.body.notes {
                        out.push((
                            n.line,
                            "notes belong to a workflow of the file that a run begins, not to one nested in another".into(),
                        ));
                    }
                    let own = agents_of(&inner.body);
                    let agents = if own.is_empty() { agents.to_vec() } else { own };
                    walk(f, w, &agents, notes, &inner.body.steps, out);
                }
                Step::Run(r) if !r.background => {
                    if let Some(target) = f.workflow(&r.target) {
                        if !target.body.notes.is_empty() {
                            out.push((
                                r.line,
                                format!(
                                    "`run {}`: it keeps notes, which belong to the runs it begins itself: begin it with `spawn`, a schedule or a signal",
                                    r.target
                                ),
                            ));
                        } else if let Some(set) = target.body.shared.first() {
                            out.push((
                                r.line,
                                format!(
                                    "`run {}`: it reads the shared notes `{set}`, which a run reads as it begins: begin it with `spawn`, a schedule or a signal",
                                    r.target
                                ),
                            ));
                        }
                    }
                }
                _ => {}
            }
            for b in s.blocks() {
                walk(f, w, agents, notes, b, out);
            }
        }
    }
    fn declared(b: &Body) -> Vec<String> {
        b.notes.iter().map(|n| n.name.clone()).collect()
    }
    fn agents_of(b: &Body) -> Vec<String> {
        b.agents.iter().filter(|a| !a.handed).map(|a| a.name.clone()).collect()
    }
    for q in &f.queues {
        if let Some(owner) = &q.owner {
            if f.agent(owner).is_none() {
                out.push((
                    q.line,
                    format!(
                        "queue `{}` is `owned by {owner}`, and there is no agent of that name: the owner is the agent whose workflows take its items{}",
                        q.name,
                        crate::check::near(owner, f.agents.iter().map(|a| a.name.as_str()))
                    ),
                ));
            }
        }
    }
    if f.type_decl(crate::ast::ITEM_STATUS).is_some_and(|t| t.line != 0) && !f.queues.is_empty() {
        out.push((
            f.type_decl(crate::ast::ITEM_STATUS).map_or(0, |t| t.line),
            format!(
                "type `{}` is the language's own where a program carries work: what `queue.status(key)` answers. Choose another name",
                crate::ast::ITEM_STATUS
            ),
        ));
    }
    // Shared notes: one name for one thing.
    let mut sets = std::collections::HashSet::new();
    for set in &f.shared_notes {
        if !sets.insert(&set.name) {
            out.push((set.line, format!("shared notes `{}` are declared twice", set.name)));
        }
        let n = &set.name;
        if f.workflow(n).is_some()
            || f.queue(n).is_some()
            || f.metric(n).is_some()
            || f.signal(n).is_some()
            || f.memory(n).is_some()
            || f.session(n).is_some()
            || f.texts.iter().any(|t| &t.name == n)
            || f.context.iter().any(|c| c == n)
            || matches!(n.as_str(), "today" | "started" | "result" | "tenant")
            || f.workflows.iter().any(|w| {
                w.params.iter().any(|p| &p.name == n) || w.body.notes.iter().any(|x| &x.name == n)
            })
        {
            out.push((
                set.line,
                format!(
                    "shared notes `{n}`: the name is also a workflow, a queue, a figure, a signal, a memory, an input or a note: choose another (the board keeps them under it, beside each workflow's own)"
                ),
            ));
        }
        let mut names = std::collections::HashSet::new();
        for note in &set.notes {
            if !names.insert(&note.name) {
                out.push((
                    note.line,
                    format!("shared notes `{n}` keep two notes named `{}`", note.name),
                ));
            }
        }
    }
    for w in &f.workflows {
        let notes = declared(&w.body);
        let mut names = std::collections::HashSet::new();
        for n in &w.body.notes {
            if !names.insert(&n.name) {
                out.push((
                    n.line,
                    format!("workflow `{}` keeps two notes named `{}`", w.name, n.name),
                ));
            }
            if w.params.iter().any(|p| p.name == n.name)
                || f.metric(&n.name).is_some()
                || matches!(n.name.as_str(), "today" | "started")
            {
                out.push((
                    n.line,
                    format!(
                        "note `{}` is also an input, a metric or one of the language's own names: choose another name",
                        n.name
                    ),
                ));
            }
        }
        walk(f, &w.name, &agents_of(&w.body), &notes, &w.body.steps, &mut out);
        for l in &w.body.ready_listens {
            if let Some(owner) = f.queue(&l.queue).and_then(|q| q.owner.as_ref()) {
                if !agents_of(&w.body).contains(owner) && f.agent(owner).is_some() {
                    out.push((
                        l.line,
                        format!(
                            "`on ready {}`: `{owner}` owns `{}`, and `{}` is not run by it: a run begun by ready work is there to take it",
                            l.queue, l.queue, w.name
                        ),
                    ));
                }
            }
            if f.queue(&l.queue).is_none() {
                out.push((
                    l.line,
                    format!(
                        "`on ready {}`: no queue of that name{}",
                        l.queue,
                        crate::check::near(&l.queue, f.queues.iter().map(|q| q.name.as_str()))
                    ),
                ));
            }
            if !f.roles.contains(&l.role) {
                out.push((
                    l.line,
                    format!("`on ready {}`: role `{}` is not declared", l.queue, l.role),
                ));
            }
            if w.params.iter().any(|p| p.default.is_none()) {
                out.push((
                    l.line,
                    format!(
                        "`on ready {}`: a run begun by ready work is given no inputs, so every input of `{}` needs a default",
                        l.queue, w.name
                    ),
                ));
            }
        }
    }
    out
}

/// The rules some `defer ... until rule(...)` of the program asks.
pub fn until_rules(f: &File) -> std::collections::HashSet<String> {
    use crate::ast::{KeepOp, Step, Until};
    fn walk(steps: &[Step], out: &mut std::collections::HashSet<String>) {
        for s in steps {
            match s {
                Step::Keep(k) => {
                    if let KeepOp::Put {
                        until: Some(Until::Rule(name, _)),
                        ..
                    } = &k.op
                    {
                        out.insert(name.clone());
                    }
                }
                Step::Workflow(w) => walk(&w.body.steps, out),
                _ => {}
            }
            for b in s.blocks() {
                walk(b, out);
            }
        }
    }
    let mut out = std::collections::HashSet::new();
    for w in &f.workflows {
        walk(&w.body.steps, &mut out);
    }
    out
}

/// Carries out what a program's policy says of what is kept (`keep notes`,
/// `keep carried`, `redact`) on a board. Answers what it dropped and
/// scrubbed. With `dry`, nothing is changed.
pub fn sweep(
    board: &dyn crate::board::Board,
    rules: &crate::retention::Rules,
    now: u64,
    dry: bool,
) -> Result<Value, String> {
    let op = rules.kept_op();
    if dry {
        // On a copy: the same arithmetic, written nowhere.
        let mut copy = Value::Null;
        board.keep(&mut |doc| {
            copy = doc.clone();
            Ok(Value::Null)
        })?;
        return apply(&mut copy, "", &op, now);
    }
    crate::board::kept(board, "", &op, now)
}

/// The workflows that begin when work is ready: each with the role it
/// begins as, for each queue that has an item ready (or whose deferred item
/// is due by the clock) and no run of that workflow already holding one.
/// An item that waits on a rule is not looked at here: a run asks the rule.
pub fn ready_listeners(
    file: &File,
    board: &dyn crate::board::Board,
    now: u64,
) -> Vec<(String, String, String)> {
    let mut out = vec![];
    for w in &file.workflows {
        for l in &w.body.ready_listens {
            let Ok(items) = crate::board::kept(
                board,
                "",
                &Op::Items {
                    queue: l.queue.clone(),
                },
                now,
            ) else {
                continue;
            };
            let ready = items.as_array().into_iter().flatten().any(|i| {
                match i["state"].as_str() {
                    Some("ready" | "deferred") => {
                        i["attempts"].as_u64().unwrap_or(0) < 3
                            && due(&i["until"], now).unwrap_or(false)
                    }
                    _ => false,
                }
            });
            if ready {
                out.push((w.name.clone(), l.role.clone(), l.queue.clone()));
            }
        }
    }
    out
}
