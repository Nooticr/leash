//! Carrying a run over to a program that changed while it was waiting. The
//! rule is the one a person would apply: what has already been played must
//! still be in the program, at the same place and written the same way.
//! Everything not played yet is free to change.

use crate::ast::*;
use crate::journal::{key_of, Journal};
use crate::Program;
use serde_json::json;
use std::collections::HashMap;

/// Every task and question of a workflow by its place, loops left open:
/// `1.2.1[].2` -> (name, fingerprint).
fn places(
    file: &File,
    steps: &[Step],
    addr: &str,
    idx: &str,
    out: &mut HashMap<String, (String, u32)>,
) {
    for s in steps {
        match s {
            Step::Task(t) => {
                out.insert(format!("{addr}.{}{idx}", t.num), (t.name.clone(), t.def));
            }
            Step::Ask(a) => {
                out.insert(
                    format!("{addr}.{}{idx}", a.num),
                    (a.out_name.clone(), a.def),
                );
            }
            Step::Workflow(w) => places(
                file,
                &w.body.steps,
                &format!("{addr}.{}{idx}", w.num),
                "",
                out,
            ),
            Step::Run(r) => {
                if let Some(target) = file.workflow(&r.target) {
                    places(
                        file,
                        &target.body.steps,
                        &format!("{addr}.{}{idx}", r.num),
                        "",
                        out,
                    );
                }
            }
            Step::For(f) => places(file, &f.steps, addr, &format!("{idx}[]"), out),
            Step::Repeat(r) => places(file, &r.steps, addr, &format!("{idx}[]"), out),
            Step::If(i) => {
                places(file, &i.then, addr, idx, out);
                places(file, &i.els, addr, idx, out);
            }
            _ => {}
        }
    }
}

/// `1.2.1[3].2` -> `1.2.1[].2`
fn open_loops(addr: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in addr.chars() {
        match c {
            '[' => {
                inside = true;
                out.push('[');
            }
            ']' => {
                inside = false;
                out.push(']');
            }
            _ if inside => {}
            _ => out.push(c),
        }
    }
    out
}

pub fn migrate(program: &Program, journal: &str) -> Result<String, Vec<String>> {
    let mut j = Journal::existing(journal).map_err(|e| vec![e])?;
    let old = j.plan_now();
    if j.events.is_empty() {
        return Err(vec![format!("{journal}: no run in this journal")]);
    }
    if old == program.plan {
        return Ok("this run is already on this version of the program".into());
    }
    if j.events
        .iter()
        .any(|e| e["kind"] == "run.done" || e["kind"] == "run.failed")
    {
        return Err(vec![
            "this run has ended: there is nothing to carry over".into()
        ]);
    }
    let name = j.events[0]["data"]["workflow"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let Some(wf) = program.file.workflow(&name) else {
        return Err(vec![format!(
            "the program no longer has a workflow `{name}`"
        )]);
    };
    let mut now = HashMap::new();
    places(&program.file, &wf.body.steps, "1", "", &mut now);

    let mut problems = vec![];
    let mut kept = 0;
    for ev in &j.events {
        if !matches!(ev["kind"].as_str(), Some("task.done" | "ask.done")) {
            continue;
        }
        let addr = ev["addr"].as_str().unwrap_or("");
        let path = ev["path"].as_str().unwrap_or("");
        let Some(was) = ev["data"]["def"].as_u64() else {
            problems.push(format!("`{path}` was recorded by an older Aether that kept no fingerprint: this run cannot be carried over"));
            continue;
        };
        match now.get(&open_loops(addr)) {
            None => problems.push(format!(
                "`{path}` ({addr}) was played, and is no longer at that place in the program"
            )),
            Some((_, def)) if *def as u64 != was => problems.push(format!(
                "`{path}` ({addr}) was played, and has been rewritten since"
            )),
            Some(_) => kept += 1,
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    j.plan = program.plan.clone();
    j.emit(
        "1",
        &name,
        "run.migrated",
        key_of(&[&program.plan]),
        json!({"from": old, "to": program.plan}),
    );
    Ok(format!(
        "carried over: {kept} step(s) already played are kept as they are; the rest will be played as the program now says"
    ))
}
