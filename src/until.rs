//! `wait until desk.free > 0 timeout 3d -> held`: a run that waits until what
//! the program keeps between runs, its notes, its queues, what it remembers of
//! a subject and the team's figures, is as a condition says.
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
/// are kept (`holder`: the workflow that plays it, for its own), of the queues
/// (`looks`) an item, by its id, or how the whole stands, and of a memory the
/// record of a subject.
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
    let case: Vec<&str> = notes.iter().copied().filter(|n| file.per_run(n)).collect();
    notes.retain(|n| !file.per_run(n));
    let own = file.workflow(workflow).map(|w| &w.body.notes);
    if names
        .iter()
        .any(|n| own.is_some_and(|own| own.iter().any(|d| d.name == *n)))
    {
        notes.push(holder);
    }
    let mut out = json!({"figures": figures, "notes": notes});
    if !case.is_empty() {
        out["case"] = json!(case);
    }
    // (A run is told of by whoever waits for it: `Runtime::runs_read`.)
    let of_queue = |q: &&(String, Option<String>)| file.queue(&q.0).is_some();
    let of_memory = |q: &&(String, Option<String>)| file.memory(&q.0).is_some();
    let subjects: Vec<_> = looks.iter().filter(of_memory).collect();
    if !subjects.is_empty() {
        out["subjects"] = json!(subjects);
    }
    let looks = looks.iter().filter(of_queue);
    let queues = looks.clone().filter(|(_, id)| id.is_none());
    let queues: Vec<&String> = queues.map(|(q, _)| q).collect();
    let items = looks.filter(|(_, id)| id.is_some());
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
                                  "reads": now_of(events, &d["reads"]), "stood": d["stood"], "until": d["until"]});
            if d["for"] == crate::inbox::NO_END {
                said["open"] = true.into();
            }
            if d["connect"].is_object() {
                said["connect"] = d["connect"].clone();
            }
            said
        })
        .collect()
}

/// How long a list of a run's own notes is written out whole at each addition.
const WHOLE: usize = 32;

/// What the line of an addition to a note of the run's own (`notes claim per
/// run`) says the note became, `now`: the whole of it, or, of a long list,
/// how many are in it and how many were when it was last written whole. A
/// list that grows by one a thousand times is not written a thousand times.
pub(crate) fn said_whole<'e>(
    mut before: impl Iterator<Item = &'e Value>,
    note: &str,
    now: &Value,
) -> Option<(usize, usize)> {
    let len = now.as_array().map(Vec::len).filter(|n| *n > WHOLE)?;
    let last = before.find(|e| e["data"]["note"] == note)?;
    let d = &last["data"];
    let whole = match d.get("now") {
        Some(had) => had.as_array()?.len(),
        None => d["whole"].as_u64()? as usize,
    };
    (whole > 0 && len < 2 * whole).then_some((len, whole))
}

/// What a note became by a line of the run: what it says, or what the lines
/// of the same note `before` it (the latest first) add up to.
pub(crate) fn became<'e>(before: impl Iterator<Item = &'e Value>, line: &'e Value) -> Value {
    let d = &line["data"];
    if let Some(now) = d.get("now") {
        return now.clone();
    }
    let mut more = vec![&d["value"]];
    let mut next = d["version"].as_u64().unwrap_or(0);
    let mut out = json!([]);
    for e in before {
        let e = &e["data"];
        if e["note"] != d["note"] || e["version"].as_u64() != next.checked_sub(1) {
            continue;
        }
        next -= 1;
        if let Some(now) = e.get("now") {
            out = now.clone();
            break;
        }
        more.push(&e["value"]);
    }
    for v in more.into_iter().rev() {
        grow(&mut out, v);
    }
    out
}

/// One more addition to a list, as `keep::added` makes it.
pub(crate) fn grow(list: &mut Value, value: &Value) {
    let Some(all) = list.as_array_mut() else {
        return;
    };
    match value {
        Value::Array(some) => all.extend(some.iter().cloned()),
        one => all.push(one.clone()),
    }
}

/// What the run has in the notes that are its alone (`notes claim per run`),
/// by set and name, as the board would keep them. `only`: of these sets.
pub fn case(events: &[Value], only: Option<&Value>) -> Value {
    let mut out = json!({});
    let its = |e: &&Value| e["kind"] == "note.written" && e["data"]["per_run"] == true;
    for e in events.iter().filter(its) {
        let (d, set) = (&e["data"], e["data"]["shared"].as_str().unwrap_or(""));
        let wanted = |o: &Value| o.as_array().is_some_and(|o| o.iter().any(|s| *s == set));
        let name = d["note"].as_str().and_then(|n| n.split_once('.'));
        let Some((_, name)) = name.filter(|_| only.is_none_or(wanted)) else {
            continue;
        };
        let version = d["version"].as_u64().unwrap_or(0);
        if out[set][name]["version"].as_u64().unwrap_or(0) < version {
            let by = &events[0]["data"]["id"];
            let value = match d.get("now") {
                Some(now) => now.clone(),
                None => {
                    let mut had = out[set][name]["value"].take();
                    grow(&mut had, &d["value"]);
                    had
                }
            };
            let mut held = json!({"version": version, "at": e["ts"], "by": by});
            // (Moved there: `json!` would copy a long list at each line.)
            held["value"] = value;
            out[set][name] = held;
        }
    }
    out
}

/// What a wait reads, with how the notes of its own run stand now, which only
/// the run's journal says (`stands` reads the rest on the board).
pub fn now_of(events: &[Value], reads: &Value) -> Value {
    let mut reads = reads.clone();
    if reads["case"].is_array() {
        let mut stand = serde_json::Map::new();
        let run = events.first().and_then(|e| e["data"]["id"].as_str());
        for (set, notes) in case(events, Some(&reads["case"]))
            .as_object()
            .into_iter()
            .flatten()
        {
            for (name, n) in notes.as_object().into_iter().flatten() {
                let whose = format!("{set}.{name} of {}", run.unwrap_or(""));
                stand.insert(whose, n["version"].clone());
            }
        }
        reads["case"] = Value::Object(stand);
    }
    reads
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

/// What is remembered of a subject, `loans(id)`: none where nobody has written
/// of it.
pub fn record(memory: &str, key: &str, board: &dyn Board, now: u64) -> Result<Value, String> {
    let op = Op::Memory(crate::memory::Mop::Get {
        memory: memory.to_string(),
        key: key.to_string(),
    });
    crate::board::kept(board, "", &op, now)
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

/// One run that a wait reads: under which name it is told of, and of how it
/// stands what the condition reads of it.
pub fn run_seen(read: &Value, stands: Result<Value, String>) -> (String, Value) {
    let mut of = stands.unwrap_or_default();
    if let (Some(fields), Some(all)) = (read["fields"].as_array(), of.as_object_mut()) {
        all.retain(|k, _| fields.iter().any(|f| f == k));
    }
    let name = format!(
        "run {} {}",
        read["workflow"].as_str().unwrap_or(""),
        read["which"]
    );
    (name, json!(crate::events::hash_of(&of)))
}

/// The runs that these waits read, `{workflow, which, one_per, fields}` each.
pub fn runs_read<'v>(all: impl IntoIterator<Item = &'v Value>) -> impl Iterator<Item = &'v Value> {
    let runs = all.into_iter().filter_map(|r| r["runs"].as_array());
    runs.flatten()
}

/// The journals beside this one whose runs wait to see how the run kept in it
/// ends: with no server, each is to be played now that it has.
pub fn waiting_for_run(file: &File, journal: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Some(id) = journal.file_stem().and_then(|s| s.to_str()) else {
        return vec![];
    };
    let beside = journal.parent().filter(|d| !d.as_os_str().is_empty());
    let dir = beside.unwrap_or(std::path::Path::new("."));
    if !waited_for(file) {
        return vec![];
    }
    let now = crate::inbox::now_ms();
    let is_it = |r: &Value| {
        let workflow = r["workflow"].as_str().unwrap_or("");
        let of = r["one_per"] == true;
        crate::others::stand_by(dir, workflow, &r["which"], of, now)
            .is_ok_and(|s| s["run"] == id && s["alive"] == false)
    };
    let waits = |path: &std::path::PathBuf| {
        // Few of the runs of a folder wait for another: the others are not
        // read as events.
        let some = std::fs::read(path).is_ok_and(|b| {
            let b = String::from_utf8_lossy(&b);
            b.contains("\"until.waiting\"") && b.contains("\"one_per\"")
        });
        let j = some.then(|| crate::journal::Journal::existing(&path.to_string_lossy()));
        let Some(Ok(j)) = j else { return false };
        let waits = open_waits(&j.events);
        let mut runs = runs_read(waits.iter().map(|w| &w["reads"]));
        runs.any(is_it)
    };
    let found = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut out: Vec<_> = (found.map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl") && p != journal)
        .filter(waits)
        .collect();
    out.sort();
    out
}

/// How those stand now, in this folder: where nothing was written to its
/// journal since it was last looked at, it is not read again.
pub fn runs_stand<'v>(
    dir: &std::path::Path,
    all: impl IntoIterator<Item = &'v Value>,
    now: u64,
) -> serde_json::Map<String, Value> {
    let one = |r: &'v Value| {
        let workflow = r["workflow"].as_str().unwrap_or("");
        let fields = r["fields"].as_array();
        let alive = fields.is_some_and(|f| f.len() == 1 && f[0] == "alive");
        let of = r["one_per"] == true;
        let stands = crate::others::seen(dir, workflow, &r["which"], of, alive, now);
        run_seen(r, stands)
    };
    runs_read(all).map(one).collect()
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
    let cases = all
        .clone()
        .into_iter()
        .filter_map(|r| r["case"].as_object());
    for (note, version) in cases.flatten() {
        out.insert(note.clone(), version.clone());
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
    if let Some(dir) = board.folder() {
        out.extend(runs_stand(&dir, all.clone(), now));
    }
    // Of a queue it is enough to know that it is not as it was.
    let short = |v: Result<Value, String>| json!(crate::events::hash_of(&v.unwrap_or_default()));
    for q in named("queues") {
        out.insert(format!("queue {q}"), short(self::figures(q, board, now)));
    }
    let accounts = |r: &'v Value| r["accounts"].as_array();
    for one in all.clone().into_iter().filter_map(accounts).flatten() {
        let (set, whose) = (one[0].as_str(), one[1].as_str());
        let (set, whose) = (set.unwrap_or(""), whose.unwrap_or(""));
        let is = board.account(set, whose).unwrap_or(Value::Null);
        out.insert(format!("account {set} {whose}"), is);
    }
    let pairs = |of: &str| {
        let all = all.clone().into_iter().filter_map(|r| r[of].as_array());
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let all = all.flatten().map(|one| (text(&one[0]), text(&one[1])));
        all.collect::<std::collections::BTreeSet<(String, String)>>()
    };
    for (memory, key) in pairs("subjects") {
        let held = record(&memory, &key, board, now).unwrap_or_default();
        out.insert(format!("{memory} {key}"), held["version"].clone());
    }
    for (queue, id) in pairs("items") {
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
