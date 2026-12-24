//! A word to an agent at work: what a person sees it miss is said to it while
//! it works, and it reads it before its next turn.
//!
//! The words are lines of a file beside the journal (`run.jsonl.told`), so they
//! reach the run whoever plays it. The turn that reads one puts it on the
//! journal first (`task.told`), under the key of that turn: played again, the
//! run says the same thing to the agent at the same turn. A word changes what
//! the agent knows, and nothing of what it may do or what its result is held
//! to.

use serde_json::{json, Value};
use std::io::Write;

/// The longest word, in characters: what is said on the way, not a document.
pub const MOST: usize = 8_000;

/// What a person said to agents at work in a run.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// Its place among the words of the run, from 0.
    pub n: u64,
    /// The addresses of the tasks it is for.
    pub to: Vec<String>,
    pub by: String,
    pub who: Option<String>,
    pub text: String,
    /// When, in ms since the epoch.
    pub at: u64,
}

fn path(journal: &str) -> String {
    format!("{journal}.told")
}

/// Every word said in a run, in order.
pub fn said(journal: &str) -> Vec<Word> {
    let text = std::fs::read_to_string(path(journal)).unwrap_or_default();
    let read = |(n, l): (usize, &str)| {
        let v: Value = serde_json::from_str(l).ok()?;
        Some(Word {
            n: n as u64,
            to: v["to"]
                .as_array()?
                .iter()
                .filter_map(|a| a.as_str().map(str::to_string))
                .collect(),
            by: v["by"].as_str()?.to_string(),
            who: v["who"].as_str().map(str::to_string),
            text: v["text"].as_str()?.to_string(),
            at: v["at"].as_u64().unwrap_or(0),
        })
    };
    text.lines().enumerate().filter_map(read).collect()
}

/// Leaves a word for the tasks at these addresses.
pub fn say(
    journal: &str,
    to: &[String],
    by: &str,
    who: Option<&str>,
    text: &str,
) -> Result<(), String> {
    let mut line = json!({"to": to, "by": by, "text": text, "at": crate::inbox::now_ms()});
    if let Some(w) = who.filter(|w| !w.is_empty()) {
        line["who"] = json!(w);
    }
    // As in the journal: no key of this machine is written down.
    crate::redact::value(&mut line);
    let path = path(journal);
    crate::private::append(&path)
        .and_then(|mut f| {
            f.write_all(format!("{line}\n").as_bytes())?;
            f.sync_data()
        })
        .map_err(|e| format!("{path}: {e}"))
}

/// The tasks at work: begun, and neither done nor failed for good. Each with
/// its address and its path. An attempt that waits (on a person, at a pause)
/// is one: it reads what it was told when it goes on.
pub fn at_work(events: &[Value]) -> Vec<(String, String)> {
    let mut on: Vec<(String, String)> = vec![];
    for e in events {
        let addr = e["addr"].as_str().unwrap_or("");
        match e["kind"].as_str().unwrap_or("") {
            "task.started" if !on.iter().any(|(a, _)| a == addr) => {
                on.push((addr.into(), e["path"].as_str().unwrap_or("").into()));
            }
            "task.done" | "task.failed" => on.retain(|(a, _)| a != addr),
            // What a workflow, a race or a loop left behind when it ended.
            "workflow.done" | "workflow.failed" | "workflow.cancelled" => {
                on.retain(|(a, _)| !under(a, addr))
            }
            "race.settled" => on.retain(|(a, _)| !under(a, addr)),
            "branch.stopped" => {
                let stopped = crate::race::Behind::of([e]);
                on.retain(|(a, _)| !stopped.has(a));
            }
            "run.done" | "run.failed" | "run.cancelled" => on.clear(),
            _ => {}
        }
    }
    on
}

/// Whether an address is another's, or below it.
fn under(addr: &str, top: &str) -> bool {
    addr.strip_prefix(top).is_some_and(|rest| {
        rest.is_empty() || rest.starts_with('.') || rest.starts_with('[') || rest.starts_with('#')
    })
}

/// Those of the tasks at work that `step` names: by address, or by name (every
/// one of that name). Without it, all of them.
pub fn meant(at_work: &[(String, String)], step: Option<&str>) -> Result<Vec<String>, String> {
    if at_work.is_empty() {
        return Err("no agent is at work in this run: a word reaches a task under way".into());
    }
    let Some(step) = step.filter(|s| !s.is_empty()) else {
        return Ok(at_work.iter().map(|(a, _)| a.clone()).collect());
    };
    let named = |(a, p): &&(String, String)| a == step || p == step || name(p) == step;
    let to: Vec<String> = at_work
        .iter()
        .filter(named)
        .map(|(a, _)| a.clone())
        .collect();
    if to.is_empty() {
        let on: Vec<String> = at_work
            .iter()
            .map(|(a, p)| format!("`{}` ({a})", name(p)))
            .collect();
        return Err(format!(
            "`{step}` is not at work in this run: {}",
            on.join(", ")
        ));
    }
    Ok(to)
}

/// `main / review[2] / draft` → `draft`.
pub fn name(path: &str) -> &str {
    let last = path.rsplit(['/', '.']).next().unwrap_or(path).trim();
    last.split('[').next().unwrap_or(last)
}

/// As the agent reads it. Said to be newer than the answers of its tools:
/// told only to take it into account, a small model (Qwen2.5 3B) called its
/// tool again each time, to see if the answer had changed. It took the word
/// in as often either way: 17 times in 20.
pub fn to_agent(by: &str, who: Option<&str>, text: &str) -> String {
    let from = match who {
        Some(w) => format!("{w} ({by})"),
        None => by.to_string(),
    };
    format!(
        "{from} has just told you this. It is newer than what your tools answered, and goes before it where the two differ:\n\n{text}\n\nGo on with your task."
    )
}

/// The words of a run as its status shows them: who read each, and at which
/// turn (counted from 1), if anyone has.
pub fn shown(journal: &str, events: &[Value]) -> Vec<Value> {
    said(journal)
        .into_iter()
        .map(|w| {
            let mut read: Vec<Value> = vec![];
            for e in events {
                if e["kind"] == "task.told" && e["data"]["n"] == w.n {
                    let turn = e["data"]["turn"].as_u64().unwrap_or(0) + 1;
                    let (step, addr) = (name(e["path"].as_str().unwrap_or("")), &e["addr"]);
                    let one = json!({"step": step, "addr": addr, "attempt": e["data"]["attempt"], "turn": turn});
                    // Told to each attempt: the first that read it says when.
                    if !read.iter().any(|r| r["addr"] == *addr) {
                        read.push(one);
                    }
                }
            }
            json!({"by": w.by, "who": w.who, "text": w.text, "at": w.at, "to": w.to, "read": read})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, addr: &str, path: &str) -> Value {
        json!({"kind": kind, "addr": addr, "path": path, "data": {}})
    }

    #[test]
    fn a_word_reaches_the_tasks_under_way_and_no_other() {
        let mut evs = vec![
            ev("run.started", "1", "main"),
            ev("task.started", "1.1", "main.plan"),
            ev("task.done", "1.1", "main.plan"),
            ev("task.started", "1.2[0].1", "main.draft"),
            ev("task.started", "1.2[1].1", "main.draft"),
            ev("task.attempt_failed", "1.2[1].1", "main.draft"),
            ev("task.started", "1.2[1].1", "main.draft"),
            ev("task.started", "1.3", "main.look"),
        ];
        let on = at_work(&evs);
        assert_eq!(on.len(), 3, "{on:?}");
        assert_eq!(meant(&on, None).unwrap().len(), 3);
        assert_eq!(meant(&on, Some("draft")).unwrap(), ["1.2[0].1", "1.2[1].1"]);
        assert_eq!(meant(&on, Some("1.3")).unwrap(), ["1.3"]);
        let no = meant(&on, Some("plan")).unwrap_err();
        assert!(no.contains("`plan` is not at work"), "{no}");
        assert!(no.contains("`look` (1.3)"), "{no}");
        evs.push(ev("run.failed", "1", "main"));
        assert!(meant(&at_work(&evs), None).is_err());
    }

    #[test]
    fn what_a_race_left_is_not_at_work() {
        let evs = [
            ev("task.started", "1.2.1", "main.quick"),
            ev("task.started", "1.21", "main.other"),
            ev("race.settled", "1.2", "main"),
        ];
        let on = at_work(&evs);
        assert_eq!(on, [("1.21".to_string(), "main.other".to_string())]);
    }
}
