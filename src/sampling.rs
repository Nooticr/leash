//! Sampled judging: `ensure judge by expert "..." sample 10%`.
//!
//! A judge costs a model turn. Once a step has a record that can be trusted,
//! judging all of its runs is paying to hear yes again; so only a share of
//! them are judged, and the first no puts every run back under a judge for a
//! while. What it needs is state across runs, kept where Leash keeps what
//! the runs of a program share: the team's board, under names that begin
//! with `$` (no program can declare or post one), one set a judged step.
//!
//!   streak  judged runs in a row that passed
//!   window  runs that are judged in full, after a no, still to come
//!   since   runs not judged since the last that was (for `every N`)
//!
//! A run's decision is made once, written on the journal (`judge.sampled`),
//! and read back when the step is played again: a resumed or replayed run
//! never decides afresh. A share of runs is told by the run's own id and the
//! step, not by chance: the same run, asked again with no journal, answers
//! the same, and a test can say which runs are judged.

use crate::ast::{Sample, SampleShare};
use crate::board::Board;
use serde_json::{json, Value};

/// What the board holds of one judged step.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub streak: i64,
    pub window: i64,
    pub since: i64,
}

/// The name a step's figures begin with: its task, as written (a changed
/// task has no record), and the check.
pub fn id(task: &str, def: u32, ensure: &str) -> String {
    format!(
        "$judge:{task}:{def:08x}:{:08x}",
        crate::journal::key_of(&[ensure])
    )
}

pub fn read(board: &dyn Board, id: &str) -> Record {
    let all = board.read().unwrap_or_default();
    let get = |f: &str| {
        all.get(&format!("{id}:{f}"))
            .and_then(Value::as_i64)
            .unwrap_or(0)
    };
    Record {
        streak: get("streak"),
        window: get("window"),
        since: get("since"),
    }
}

/// Judge this run, or not, and why.
pub fn decide(s: &Sample, rec: &Record, run: &str, step: &str) -> (bool, String) {
    if rec.window > 0 {
        return (
            true,
            format!("judged in full after a refusal: {} run(s) left", rec.window),
        );
    }
    if rec.streak < s.after as i64 {
        return (
            true,
            format!(
                "no record yet: {} of {} judged runs passed in a row",
                rec.streak, s.after
            ),
        );
    }
    match s.share {
        SampleShare::Percent(p) => {
            let at = crate::journal::key_of(&[run, step]) % 100;
            if at < p {
                (true, format!("sampled: this run falls in the {p}% judged"))
            } else {
                (false, format!("trusted: {} judged runs in a row passed, and this run is not in the {p}% judged", rec.streak))
            }
        }
        SampleShare::Every(n) => {
            if rec.since + 1 >= n as i64 {
                (
                    true,
                    format!("sampled: one run in {n} is judged, and it is this one"),
                )
            } else {
                (false, format!("trusted: {} judged runs in a row passed, and {} of {n} runs since the last judged", rec.streak, rec.since + 1))
            }
        }
    }
}

fn put(board: &dyn Board, key: &str, id: &str, field: &str, add: bool, v: i64) {
    let _ = board.post(
        &format!("{key}|{field}"),
        &format!("{id}:{field}"),
        add,
        &Value::from(v),
        &Value::from(0),
    );
}

/// Written as the decision is made. `key` names this decision (the run, the
/// step, the attempt): a step played again moves nothing twice.
///
/// A window is made of runs: it is used once by a run, at its first attempt,
/// not again by the attempts that follow a refusal.
pub fn decided(board: &dyn Board, key: &str, id: &str, rec: &Record, judged: bool, first: bool) {
    if !judged {
        put(board, key, id, "since", true, 1);
    } else {
        put(board, key, id, "since", false, 0);
        if rec.window > 0 && first {
            put(board, key, id, "window", true, -1);
        }
    }
}

/// Written when a judged run has its verdict: a yes adds to the record, a
/// refusal (or no answer) ends it and puts the next runs back under a judge.
pub fn judged(board: &dyn Board, key: &str, id: &str, s: &Sample, passed: bool) {
    if passed {
        put(board, key, id, "streak", true, 1);
    } else {
        put(board, key, id, "streak", false, 0);
        put(board, key, id, "window", false, s.window as i64);
    }
}

/// A test says that a step has its record already.
pub fn trust(board: &dyn Board, id: &str, streak: i64, since: i64) {
    put(board, "given", id, "streak", false, streak);
    put(board, "given", id, "since", false, since);
}

pub fn event(ensure: &str, s: &Sample, rec: &Record, judged: bool, why: &str) -> Value {
    json!({
        "ensure": ensure, "decision": if judged { "judged" } else { "skipped" }, "why": why,
        "share": s.spelled(), "streak": rec.streak, "window": rec.window, "since": rec.since,
    })
}
