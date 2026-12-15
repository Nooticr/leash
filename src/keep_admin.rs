//! What a person does with notes and carried work: `leash notes`, `leash
//! carried`, and the server's `/notes` and `/carried` routes. Both go
//! through the same few functions, so that they cannot disagree.

use crate::ast::File;
use crate::board::{kept, Board};
use crate::keep::{show, Op};
use serde_json::{json, Value};

fn now() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// The notes of each workflow: what is declared (with what is kept, or the
/// version 0 it starts as) and what is kept that no program declares.
pub fn notes(file: &File, board: &dyn Board, only: Option<&str>) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    // Each workflow's own notes, then the shared ones, each set under its
    // name: the board keeps both the same way.
    let holders = file
        .workflows
        .iter()
        .map(|w| (&w.name, &w.body.notes))
        .chain(file.shared_notes.iter().map(|s| (&s.name, &s.notes)));
    for (holder, decls) in holders {
        if only.is_some_and(|o| o != holder) {
            continue;
        }
        let held = kept(board, "", &Op::Notes { workflow: holder.clone() }, now())?;
        let mut list = serde_json::Map::new();
        for n in decls {
            let h = held.get(&n.name);
            list.insert(
                n.name.clone(),
                json!({
                    "type": crate::expr::type_name(&n.ty),
                    "declared": true,
                    "kept": h.is_some(),
                    "value": h.map(|h| h["value"].clone()).unwrap_or(Value::Null),
                    "version": h.map(|h| h["version"].clone()).unwrap_or(json!(0)),
                    "at": h.and_then(|h| h["at"].as_u64()).map(show),
                    "by": h.map(|h| h["by"].clone()),
                }),
            );
        }
        for (name, h) in held.as_object().into_iter().flatten() {
            if !list.contains_key(name) {
                list.insert(
                    name.clone(),
                    json!({"declared": false, "kept": true, "value": h["value"], "version": h["version"],
                        "at": h["at"].as_u64().map(show), "by": h["by"]}),
                );
            }
        }
        if !list.is_empty() {
            out.insert(holder.clone(), Value::Object(list));
        }
    }
    if let Some(o) = only {
        if file.workflow(o).is_none() && file.shared(o).is_none() {
            return Err(format!("no workflow and no shared notes `{o}`"));
        }
    }
    Ok(Value::Object(out))
}

pub fn note_set(
    file: &File,
    board: &dyn Board,
    workflow: &str,
    name: &str,
    value: &Value,
) -> Result<Value, String> {
    let decls = match (file.workflow(workflow), file.shared(workflow)) {
        (Some(w), _) => &w.body.notes,
        (None, Some(s)) => &s.notes,
        (None, None) => return Err(format!("no workflow and no shared notes `{workflow}`")),
    };
    let n = decls
        .iter()
        .find(|n| n.name == name)
        .ok_or_else(|| format!("`{workflow}` keeps no note `{name}`"))?;
    crate::expr::conform(value, &n.ty, file)
        .map_err(|m| format!("not a {}: {m}", crate::expr::type_name(&n.ty)))?;
    kept(
        board,
        "",
        &Op::NoteSet {
            workflow: workflow.into(),
            name: name.into(),
            value: value.clone(),
        },
        now(),
    )
}

pub fn note_clear(board: &dyn Board, workflow: &str, name: Option<&str>) -> Result<Value, String> {
    kept(
        board,
        "",
        &Op::NoteClear {
            workflow: workflow.into(),
            name: name.map(String::from),
        },
        now(),
    )
}

fn item_json(i: &Value) -> Value {
    json!({"id": i["id"], "state": i["state"], "value": i["value"], "attempts": i["attempts"],
        "reason": i["reason"], "until": until_text(&i["until"]), "taken_by": i["taken_by"], "by": i["by"],
        "created": i["created"].as_u64().map(show), "updated": i["updated"].as_u64().map(show),
        "history": i["history"]})
}

/// What an item waits for, in words.
pub fn until_text(u: &Value) -> Value {
    if let Some(at) = u["at"].as_u64() {
        json!(format!("until {}", show(at)))
    } else if let Some(r) = u["rule"].as_str() {
        let args: Vec<String> = u["args"]
            .as_array()
            .map(|a| a.iter().map(crate::expr::text).collect())
            .unwrap_or_default();
        json!(format!("until {r}({})", args.join(", ")))
    } else {
        Value::Null
    }
}

/// How many items of each queue are in each state.
pub fn counts(file: &File, board: &dyn Board) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    for q in &file.queues {
        let items = kept(board, "", &Op::Items { queue: q.name.clone() }, now())?;
        let mut c = serde_json::Map::new();
        for s in ["ready", "deferred", "taken", "done", "blocked"] {
            let n = items
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| i["state"] == s)
                .count();
            c.insert(s.into(), json!(n));
        }
        // The agent whose workflows take its items, when one owns it.
        if let Some(o) = &q.owner {
            c.insert("owner".into(), json!(o));
        }
        out.insert(q.name.clone(), Value::Object(c));
    }
    Ok(Value::Object(out))
}

pub fn items(
    file: &File,
    board: &dyn Board,
    queue: &str,
    state: Option<&str>,
) -> Result<Value, String> {
    if file.queue(queue).is_none() {
        return Err(format!("no queue `{queue}`"));
    }
    let items = kept(board, "", &Op::Items { queue: queue.into() }, now())?;
    Ok(Value::Array(
        items
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| state.is_none_or(|s| i["state"] == s))
            .map(item_json)
            .collect(),
    ))
}

/// What a person may do with an item.
pub fn act(
    file: &File,
    board: &dyn Board,
    queue: &str,
    id: &str,
    what: &str,
    done: bool,
    reason: &str,
) -> Result<Value, String> {
    if file.queue(queue).is_none() {
        return Err(format!("no queue `{queue}`"));
    }
    let (queue, id) = (queue.to_string(), id.to_string());
    let op = match what {
        "release" => Op::ItemRelease { queue, id },
        "ready" => Op::ItemReady { queue, id },
        "close" => Op::ItemClose {
            queue,
            id,
            done,
            reason: reason.into(),
        },
        "drop" => Op::ItemDrop { queue, id },
        other => return Err(format!("`{other}` is not something to do with an item")),
    };
    kept(board, "", &op, now())
}

/// Work handed to a queue from outside: the application says there is
/// something to do. Held to the queue's type, named as every item is.
pub fn add(
    file: &File,
    board: &dyn Board,
    queue: &str,
    item: &Value,
    until: Option<&str>,
    reason: &str,
) -> Result<Value, String> {
    let q = file
        .queue(queue)
        .ok_or_else(|| format!("no queue `{queue}`"))?;
    crate::expr::conform(item, &q.ty, file)
        .map_err(|m| format!("not a {}: {m}", crate::expr::type_name(&q.ty)))?;
    let id = crate::keep::identity(item, &q.by)?;
    let until = match until {
        None => Value::Null,
        Some(t) => json!({"at": crate::keep::moment(t)
            .ok_or_else(|| format!("{t:?} is not a date (2027-01-04) or a moment (2027-01-04T09:00:00Z)"))?}),
    };
    kept(
        board,
        "",
        &Op::Put {
            queue: queue.into(),
            id,
            value: item.clone(),
            until,
            reason: reason.into(),
            run: "a person".into(),
            by: "a person".into(),
        },
        now(),
    )
}

fn failed(m: String) -> (u16, Value) {
    (400, json!({"error": m}))
}

/// The server's routes: `GET /notes`, `GET /notes/{workflow}`, `PUT
/// /notes/{workflow}/{name}` `{"value": ...}`, `DELETE /notes/{workflow}`
/// (or `/{name}`); `GET /carried`, `GET /carried/{queue}[?state=]`, `POST
/// /carried/{queue}` `{"item": ..., "until"?, "reason"?}`, `POST
/// /carried/{queue}/{id}/release|ready|close` (`{"outcome": "done"|"blocked",
/// "reason"}`), `DELETE /carried/{queue}/{id}`.
pub fn route(
    file: &File,
    board: &dyn Board,
    method: &str,
    segments: &[&str],
    query: &str,
    body: &Value,
) -> (u16, Value) {
    let ok = |r: Result<Value, String>| match r {
        Ok(v) => (200, v),
        Err(m) => failed(m),
    };
    match (method, segments) {
        ("GET", ["notes"]) => ok(notes(file, board, None).map(|n| json!({"notes": n}))),
        ("GET", ["notes", wf]) => ok(notes(file, board, Some(wf)).map(|n| json!({"notes": n}))),
        ("PUT", ["notes", wf, name]) => match body.get("value") {
            Some(v) => ok(note_set(file, board, wf, name, v)),
            None => failed("the body is {\"value\": ...}".into()),
        },
        ("DELETE", ["notes", wf]) => ok(note_clear(board, wf, None)),
        ("DELETE", ["notes", wf, name]) => ok(note_clear(board, wf, Some(name))),
        ("GET", ["carried"]) => ok(counts(file, board).map(|c| json!({"queues": c}))),
        ("GET", ["carried", q]) => {
            let state = crate::serve::query_value(query, "state");
            ok(items(file, board, q, state).map(|i| json!({"items": i})))
        }
        ("POST", ["carried", q]) => match body.get("item") {
            Some(item) => ok(add(
                file,
                board,
                q,
                item,
                body["until"].as_str(),
                body["reason"].as_str().unwrap_or(""),
            )),
            None => failed("the body is {\"item\": {...}, \"until\"?: \"2027-01-04\", \"reason\"?: \"...\"}".into()),
        },
        ("POST", ["carried", q, id, what @ ("release" | "ready" | "close")]) => {
            let done = body["outcome"].as_str() != Some("blocked");
            if *what == "close" && !done && body["reason"].as_str().is_none_or(str::is_empty) {
                return failed("an item closed blocked says why: {\"outcome\": \"blocked\", \"reason\": \"...\"}".into());
            }
            ok(act(
                file,
                board,
                q,
                id,
                what,
                done,
                body["reason"].as_str().unwrap_or(""),
            ))
        }
        ("DELETE", ["carried", q, id]) => ok(act(file, board, q, id, "drop", true, "")),
        _ => (404, json!({"error": "no such route"})),
    }
}

// ---- the command line ----

fn print_notes(file: &File, n: &Value) {
    for (wf, list) in n.as_object().into_iter().flatten() {
        match file.shared(wf) {
            Some(_) => {
                let users: Vec<&str> = file
                    .workflows
                    .iter()
                    .filter(|w| w.body.shared.contains(wf))
                    .map(|w| w.name.as_str())
                    .collect();
                println!(
                    "{wf}  (shared: {})",
                    if users.is_empty() {
                        "no workflow reads them".to_string()
                    } else {
                        format!("read by {}", users.join(", "))
                    }
                );
            }
            None => println!("{wf}"),
        }
        for (name, h) in list.as_object().into_iter().flatten() {
            let value = crate::expr::short(&h["value"], 100);
            if h["kept"] == true {
                println!(
                    "  {name:<16} = {value}   (version {}, written {} by {}{})",
                    h["version"],
                    h["at"].as_str().unwrap_or("?"),
                    h["by"].as_str().unwrap_or("?"),
                    if h["declared"] == false {
                        ", no longer declared by the program"
                    } else {
                        ""
                    }
                );
            } else {
                println!("  {name:<16}   (not written yet: it is what the program says it starts as)");
            }
        }
    }
}

/// `leash notes <program> [workflow] [set NAME JSON | clear [NAME]]`
pub fn notes_command(file: &File, board: &dyn Board, args: &[String]) -> Result<i32, String> {
    match args {
        [] => print_notes(file, &notes(file, board, None)?),
        [wf] => print_notes(file, &notes(file, board, Some(wf))?),
        [wf, set, name, value] if set == "set" => {
            let v: Value = serde_json::from_str(value)
                .or_else(|_| Ok::<Value, String>(Value::String(value.clone())))?;
            let r = note_set(file, board, wf, name, &v)?;
            println!("`{name}` of `{wf}` is now version {}", r["version"]);
        }
        [wf, clear] if clear == "clear" => {
            let r = note_clear(board, wf, None)?;
            println!("cleared {} note(s) of `{wf}`", r["cleared"]);
        }
        [wf, clear, name] if clear == "clear" => {
            let r = note_clear(board, wf, Some(name))?;
            println!("cleared {} note(s) of `{wf}`", r["cleared"]);
        }
        _ => {
            return Err("usage: leash notes <program> [workflow] [set NAME JSON | clear [NAME]]".into())
        }
    }
    Ok(0)
}

/// `leash carried <program> [queue [state] | queue add JSON [until DATE] |
/// queue release|ready|drop ID | queue close ID done|blocked [reason]]`
pub fn carried_command(file: &File, board: &dyn Board, args: &[String]) -> Result<i32, String> {
    match args {
        [] => {
            for (q, c) in counts(file, board)?.as_object().into_iter().flatten() {
                let line: Vec<String> = c
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(_, n)| n.as_u64().is_some_and(|n| n != 0))
                    .map(|(s, n)| format!("{n} {s}"))
                    .collect();
                println!(
                    "{q:<16} {}{}",
                    if line.is_empty() { "empty".into() } else { line.join(", ") },
                    match c["owner"].as_str() {
                        Some(o) => format!("   (owned by {o})"),
                        None => String::new(),
                    }
                );
            }
        }
        [q] | [q, _] if args.len() == 1 || !matches!(args[1].as_str(), "add" | "release" | "ready" | "drop" | "close") => {
            let state = args.get(1).map(String::as_str);
            if let Some(o) = file.queue(q).and_then(|d| d.owner.as_ref()) {
                println!("owned by {o}: only the workflows it works in take or close these");
            }
            for i in items(file, board, q, state)?.as_array().into_iter().flatten() {
                println!(
                    "{:<16} {:<9} attempts {}  {}{}{}",
                    i["id"].as_str().unwrap_or(""),
                    i["state"].as_str().unwrap_or(""),
                    i["attempts"],
                    match i["by"].as_str() {
                        Some(b) if !b.is_empty() => format!("by {b}  "),
                        _ => String::new(),
                    },
                    i["until"].as_str().unwrap_or(""),
                    match i["reason"].as_str() {
                        Some(r) if !r.is_empty() => format!("  last: {r}"),
                        _ => String::new(),
                    }
                );
                for h in i["history"].as_array().into_iter().flatten().rev().take(3).collect::<Vec<_>>().into_iter().rev() {
                    println!(
                        "    {} {} {}{}",
                        h["at"].as_u64().map(show).unwrap_or_default(),
                        h["event"].as_str().unwrap_or(""),
                        h["run"].as_str().unwrap_or(""),
                        match h["reason"].as_str() {
                            Some(r) if !r.is_empty() => format!(": {r}"),
                            _ => String::new(),
                        }
                    );
                }
            }
        }
        [q, add, json, rest @ ..] if add == "add" => {
            let item: Value = serde_json::from_str(json).map_err(|e| format!("the item: {e}"))?;
            let until = match rest {
                [u, date] if u == "until" => Some(date.as_str()),
                [] => None,
                _ => return Err("usage: leash carried <program> <queue> add JSON [until DATE]".into()),
            };
            let r = add_item(file, board, q, &item, until)?;
            println!("{}", r);
        }
        [q, what, id] if matches!(what.as_str(), "release" | "ready" | "drop") => {
            act(file, board, q, id, what, true, "")?;
            println!("`{id}` of `{q}`: {what} done");
        }
        [q, c, id, how, reason @ ..] if c == "close" && (how == "done" || how == "blocked") => {
            let reason = reason.join(" ");
            if how == "blocked" && reason.is_empty() {
                return Err("an item closed blocked says why".into());
            }
            act(file, board, q, id, "close", how == "done", &reason)?;
            println!("`{id}` of `{q}` is {how}");
        }
        _ => return Err("usage: leash carried <program> [queue [state] | queue add JSON [until DATE] | queue release|ready|drop ID | queue close ID done|blocked [reason]]".into()),
    }
    Ok(0)
}

fn add_item(
    file: &File,
    board: &dyn Board,
    q: &str,
    item: &Value,
    until: Option<&str>,
) -> Result<Value, String> {
    add(file, board, q, item, until, "added by a person")
}
