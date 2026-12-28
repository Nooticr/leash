//! `record: result`, on an agent: what it was asked, what it said and what
//! its tools answered are not written in the run's journal. What it hands in
//! is, with how many turns it took, what they cost and which tools it called.
//!
//! A run that stops in the middle of such a task has nothing to take it up
//! from: the attempt begins again. So the agent has no tool that acts
//! (`flow.rs`): it would not know that it had.

use crate::ast::File;
use serde_json::{json, Value};

/// Whether a tool changes something outside the program, or may: one nothing
/// is said of is taken to.
pub fn acts(f: &File, full: &str) -> bool {
    if let Some(name) = full.strip_prefix("leash.") {
        return name == "write_file";
    }
    match (f.contract(full), f.short_contract(full)) {
        (Some(c), _) => crate::taint::acts(c),
        (None, Some((acts, _))) => acts,
        // A workflow, a tool made in the run, or a set that says nothing.
        (None, None) => !full.starts_with("skill."),
    }
}

/// An event of the agent's work, without its words.
pub fn stripped(kind: &str, mut data: Value) -> Value {
    let (empty, gone): (&[&str], &[&str]) = match kind {
        "task.started" => (&["goal", "system"], &["fixed"]),
        "agent.turn" => (&["text"], &["reply", "sent"]),
        "tool.called" => (&[], &["args"]),
        "tool.returned" => (&["result"], &["whole", "answer", "form"]),
        "turn.dropped" => (&["so_far"], &[]),
        "data.masked" => (&[], &["values"]),
        "gate.blocked" | "once.found" => (&[], &["args"]),
        // Why a call was not made quotes what was sent.
        "tool.denied" => (&[], &["args", "placeholders", "contract"]),
        "tool.broken" => (&["reason"], &[]),
        "workflow.started" => (&[], &["given"]),
        "workflow.done" => (&[], &["gave"]),
        _ => return data,
    };
    if let Some(m) = data.as_object_mut() {
        for k in empty {
            if m.contains_key(*k) {
                m.insert(k.to_string(), json!(""));
            }
        }
        for k in gone {
            m.remove(*k);
        }
        m.insert("unrecorded".into(), json!(true));
    }
    data
}
