//! `require priority >= 1 else "..."`, in a workflow: what its inputs must
//! meet, beyond their types, for a run to begin. It is looked at before
//! anything is written, wherever the run would begin from, and what is said of
//! inputs that do not meet it is the program's own words.

use crate::ast::{File, Workflow};
use serde_json::{Map, Value};

/// The inputs of a run, with the values those that were not given start with.
pub fn filled(file: &File, wf: &Workflow, given: &Value) -> Result<Map<String, Value>, String> {
    let mut scope = given.as_object().cloned().unwrap_or_default();
    for p in &wf.params {
        if !scope.contains_key(&p.name) {
            if let Some(d) = &p.default {
                let v = crate::testing::eval_in(file, d, &Value::Object(scope.clone()))?;
                scope.insert(p.name.clone(), v);
            }
        }
    }
    Ok(scope)
}

/// The words of the first `require` these inputs do not meet. `today` is the
/// day it is where the run begins.
pub fn unmet(
    file: &File,
    wf: &Workflow,
    mut inputs: Map<String, Value>,
    today: Option<String>,
) -> Option<String> {
    if wf.body.requires.is_empty() {
        return None;
    }
    if let Some(day) = today {
        inputs.entry("today").or_insert(Value::String(day));
    }
    let inputs = Value::Object(inputs);
    for r in &wf.body.requires {
        match crate::testing::eval_in(file, &r.on, &inputs) {
            Ok(Value::Bool(true)) => {}
            Ok(_) => {
                return Some(match crate::testing::eval_in(file, &r.says, &inputs) {
                    Ok(Value::String(words)) => words,
                    _ => format!("`require {}` does not hold", r.src),
                })
            }
            Err(m) => return Some(format!("`require {}` cannot be worked out: {m}", r.src)),
        }
    }
    None
}

/// The same, for a run that would begin at `at` with these inputs.
pub fn refuses(file: &File, wf: &Workflow, given: &Value, at: u64) -> Option<String> {
    if wf.body.requires.is_empty() {
        return None;
    }
    let zone = crate::zone::of_run(file, &Value::Null);
    let today = crate::zone::day_at(at as i64, zone.as_deref());
    match filled(file, wf, given) {
        Ok(full) => unmet(file, wf, full, today),
        Err(m) => Some(m),
    }
}
