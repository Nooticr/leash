//! What a run took as it was handed in. A task with no check of its own
//! ends as soon as something of its type comes back: an answer beside the
//! point is its result, and the run ends "done" on it. Nothing can tell
//! that such a text is wrong, since nothing read it; what can be told is
//! that nothing did. A run says so at its end, for each text no check of
//! its task read, so that "done" never means more than what was checked.

use crate::ast::{Ensure, File, Step, Task, Type};
use serde_json::Value;

/// One place of a run where texts were taken unread: `main/content[]`,
/// the texts by name, and how many results that was.
#[derive(Debug, Clone, PartialEq)]
pub struct Unchecked {
    pub place: String,
    pub texts: Vec<String>,
    pub times: usize,
}

/// One place for every item of a list and every round of a loop:
/// `main/read[3]` is `main/read[]`.
pub fn place(path: &str) -> String {
    let mut said = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '[' => {
                inside = true;
                said.push_str("[]");
            }
            ']' => inside = false,
            c if !inside => said.push(c),
            _ => {}
        }
    }
    said
}

/// What a run's journal says was taken unread, place by place, in the
/// order the run got there.
pub fn of(events: &[Value]) -> Vec<Unchecked> {
    let mut out: Vec<Unchecked> = vec![];
    let mut seen: Vec<&str> = vec![];
    for ev in events {
        if ev["kind"] != "task.done" {
            continue;
        }
        let Some(texts) = ev["data"]["unchecked"].as_array() else {
            continue;
        };
        // A task asked again (a check of its workflow sent it back) is one
        // result, the last.
        let addr = ev["addr"].as_str().unwrap_or("");
        let again = seen.contains(&addr);
        seen.push(addr);
        let texts: Vec<String> = texts
            .iter()
            .filter_map(|t| t.as_str().map(String::from))
            .collect();
        let place = place(ev["path"].as_str().unwrap_or(""));
        match out.iter_mut().find(|u| u.place == place) {
            Some(u) => {
                if !again {
                    u.times += 1;
                }
                for t in texts {
                    if !u.texts.contains(&t) {
                        u.texts.push(t);
                    }
                }
            }
            None => out.push(Unchecked {
                place,
                texts,
                times: 1,
            }),
        }
    }
    out
}

/// As JSON, for the journal and for a caller over the network.
pub fn json(all: &[Unchecked]) -> Value {
    Value::Array(
        all.iter()
            .map(|u| serde_json::json!({"task": u.place, "texts": u.texts, "times": u.times}))
            .collect(),
    )
}

/// Read back from a `run.done` event.
pub fn from_json(v: &Value) -> Vec<Unchecked> {
    v.as_array()
        .map(|items| {
            items
                .iter()
                .map(|u| Unchecked {
                    place: u["task"].as_str().unwrap_or("").to_string(),
                    texts: u["texts"]
                        .as_array()
                        .map(|t| {
                            t.iter()
                                .filter_map(|x| x.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default(),
                    times: u["times"].as_u64().unwrap_or(1) as usize,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The lines a run ends on when it took texts unread.
pub fn said(all: &[Unchecked]) -> Vec<String> {
    if all.is_empty() {
        return vec![];
    }
    let wide = all.iter().map(|u| u.place.len()).max().unwrap_or(0);
    let mut out = vec![
        "-- taken as handed in: no check of its task read what these say, and a wrong answer there"
            .to_string(),
        "   would have ended this run the same way".to_string(),
    ];
    for u in all {
        out.push(format!(
            "     {:wide$}  {}{}",
            u.place,
            u.texts
                .iter()
                .map(|t| format!("`{t}`"))
                .collect::<Vec<_>>()
                .join(", "),
            if u.times > 1 {
                format!("  ({} results)", u.times)
            } else {
                String::new()
            }
        ));
    }
    out.push(
        "   to hold one: an `ensure` in its task (`leash test` says which wrong results get through);"
            .to_string(),
    );
    out.push(
        "   to say a text is free: `unchecked: ok` beside its `ensure`; `--unchecked fail` makes this a failure"
            .to_string(),
    );
    out
}

/// Whether a value of this type holds a text someone writes: a `Text`,
/// alone or inside a record, a list, a tuple. One of a few texts is a
/// choice, and a number is a number.
pub fn has_text(t: &Type, f: &File) -> bool {
    fn go(t: &Type, f: &File, seen: &mut Vec<String>) -> bool {
        match f.under(t) {
            Type::Text | Type::Json => true,
            Type::List(inner) | Type::Map(inner) | Type::Optional(inner) => go(inner, f, seen),
            Type::Tuple(parts) => parts.iter().any(|p| go(p, f, seen)),
            Type::Named(name) => {
                if seen.contains(name) {
                    return false;
                }
                seen.push(name.clone());
                let Some(decl) = f.type_decl(name) else {
                    return false;
                };
                decl.fields.iter().any(|(_, ty)| go(ty, f, seen))
                    || decl
                        .variants
                        .iter()
                        .any(|v| v.fields.iter().any(|(_, ty)| go(ty, f, seen)))
            }
            _ => false,
        }
    }
    go(t, f, &mut vec![])
}

/// Read from the program alone: a task that writes no check at all and
/// hands in a text. (A run says more: it plays the checks a task does
/// write, and finds the texts they do not read.)
pub fn bare(t: &Task, f: &File) -> bool {
    if t.unchecked_ok || !t.fixes.is_empty() || !has_text(&t.out_type, f) {
        return false;
    }
    // The check a short task is given when it writes none.
    let implied = format!("{}.exists", t.out_name);
    t.ensures
        .iter()
        .all(|en| matches!(en, Ensure::Expr(_, src, Some(_)) if *src == implied))
}

/// Every task of these steps, with those of the blocks and workflows they
/// hold.
pub fn tasks<'a>(steps: &'a [Step], out: &mut Vec<&'a Task>) {
    for s in steps {
        match s {
            Step::Task(t) => out.push(t),
            Step::Workflow(w) => tasks(&w.body.steps, out),
            other => {
                for b in other.blocks() {
                    tasks(b, out);
                }
            }
        }
    }
}

/// The application's own code that failed while the run went on: a
/// handler called from a hook, by its name, with what it said. The run's
/// result does not depend on it, and its failure is no failure of the run;
/// it is said at the end all the same, once a handler.
pub fn handlers_failed(events: &[Value]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for ev in events {
        if ev["kind"] != "handler.failed" {
            continue;
        }
        let name = ev["data"]["handler"].as_str().unwrap_or("").to_string();
        let why = ev["data"]["reason"].as_str().unwrap_or("").to_string();
        if !out.iter().any(|(n, _)| *n == name) {
            out.push((name, why));
        }
    }
    out
}

/// The lines a run ends on when a handler failed on its way.
pub fn handlers_said(failed: &[(String, String)]) -> Vec<String> {
    failed
        .iter()
        .map(|(name, why)| {
            format!("-- the application's `{name}` failed while the run went on: {why}")
        })
        .collect()
}
