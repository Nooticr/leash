//! `reuse: 30d` in a task: its result is given again, to any run, for as
//! long, when the task, its agent and all it reads are the same (SPEC §3,
//! *A result used again*).
//!
//! What is kept is on the board, in a section of its own beside the notes:
//!
//! ```text
//! { "reused": { "classify": { "<key>": {value, run, at, until, by, turns} } } }
//! ```
//!
//! The key is made of what the agent would have been told: a word changed
//! in the task, another model, another value read, and it is another key.
//! Nothing is claimed before it is worked out: two runs that ask at the same
//! moment both ask the model, and the last one's result is kept.

use crate::ast::{AgentDecl, File, Task, Type};
use crate::board::Board;
use crate::parts::part;
use serde_json::{json, Map, Value};

/// The results kept of one task where it does not say: past this, the oldest
/// go.
pub const MOST: usize = 1000;
/// As many as a task may say: the board is read and written whole.
pub const LIMIT: usize = 10_000;
/// The longest result that is kept, in bytes: the board is read and written
/// whole.
pub const LARGEST: usize = 16 * 1024;

fn section(doc: &mut Value) -> &mut Map<String, Value> {
    if !doc.is_object() {
        *doc = json!({});
    }
    let m = doc.as_object_mut().expect("an object");
    m.entry("reused").or_insert_with(|| json!({}));
    m["reused"].as_object_mut().expect("an object")
}

/// The result kept under this key, if it is no older than `ms`.
pub fn find(
    board: &dyn Board,
    task: &str,
    key: &str,
    ms: u64,
    now: u64,
) -> Result<Option<Value>, String> {
    let of = |_: &Value| Some(vec![part(&["reused", task, key])]);
    let held = board.keep_at(&of, &mut |doc| Ok(doc["reused"][task][key].clone()))?;
    let at = held["at"].as_u64().unwrap_or(0);
    // A clock set back makes nothing young again: what is from later than
    // now is taken as kept now.
    Ok((held.is_object() && now.saturating_sub(at) < ms).then_some(held))
}

/// Keeps a result for `ms`, the last `most` of the task, and lets go of
/// those whose time has passed.
/// False when it is too long to be kept.
#[allow(clippy::too_many_arguments)]
pub fn keep(
    board: &dyn Board,
    task: &str,
    key: &str,
    value: &Value,
    (run, by, turns): (&str, &str, i64),
    (ms, most): (u64, usize),
    now: u64,
) -> Result<bool, String> {
    if value.to_string().len() > LARGEST {
        return Ok(false);
    }
    board.keep_at(&|_| Some(vec![part(&["reused", task])]), &mut |doc| {
        let all = section(doc);
        let t = all
            .entry(task)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("an object");
        t.retain(|_, r| r["until"].as_u64().is_none_or(|u| u > now));
        t.remove(key);
        while t.len() >= most.max(1) {
            let oldest = t
                .iter()
                .min_by_key(|(_, r)| r["at"].as_u64().unwrap_or(0))
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => t.remove(&k),
                None => break,
            };
        }
        t.insert(
            key.to_string(),
            json!({"value": value, "run": run, "by": by, "turns": turns,
                "at": now, "until": now.saturating_add(ms)}),
        );
        Ok(Value::Null)
    })?;
    Ok(true)
}

/// What is kept, for one task or for all: `[{task, key, value, ...}]`,
/// the newest first.
pub fn list(board: &dyn Board, task: Option<&str>) -> Result<Vec<Value>, String> {
    let of = |_: &Value| Some(vec![part(&["reused"])]);
    let all = board.keep_at(&of, &mut |doc| Ok(doc["reused"].clone()))?;
    let mut out = vec![];
    for (t, kept) in all.as_object().into_iter().flatten() {
        if task.is_some_and(|w| w != t) {
            continue;
        }
        for (key, r) in kept.as_object().into_iter().flatten() {
            let mut r = r.clone();
            r["task"] = json!(t);
            r["key"] = json!(key);
            out.push(r);
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r["at"].as_u64().unwrap_or(0)));
    Ok(out)
}

/// Forgets what is kept of a task, or of every task. How many results.
pub fn clear(board: &dyn Board, task: Option<&str>) -> Result<usize, String> {
    let n = board.keep_at(&|_| Some(vec![part(&["reused"])]), &mut |doc| {
        if !doc["reused"].is_object() {
            return Ok(json!(0));
        }
        let all = section(doc);
        let names: Vec<String> = all
            .keys()
            .filter(|k| task.is_none_or(|t| t == *k))
            .cloned()
            .collect();
        let n: usize = names
            .iter()
            .filter_map(|k| all.remove(k))
            .map(|v| v.as_object().map_or(0, Map::len))
            .sum();
        Ok(json!(n))
    })?;
    board.settle()?;
    Ok(n.as_u64().unwrap_or(0) as usize)
}

/// The tasks of a program that say `reuse:`.
pub fn tasks(f: &File) -> Vec<&Task> {
    let mut all = crate::memory::tasks(f);
    all.retain(|t| t.reuse.is_some());
    all
}

/// `leash reuse <program> [task] | clear [task]`
pub fn command(file: &File, board: &dyn Board, args: &[String]) -> Result<i32, String> {
    let known = |name: &str| -> Result<(), String> {
        if tasks(file).iter().any(|t| t.name == name) {
            return Ok(());
        }
        // One the program had once, whose results are still there.
        if list(board, Some(name)).is_ok_and(|l| !l.is_empty()) {
            return Ok(());
        }
        let hint = crate::check::near(name, tasks(file).iter().map(|t| t.name.as_str()));
        Err(format!("no task `{name}` says `reuse:`{hint}"))
    };
    match args {
        [word, rest @ ..] if word == "clear" && rest.len() <= 1 => {
            let task = rest.first().map(String::as_str);
            if let Some(t) = task {
                known(t)?;
            }
            let n = clear(board, task)?;
            println!("cleared {n} result(s): the next run that asks for one asks the agent");
            Ok(0)
        }
        [] | [_] => {
            let task = args.first().map(String::as_str);
            if let Some(t) = task {
                known(t)?;
            }
            let all = list(board, task)?;
            if all.is_empty() {
                println!("no result is kept to be used again");
            }
            let when = |v: &Value| v.as_u64().map(crate::keep::show).unwrap_or_default();
            for r in all {
                println!(
                    "{:<20} {} by {} in run {}, until {}\n    {}",
                    r["task"].as_str().unwrap_or(""),
                    when(&r["at"]),
                    r["by"].as_str().unwrap_or(""),
                    r["run"].as_str().unwrap_or(""),
                    when(&r["until"]),
                    crate::expr::short(&r["value"], 120),
                );
            }
            Ok(0)
        }
        _ => Err("usage: leash reuse <program> [task] | clear [task]".into()),
    }
}

/// Whether a value of this type holds the path of a file: the file is the
/// run's, and may be gone when another run is given its path.
pub(crate) fn holds_file(f: &File, t: &Type, seen: &mut Vec<String>) -> bool {
    match f.under(t) {
        Type::Image | Type::Audio | Type::Video | Type::Document | Type::Model3D | Type::File => {
            true
        }
        Type::List(t) | Type::Map(t) | Type::Optional(t) => holds_file(f, t, seen),
        Type::Tuple(ts) => ts.iter().any(|t| holds_file(f, t, seen)),
        Type::Named(n) if !seen.contains(n) => {
            seen.push(n.clone());
            f.type_decl(n).is_some_and(|d| {
                let of_shapes = d.variants.iter().flat_map(|v| &v.fields);
                let mut all = d.fields.iter().chain(of_shapes);
                all.any(|(_, t)| holds_file(f, t, seen))
            })
        }
        _ => false,
    }
}

/// What a result cannot be used again for: work that is more than its
/// result, and what a kept copy would outlive.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    for t in tasks(f) {
        let mut no = |why: String| {
            out.push((
                t.line,
                format!("task `{}` says `reuse:`, and {why}", t.name),
            ))
        };
        for name in &t.tools {
            let Some(full) = f.full_tool(name) else {
                continue;
            };
            if full.starts_with(&format!("{}.", crate::offered::SET)) {
                no(format!("is offered the workflow `{name}`: a result used again would not run it. Run the workflow in a step of its own"));
                continue;
            }
            if full.starts_with(&format!("{}.", crate::builtin::SET)) {
                if name == "write_file" {
                    no("is offered `write_file`: a result used again would write nothing".into());
                }
                continue;
            }
            let acts = match (f.contract(&full), f.short_contract(&full)) {
                (Some(c), _) => Some(crate::taint::acts(c)),
                (None, Some((acts, _))) => Some(acts),
                (None, None) => None,
            };
            match acts {
                Some(true) => no(format!(
                    "is offered `{full}`, which acts: a result used again would not do it. Do it in a `call` of its own, after the task"
                )),
                None => no(format!(
                    "is offered `{full}`, of which nothing says whether it acts: write `reads: [{name}]` in its set if it only reads"
                )),
                Some(false) => {}
            }
        }
        if !t.delegates.is_empty() || t.makes.is_some() {
            no("hands work on or makes steps of its own: only its result would be kept, not that work".into());
        }
        if holds_file(f, &t.out_type, &mut vec![]) {
            no(format!(
                "its result `{}` holds a file, which belongs to the run that made it",
                t.out_name
            ));
        }
        for n in &t.kept.reads {
            if f.memory(&n.name).is_some_and(|m| m.erasable) {
                no(format!(
                    "reads `{}`, which is erased on request: a kept result would outlive what was forgotten",
                    n.name
                ));
            }
        }
    }
    out
}

/// What of an agent its answers depend on.
pub(crate) fn print_of(a: &AgentDecl) -> Value {
    let mut all = json!([
        a.provider,
        a.model,
        a.url,
        a.url_var,
        a.system,
        a.thinking,
        a.temperature,
        a.top_p,
        a.seed,
        a.stop,
        a.max_tokens,
        a.context,
        a.tool_calls,
        a.no_tools,
        a.parameters,
    ]);
    for (what, c) in crate::condense::of(a) {
        if let Some(all) = all.as_array_mut() {
            all.push(c.print(what));
        }
    }
    if let (Some(i), Some(all)) = (&a.interface, all.as_array_mut()) {
        all.push(json!(["interface", i]));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::MemoryBoard;

    fn kept(b: &MemoryBoard, key: &str, now: u64) -> bool {
        keep(b, "t", key, &json!("x"), ("r1", "a", 1), (1000, MOST), now).unwrap()
    }

    #[test]
    fn a_result_is_found_until_its_time_has_passed() {
        let b = MemoryBoard::default();
        assert!(find(&b, "t", "k", 1000, 0).unwrap().is_none());
        assert!(kept(&b, "k", 5000));
        assert_eq!(
            find(&b, "t", "k", 1000, 5999).unwrap().unwrap()["run"],
            "r1"
        );
        assert!(find(&b, "t", "k", 1000, 6000).unwrap().is_none());
        // A program that now says a shorter time is held to it.
        assert!(find(&b, "t", "k", 10, 5500).unwrap().is_none());
        assert!(find(&b, "u", "k", 1000, 5000).unwrap().is_none());
        // Those whose time has passed go when another is kept.
        assert!(kept(&b, "l", 7000));
        assert_eq!(list(&b, None).unwrap().len(), 1);
        assert_eq!(clear(&b, Some("u")).unwrap(), 0);
        assert_eq!(clear(&b, None).unwrap(), 1);
        assert!(list(&b, None).unwrap().is_empty());
    }

    #[test]
    fn a_long_result_is_not_kept_and_the_oldest_of_many_goes() {
        let b = MemoryBoard::default();
        let long = json!("é".repeat(LARGEST));
        assert!(!keep(&b, "t", "k", &long, ("r", "a", 1), (1000, MOST), 0).unwrap());
        for i in 0..=MOST as u64 {
            keep(
                &b,
                "t",
                &format!("k{i}"),
                &json!(i),
                ("r", "a", 1),
                (1 << 40, MOST),
                i,
            )
            .unwrap();
        }
        assert_eq!(list(&b, Some("t")).unwrap().len(), MOST);
        assert!(find(&b, "t", "k0", 1 << 40, 5000).unwrap().is_none());
        assert!(find(&b, "t", "k1", 1 << 40, 5000).unwrap().is_some());
    }
}
