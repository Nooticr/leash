//! `leash worklist`, `leash next`, and the server's `/worklist`: what waits
//! for people, over every run and queue, the most pressing first, and the
//! next of it taken in hand in one go.

use crate::ast::File;
use crate::board::Board;
use crate::people::{self, Person, Whose};
use serde_json::{json, Value};
use std::cmp::Reverse;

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
    /// `offered`: nobody has it; `taken`: somebody does.
    pub state: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<usize>,
}

/// The words a look is told by, as a query and as flags.
pub const WORDS: [&str; 8] = [
    "as", "who", "workflow", "run", "queue", "state", "sort", "limit",
];

pub const SORTS: [&str; 5] = ["pressing", "priority", "due", "oldest", "newest"];

impl Look {
    /// As it was asked for, held to the program: a word that is none of
    /// these, or that names nothing, is said and not passed over.
    pub fn of(file: &File, said: &[(String, String)]) -> Result<Look, String> {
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
                    known(&["offered", "taken"], "state")?;
                    look.state = one;
                }
                "sort" => {
                    known(&SORTS, "order")?;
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
        if look.queue.is_some() && (look.workflow.is_some() || look.run.is_some()) {
            return Err(
                "a queue is no part of a run: `queue` goes without `workflow` and `run`".into(),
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
            for mut q in people::asked(path, &whose, &seen) {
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
    if look.workflow.is_none() && look.run.is_none() {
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
    match look.state.as_deref() {
        Some("taken") => all.retain(taken),
        Some(_) => all.retain(offered),
        None => {}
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
        _ => all.sort_by_key(|v| (rank(v), due(v), since(v))),
    }
    all.truncate(look.limit.unwrap_or(usize::MAX));
    Ok(all)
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
    if look.state.is_some() || look.limit.is_some() {
        return Err("the next piece of work is the first that is offered: `state` and `limit` are for the worklist".into());
    }
    let me = Person::new(role, Some(who));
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
            if crate::hand(path, &text("ask"), "claim", &me, &Default::default()).is_ok() {
                v["claimed"] = json!({"by": me.role, "who": me.who});
                return Ok(Some(v));
            }
            continue;
        }
        let queue = text("queue");
        if full.contains(&queue) {
            continue;
        }
        let hand = crate::keep_admin::Hand {
            role,
            who,
            ..Default::default()
        };
        match crate::keep_admin::act(file, board, &queue, &text("id"), "take", &hand) {
            Ok(_) => {
                v["state"] = json!("taken");
                v["in_hand"] = json!({"by": me.role, "who": me.who});
                return Ok(Some(v));
            }
            // `at most 2 taken`: no other of that queue either.
            Err(m) if m.contains("at most") => full.push(queue),
            Err(_) => {}
        }
    }
    Ok(None)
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
    } else {
        ""
    };
    // What there is besides an answer: `approve | reject` say it themselves.
    let no = match (v["optional"] == true, v["declines"] == true) {
        (true, _) => "\n    `reject` goes on without an answer",
        (_, true) => "\n    `reject` declines it, and the step ends there",
        _ => "",
    };
    format!(
        "{}  ({of})\n    {} {} since {}{held}{still}{marks}{no}{}",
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
