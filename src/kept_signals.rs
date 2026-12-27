//! The signals a folder of runs keeps, as whoever runs the program sees them:
//! `leash signals`, `GET /signals`, and those taken back before a run that is
//! still to wait for them hears them.

use crate::ast::File;
use crate::inbox::{now_ms, FileInbox, Signal};
use crate::worklist::{condition, fits, readable};
use serde_json::{json, Value};
use std::path::Path;

/// Which of them: of one name, of one id, and those of which a condition
/// holds.
#[derive(Default)]
pub struct Which<'a> {
    pub name: Option<&'a str>,
    pub id: Option<&'a str>,
    pub only: Option<&'a str>,
}

/// What a condition reads: the fields of the value, `value` itself, and what
/// the signal says of itself, where the value has no field of that name.
fn fields(s: &Signal) -> Value {
    let mut all = s.brief();
    all["value"] = s.value.clone();
    for (k, v) in s.value.as_object().into_iter().flatten() {
        all[k] = v.clone();
    }
    all
}

fn those(file: &File, runs: &Path, which: &Which) -> Result<Vec<Signal>, String> {
    if let Some(n) = which.name.filter(|n| file.signal(n).is_none()) {
        let known: Vec<&str> = file.signals.iter().map(|s| s.name.as_str()).collect();
        return Err(format!(
            "no signal `{n}`: the program has {}",
            known.join(", ")
        ));
    }
    let only = which.only.map(condition).transpose()?;
    let now = now_ms();
    let mut all = FileInbox(runs.join("signals")).every();
    // One that a program gives an id is kept as `<signal>/<id>`.
    let its = |s: &Signal, i: &str| {
        let own = s.id.strip_prefix(s.name.as_str());
        i == s.id || own.and_then(|o| o.strip_prefix('/')) == Some(i)
    };
    all.retain(|s| {
        !s.gone(now) && which.name.is_none_or(|n| n == s.name) && which.id.is_none_or(|i| its(s, i))
    });
    if let Some(e) = &only {
        let read: Vec<Value> = all.iter().map(fields).collect();
        readable(e, &read)?;
        let mut read = read.iter();
        all.retain(|_| read.next().is_some_and(|v| fits(file, e, v)));
    }
    all.sort_by_cached_key(Signal::moment);
    Ok(all)
}

fn shown(s: &Signal) -> Value {
    let mut v = s.brief();
    v["signal"] = json!(s.name);
    v["value"] = s.value.clone();
    v["at"] = json!(crate::keep::stamp_ms(s.at));
    v
}

/// Those that are kept: each with its value, who said it, and when.
pub fn list(file: &File, runs: &Path, which: &Which) -> Result<Value, String> {
    let all = those(file, runs, which)?;
    Ok(json!({"signals": all.iter().map(shown).collect::<Vec<_>>()}))
}

/// Takes them back. A run that waits, or that will, does not hear them; what
/// has begun with one goes on; one that waits to be sent to another service
/// or member does not go. The id is known still: sent again, it is the same
/// event, and for nobody. `sent`: those that had gone out by then, by the
/// `events` block that sent them.
pub fn drop(file: &File, runs: &Path, which: &Which) -> Result<Value, String> {
    let all = those(file, runs, which)?;
    let inbox = FileInbox(runs.join("signals"));
    for s in &all {
        inbox.take_back(s)?;
    }
    let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    let mut said = json!({"dropped": ids.len(), "ids": ids});
    for d in &file.events {
        let gone = crate::bus::sent(runs, &d.name);
        let gone: Vec<&&str> = ids.iter().filter(|i| gone.contains(**i)).collect();
        if !gone.is_empty() {
            said["sent"][&d.name] = json!(gone);
        }
    }
    Ok(said)
}

/// `leash signals <program> [NAME | drop NAME [ID]] [--where COND]`.
pub fn command(
    file: &File,
    runs: &Path,
    args: &[String],
    only: Option<&str>,
    as_json: bool,
) -> Result<i32, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let said = match words.as_slice() {
        ["drop", name, id @ ..] if id.len() < 2 => {
            let which = Which {
                name: Some(name),
                id: id.first().copied(),
                only,
            };
            let said = drop(file, runs, &which)?;
            if !as_json {
                match (id.first(), said["dropped"] == json!(0)) {
                    (Some(id), true) => {
                        println!("no signal `{name}` with the id `{id}` is kept: `leash signals <program> {name}` lists them")
                    }
                    _ => println!("{} signal(s) `{name}` taken back", said["dropped"]),
                }
                for (block, ids) in said["sent"].as_object().into_iter().flatten() {
                    println!(
                        "{} of them had been sent to `{block}` already",
                        ids.as_array().map_or(0, Vec::len)
                    );
                }
            }
            said
        }
        name @ ([] | [_]) if *name != ["drop"] => {
            let which = Which {
                name: name.first().copied(),
                only,
                ..Which::default()
            };
            let said = list(file, runs, &which)?;
            let all = said["signals"].as_array().map_or(&[][..], Vec::as_slice);
            if !as_json {
                for s in all {
                    let mut text = s["value"].to_string();
                    if text.chars().count() > 90 {
                        text = text.chars().take(89).collect::<String>() + "…";
                    }
                    println!(
                        "{:<16} {}  {}  by {}  {text}",
                        s["signal"].as_str().unwrap_or(""),
                        s["at"].as_str().unwrap_or(""),
                        s["id"].as_str().unwrap_or(""),
                        s["by"].as_str().unwrap_or(""),
                    );
                }
                println!("{} kept", all.len());
            }
            said
        }
        _ => {
            return Err(
                "usage: leash signals <program> [NAME | drop NAME [ID]] [--where CONDITION] [--runs DIR] [--json yes]"
                    .into(),
            )
        }
    };
    if as_json {
        println!("{said}");
    }
    Ok(0)
}
