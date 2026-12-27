//! `leash worklist`, `leash next`, and the server's `/worklist`: what waits
//! for people, over every run and queue, the most pressing first, and the
//! next of it taken in hand in one go.

use crate::ast::{Arg, Expr, File, Part};
use crate::board::Board;
use crate::people::{self, Person, Whose};
use serde_json::{json, Value};
use std::cmp::{Ordering, Reverse};

/// What is looked for, and in which order.
#[derive(Debug, Clone, Default)]
pub struct Look {
    pub role: Option<String>,
    pub who: Option<String>,
    /// Only the questions of runs of this workflow, of this run; only the
    /// items of this queue.
    pub workflow: Option<String>,
    pub run: Option<String>,
    pub queue: Option<String>,
    /// Only the questions of that name, whichever run asks.
    pub step: Option<String>,
    /// `offered`: nobody has it; `taken`: somebody does; `suspended`: they
    /// have laid it aside.
    pub state: Option<String>,
    /// `cents > 1000 && store == "north"`: what the work itself says.
    pub only: Option<Expr>,
    /// One of `SORTS`, or a field of the work itself; `-cents`, the most
    /// first.
    pub sort: Option<String>,
    pub limit: Option<usize>,
    /// The next piece is begun, and not only taken.
    pub begin: bool,
}

/// The words a look is told by, as a query and as flags.
pub const WORDS: [&str; 11] = [
    "as", "who", "workflow", "run", "queue", "step", "state", "where", "sort", "limit", "begin",
];

pub const SORTS: [&str; 5] = ["pressing", "priority", "due", "oldest", "newest"];

impl Look {
    /// As it was asked for, held to the program: a word that is none of
    /// these, or that names nothing, is said and not passed over.
    pub fn of(file: &File, said: &[(String, String)], next: bool) -> Result<Look, String> {
        let mut look = Look::default();
        for (k, v) in said {
            let one = Some(v.trim().to_string()).filter(|v| !v.is_empty());
            let known = |all: &[&str], what: &str| match all.contains(&v.trim()) {
                true => Ok(()),
                false => Err(format!("no {what} `{v}`: {}", all.join(", "))),
            };
            match k.as_str() {
                "as" => {
                    let roles: Vec<&str> = file.roles.iter().map(String::as_str).collect();
                    known(&roles, "role")?;
                    look.role = one;
                }
                "who" => look.who = one,
                "workflow" => {
                    let all = file.workflows.iter().map(|w| w.name.as_str());
                    known(&all.collect::<Vec<_>>(), "workflow")?;
                    look.workflow = one;
                }
                "run" => look.run = one,
                "queue" => {
                    let of = file.queues.iter().filter(|q| !q.people.is_empty());
                    let all: Vec<&str> = of.map(|q| q.name.as_str()).collect();
                    known(&all, "queue that people work named")?;
                    look.queue = one;
                }
                "state" => {
                    known(&["offered", "taken", "suspended"], "state")?;
                    look.state = one;
                }
                "step" => look.step = one,
                "where" => {
                    look.only = match &one {
                        Some(w) => Some(condition(w)?),
                        None => None,
                    }
                }
                "begin" => {
                    known(&["yes", "no", "true", "false"], "answer to `begin`")?;
                    look.begin = ["yes", "true"].contains(&v.trim());
                }
                // One of these orders, or a field of the work.
                "sort" => {
                    let field = v.trim().trim_start_matches('-');
                    if field.is_empty() || !field.split('.').all(is_name) {
                        return Err(format!(
                            "no order `{v}`: {}, or a field of the work (`cents`, `-cents` for the most first)",
                            SORTS.join(", ")
                        ));
                    }
                    look.sort = one;
                }
                "limit" => {
                    let n = v.trim().parse().ok().filter(|n| *n > 0);
                    look.limit = Some(n.ok_or(format!("`limit` is a number from 1, not `{v}`"))?);
                }
                k => {
                    return Err(format!(
                        "`{k}` is nothing a worklist is asked for: {}",
                        WORDS.join(", ")
                    ))
                }
            }
        }
        let of_a_run = look.workflow.is_some() || look.run.is_some() || look.step.is_some();
        if look.queue.is_some() && of_a_run {
            return Err(
                "a queue is no part of a run: `queue` goes without `workflow`, `run` and `step`"
                    .into(),
            );
        }
        if look.begin && !next {
            return Err(
                "`begin` goes with the next piece, which is taken and begun: a list begins nothing"
                    .into(),
            );
        }
        Ok(look)
    }

    fn whose(&self) -> Whose<'_> {
        Whose {
            role: self.role.as_deref(),
            who: self.who.as_deref(),
        }
    }

    /// Whether this run, by its id or its journal, is the one looked at.
    fn of_run(&self, id: &str, path: &str) -> bool {
        let Some(run) = &self.run else { return true };
        let name = std::path::Path::new(run);
        run == id || run == path || name.file_stem().is_some_and(|s| s == id) && run != id
    }
}

/// What waits, in order: each with its `kind`, `question` or `item`, and for
/// a question the `run` it is of. `runs`: the id and the journal of each run
/// that may be looked at.
pub fn waiting(
    file: &File,
    board: &dyn Board,
    runs: &[(String, String)],
    look: &Look,
) -> Result<Vec<Value>, String> {
    let whose = look.whose();
    // Where the program says who its people are, a name is one of them, and of
    // that role: what is somebody else's is shown to nobody as theirs.
    if let Some(who) = &look.who {
        crate::staff::known(file, look.role.as_deref().unwrap_or(""), who)?;
    }
    let is = |role: &str| {
        let known = |who: &String| crate::staff::known(file, role, who).is_ok();
        look.who.as_ref().is_none_or(known)
    };
    let mut all = vec![];
    // `access { offered: [manager]  taken: [manager] }`
    let seen = |workflow: &str, rights: &Value, taken: bool| {
        let what = if taken { "taken" } else { "offered" };
        // As its question says; one put by an earlier version, as the
        // workflow does.
        let roles: Vec<String> = match rights[what].as_array() {
            Some(r) => r.iter().filter_map(|r| Some(r.as_str()?.into())).collect(),
            None => {
                let access = file.workflow(workflow).and_then(|w| w.body.access.as_ref());
                access?.own(what)?.to_vec()
            }
        };
        Some(look.role.as_ref().is_some_and(|r| roles.contains(r)))
    };
    if look.queue.is_none() {
        for (id, path) in runs.iter().filter(|(id, path)| look.of_run(id, path)) {
            for mut q in people::asked(path, &whose, &is, &seen) {
                q["run"] = json!(id);
                q["kind"] = json!("question");
                all.push(q);
            }
        }
    }
    all.retain(|q| {
        look.workflow
            .as_ref()
            .is_none_or(|w| q["workflow"] == w.as_str())
    });
    if let Some(step) = &look.step {
        all.retain(|q| same_step(q, step));
    }
    if look.workflow.is_none() && look.run.is_none() && look.step.is_none() {
        for mut i in people::to_work(file, board, &whose)? {
            if look.queue.as_ref().is_none_or(|q| i["queue"] == q.as_str()) {
                i["kind"] = json!("item");
                all.push(i);
            }
        }
    }
    let taken = |v: &Value| match v["kind"] == "question" {
        true => v["claimed"].is_object(),
        false => v["state"] == "taken",
    };
    // One that waits for its day is offered to nobody yet.
    let offered = |v: &Value| !taken(v) && (v["kind"] == "question" || v["state"] == "ready");
    let laid = |v: &Value| !v["suspended"].is_null() || !v["in_hand"]["suspended"].is_null();
    match look.state.as_deref() {
        Some("taken") => all.retain(taken),
        Some("suspended") => all.retain(laid),
        Some(_) => all.retain(offered),
        None => {}
    }
    if let Some(only) = &look.only {
        for name in names(only) {
            has_field(&all, &name)?;
        }
        all.retain(|v| holds(file, only, v));
    }
    let rank = |v: &Value| {
        let p = v["priority"].as_str().unwrap_or("normal");
        let at = crate::ast::PRIORITIES.iter().position(|x| *x == p);
        at.unwrap_or(2)
    };
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    // A moment is written so that later sorts after; none comes last.
    let due = |v: &Value| (v["due"].as_str().is_none(), text(&v["due"]));
    let since = |v: &Value| match v["kind"] == "question" {
        true => text(&v["since"]),
        false => text(&v["created"]),
    };
    match look.sort.as_deref().unwrap_or("pressing") {
        "due" => all.sort_by_key(|v| (due(v), rank(v), since(v))),
        "priority" => all.sort_by_key(|v| (rank(v), since(v))),
        "oldest" => all.sort_by_key(since),
        "newest" => all.sort_by_key(|v| Reverse(since(v))),
        "pressing" => all.sort_by_key(|v| (rank(v), due(v), since(v))),
        field => {
            let (name, down) = match field.strip_prefix('-') {
                Some(f) => (f, true),
                None => (field, false),
            };
            if SORTS.contains(&name) {
                return Err(format!(
                    "`{name}` is an order of its own: leave the `-` out"
                ));
            }
            has_field(&all, name)?;
            // What does not say it comes last, whichever way it goes.
            all.sort_by(|a, b| {
                let (x, y) = (said(a, name), said(b, name));
                match (x.is_null(), y.is_null()) {
                    (false, false) if down => compared(&y, &x),
                    (false, false) => compared(&x, &y),
                    (a, b) => a.cmp(&b),
                }
                .then_with(|| (rank(a), due(a), since(a)).cmp(&(rank(b), due(b), since(b))))
            });
        }
    }
    all.truncate(look.limit.unwrap_or(usize::MAX));
    Ok(all)
}

fn is_name(w: &str) -> bool {
    let mut cs = w.chars();
    cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && cs.all(|c| c.is_alphanumeric() || c == '_')
}

/// Whether a question is the one of that name: `pay`, or as its run writes
/// it where it is played inside others.
fn same_step(q: &Value, step: &str) -> bool {
    let path = q["step"].as_str().unwrap_or("");
    path == step
        || path
            .rsplit(['.', '/', '>'])
            .next()
            .is_some_and(|l| l.trim() == step)
}

/// What the work itself says: of an item, its value; of a question, what it
/// shows.
fn work(v: &Value) -> &Value {
    match v["kind"] == "question" {
        true => &v["show"],
        false => &v["value"],
    }
}

fn said(v: &Value, name: &str) -> Value {
    let mut at = work(v);
    for part in name.split('.') {
        at = &at[part];
    }
    at.clone()
}

/// A name that nothing of the list has is a mistake, and said.
fn has_field(all: &[Value], name: &str) -> Result<(), String> {
    if all.is_empty() || all.iter().any(|v| !said(v, name).is_null()) {
        return Ok(());
    }
    let mut known: Vec<&str> = vec![];
    for k in all
        .iter()
        .filter_map(|v| work(v).as_object())
        .flat_map(|o| o.keys())
    {
        if !known.contains(&k.as_str()) {
            known.push(k);
        }
    }
    Err(match known.is_empty() {
        true => format!("nothing on the list has a `{name}`: what it shows has no fields"),
        false => format!(
            "nothing on the list has a `{name}`: there is {}",
            known.join(", ")
        ),
    })
}

fn compared(a: &Value, b: &Value) -> Ordering {
    let money = |v: &Value| crate::money::Money::parse(v.as_str()?).ok();
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
            x.total_cmp(&y)
        }
        _ => {
            let amounts = money(a).zip(money(b)).and_then(|(x, y)| x.order(&y).ok());
            amounts.unwrap_or_else(|| crate::expr::text(a).cmp(&crate::expr::text(b)))
        }
    }
}

/// `where`: a condition over the fields of the work, as one is written in a
/// program, of fields, values and what compares them.
pub(crate) fn condition(src: &str) -> Result<Expr, String> {
    let wrong = |m: &str| {
        format!("`where` is a condition over the fields of the work, `cents > 1000 && store == \"north\"`: {m}")
    };
    let e = crate::parser::parse_condition(src).map_err(|m| wrong(&m))?;
    fn plain(e: &Expr) -> bool {
        match e {
            Expr::Lit(_) | Expr::Var(_) => true,
            Expr::Str(parts) => parts.iter().all(|p| matches!(p, Part::Lit(_))),
            Expr::Field(e, _) | Expr::Not(e) | Expr::Neg(e) => plain(e),
            Expr::Binary(a, _, b) => plain(a) && plain(b),
            Expr::List(all) => all.iter().all(plain),
            Expr::Call(of, how, args) => {
                ["contains", "starts_with", "ends_with", "lower", "len"].contains(&how.as_str())
                    && plain(of)
                    && args.iter().all(|a| matches!(a, Arg::Expr(e) if plain(e)))
            }
            _ => false,
        }
    }
    match plain(&e) {
        true => Ok(e),
        false => Err(wrong(
            "it compares fields and values, and calls nothing but `contains`, `starts_with`, `ends_with`, `lower` and `len`",
        )),
    }
}

/// The fields a condition reads.
fn names(e: &Expr) -> Vec<String> {
    let mut out = vec![];
    crate::expr::reads(e, &mut vec![], &mut out);
    out
}

/// Whether the condition holds of a piece of work: not where it lacks what
/// is asked of it.
fn holds(file: &File, only: &Expr, v: &Value) -> bool {
    fits(file, only, work(v))
}

/// A condition that reads what none of these has is a mistake, and said:
/// it would hold of nothing.
pub(crate) fn readable(only: &Expr, all: &[Value]) -> Result<(), String> {
    for n in names(only) {
        if all.is_empty() || all.iter().any(|v| !v[n.as_str()].is_null()) {
            continue;
        }
        let mut known: Vec<&str> = all
            .iter()
            .filter_map(Value::as_object)
            .flat_map(|o| o.iter().filter(|(_, v)| !v.is_null()))
            .map(|(k, _)| k.as_str())
            .collect();
        known.sort_unstable();
        known.dedup();
        return Err(format!(
            "`where` reads `{n}`, which none of these has: they have {}",
            known.join(", ")
        ));
    }
    Ok(())
}

/// The same, of its fields.
pub(crate) fn fits(file: &File, only: &Expr, fields: &Value) -> bool {
    let known = names(only).iter().all(|n| !fields[n.as_str()].is_null());
    known && crate::testing::eval_in(file, only, fields).is_ok_and(|r| r == true)
}

/// As the server and `--json yes` give it: the questions and the items, each
/// in order, with the place of each in the whole (`place`, from 1).
pub fn as_lists(all: Vec<Value>) -> Value {
    let (mut questions, mut items) = (vec![], vec![]);
    for (i, mut v) in all.into_iter().enumerate() {
        v["place"] = json!(i + 1);
        let kind = v.as_object_mut().and_then(|o| o.remove("kind"));
        match kind == Some(json!("question")) {
            true => questions.push(v),
            false => items.push(v),
        }
    }
    json!({"questions": questions, "items": items})
}

/// One at a time, of those who ask for the next piece of work under one name.
fn turn_of(who: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    type Turns = std::collections::HashMap<String, std::sync::Weak<std::sync::Mutex<()>>>;
    static TURNS: std::sync::OnceLock<std::sync::Mutex<Turns>> = std::sync::OnceLock::new();
    let turns = TURNS.get_or_init(Default::default);
    let mut turns = turns.lock().unwrap_or_else(|e| e.into_inner());
    turns.retain(|_, t| t.strong_count() > 0);
    let name = who.trim().to_lowercase();
    if let Some(t) = turns.get(&name).and_then(std::sync::Weak::upgrade) {
        return t;
    }
    let t = std::sync::Arc::new(std::sync::Mutex::new(()));
    turns.insert(name, std::sync::Arc::downgrade(&t));
    t
}

/// The first thing that is offered to this person, and is theirs from now
/// on. None where nothing is.
pub fn next(
    file: &File,
    board: &dyn Board,
    runs: &[(String, String)],
    look: &Look,
) -> Result<Option<Value>, String> {
    let (Some(role), Some(who)) = (&look.role, &look.who) else {
        return Err(
            "the next piece of work is taken by somebody: say as whom (`as`), and who you are (`who`)"
                .into(),
        );
    };
    crate::staff::says(file, role, who)?;
    // Asked several times at once by one person, each gets another piece:
    // what the first is given is in their hands before the second looks.
    let turn = turn_of(who);
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    let hand = if look.begin { "begin" } else { "claim" };
    if look.state.is_some() || look.limit.is_some() {
        return Err("the next piece of work is the first that is offered: `state` and `limit` are for the worklist".into());
    }
    let me = Person::new(role, Some(who));
    // The next of one case may be in their hands already: it names them, or
    // was put to them before.
    if look.run.is_some() && look.begin {
        let taken = Some("taken".into());
        let look = Look {
            state: taken,
            ..look.clone()
        };
        let theirs = |v: &Value| {
            let of = v["claimed"]["who"].as_str().unwrap_or("");
            v["suspended"].is_null() && people::one_name(of, me.who)
        };
        let all = waiting(file, board, runs, &look)?;
        if let Some(mut v) = all.into_iter().find(theirs) {
            let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
            let run = text("run");
            if let Some((_, path)) = runs.iter().find(|(id, _)| *id == run) {
                crate::hand(path, &text("ask"), "begin", &me, &Default::default())?;
            }
            if v["claimed"]["begun"].is_null() {
                v["claimed"]["begun"] = json!(crate::inbox::now_ms());
            }
            return Ok(Some(v));
        }
    }
    // What they may look at and not work on is not taken.
    let look = Look {
        state: Some("offered".into()),
        ..look.clone()
    };
    let mut full = vec![];
    for mut v in waiting(file, board, runs, &look)? {
        if v["yours"] != true {
            continue;
        }
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        // Somebody else may have been quicker, and have it by now.
        if v["kind"] == "question" {
            let run = text("run");
            let Some((_, path)) = runs.iter().find(|(id, _)| *id == run) else {
                continue;
            };
            if crate::hand(path, &text("ask"), hand, &me, &Default::default()).is_ok() {
                v["claimed"] = json!({"by": me.role, "who": me.who});
                if look.begin {
                    v["claimed"]["begun"] = json!(crate::inbox::now_ms());
                }
                return Ok(Some(v));
            }
            continue;
        }
        let queue = text("queue");
        if full.contains(&queue) {
            continue;
        }
        let by = crate::keep_admin::Hand {
            role,
            who,
            ..Default::default()
        };
        let what = if look.begin { "begin" } else { "take" };
        match crate::keep_admin::act(file, board, &queue, &text("id"), what, &by) {
            Ok(_) => {
                v["state"] = json!("taken");
                v["in_hand"] = json!({"by": me.role, "who": me.who});
                if look.begin {
                    let now = crate::keep::show(crate::inbox::now_ms());
                    v["in_hand"]["begun"] = json!(now);
                }
                return Ok(Some(v));
            }
            // `at most 2 taken`: no other of that queue either.
            Err(m) if m.contains("at most") => full.push(queue),
            Err(_) => {}
        }
    }
    Ok(None)
}

/// What whoever has just finished a piece of work goes on with, taken and
/// begun for them: another of the same kind, the next of the same case, or
/// whatever comes first.
pub const THEN: [&str; 3] = ["alike", "case", "any"];

/// `then`, asked of the work that is being finished: `kind` is the question
/// (as `pending` has it) with its workflow and its run, or the queue.
pub enum Finished<'a> {
    Question {
        run: &'a str,
        workflow: &'a str,
        step: &'a str,
    },
    Item(&'a str),
}

pub fn then(how: &str, role: &str, who: &str, done: &Finished) -> Result<Look, String> {
    if !THEN.contains(&how) {
        return Err(format!(
            "`then` is what comes next for them: {}, not `{how}`",
            THEN.join(", ")
        ));
    }
    if who.trim().is_empty() {
        return Err("`then` hands the next piece of work to somebody: say who (`who`)".into());
    }
    let mut look = Look {
        role: Some(role.to_string()),
        who: Some(who.trim().to_string()),
        begin: true,
        ..Default::default()
    };
    match (how, done) {
        ("any", _) => {}
        ("case", Finished::Question { run, .. }) => look.run = Some(run.to_string()),
        ("case", Finished::Item(q)) => {
            return Err(format!(
                "an item of `{q}` is of no run: `then` is `alike` (the next of `{q}`) or `any`"
            ))
        }
        (_, Finished::Question { workflow, step, .. }) => {
            look.workflow = Some(workflow.to_string());
            look.step = Some(step.to_string());
        }
        (_, Finished::Item(q)) => look.queue = Some(q.to_string()),
    }
    Ok(look)
}

/// The look for what comes after an open question of a run is answered.
pub fn after_answer(
    how: &str,
    role: &str,
    who: &str,
    run: &str,
    path: &str,
    ask: &str,
) -> Result<Look, String> {
    let j = crate::journal::Journal::existing(path)?;
    let open = j.pending();
    let q = open.iter().find(|q| q["data"]["id"] == ask);
    // One answered already is told so by its answer.
    let step = q.and_then(|q| q["path"].as_str()).unwrap_or("");
    let workflow = j.workflow_name().unwrap_or("");
    let done = Finished::Question {
        run,
        workflow,
        step,
    };
    then(how, role, who, &done)
}

/// A line or two of each, for a terminal.
pub fn shown(v: &Value) -> String {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let list = |v: &Value| {
        let all = v.as_array().into_iter().flatten();
        all.map(text).collect::<Vec<_>>().join(", ")
    };
    let mut marks = String::new();
    if let Some(p) = v["priority"].as_str().filter(|p| *p != "normal") {
        marks.push_str(&format!(", {p}"));
    }
    if let Some(d) = v["due"].as_str() {
        let late = if v["overdue"] == true {
            "overdue since"
        } else {
            "due"
        };
        marks.push_str(&format!(", {late} {d}"));
    }
    if let Some(d) = v["expires"].as_str().filter(|d| !d.is_empty()) {
        marks.push_str(&format!(", for nobody after {d}"));
    }
    if v["kind"] != "question" {
        let state = match v["in_hand"]["who"].as_str() {
            Some(who) => format!("in the hands of {who}"),
            None => text(&v["state"]),
        };
        if let Some(a) = v["assignee"].as_str().filter(|a| !a.is_empty()) {
            marks.push_str(&format!(", assigned to {a}"));
        }
        return format!(
            "{} of {}: {}\n    {state}{marks}{}",
            text(&v["id"]),
            text(&v["queue"]),
            crate::expr::short(&v["value"], 100),
            extras(v)
        );
    }
    let mut of = list(&v["roles"]);
    for (word, names) in [("", list(&v["for"])), ("not ", list(&v["not"]))] {
        if !names.is_empty() {
            of.push_str(&format!(", {word}{names}"));
        }
    }
    let held = match v["claimed"]["who"].as_str() {
        Some(who) if v["claimed"]["begun"].is_u64() => format!(", begun by {who}"),
        Some(who) => format!(", in the hands of {who}"),
        None => String::new(),
    };
    let still = if v["suspended"].is_string() {
        ", its time stands still"
    } else if v["early"] == true {
        ", before its turn"
    } else {
        ""
    };
    // What there is besides an answer: `approve | reject` say it themselves.
    let no = match (v["optional"] == true, v["declines"] == true) {
        (true, _) => "\n    `reject` goes on without an answer",
        (_, true) => "\n    `reject` declines it, and the step ends there",
        _ => "",
    };
    let about = match &v["show"] {
        Value::Null => String::new(),
        v => format!("\n    {}", crate::expr::short(v, 100)),
    };
    format!(
        "{}  ({of}){about}\n    {} {} since {}{held}{still}{marks}{no}{}",
        text(&v["message"]),
        text(&v["run"]),
        text(&v["ask"]),
        text(&v["since"]),
        extras(v)
    )
}

/// What was noted, who helps, and the draft of an answer.
fn extras(v: &Value) -> String {
    let mut out = String::new();
    let hand = if v["kind"] == "question" {
        &v["claimed"]
    } else {
        &v["in_hand"]
    };
    let with: Vec<&str> = (hand["with"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    if !with.is_empty() {
        out.push_str(&format!("\n    with the help of {}", with.join(", ")));
    }
    if v["draft"].is_object() {
        out.push_str(&format!(
            "\n    draft by {}: {}",
            v["draft"]["who"].as_str().unwrap_or(""),
            crate::expr::short(&v["draft"]["value"], 100)
        ));
    }
    if v["kind"] == "question" {
        for n in v["notes"].as_array().into_iter().flatten() {
            let of = |k: &str| n[k].as_str().unwrap_or("");
            out.push_str(&format!("\n    {}: {}", of("who"), of("note")));
        }
    }
    out
}
