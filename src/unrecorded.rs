//! `record: result`, on an agent: what it was asked, what it said and what
//! its tools answered are not written in the run's journal. What it hands in
//! is, with how many turns it took, what they cost and which tools it called.
//!
//! A run that stops in the middle of such a task has nothing to take it up
//! from: the attempt begins again. So the agent has no tool that acts
//! (`flow.rs`): it would not know that it had.

use crate::ast::{File, Step};
use serde_json::{json, Value};

/// Notes the tools whose call has an `undo` beside it, the one below it, or
/// one written ahead of it: what has to be put right was done.
pub fn what_is_undone(file: &mut File) {
    fn walk(steps: &[Step], out: &mut Vec<String>) {
        for (i, s) in steps.iter().enumerate() {
            if matches!(s, Step::Undo(_)) {
                let of = |s: Option<&Step>| match s {
                    Some(Step::Call(c)) => Some(c.tool.clone()),
                    _ => None,
                };
                let above = i.checked_sub(1).and_then(|i| steps.get(i));
                out.extend(of(above).or_else(|| of(steps.get(i + 1))));
            }
            s.blocks().into_iter().for_each(|b| walk(b, out));
        }
    }
    let mut found = vec![];
    for w in &file.workflows {
        walk(&w.body.steps, &mut found);
    }
    for full in found {
        let short = full.rsplit('.').next().unwrap_or(&full).to_string();
        let its = |e: &mut crate::ast::Endpoint| {
            let all = e.apis.iter_mut().chain(&mut e.contracts);
            all.filter(|t| t.name == short)
                .for_each(|t| t.undone = true);
        };
        file.tools.iter_mut().for_each(its);
    }
}

/// Whether a call of this tool is let finish when what it is part of is given
/// up, and spoken of when nobody knows how it ended: every one, but those of
/// a tool that only reads.
pub fn let_finish(f: &File, full: &str) -> bool {
    f.contract(full)
        .is_none_or(|c| crate::taint::acts(c) || c.undone && !c.reads)
}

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
        crate::changing::KIND => (&["path", "answer"], &[]),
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
