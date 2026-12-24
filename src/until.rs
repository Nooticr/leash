//! `wait until desk.free > 0 timeout 3d -> held`: a run that waits until what
//! the program keeps between runs, its notes, its queues and the team's
//! figures, is as a condition says.
//!
//! The condition reads what the run has too, so it is the run that asks it,
//! each time it is played. Here is what tells whoever plays runs that there
//! is something new to ask it of: which notes, items and figures a wait reads
//! (written on the journal as it begins, `until.waiting`, with how they stood
//! then), and how they stand on the board.

use crate::ast::{Expr, File};
use crate::board::Board;
use crate::keep::Op;
use serde_json::{json, Value};

/// Whether what this name stands for may change while a run waits.
pub fn changes(file: &File, name: &str) -> bool {
    let own = |w: &crate::ast::Workflow| w.body.notes.iter().any(|n| n.name == name);
    file.metric(name).is_some()
        || file.shared_notes.iter().any(|s| s.name == name)
        || file.workflows.iter().any(own)
}

/// Whether any workflow of the program waits so.
pub fn waited_for(file: &File) -> bool {
    use crate::ast::Step;
    fn some(steps: &[Step]) -> bool {
        steps.iter().any(|s| match s {
            Step::WaitHeld(_) => true,
            Step::Workflow(w) => some(&w.body.steps),
            _ => s.blocks().into_iter().any(some),
        })
    }
    file.workflows.iter().any(|w| some(&w.body.steps))
}

/// What a condition reads of the board: the figures, under whom the notes
/// are kept (`holder`: the workflow that plays it, for its own), and of the
/// queues (`looks`) an item, by its id, or how the whole stands.
pub fn reads(
    file: &File,
    cond: &Expr,
    looks: &[(String, Option<String>)],
    workflow: &str,
    holder: &str,
) -> Value {
    let mut names = vec![];
    crate::expr::reads(cond, &mut vec![], &mut names);
    let of = |n: &&String| file.metric(n).is_some();
    let figures: Vec<&String> = names.iter().filter(of).collect();
    let shared = |n: &&String| file.shared_notes.iter().any(|s| s.name == **n);
    let mut notes: Vec<&str> = names.iter().filter(shared).map(String::as_str).collect();
    let own = file.workflow(workflow).map(|w| &w.body.notes);
    if names
        .iter()
        .any(|n| own.is_some_and(|own| own.iter().any(|d| d.name == *n)))
    {
        notes.push(holder);
    }
    let mut out = json!({"figures": figures, "notes": notes});
    let queues = looks.iter().filter(|(_, id)| id.is_none());
    let queues: Vec<&String> = queues.map(|(q, _)| q).collect();
    let items = looks.iter().filter(|(_, id)| id.is_some());
    let items: Vec<&(String, Option<String>)> = items.collect();
    if !queues.is_empty() {
        out["queues"] = json!(queues);
    }
    if !items.is_empty() {
        out["items"] = json!(items);
    }
    out
}

/// The waits a run has not yet ended: `{addr, step, cond, reads, until}`. A
/// run that is over waits for nothing.
pub fn open_waits(events: &[Value]) -> Vec<Value> {
    let kind = |e: &Value, of: &[&str]| e["kind"].as_str().is_some_and(|k| of.contains(&k));
    if !events.iter().any(|e| kind(e, &["until.waiting"]))
        || events
            .iter()
            .any(|e| kind(e, &["run.done", "run.failed", "run.cancelled"]))
    {
        return vec![];
    }
    let behind = crate::race::Behind::of(events);
    let ended = |w: &Value| {
        events
            .iter()
            .any(|e| kind(e, &["until.held", "until.timeout"]) && e["addr"] == w["addr"])
    };
    events
        .iter()
        .filter(|e| kind(e, &["until.waiting"]) && !behind.holds(e) && !ended(e))
        .map(|w| {
            let d = &w["data"];
            let mut said = json!({"addr": w["addr"], "step": w["path"], "cond": d["cond"],
                                  "reads": d["reads"], "stood": d["stood"], "until": d["until"]});
            if d["for"] == crate::inbox::NO_END {
                said["open"] = true.into();
            }
            said
        })
        .collect()
}

/// How an item stands, `fixes.status(id)`, as a program reads it: with whose
/// the queue is, and who answers for the item.
pub fn status(
    q: &crate::ast::QueueDecl,
    id: &str,
    board: &dyn Board,
    now: u64,
) -> Result<Value, String> {
    let op = Op::Status {
        queue: q.name.clone(),
        id: id.to_string(),
    };
    let mut status = crate::board::kept(board, "", &op, now)?;
    status["owner"] = json!(q.owner.clone().unwrap_or_default());
    let assignee = status["assignee"].as_str().unwrap_or("").to_string();
    status["responsible"] = match assignee.is_empty() {
        true => status["owner"].clone(),
        false => json!(assignee),
    };
    Ok(status)
}

/// A queue's work figures, `fixes.figures()`, as a program reads them.
pub fn figures(queue: &str, board: &dyn Board, now: u64) -> Result<Value, String> {
    let op = Op::Figures {
        queue: queue.to_string(),
    };
    crate::board::kept(board, "", &op, now).map(|f| crate::keep::program_figures(&f))
}

/// How what these waits read stood as each began. Where two saw it differ, it
/// is not known (`null`): it is news to one of them.
pub fn stood(waits: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for (k, v) in waits
        .iter()
        .filter_map(|w| w["stood"].as_object())
        .flatten()
    {
        let was = out.entry(k.clone()).or_insert_with(|| v.clone());
        if was != v {
            *was = Value::Null;
        }
    }
    Value::Object(out)
}

/// How what this run waits to see change stands now, where it is not as it was
/// when it was last looked at (`last`; the first time: as each wait began). It
/// should be played now: nobody else may be there to do it.
pub fn news(events: &[Value], board: &dyn Board, last: Option<&Value>) -> Option<Value> {
    let waits = open_waits(events);
    if waits.is_empty() {
        return None;
    }
    let reads: Vec<&Value> = waits.iter().map(|w| &w["reads"]).collect();
    let now = stands(board, reads, crate::inbox::now_ms());
    (last.unwrap_or(&stood(&waits)) != &now).then_some(now)
}

/// How all that is read here (`reads` of each wait) stands on the board now:
/// the same as before, and there is nothing new to ask.
pub fn stands<'v>(
    board: &dyn Board,
    all: impl IntoIterator<Item = &'v Value> + Clone,
    now: u64,
) -> Value {
    let mut out = serde_json::Map::new();
    let named = |of: &str| {
        let all = all.clone().into_iter().filter_map(|r| r[of].as_array());
        let mut all: Vec<&str> = all.flatten().filter_map(Value::as_str).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let figures = named("figures");
    if !figures.is_empty() {
        let now = board.read().unwrap_or_default();
        for f in figures {
            out.insert(
                format!("figure {f}"),
                now.get(f).cloned().unwrap_or_default(),
            );
        }
    }
    for n in named("notes") {
        let op = Op::Notes {
            workflow: n.to_string(),
        };
        // One that cannot be read is no news; the run says so if it is played.
        let held = crate::board::kept(board, "", &op, now).unwrap_or_default();
        let versions: serde_json::Map<String, Value> = held
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, n)| (name.clone(), n["version"].clone()))
            .collect();
        out.insert(format!("notes {n}"), Value::Object(versions));
    }
    // Of a queue it is enough to know that it is not as it was.
    let short = |v: Result<Value, String>| json!(crate::events::hash_of(&v.unwrap_or_default()));
    for q in named("queues") {
        out.insert(format!("queue {q}"), short(self::figures(q, board, now)));
    }
    let items = all
        .clone()
        .into_iter()
        .filter_map(|r| r["items"].as_array());
    for one in items.flatten() {
        let (queue, id) = (one[0].as_str().unwrap_or(""), one[1].as_str().unwrap_or(""));
        let op = Op::Status {
            queue: queue.to_string(),
            id: id.to_string(),
        };
        out.insert(
            format!("item {queue} {id}"),
            short(crate::board::kept(board, "", &op, now)),
        );
    }
    Value::Object(out)
}
