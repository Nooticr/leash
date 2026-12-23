//! Going back in a run: its history, step by step, and a new run forked
//! from any point of it, with a step's result changed if one wishes.
//!
//! The journal is the run, and a run resumed from its journal plays what
//! is not on record and reads back what is. So the run as it stood after
//! any event is the journal cut there, and a fork is that cut written to a
//! new file: playing it goes on from that point, asks again what had not
//! been answered there, and redoes what came after. The run it came from
//! is not touched.

use crate::ast::{File, Step, Type};
use crate::expr::short;
use serde_json::{json, Value};

/// A point of a run one can go back to: the run as it stood after the
/// event numbered `n` (its line in the journal, from 1).
#[derive(Debug, Clone)]
pub struct Point {
    pub n: usize,
    pub addr: String,
    pub path: String,
    pub kind: String,
    /// What happened there, in a few words.
    pub what: String,
}

/// The kinds of event a run is worth going back to.
const POINTS: &[&str] = &[
    "task.done",
    "call.done",
    "ask.waiting",
    "ask.answered",
    "signal.waiting",
    "signal.received",
    "signal.timeout",
    "branch.taken",
    "repeat.round",
    "loop.expanded",
    "loop.broke",
    "loop.enough",
    "race.won",
    "race.failed",
    "workflow.done",
    "workflow.failed",
    "run.done",
    "run.failed",
    "run.forked",
];

fn events(journal: &str) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(journal).map_err(|e| format!("{journal}: {e}"))?;
    // A last line a crash left half written is not part of the run.
    let whole = text.rfind('\n').map(|i| &text[..i + 1]).unwrap_or("");
    whole
        .lines()
        .enumerate()
        .map(|(i, l)| {
            serde_json::from_str(l)
                .map_err(|e| format!("{journal}: line {} is not an event ({e})", i + 1))
        })
        .collect()
}

/// The points of a run, in order.
pub fn history(journal: &str) -> Result<Vec<Point>, String> {
    let evs = events(journal)?;
    if evs.is_empty() {
        return Err(format!("{journal}: no run here"));
    }
    Ok(evs
        .iter()
        .enumerate()
        .filter(|(_, e)| POINTS.contains(&e["kind"].as_str().unwrap_or("")))
        .map(|(i, e)| {
            let d = &e["data"];
            let what = match e["kind"].as_str().unwrap_or("") {
                "task.done" | "call.done" if d["skipped"].is_string() => {
                    format!("gone on without: {}", short(&d["skipped"], 80))
                }
                "task.done" | "call.done" => short(&d["output"], 80),
                "ask.waiting" => format!("asks {}", d["id"].as_str().unwrap_or("")),
                // Who answered (the role, and the person where named),
                // and the value only where one was given.
                "ask.answered" => format!(
                    "{} by {}{}{}",
                    d["answer"].as_str().unwrap_or(""),
                    d["by"].as_str().unwrap_or(""),
                    d["who"]
                        .as_str()
                        .map(|w| format!(" ({w})"))
                        .unwrap_or_default(),
                    if d["value"].is_null() {
                        String::new()
                    } else {
                        format!(": {}", short(&d["value"], 60))
                    }
                ),
                "signal.waiting" => {
                    format!("waits for {}", d["signal"].as_str().unwrap_or(""))
                }
                "signal.received" => format!(
                    "{} from {}: {}",
                    d["signal"].as_str().unwrap_or(""),
                    d["by"].as_str().unwrap_or("nobody named"),
                    short(&d["value"], 60)
                ),
                "signal.timeout" => "nothing came in time".to_string(),
                "branch.taken" => short(d, 60),
                "repeat.round" => short(d, 60),
                "loop.broke" => crate::journal::left_early(d, "broke"),
                "race.won" | "race.failed" | "loop.enough" => crate::journal::race_told(e),
                "run.failed" | "workflow.failed" => short(&d["reason"], 80),
                "run.forked" => format!(
                    "forked from {} after event {}",
                    d["from"].as_str().unwrap_or(""),
                    d["at"]
                ),
                _ => String::new(),
            };
            Point {
                n: i + 1,
                addr: e["addr"].as_str().unwrap_or("").to_string(),
                path: e["path"].as_str().unwrap_or("").to_string(),
                kind: e["kind"].as_str().unwrap_or("").to_string(),
                what,
            }
        })
        .collect())
}

/// What a fork did.
#[derive(Debug, Clone)]
pub struct Forked {
    /// Events kept from the run it came from.
    pub kept: usize,
    /// Events of the run it came from left behind, to be played again.
    pub dropped: usize,
    /// The step whose result was changed, and what it had been.
    pub changed: Option<(String, Value)>,
}

/// Writes to `to` a new run: `from` as it stood after event `at`, or right
/// after step `set.0` ended with its result replaced by `set.1`. Nothing
/// is played; the new run is played (resumed) like any other.
pub fn fork(
    file: &File,
    from: &str,
    to: &str,
    at: Option<usize>,
    set: Option<(&str, Value)>,
    by: &str,
) -> Result<Forked, String> {
    if std::path::Path::new(to).exists() {
        return Err(format!(
            "{to} already exists: a fork is written to a new file"
        ));
    }
    if std::path::Path::new(&format!("{from}.playing")).exists() {
        // Its tail may be half a step: read it once it rests.
        if let Ok(text) = std::fs::read_to_string(format!("{from}.playing")) {
            let pid = text.lines().next().unwrap_or("");
            if std::path::Path::new(&format!("/proc/{pid}")).exists() {
                return Err(format!(
                    "{from} is being played right now (process {pid}): fork it once it waits or has ended"
                ));
            }
        }
    }
    let mut evs = events(from)?;
    if evs.is_empty() || evs[0]["kind"] != "run.started" {
        return Err(format!("{from}: not a run (no `run.started` first)"));
    }
    let total = evs.len();
    let mut changed = None;
    let cut = match (at, &set) {
        (Some(_), Some(_)) => {
            return Err(
                "give `--at` or `--set`, not both: a changed result is the point the fork goes on from".into(),
            )
        }
        (None, None) => {
            return Err("say where to go back to: `--at <event>` (see `leash history`) or `--set <step>=<value>`".into())
        }
        (Some(n), None) => {
            if n == 0 || n > total {
                return Err(format!("{from} has events 1 to {total}: there is no event {n}"));
            }
            n
        }
        (None, Some((addr, value))) => {
            let ends = |e: &Value| matches!(e["kind"].as_str(), Some("task.done" | "call.done"));
            let Some(i) = evs.iter().rposition(|e| {
                // The step is named by its address (`1.2`), its path
                // (`main/draft`) or its name; the last one of that name.
                let path = e["path"].as_str().unwrap_or("");
                ends(e)
                    && (e["addr"] == *addr
                        || path == *addr
                        || path.rsplit('/').next() == Some(*addr))
            }) else {
                let done: Vec<String> = evs
                    .iter()
                    .filter(|e| ends(e))
                    .map(|e| {
                        format!(
                            "{} ({})",
                            e["addr"].as_str().unwrap_or(""),
                            e["path"].as_str().unwrap_or("")
                        )
                    })
                    .collect();
                if let Some(why) = heard(&evs, addr) {
                    return Err(why);
                }
                return Err(match done.is_empty() {
                    true => format!("no step {addr} ended in {from}, and none did: `leash history` lists its events, and `--at <event>` goes back to one of them"),
                    false => format!(
                        "no step {addr} ended in {from}. The steps that ended: {}",
                        done.join(", ")
                    ),
                });
            };
            let path = evs[i]["path"].as_str().unwrap_or("").to_string();
            if let Some(ty) = type_of(file, &path) {
                crate::expr::conform(value, &ty, file).map_err(|why| {
                    format!(
                        "{path} hands in a {}: {why}",
                        crate::expr::type_name(&ty)
                    )
                })?;
            } else {
                return Err(format!("{path}: no such step in this program, so its result cannot be checked"));
            }
            let was = evs[i]["data"]["output"].clone();
            evs[i]["data"]["output"] = value.clone();
            changed = Some((evs[i]["addr"].as_str().unwrap_or(addr).to_string(), was));
            i + 1
        }
    };
    let mut kept: Vec<Value> = evs.into_iter().take(cut).collect();
    // A run of its own: its id is new, so what it asks of a tool is asked
    // under keys of its own, and nothing it does is taken for a step of the
    // run it came from.
    let old_id = kept[0]["data"]["id"].as_str().unwrap_or("run").to_string();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    kept[0]["data"]["id"] = json!(format!("{old_id}-fork-{stamp:x}"));
    let plan = kept[0]["plan"].clone();
    let forks = kept.iter().filter(|e| e["kind"] == "run.forked").count();
    let mut data = json!({"from": from, "at": cut, "by": by, "of": total});
    // The hash of the line it goes on from: the new run's chain starts anew,
    // and this says which line of the old one it began after.
    if let Some(h) = kept.last().and_then(|e| e["h"].as_str()) {
        data["head"] = json!(h);
    }
    if let (Some((addr, was)), Some((_, now))) = (&changed, &set) {
        data["set"] = json!({"addr": addr, "was": was, "now": now});
    }
    kept.push(json!({
        "ts": stamp as u64, "plan": plan, "addr": "1", "path": kept[0]["path"],
        "kind": "run.forked", "k": format!("1|run.forked|0|{forks}"), "data": data,
    }));
    let mut text = String::new();
    for e in &kept {
        text.push_str(&e.to_string());
        text.push('\n');
    }
    // The fork is a journal of its own: chained from its first line, and
    // signed as the run it came from was, or as the program says.
    let source = std::fs::read_to_string(from).unwrap_or_default();
    let signer = match crate::chain::signer_of(&source)? {
        Some(s) => Some(s),
        None => match file.signing_var() {
            Some(var) => Some(crate::chain::Signer::from_env(var)?),
            None => None,
        },
    };
    if let Some(s) = &signer {
        let mut first: Value =
            serde_json::from_str(text.lines().next().unwrap_or("{}")).map_err(|e| e.to_string())?;
        first["data"]["signing"] = s.declared();
        let rest: Vec<&str> = text.lines().skip(1).collect();
        text = format!(
            "{first}\n{}{}",
            rest.join("\n"),
            if rest.is_empty() { "" } else { "\n" }
        );
    }
    let (text, head) = crate::chain::reseal(&text, signer.as_ref());
    let tmp = format!("{to}.writing");
    crate::private::write(&tmp, text).map_err(|e| format!("{to}: {e}"))?;
    std::fs::rename(&tmp, to).map_err(|e| format!("{to}: {e}"))?;
    if let Some(h) = head {
        crate::chain::keep_head(to, &h, signer.as_ref())?;
    }
    Ok(Forked {
        kept: cut,
        dropped: total - cut,
        changed,
    })
}

/// What a person answered, or what a signal brought, is never rewritten: the
/// record would say of somebody what they did not say, and a no made a yes
/// would let a call through. The run goes back to before it was heard, and
/// hears it anew. `None`: the step is neither.
fn heard(evs: &[Value], addr: &str) -> Option<String> {
    let of = |e: &Value| {
        let path = e["path"].as_str().unwrap_or("");
        e["addr"] == *addr || path == addr || path.rsplit('/').next() == Some(addr)
    };
    let i = evs.iter().rposition(|e| {
        matches!(e["kind"].as_str(), Some("ask.answered" | "signal.received")) && of(e)
    })?;
    let asked = evs[i]["kind"] == "ask.answered";
    // The question of this answer, or the wait for this signal.
    let before = evs[..i]
        .iter()
        .rposition(|e| {
            let kind = if asked {
                "ask.waiting"
            } else {
                "signal.waiting"
            };
            e["kind"] == kind && of(e) && (!asked || e["data"]["id"] == evs[i]["data"]["id"])
        })
        .map_or(i, |w| w + 1);
    Some(if asked {
        format!(
            "{addr} is a question, and what a person answered is theirs alone to change: go back to where it was asked with `--at {before}`, then answer it again with `leash answer`"
        )
    } else {
        format!(
            "{addr} is a wait for a signal, and what came is not a step's result to change: `--at {before}` goes back to where it waited, and the new run hears what its inbox holds, that signal among it if it is still there"
        )
    })
}

/// The type a step hands in, found from its path in the run
/// (`main/decide/recommend[1]` is a step named `recommend`).
fn type_of(file: &File, path: &str) -> Option<Type> {
    let last = path.rsplit('/').next()?;
    let name = last.split('[').next()?;
    let mut found: Vec<Type> = vec![];
    fn walk(list: &[Step], name: &str, out: &mut Vec<Type>) {
        for s in list {
            match s {
                Step::Task(t) if t.name == name => out.push(t.out_type.clone()),
                Step::Call(c) if c.out_name == name => out.push(c.out_type.clone()),
                Step::Workflow(w) => walk(&w.body.steps, name, out),
                other => {
                    for b in other.blocks() {
                        walk(b, name, out);
                    }
                }
            }
        }
    }
    for w in &file.workflows {
        walk(&w.body.steps, name, &mut found);
    }
    found.dedup();
    match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}
