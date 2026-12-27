//! `when desk.free < 3 as owner` and `on change desk.free as owner`, in a
//! workflow: a run of it begins when what the program keeps between runs (a
//! note, one of the team's figures, a queue) comes to be as a condition says,
//! or is no longer what it was.
//!
//! It is looked at right after each write, by the run that wrote, and by
//! whoever plays runs (`leash serve`, `leash tick`) for what a person or
//! another program changed. What was last seen is kept on the board, under the
//! workflow and the words of the condition, and moves in one transaction: of
//! those that look at the same moment, one begins the run. How things stand is
//! read before that, so whoever moves it looks once more: a look at something
//! that has changed since is put right by the next.
//!
//! A run it begins is owed until it has begun: where the process stops between
//! the two, whoever looks later begins it, under the same id.
//!
//! `on change customers as owner`, of a memory, is told by the run that writes
//! the record (`runtime/when.rs`), as a signal is.

use crate::ast::{Expr, File, KeepOp, Step, WhenListen, Workflow};
use crate::board::Board;
use crate::parts::part;
use serde_json::{json, Value};

/// What the board keeps what was last seen under.
const SECTION: &str = "when_seen";
/// A run owed for longer than this is begun by whoever looks.
const OWED_MS: u64 = 60_000;
/// How many times a look is taken again because things moved.
const LOOKS: usize = 20;

/// A run that is to begin.
#[derive(Debug, Clone)]
pub struct Due {
    pub workflow: String,
    pub role: String,
    pub run: String,
    pub inputs: Value,
    /// The condition as written, or what changed.
    pub src: String,
    key: String,
}

impl Due {
    /// What begins it, where no run wrote what it is begun for.
    pub fn request(&self) -> crate::runtime::Spawn {
        crate::runtime::Spawn {
            id: self.run.clone(),
            workflow: self.workflow.clone(),
            inputs: self.inputs.clone(),
            context: json!({}),
            role: self.role.clone(),
            origin: json!({ "when": self.src }),
        }
    }

    /// Begun by the record of a memory that a run wrote.
    pub fn of_record(file: &File, w: &Workflow, l: &WhenListen, run: String, v: Value) -> Due {
        Due {
            workflow: w.name.clone(),
            role: l.role.clone(),
            run,
            inputs: inputs(file, w, l, &v),
            src: format!("{} {}", l.word(), l.src),
            key: String::new(),
        }
    }
}

/// What was written: only what reads it is looked at.
#[derive(Debug, Clone, Copy)]
pub enum Wrote<'x> {
    Notes(&'x str),
    Figure(&'x str),
    Queues,
    /// By somebody else, or not known: everything is looked at.
    Any,
}

/// Every such line of the file, with its workflow, those of a memory aside.
pub fn lines(file: &File) -> impl Iterator<Item = (&Workflow, &WhenListen)> {
    file.workflows
        .iter()
        .flat_map(|w| w.body.when_listens.iter().map(move |l| (w, l)))
        .filter(|(_, l)| l.memory(file).is_none())
}

/// What the run is given: what changed as it is now, where the workflow takes
/// it. A condition says nothing but that it holds.
pub fn inputs(file: &File, w: &Workflow, l: &WhenListen, now: &Value) -> Value {
    match w.params.first() {
        // One of another type, with a value of its own, is not for it
        // (`types.rs`).
        Some(p) if !l.holds && (p.default.is_none() || takes(file, p, now)) => {
            json!({p.name.clone(): now})
        }
        _ => json!({}),
    }
}

fn takes(file: &File, p: &crate::ast::Param, now: &Value) -> bool {
    crate::expr::conform(now, &p.ty, file).is_ok()
}

pub fn plain(name: &str) -> String {
    let one = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    name.chars().map(one).collect()
}

fn reads(file: &File, l: &WhenListen) -> Value {
    let looks: Vec<(String, Option<String>)> =
        l.looks.iter().map(|q| (q.queue.clone(), None)).collect();
    crate::until::reads(file, &l.on, &looks, "", "")
}

fn touched(file: &File, l: &WhenListen, wrote: Wrote) -> bool {
    let reads = reads(file, l);
    let has = |of: &str, name: &str| {
        let all = reads[of].as_array();
        all.is_some_and(|a| a.iter().any(|x| x == name))
    };
    match wrote {
        Wrote::Notes(set) => has("notes", set),
        Wrote::Figure(name) => has("figures", name),
        Wrote::Queues => !l.looks.is_empty(),
        Wrote::Any => true,
    }
}

/// How what a line names stands on a board now.
fn stands(file: &File, l: &WhenListen, board: &dyn Board, now: u64) -> Result<Value, String> {
    let nothing = json!({});
    let mut vars = serde_json::Map::new();
    let reads = reads(file, l);
    let names = |of: &str| {
        let all = reads[of].as_array().cloned().unwrap_or_default();
        all.into_iter()
            .filter_map(|n| n.as_str().map(String::from))
            .collect::<Vec<_>>()
    };
    for set in names("notes") {
        let Some(decl) = file.shared(&set) else {
            continue;
        };
        let op = crate::keep::Op::Notes {
            workflow: set.clone(),
        };
        let held = crate::board::kept(board, "", &op, now)?;
        let mut all = serde_json::Map::new();
        for n in &decl.notes {
            let v = match held[&n.name].get("value") {
                Some(v) => v.clone(),
                None => crate::testing::eval_in(file, &n.default, &nothing)?,
            };
            all.insert(n.name.clone(), v);
        }
        vars.insert(set, Value::Object(all));
    }
    let figures = names("figures");
    if !figures.is_empty() {
        let posted = board.read()?;
        for f in figures {
            let start = file.metric(&f).map(|m| m.start.clone());
            let v = posted.get(&f).cloned().or(start).unwrap_or_default();
            vars.insert(f, v);
        }
    }
    for q in &l.looks {
        let v = match &q.key {
            Some(key) => {
                let decl = file.queue(&q.queue).ok_or("no queue of that name")?;
                let of = crate::testing::eval_in(file, key, &nothing)?;
                let id = crate::keep::identity(&json!({ decl.by.clone(): of }), &decl.by)?;
                crate::until::status(decl, &id, board, now)?
            }
            None => crate::until::figures(&q.queue, board, now)?,
        };
        vars.insert(q.bind.clone(), v);
    }
    crate::testing::eval_in(file, &l.on, &Value::Object(vars))
}

fn key_of(w: &Workflow, l: &WhenListen) -> String {
    let word = if l.holds { "when" } else { "change" };
    format!("{} {word} {}", w.name, l.src)
}

/// What a line has seen before anyone looked: a condition that did not hold,
/// or what the program starts with.
fn first(file: &File, l: &WhenListen, now: u64) -> Result<Value, String> {
    match l.holds {
        true => Ok(Value::Bool(false)),
        false => stands(file, l, &crate::board::MemoryBoard::default(), now),
    }
}

/// Looks at every line that reads what was written: the runs to begin, each
/// once, whoever looks. `quietly`: what is seen is only taken note of, as a
/// test does with what it is given before its run.
pub fn look(
    file: &File,
    board: &dyn Board,
    wrote: Wrote,
    now: u64,
    quietly: bool,
) -> Result<Vec<Due>, String> {
    let mut out = vec![];
    for (w, l) in lines(file) {
        if !touched(file, l, wrote) {
            continue;
        }
        let key = key_of(w, l);
        let fail = |m: String| format!("`{} {}`: {m}", l.word(), l.src);
        let before = first(file, l, now).map_err(fail)?;
        for _ in 0..LOOKS {
            let v = stands(file, l, board, now).map_err(fail)?;
            let of = |_: &Value| Some(vec![part(&[SECTION, &key])]);
            let got = board
                .keep_at(&of, &mut |doc| {
                    Ok(seen(doc, &key, w, l, &v, &before, now, quietly))
                })
                .map_err(fail)?;
            for run in got["begin"].as_array().into_iter().flatten() {
                out.push(Due {
                    workflow: w.name.clone(),
                    role: l.role.clone(),
                    run: run["run"].as_str().unwrap_or("").to_string(),
                    inputs: inputs(file, w, l, &run["value"]),
                    src: format!("{} {}", l.word(), l.src),
                    key: key.clone(),
                });
            }
            if got["moved"] != true {
                break;
            }
        }
    }
    Ok(out)
}

/// One look at one line, against what was last seen: `{moved, begin}`.
#[allow(clippy::too_many_arguments)]
fn seen(
    doc: &mut Value,
    key: &str,
    w: &Workflow,
    l: &WhenListen,
    v: &Value,
    before: &Value,
    now: u64,
    quietly: bool,
) -> Value {
    let was = doc[SECTION][key].get("was").unwrap_or(before).clone();
    let mut begin = vec![];
    let moved = was != *v;
    if moved {
        let slot = slot(doc, key);
        slot["was"] = v.clone();
        if !quietly && (!l.holds || *v == true) {
            let n = slot["n"].as_u64().unwrap_or(0) + 1;
            slot["n"] = json!(n);
            let run = format!("when-{}-{now}-{n}", plain(&w.name));
            let owed = json!({"run": run, "value": v, "at": now});
            begin.push(owed.clone());
            match slot["owed"].as_array_mut() {
                Some(a) => a.push(owed),
                None => slot["owed"] = json!([owed]),
            }
        }
    }
    // Those a process that stopped never began.
    let late = |o: &&Value| {
        let at = o["at"].as_u64().unwrap_or(0);
        now.saturating_sub(at) > OWED_MS
    };
    let old = doc[SECTION][key]["owed"].as_array().into_iter().flatten();
    begin.extend(old.filter(late).cloned());
    json!({"moved": moved, "begin": begin})
}

fn slot<'d>(doc: &'d mut Value, key: &str) -> &'d mut Value {
    if !doc[SECTION].is_object() {
        doc[SECTION] = json!({});
    }
    let all = doc[SECTION].as_object_mut().expect("made above");
    all.entry(key.to_string()).or_insert_with(|| json!({}))
}

/// This run has begun, or cannot: it is owed no more.
pub fn begun(board: &dyn Board, due: &Due) -> Result<(), String> {
    let of = |_: &Value| Some(vec![part(&[SECTION, &due.key])]);
    board.keep_at(&of, &mut |doc| {
        if let Some(a) = doc[SECTION][&due.key]
            .get_mut("owed")
            .and_then(Value::as_array_mut)
        {
            a.retain(|o| o["run"] != due.run.as_str());
        }
        Ok(Value::Null)
    })?;
    Ok(())
}

/// What a step writes, as the program says it.
enum Writes<'s> {
    Note(&'s str, &'s str),
    Figure(&'s str),
    Queue(&'s str),
    Memory(&'s str),
}

fn writes(step: &Step) -> Vec<Writes<'_>> {
    match step {
        Step::Post(p) => vec![Writes::Figure(&p.metric)],
        Step::Task(t) => {
            let all = t.kept.remembers.iter();
            all.map(|r| Writes::Memory(&r.name)).collect()
        }
        Step::Keep(k) => match &k.op {
            KeepOp::Note {
                set: Some(set),
                name,
                ..
            } => vec![Writes::Note(set, name)],
            KeepOp::Remember { write } => vec![Writes::Memory(&write.name)],
            KeepOp::Put { queue, .. }
            | KeepOp::Close { queue, .. }
            | KeepOp::Mark { queue, .. }
            | KeepOp::Refuse { queue, .. }
            | KeepOp::Take { queue, .. } => vec![Writes::Queue(queue)],
            KeepOp::Move(m) => m.queue().map(|q| Writes::Queue(q)).into_iter().collect(),
            KeepOp::Hand { from, queue, .. } => {
                let all = from.iter().chain([queue]);
                all.map(|q| Writes::Queue(q)).collect()
            }
            _ => vec![],
        },
        _ => vec![],
    }
}

/// Whether an expression reads the note of a set, or the whole of the set.
pub fn reads_note(e: &Expr, set: &str, note: &str) -> bool {
    fn go(e: &mut Expr, set: &str, note: &str, found: &mut bool) {
        if let Expr::Field(of, name) = e {
            if matches!(&**of, Expr::Var(s) if s == set) {
                *found |= name == note;
                return;
            }
        }
        *found |= matches!(e, Expr::Var(s) if s == set);
        for (inner, _) in e.inner_mut() {
            go(inner, set, note, found);
        }
    }
    let mut found = false;
    go(&mut e.clone(), set, note, &mut found);
    found
}

/// Whether a value of this name is read, under no `x => ...` of that name.
pub fn reads_name(e: &Expr, name: &str) -> bool {
    let inner = e.inner();
    matches!(e, Expr::Var(n) if n == name)
        || inner
            .iter()
            .any(|(x, items)| !items.iter().any(|i| i == name) && reads_name(x, name))
}

/// The workflows begun because this step changes what they are told of. A
/// `when` is not among them: what it begins is over once it holds, until it
/// has not held again (`MOST_ROUNDS`).
pub fn told_by<'f>(file: &'f File, step: &Step) -> Vec<&'f Workflow> {
    let all = writes(step);
    if all.is_empty() {
        return vec![];
    }
    let hears = |l: &WhenListen| {
        all.iter().any(|w| match w {
            Writes::Note(set, note) => reads_note(&l.on, set, note),
            Writes::Figure(name) => reads_note(&l.on, name, ""),
            Writes::Queue(q) => l.looks.iter().any(|x| x.queue == *q),
            Writes::Memory(m) => l.memory(file).is_some_and(|d| d.name == *m),
        })
    };
    let of = |w: &&Workflow| w.body.when_listens.iter().any(|l| !l.holds && hears(l));
    file.workflows.iter().filter(of).collect()
}

/// How many runs of a workflow with a `when`, and no `depth`, may stand in
/// one line, each begun by what the one before wrote.
pub const MOST_ROUNDS: usize = crate::deep::MOST;

/// How many of a workflow may stand in a line, where that is bounded.
pub fn most(w: &Workflow) -> Option<usize> {
    let said = w.body.depth.map(|(n, _)| n);
    let holds = w.body.when_listens.iter().any(|l| l.holds);
    said.or(holds.then_some(MOST_ROUNDS))
}
