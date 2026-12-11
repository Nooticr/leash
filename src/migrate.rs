//! Carrying a run over to a program that changed while it was waiting. The
//! rule is the one a person would apply: what has already been played must
//! still be in the program, at the same place, written the same way and fed
//! the same way. Everything not played yet is free to change.

use crate::ast::*;
use crate::journal::{key_of, Journal};
use crate::Program;
use serde_json::json;
use std::collections::HashMap;

/// A type spelled out down to its fields, so that changing a field of a type
/// counts as changing every step that produces it.
fn spelled(t: &Type, file: &File) -> String {
    match t {
        Type::List(inner) => format!("List<{}>", spelled(inner, file)),
        Type::Named(n) => match file.type_decl(n) {
            Some(d) => {
                let fields: Vec<String> = d
                    .fields
                    .iter()
                    .map(|(f, ty)| format!("{f}:{}", spelled(ty, file)))
                    .collect();
                format!("{n}{{{}}}", fields.join(","))
            }
            None => n.clone(),
        },
        other => crate::expr::type_name(other),
    }
}

/// Folds the full shape of each step's output into its fingerprint. Done once
/// the whole program is known, since a type may be declared in another file.
pub fn seal(file: &mut File) {
    fn steps(list: &mut [Step], types: &File) {
        for s in list {
            match s {
                Step::Task(t) => {
                    t.def = key_of(&[&t.def.to_string(), &spelled(&t.out_type, types)])
                }
                Step::Ask(a) => a.def = key_of(&[&a.def.to_string(), &spelled(&a.out_type, types)]),
                Step::Workflow(w) => {
                    w.def = key_of(&[&w.def.to_string(), &spelled(&w.out_type, types)]);
                    steps(&mut w.body.steps, types);
                }
                Step::For(f) => steps(&mut f.steps, types),
                Step::Repeat(r) => steps(&mut r.steps, types),
                Step::If(i) => {
                    steps(&mut i.then, types);
                    steps(&mut i.els, types);
                }
                _ => {}
            }
        }
    }
    let types = file.clone();
    for w in &mut file.workflows {
        // A workflow's fingerprint also covers the types of what flows in.
        let ins: Vec<String> = w.params.iter().map(|p| spelled(&p.ty, &types)).collect();
        w.def = key_of(&[
            &w.def.to_string(),
            &spelled(&w.out_type, &types),
            &ins.join(","),
        ]);
        steps(&mut w.body.steps, &types);
    }
}

/// Everything of a workflow that a journal can point at, by its place, loops
/// left open: `1.2.1[].2` for a step, `1.2[]#3` for the third block there.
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
            Step::Workflow(w) => {
                let a = format!("{addr}.{}{idx}", w.num);
                out.insert(a.clone(), (w.name.clone(), w.def));
                places(file, &w.body.steps, &a, "", out);
            }
            Step::Run(r) => {
                if let Some(target) = file.workflow(&r.target) {
                    let a = format!("{addr}.{}{idx}", r.num);
                    out.insert(a.clone(), (target.name.clone(), target.def));
                    places(file, &target.body.steps, &a, "", out);
                }
            }
            Step::For(f) => {
                out.insert(
                    format!("{addr}{idx}#{}", f.seq),
                    (format!("for {}", f.var), f.def),
                );
                places(file, &f.steps, addr, &format!("{idx}[]"), out);
            }
            Step::Repeat(r) => {
                out.insert(
                    format!("{addr}{idx}#{}", r.seq),
                    (format!("repeat until {}", r.src), r.def),
                );
                places(file, &r.steps, addr, &format!("{idx}[]"), out);
            }
            Step::If(i) => {
                out.insert(
                    format!("{addr}{idx}#{}", i.seq),
                    (format!("if {}", i.src), i.def),
                );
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

    let mut problems: Vec<String> = vec![];
    let mut kept = 0;
    for ev in &j.events {
        let addr = ev["addr"].as_str().unwrap_or("");
        let path = ev["path"].as_str().unwrap_or("");
        let d = &ev["data"];
        // What each kind of record points at: a step, or a block by number.
        let place = match ev["kind"].as_str() {
            Some("task.done" | "ask.done") => open_loops(addr),
            // The run's own workflow is still open: it is the one changing.
            Some("workflow.done") if addr != "1" => open_loops(addr),
            Some("loop.expanded" | "branch.taken" | "repeat.round") => {
                format!("{}#{}", open_loops(addr), d["seq"].as_u64().unwrap_or(0))
            }
            _ => continue,
        };
        let what = if place.contains('#') {
            "decided"
        } else {
            "played"
        };
        let Some(was) = d["def"].as_u64() else {
            problems.push(format!("`{path}` was recorded by an older Aether that kept no fingerprint: this run cannot be carried over"));
            continue;
        };
        let problem = match now.get(&place) {
            None => Some(format!(
                "`{path}` ({addr}) was {what}, and is no longer at that place in the program"
            )),
            Some((label, def)) if *def as u64 != was => Some(format!(
                "`{label}` ({addr}) was {what}, and has been rewritten since"
            )),
            Some(_) => None,
        };
        match problem {
            Some(p) if !problems.contains(&p) => problems.push(p),
            Some(_) => {}
            None if !place.contains('#') => kept += 1,
            None => {}
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    // Numbered, so going to a version the run has been on before is a new
    // move and not one already made.
    let moves = j
        .events
        .iter()
        .filter(|e| e["kind"] == "run.migrated")
        .count() as u32;
    j.plan = program.plan.clone();
    j.emit(
        "1",
        &name,
        "run.migrated",
        moves,
        json!({"from": old, "to": program.plan}),
    );
    Ok(format!(
        "carried over: {kept} step(s) already played are kept as they are; the rest will be played as the program now says"
    ))
}
