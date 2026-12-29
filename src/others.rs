//! What a run knows of other runs, and says to them.
//!
//! `one per user`: a workflow's runs are of something, and one at a time
//! lives for each. Which one that is is kept in the folder of the runs
//! (`.one/`), a small file for each, named by a hash: it holds the run's id
//! and nothing of what the run is of. Whether that run still lives is read
//! from its journal, so a run that ended, however it did, is in nobody's way.
//!
//! `account.status(user)`: how a run stands, read from its journal at once,
//! whatever it is busy with, and recorded by the run that asked.

use crate::ast::{File, KeepOp, Step, Type, TypeDecl, Workflow};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The type of `state`, in what `status` gives.
pub const STATE: &str = "RunState";
/// The states a run can be in; `none`: there is no such run.
pub const STATES: [&str; 9] = [
    "none",
    "starting",
    "running",
    "waiting",
    "paused",
    "held",
    "done",
    "failed",
    "cancelled",
];

/// How long a run that is about to begin has to make its journal: between
/// the two, whoever asked for it may have died.
const TO_BEGIN: u64 = 60_000;

/// The type `W.status(...)` gives, for the workflow `W`. No program can write
/// it: it is this workflow's own.
pub fn type_name(workflow: &str) -> String {
    format!("{workflow}.status")
}

fn asked_of(file: &File) -> Vec<String> {
    fn walk(file: &File, steps: &[Step], out: &mut Vec<String>) {
        for s in steps {
            if let Step::Keep(k) = s {
                if let KeepOp::Stand { workflow, .. } = &k.op {
                    if !out.contains(workflow) {
                        out.push(workflow.clone());
                    }
                }
            }
            // `wait until !archive.status(id).alive`
            if let Step::WaitHeld(w) = s {
                for l in &w.looks {
                    if file.workflow(&l.queue).is_some() && !out.contains(&l.queue) {
                        out.push(l.queue.clone());
                    }
                }
            }
            if let Step::Workflow(w) = s {
                walk(file, &w.body.steps, out);
            }
            s.blocks().into_iter().for_each(|b| walk(file, b, out));
        }
    }
    let mut out = vec![];
    for w in &file.workflows {
        walk(file, &w.body.steps, &mut out);
    }
    out
}

/// The types of what `status` gives, once the program is whole.
pub fn derive_types(file: &mut File) -> Vec<String> {
    let asked = asked_of(file);
    if asked.is_empty() {
        return vec![];
    }
    let mut wrong = vec![];
    let plain = |name: &str| TypeDecl {
        held: Default::default(),
        guards: vec![],
        from: None,
        name: name.to_string(),
        params: vec![],
        labels: vec![],
        origin: None,
        fields: vec![],
        docs: vec![],
        choices: vec![],
        untrusted: vec![],
        variants: vec![],
        line: 0,
    };
    match file.types.iter().find(|t| t.name == STATE) {
        Some(t) if t.line == 0 => {}
        Some(t) => wrong.push(format!(
            "line {}: `{STATE}` is the type of `state` in what `{}.status(...)` gives, and this program has a type of that name: choose another",
            t.line, asked[0]
        )),
        None => file.types.push(TypeDecl {
            held: Default::default(),
            guards: vec![],
            from: None,
            choices: STATES.iter().map(|s| s.to_string()).collect(),
            ..plain(STATE)
        }),
    }
    let maybe = |t: Type| match t {
        Type::Optional(_) => t,
        t => Type::Optional(Box::new(t)),
    };
    for name in asked {
        let made = type_name(&name);
        if file.types.iter().any(|t| t.name == made) {
            continue;
        }
        let Some(w) = file.workflow(&name) else {
            continue;
        };
        let mut fields = vec![
            (
                "state",
                Type::Named(STATE.into()),
                "how it stands: `none` if there is no such run",
            ),
            (
                "alive",
                Type::Bool,
                "whether it goes on: begun, and not over",
            ),
            ("run", maybe(Type::Text), "its id"),
            (
                "result",
                maybe(w.out_type.clone()),
                "what it gave, once done",
            ),
            (
                "error",
                maybe(Type::Text),
                "why it failed, or was cancelled",
            ),
            (
                "asks",
                Type::List(Box::new(Type::Text)),
                "what it waits for a person to answer",
            ),
            ("began", maybe(Type::Text), "when it began"),
            ("ended", maybe(Type::Text), "when it was over"),
        ];
        if let Some((t, _)) = &w.body.shows {
            fields.insert(3, ("shown", maybe(t.clone()), "what it last showed"));
        }
        file.types.push(TypeDecl {
            held: Default::default(),
            guards: vec![],
            from: None,
            docs: fields
                .iter()
                .map(|(n, _, d)| (n.to_string(), d.to_string()))
                .collect(),
            fields: fields
                .into_iter()
                .map(|(n, t, _)| (n.to_string(), t))
                .collect(),
            ..plain(&made)
        });
    }
    wrong
}

/// What `status` gives of a run there is none of.
pub fn none() -> Value {
    json!({"state": "none", "alive": false, "run": null, "shown": null, "result": null,
        "error": null, "asks": [], "began": null, "ended": null})
}

fn moment(ms: &Value) -> Value {
    ms.as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map_or(Value::Null, |t| {
            json!(t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        })
}

/// The journal of a run of this folder.
fn journal_of(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.jsonl"))
}

/// Where a server keeps what an accepted run is begun with, until its journal
/// has a first line.
fn launch_of(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.jsonl.launch"))
}

/// Whether the run has begun, or will be when a server looks.
pub(crate) fn accepted(dir: &Path, id: &str) -> bool {
    launch_of(dir, id).exists() || crate::journal::begun(journal_of(dir, id))
}

/// A process, as a run that waits to begin says who will begin it.
fn begun_by(pid: u32, host: &str, began: &str) -> Value {
    json!({"pid": pid, "host": host, "began": began})
}

/// Leaves a run to be begun: by the process this one hands it to
/// (`handed_to`), or by whoever looks once that is gone, the next server of
/// the folder or the command line (`left`). On the disk when this returns.
pub fn accept(dir: &Path, run: &crate::runtime::Spawn, now: u64) -> Result<(), String> {
    let path = launch_of(dir, &run.id);
    let (pid, host, began) = crate::journal::here();
    let launch = json!({
        "workflow": run.workflow, "inputs": run.inputs, "context": run.context,
        "as": run.role, "origin": run.origin, "asked": false, "since": now,
        "by": begun_by(pid, &host, &began),
    });
    crate::durable::replace(&path, launch.to_string().as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    // Its journal is there and empty, as that of any run accepted: it is
    // begun however long after.
    let _ = crate::private::create_new(journal_of(dir, &run.id));
    Ok(())
}

/// The run is begun by that process of this machine: as long as it is there
/// nobody else begins it.
pub fn handed_to(dir: &Path, id: &str, pid: u32) {
    let path = launch_of(dir, id);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    // (Gone already where that process was quick.)
    let Ok(mut l) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let host = l["by"]["host"].as_str().unwrap_or("").to_string();
    let began = crate::alive::since(pid).unwrap_or_default();
    l["by"] = begun_by(pid, &host, &began);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    // Flushed: what the run is begun with is in it. Which of the two is there
    // after a power cut is the same.
    if crate::private::write(&tmp, l.to_string()).is_ok() {
        let _ = crate::durable::moved(&tmp, &path);
    }
}

/// It has begun, or will not: nobody is to begin it any more.
pub fn no_longer_left(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(launch_of(dir, id));
}

/// The runs of the folder that were to be begun and were not, whose process
/// is gone: it was killed first, or the power went. `but` the one whose
/// journal this process is about to play.
pub fn left(file: &File, dir: &Path, but: Option<&Path>) -> Vec<crate::runtime::Spawn> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let id = name.strip_suffix(".jsonl.launch");
        let its = |id: &&str| but.and_then(Path::file_name) == journal_of(dir, id).file_name();
        let Some(id) = id.filter(|id| an_id(id) && !its(id)) else {
            continue;
        };
        if crate::journal::begun(journal_of(dir, id)) {
            no_longer_left(dir, id);
            continue;
        }
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let l: Value = serde_json::from_str(&text).unwrap_or_default();
        let said = |k: &str| l[k].as_str().unwrap_or("").to_string();
        let by = &l["by"];
        // One of a server that says nothing of itself, or a moment that was
        // missed: that is for a server.
        let (Some(pid), Some(host), true) = (
            by["pid"].as_u64(),
            by["host"].as_str(),
            l["missed"].is_null(),
        ) else {
            continue;
        };
        let began = by["began"].as_str().unwrap_or("");
        let mine = pid == u64::from(std::process::id());
        let there = crate::journal::there(pid as u32, host, began, &e.path());
        if mine || there.is_some() || file.workflow(&said("workflow")).is_none() {
            continue;
        }
        let run = crate::runtime::Spawn {
            id: id.to_string(),
            workflow: said("workflow"),
            inputs: l["inputs"].clone(),
            context: l["context"].clone(),
            role: said("as"),
            origin: l["origin"].clone(),
        };
        out.push((l["since"].as_u64(), run));
    }
    out.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
    out.into_iter().map(|(_, run)| run).collect()
}

/// Whether this can be the id of a run: one is the name of a file of the
/// folder, and nothing said by a program or a caller leads out of it.
pub(crate) fn an_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// How the run of that id stands, and the one that goes on in its place if it
/// began again. `workflow`: a run of another is not the one asked for.
pub fn stand(dir: &Path, id: &str, workflow: &str) -> Result<Value, String> {
    if !an_id(id) {
        return Ok(none());
    }
    let mut id = id.to_string();
    let mut shown = Value::Null;
    for _ in 0..10_000 {
        let path = journal_of(dir, &id);
        let there = path.try_exists();
        if !there.map_err(|e| format!("{}: {e}", path.display()))? {
            // Accepted by a server, and waiting for its place.
            if !PathBuf::from(format!("{}.launch", path.display())).exists() {
                return Ok(none());
            }
            let mut s = none();
            (s["state"], s["alive"], s["run"]) = (json!("starting"), json!(true), json!(id));
            return Ok(s);
        }
        let mut s = crate::status(&path.to_string_lossy())?;
        if s["state"] != "starting" && s["workflow"] != workflow {
            return Err(format!(
                "run `{id}` is one of `{}`, not of `{workflow}`",
                s["workflow"].as_str().unwrap_or("?")
            ));
        }
        if !s["shown"].is_null() {
            shown = s["shown"].take();
        }
        if let Some(next) = s["goes_on"].as_str().filter(|n| an_id(n)) {
            // The next one may not have its journal yet: this one stands for it.
            if journal_of(dir, next).exists() {
                id = next.to_string();
                continue;
            }
        }
        return Ok(as_told(&s, &id, shown));
    }
    Err(format!(
        "run `{id}`: it began again more times than can be followed"
    ))
}

/// What `status` gives of a run, from how its journal says it stands.
fn as_told(s: &Value, id: &str, shown: Value) -> Value {
    let state = s["state"].as_str().unwrap_or("running");
    let over = matches!(state, "done" | "failed" | "cancelled") && !s["goes_on"].is_string();
    let asks: Vec<Value> = s["pending"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["message"].as_str().map(|m| json!(m)))
        .collect();
    json!({
        "state": if s["goes_on"].is_string() { "running" } else { state },
        "alive": !over,
        "run": id,
        "shown": shown,
        "result": if over && state == "done" { s["output"].clone() } else { Value::Null },
        "error": match state {
            "failed" => s["reason"].clone(),
            "cancelled" => s["cancelled"]["reason"].clone(),
            _ => Value::Null,
        },
        "asks": asks,
        "began": moment(&s["started_at"]),
        "ended": if over { moment(&s["ended_at"]) } else { Value::Null },
    })
}

/// Whether the run of this id was stopped by this step (`Reach::step`).
pub fn stopped_by(dir: &Path, id: &str, step: &str) -> bool {
    an_id(id)
        && crate::status(&journal_of(dir, id).to_string_lossy())
            .is_ok_and(|s| s["cancelled"]["from"] == step)
}

/// The same of a run whose journal is held in memory (a test's).
pub(crate) fn stand_in_memory(j: &crate::journal::Journal, id: &str) -> Option<Value> {
    let mut s = crate::standing(j, "").ok()?;
    // An answer that takes its time (`takes 5m`) is an agent at work, and no
    // wait of the run.
    let asks = s["pending"].as_array().is_some_and(|p| !p.is_empty());
    if s["state"] == "waiting" && !asks && !crate::tell::at_work(&j.events).is_empty() {
        s["state"] = json!("running");
    }
    Some(as_told(&s, id, s["shown"].clone()))
}

/// Whether the run lives: it is under way, waits, or is about to begin.
pub(crate) fn lives(dir: &Path, id: &str, since: u64, now: u64) -> bool {
    let path = journal_of(dir, id);
    let young = now.saturating_sub(since) < TO_BEGIN;
    match std::fs::metadata(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => true,
        Err(_) => young || PathBuf::from(format!("{}.launch", path.display())).exists(),
        Ok(_) if !crate::journal::begun(&path) => {
            young || PathBuf::from(format!("{}.launch", path.display())).exists()
        }
        // One whose journal cannot be read is not known to be over.
        Ok(_) => match crate::journal::ending(&path) {
            Ok(e) => match e.over.as_ref().map(|o| o["data"]["goes_on"].as_str()) {
                // It hands over: the next one takes its place as it begins.
                Some(Some(next)) => next != id && lives(dir, next, since.max(e.last_at), now),
                Some(None) => false,
                None => true,
            },
            Err(_) => true,
        },
    }
}

thread_local! {
    /// The locks this thread holds, while a run ends or a signal arrives
    /// (`Place::turn`, `turns_of`).
    static TURNS: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(vec![]) };
}

/// The end of a run and the beginning of the next in its place, as one.
pub struct Turn(PathBuf, std::fs::File);

impl Turn {
    pub(crate) fn at(lock: PathBuf) -> Result<Turn, String> {
        let file = crate::durable::hold(&lock, Duration::from_secs(30), "the runs of one")?;
        TURNS.with(|t| t.borrow_mut().push(lock.clone()));
        Ok(Turn(lock, file))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TURNS.with(|t| t.borrow_mut().retain(|l| *l != self.0));
        let _ = self.1.unlock();
    }
}

/// Holds the places of what a signal is of, for the workflows that listen for
/// it, until this is dropped. The moment a signal arrived, its being kept and
/// which run it finds alive are one step then. Were they three, one that
/// arrived just before a run took its place, and looked for a run just after,
/// would be left to that run, which hears only what came since it began.
pub fn turns_of(file: &File, signal: &str, value: &Value, dir: &Path) -> Result<Vec<Turn>, String> {
    let mut locks = vec![];
    for (w, l) in file.listeners(signal) {
        if l.gathers() || w.body.one_per.is_none() {
            continue;
        }
        let inputs = json!({w.params[0].name.clone(): value});
        // What it is of may be none: said where the run would begin.
        if let Ok(Some(p)) = place(file, w, &inputs, dir) {
            locks.push(p.lock_file());
        }
    }
    // In one order, so that two signals never wait for each other.
    locks.sort();
    locks.dedup();
    locks.retain(|l| !TURNS.with(|t| t.borrow().contains(l)));
    locks.into_iter().map(Turn::at).collect()
}

/// Where the run of one subject is written down.
#[derive(Debug, Clone)]
pub struct Place {
    dir: PathBuf,
    file: PathBuf,
}

/// What a run is of, given these inputs, for a workflow that is `one per`
/// something: a text, a number, or a record or tuple of such.
pub fn subject(file: &File, wf: &Workflow, inputs: &Value) -> Result<Option<Value>, String> {
    let Some(one) = &wf.body.one_per else {
        return Ok(None);
    };
    // An input that was not given has the value it starts with.
    let scope = crate::required::filled(file, wf, inputs)?;
    let of = crate::testing::eval_in(file, &one.on, &Value::Object(scope))
        .map_err(|m| format!("`one per {}`: {m}", one.src))?;
    if of.is_null() || of.as_str().is_some_and(|t| t.trim().is_empty()) {
        return Err(format!(
            "`one per {}`: it is empty, and names nothing",
            one.src
        ));
    }
    Ok(Some(of))
}

/// Under which name the board keeps the notes of a run of this workflow with
/// these inputs: the workflow's, and for one that is `one per` something,
/// each has its own: `account("ana")`.
pub fn holder(file: &File, wf: &Workflow, inputs: &Value) -> Result<String, String> {
    if wf.body.notes.is_empty() {
        return Ok(wf.name.clone());
    }
    Ok(match subject(file, wf, inputs)? {
        Some(of) => format!("{}({})", wf.name, sorted(&of)),
        None => wf.name.clone(),
    })
}

/// The run a person names by what it is of: `account("ana")`, or, of more
/// than one thing, `desk(["ana", 3])`. The workflow, and what it is of.
pub fn holder_of<'f>(file: &'f File, name: &str) -> Result<Option<(&'f Workflow, Value)>, String> {
    let Some((wf, of)) = name.split_once('(') else {
        return Ok(None);
    };
    let (Some(w), Some(of)) = (file.workflow(wf), of.strip_suffix(')')) else {
        return Ok(None);
    };
    if w.body.one_per.is_none() {
        return Err(format!(
            "`{wf}` is not `one per` anything: a run of it is named by its id"
        ));
    }
    // A name a shell took the quotes of is still a text.
    let of = serde_json::from_str(of).unwrap_or_else(|_| json!(of));
    Ok(Some((w, of)))
}

/// The holder of notes a person names: `account("ana")`, the notes one run
/// of `account` at a time has. Its workflow, and the name as it is kept.
pub fn holder_named<'f>(
    file: &'f File,
    name: &str,
) -> Result<Option<(&'f Workflow, String)>, String> {
    let (wf, of) = match name.split_once('(') {
        Some((wf, of)) => (wf, of.strip_suffix(')')),
        None => (name, None),
    };
    let Some(w) = file.workflow(wf) else {
        return Ok(None);
    };
    match (&w.body.one_per, of) {
        (None, None) if name == wf => Ok(Some((w, name.to_string()))),
        (None, _) => Err(format!(
            "`{wf}` keeps the same notes for all its runs: `{wf}`, with nothing after it"
        )),
        (Some(one), None) => Err(format!(
            "`{wf}` keeps notes for each `{}`: say of which, `{wf}(\"ana\")`",
            one.src
        )),
        // A name a shell took the quotes of is still a text.
        (Some(_), Some(of)) => {
            let of = serde_json::from_str(of).unwrap_or_else(|_| json!(of));
            Ok(Some((w, format!("{wf}({})", sorted(&of)))))
        }
    }
}

/// The place a run of this workflow takes, given these inputs, in the folder.
pub fn place(
    file: &File,
    wf: &Workflow,
    inputs: &Value,
    dir: &Path,
) -> Result<Option<Place>, String> {
    Ok(subject(file, wf, inputs)?.map(|of| place_of(wf, &of, dir)))
}

/// Whether a run of this workflow has to do with other runs: it is one of
/// those of something, or it asks how one stands, stops one or speaks to it.
pub fn knows(file: &File, wf: &Workflow) -> bool {
    fn asks(file: &File, steps: &[Step], seen: &mut Vec<String>) -> bool {
        steps.iter().any(|s| match s {
            Step::Keep(k) => matches!(
                k.op,
                KeepOp::Stand { .. }
                    | KeepOp::Stop { .. }
                    | KeepOp::StopEvery { .. }
                    | KeepOp::Tell { .. }
            ),
            Step::WaitHeld(w) => w.looks.iter().any(|l| file.workflow(&l.queue).is_some()),
            Step::Workflow(w) => asks(file, &w.body.steps, seen),
            Step::Run(r) if !seen.contains(&r.target) => {
                seen.push(r.target.clone());
                file.workflow(&r.target)
                    .is_some_and(|w| asks(file, &w.body.steps, seen))
            }
            _ => s.blocks().into_iter().any(|b| asks(file, b, seen)),
        })
    }
    wf.body.one_per.is_some() || asks(file, &wf.body.steps, &mut vec![wf.name.clone()])
}

/// What a run last showed; one that has shown nothing yet has what the run
/// it goes on from showed.
pub fn shown(events: &[Value]) -> Option<Value> {
    let last = events.iter().rev().find(|e| e["kind"] == "run.shown");
    if let Some(e) = last {
        return Some(e["data"]["value"].clone());
    }
    let before = &events.first()?["data"]["origin"]["shown"];
    (!before.is_null()).then(|| before.clone())
}

/// The value as JSON, the fields of each record in the order of their names.
fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let all: std::collections::BTreeMap<&String, &Value> = m.iter().collect();
            Value::Object(
                all.into_iter()
                    .map(|(k, v)| (k.clone(), sorted(v)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        v => v.clone(),
    }
}

/// The same value is written the same, however its fields came.
fn one_way(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut all: Vec<(&String, &Value)> = m.iter().collect();
            all.sort_by_key(|(k, _)| *k);
            Value::Array(all.iter().map(|(k, v)| json!([k, one_way(v)])).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(one_way).collect()),
        v => v.clone(),
    }
}

/// How the run stands that a step names: by what it is of, where its workflow
/// is `one per` something (`of`), or by its id.
pub fn stand_by(
    dir: &Path,
    workflow: &str,
    which: &Value,
    of: bool,
    now: u64,
) -> Result<Value, String> {
    let id = which.as_str().filter(|id| an_id(id));
    if !of {
        let id = which
            .as_str()
            .ok_or_else(|| format!("the id of a run is a text, and this is {which}"))?;
        return stand(dir, id, workflow);
    }
    // Named by a run of it all the same (what a `spawn` gave).
    if let Some(s) = id
        .filter(|id| accepted(dir, id))
        .and_then(|id| stand(dir, id, workflow).ok())
    {
        return Ok(s);
    }
    place_named(workflow, which, dir).stand(workflow, now)
}

/// How a run stood when it was last looked at, and by which files that is
/// told: while they are as they were, so is the run.
struct Seen {
    files: Vec<(PathBuf, Option<(std::time::SystemTime, u64)>)>,
    stands: Value,
    /// When it was read, and how long that took.
    at: std::time::Instant,
    took: std::time::Duration,
}

/// How many runs are remembered so, at most.
const SEEN: usize = 4096;

static LAST_SEEN: std::sync::Mutex<Option<std::collections::HashMap<(PathBuf, String), Seen>>> =
    std::sync::Mutex::new(None);

fn stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The same for whoever looks each second whether a run has changed. A
/// journal is not read again for as long as nothing was written to it, and
/// one that is long and always written to takes a twentieth of the time at
/// most. `alive`: that is all that is asked, and its last lines say it.
pub(crate) fn seen(
    dir: &Path,
    workflow: &str,
    which: &Value,
    of: bool,
    alive: bool,
    now: u64,
) -> Result<Value, String> {
    let key = (dir.to_path_buf(), format!("{workflow} {of} {which}"));
    let lock = || LAST_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = lock().as_ref().and_then(|all| all.get(&key)) {
        let still = |(p, was): &(PathBuf, _)| stamp(p) == *was;
        if s.files.iter().all(still) || s.at.elapsed() < s.took * 20 {
            return Ok(s.stands.clone());
        }
        let run = s.stands["run"].as_str().filter(|r| alive && an_id(r));
        let goes_on =
            |r| crate::journal::ending(&journal_of(dir, r)).is_ok_and(|e| e.over.is_none());
        if s.stands["alive"] == true && run.is_some_and(goes_on) {
            return Ok(s.stands.clone());
        }
    }
    let at = std::time::Instant::now();
    // Which files those are is known once it is read, and what is written
    // while it is makes it news at the next look.
    let place = of.then(|| place_named(workflow, which, dir).file);
    let first = which.as_str().filter(|id| an_id(id));
    let mut files: Vec<PathBuf> = place.into_iter().collect();
    files.extend(first.map(|id| journal_of(dir, id)));
    let stamped = |files: &[PathBuf]| -> Vec<_> {
        let all = files.iter().map(|p| (p.clone(), stamp(p)));
        all.collect()
    };
    let mut before = stamped(&files);
    let mut stands = stand_by(dir, workflow, which, of, now)?;
    if let Some(run) = stands["run"].as_str().filter(|r| an_id(r)) {
        let path = journal_of(dir, run);
        if !files.contains(&path) {
            before.extend(stamped(&[path]));
            stands = stand_by(dir, workflow, which, of, now)?;
        }
    }
    let mut all = lock();
    let all = all.get_or_insert_with(Default::default);
    // One about to begin, or to hand over to the next, may change with no
    // word in these files.
    let settled = match stands["state"].as_str() {
        Some("none" | "starting") => false,
        _ => match stands["run"]
            .as_str()
            .map(|r| crate::journal::ending(&journal_of(dir, r)))
        {
            Some(Ok(e)) => e.over.is_none() || stands["alive"] == false,
            _ => false,
        },
    };
    if settled {
        if all.len() >= SEEN {
            all.clear();
        }
        let stands = stands.clone();
        let took = at.elapsed();
        all.insert(
            key,
            Seen {
                files: before,
                stands,
                at,
                took,
            },
        );
    } else {
        all.remove(&key);
    }
    Ok(stands)
}

/// The place of the run that is of this.
pub fn place_of(wf: &Workflow, of: &Value, dir: &Path) -> Place {
    place_named(&wf.name, of, dir)
}

fn place_named(workflow: &str, of: &Value, dir: &Path) -> Place {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(workflow.as_bytes());
    h.update(b"\0");
    h.update(one_way(of).to_string().as_bytes());
    let name: String = h
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    Place {
        dir: dir.to_path_buf(),
        file: dir.join(".one").join(format!("{name}.json")),
    }
}

impl Place {
    /// Who has the place, and since when. An error where that cannot be read:
    /// it is not free for that.
    fn read(&self) -> Result<Option<(String, u64)>, String> {
        let text = crate::journal::text_if_any(&self.file)?;
        let v = text.and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let id = v.as_ref().and_then(|v| v["run"].as_str());
        let id = id.filter(|r| an_id(r)).map(str::to_string);
        Ok(id.map(|id| (id, v.map_or(0, |v| v["at"].as_u64().unwrap_or(0)))))
    }

    /// `was`: the run that goes on as this one.
    fn write(&self, id: &str, now: u64, was: Option<&str>) -> Result<(), String> {
        let mut held = json!({"run": id, "at": now});
        if let Some(was) = was {
            held["was"] = json!(was);
        }
        crate::durable::replace(&self.file, held.to_string().as_bytes())
            .map_err(|e| format!("{}: {e}", self.file.display()))
    }

    /// How the run that has the place stands. One that was handed it and has
    /// written nothing yet lives, and shows what the one before it showed.
    pub fn stand(&self, workflow: &str, now: u64) -> Result<Value, String> {
        for _ in 0..3 {
            let Some((id, at)) = self.read()? else {
                return Ok(none());
            };
            let mut s = stand(&self.dir, &id, workflow)?;
            let new = s["state"] == "none" || s["state"] == "starting" && s["shown"].is_null();
            let was = crate::journal::text_if_any(&self.file)?;
            let was = was.and_then(|t| serde_json::from_str::<Value>(&t).ok());
            let was = was.filter(|v| v["run"] == id.as_str());
            let Some(was) = was
                .as_ref()
                .and_then(|v| v["was"].as_str())
                .filter(|w| an_id(w))
            else {
                return Ok(s);
            };
            if !new || !lives(&self.dir, &id, at, now) {
                return Ok(s);
            }
            let before = stand(&self.dir, was, workflow)?;
            // It began while this was read.
            if before["run"] == id.as_str() {
                continue;
            }
            if s["state"] == "none" {
                (s["state"], s["alive"], s["run"]) = (json!("starting"), json!(true), json!(id));
            }
            s["shown"] = before["shown"].clone();
            return Ok(s);
        }
        Ok(none())
    }

    fn lock_file(&self) -> PathBuf {
        // A few locks for all of them: none is left behind for each.
        let name = self.file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        self.file
            .with_file_name(format!("{}.lock", &name[..2.min(name.len())]))
    }

    fn locked<T>(&self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let lock = self.lock_file();
        // The run that ends, and begins the next in its place, holds it.
        if TURNS.with(|t| t.borrow().contains(&lock)) {
            return f();
        }
        crate::durable::locked(&lock, Duration::from_secs(30), "the runs of one", f)
    }

    /// Nobody else takes the place, nor looks at who has it, until this is
    /// let go of: what this thread does to the place meanwhile goes through.
    pub fn turn(&self) -> Result<Turn, String> {
        Turn::at(self.lock_file())
    }

    /// When the run `id` took the place, if it is the one that has it: what
    /// comes from then on is left to it.
    pub fn since(&self, id: &str) -> Option<u64> {
        let its = self.read().ok()?;
        its.filter(|(held, _)| held == id).map(|(_, at)| at)
    }

    /// The last run there was of it, alive or not.
    pub fn run(&self) -> Result<Option<String>, String> {
        Ok(self.read()?.map(|(id, _)| id))
    }

    /// Takes the place for the run `id`, unless another lives there: then
    /// answers which.
    pub fn claim(&self, id: &str, now: u64) -> Result<Option<String>, String> {
        self.locked(|| {
            // It may have waited for the run before to end.
            let now = now.max(crate::inbox::now_ms());
            if let Some((held, at)) = self.read()? {
                if held == id {
                    return Ok(None);
                }
                if lives(&self.dir, &held, at, now) {
                    return Ok(Some(held));
                }
            }
            self.write(id, now, None)?;
            Ok(None)
        })
    }

    /// Lets go of a place taken for a run that did not begin.
    pub fn leave(&self, id: &str) {
        let _ = self.locked(|| {
            if self.run()?.as_deref() == Some(id) && !journal_of(&self.dir, id).exists() {
                let _ = std::fs::remove_file(&self.file);
            }
            Ok(())
        });
    }

    /// The run `from` goes on as `to`, in its place.
    pub fn hand_over(&self, from: &str, to: &str, now: u64) -> Result<(), String> {
        self.locked(|| match self.read()? {
            Some((held, _)) if held != from && held != to => Ok(()),
            _ => self.write(to, now, Some(from)),
        })
    }
}

/// Why a run is not begun: another lives for what it is of.
pub fn taken(wf: &Workflow, run: &str) -> String {
    let of = wf.body.one_per.as_ref().map_or("", |o| o.src.as_str());
    format!(
        "`{}` has one run at a time for each `{of}`, and run `{run}` lives for this one",
        wf.name
    )
}

/// Removes what is written down of runs that are no more: their journals were
/// pruned. `gone`: how long ago the place must have been taken.
pub fn sweep(dir: &Path, now: u64) {
    let Ok(all) = std::fs::read_dir(dir.join(".one")) else {
        return;
    };
    for e in all.flatten() {
        let file = e.path();
        if file.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let p = Place {
            dir: dir.to_path_buf(),
            file,
        };
        let _ = p.locked(|| {
            if let Some((id, at)) = p.read()? {
                if now.saturating_sub(at) > TO_BEGIN
                    && matches!(journal_of(dir, &id).try_exists(), Ok(false))
                    && !lives(dir, &id, at, now)
                {
                    let _ = std::fs::remove_file(&p.file);
                }
            }
            Ok(())
        });
    }
}

/// What a run asks to have said to another: to stop, or a word to its agents.
#[derive(Debug, Clone)]
pub struct Reach {
    pub workflow: String,
    /// The id of the run.
    pub run: String,
    /// The text of a `tell`; `None` for a `cancel`.
    pub tell: Option<String>,
    /// Why it is to stop.
    pub reason: String,
    /// As whom: the role of the run that asks.
    pub role: String,
    /// The run that asks.
    pub from: String,
    /// The step of it that does, by its address.
    pub at: String,
}

impl Reach {
    /// Who asks, as the run that is stopped keeps it.
    pub fn step(&self) -> String {
        format!("{} {}", self.from, self.at)
    }
}

/// Says it to the run of that id in the folder, and answers whether there was
/// somebody to hear: a run told to stop had not ended, and a word found an
/// agent at work. Whoever plays the run is not told here.
pub fn reach(program: &crate::Program, dir: &Path, ask: &Reach) -> Result<bool, String> {
    let path = journal_of(dir, &ask.run);
    let path = path.to_string_lossy();
    let over = || {
        crate::journal::Journal::existing(&path)
            .is_ok_and(|j| j.ended().is_some() || j.cancelled().is_some())
    };
    let Some(text) = &ask.tell else {
        let reason = match ask.reason.trim() {
            "" => format!("run `{}` asked for it", ask.from),
            r => r.to_string(),
        };
        let said = crate::host::Stopped {
            by: ask.role.clone(),
            reason,
            next: None,
            from: Some(ask.step()),
        };
        return match crate::stop(program, &path, &said) {
            Ok(_) => Ok(true),
            // It ended a moment ago, by itself.
            Err(_) if over() => Ok(false),
            Err(m) => Err(m),
        };
    };
    let at_work = crate::journal::Journal::existing(&path)
        .map(|j| crate::tell::at_work(&j.events))
        .unwrap_or_default();
    if at_work.is_empty() {
        return Ok(false);
    }
    match crate::tell(program, &path, &ask.role, None, None, text) {
        Ok(_) => Ok(true),
        Err(_) if over() => Ok(false),
        Err(m) => Err(m),
    }
}

/// Whether a run of `workflow` may begin as `id` with these inputs: it takes
/// the place of what it is of. Otherwise, the id of the run that lives.
pub fn begins(
    file: &File,
    workflow: &str,
    inputs: &Value,
    dir: &Path,
    id: &str,
    now: u64,
) -> Result<Option<String>, String> {
    let Some(wf) = file.workflow(workflow) else {
        return Ok(None);
    };
    match place(file, wf, inputs, dir)? {
        Some(p) => p.claim(id, now),
        None => Ok(None),
    }
}

/// The place that the run `from` holds, if a run of `workflow` with these
/// inputs is of the same: the one that goes on for it takes it over.
pub fn held_by(
    file: &File,
    workflow: &str,
    inputs: &Value,
    dir: &Path,
    from: &str,
) -> Result<Option<Place>, String> {
    let Some(wf) = file.workflow(workflow) else {
        return Ok(None);
    };
    let place = place(file, wf, inputs, dir)?;
    let its = match &place {
        Some(p) => p.run()?.as_deref() == Some(from),
        None => false,
    };
    Ok(place.filter(|_| its))
}

/// What reaches another run: whoever embeds the engine knows where it is
/// played. Answers whether there was somebody to hear.
pub type Reacher<'a> = std::sync::Arc<dyn Fn(&Reach) -> Result<bool, String> + Send + Sync + 'a>;
