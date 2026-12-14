//! Carrying a run over to a program that changed while it was waiting. The
//! rule is the one a person would apply: what has already been played or
//! decided must still be in the program, at the same place, written the same
//! way, fed the same way and framed the same way. Everything not reached yet
//! is free to change.

use crate::ast::*;
use crate::journal::{key_of, Journal};
use crate::Program;
use serde_json::json;
use std::collections::HashMap;

/// A type spelled out down to its fields, so that changing a field of a type
/// counts as changing every step that produces it.
fn spelled(t: &Type, file: &File) -> String {
    spelled_in(t, file, &mut vec![])
}

/// `inside` are the types being spelled out around this one: a type that
/// holds itself is named there, not spelled again.
fn spelled_in(t: &Type, file: &File, inside: &mut Vec<String>) -> String {
    if let Type::Named(n) = t {
        if inside.contains(n) {
            return n.clone();
        }
        inside.push(n.clone());
        let out = spelled_named(t, file, inside);
        inside.pop();
        return out;
    }
    spelled_named(t, file, inside)
}

fn spelled_named(t: &Type, file: &File, inside: &mut Vec<String>) -> String {
    match t {
        Type::List(inner) => format!("List<{}>", spelled_in(inner, file, inside)),
        Type::Optional(inner) => format!("{}?", spelled_in(inner, file, inside)),
        Type::Named(n) => match file.type_decl(n) {
            Some(d) if !d.choices.is_empty() => format!("{n}={:?}", d.choices),
            Some(d) if !d.variants.is_empty() => {
                let shapes: Vec<String> = d
                    .variants
                    .iter()
                    .map(|v| {
                        let fields: Vec<String> = v
                            .fields
                            .iter()
                            .map(|(f, ty)| format!("{f}:{}", spelled_in(ty, file, inside)))
                            .collect();
                        format!("{}({})", v.tag(), fields.join(","))
                    })
                    .collect();
                format!("{n}[{}]", shapes.join("|"))
            }
            Some(d) => {
                let fields: Vec<String> = d
                    .fields
                    .iter()
                    .map(|(f, ty)| format!("{f}:{}", spelled_in(ty, file, inside)))
                    .collect();
                format!("{n}{{{}}}", fields.join(","))
            }
            None => n.clone(),
        },
        Type::Tuple(parts) => format!(
            "({})",
            parts
                .iter()
                .map(|p| spelled_in(p, file, inside))
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => crate::expr::type_name(other),
    }
}

/// Everything declared outside workflows, as one number: the agents and what
/// they are told, the tools and where they live, the handlers, the roles, the
/// context, the types and the imported texts. A run starts with these, and is
/// carried over only to a program that still has them as they were.
fn declarations(file: &File) -> u32 {
    let mut all = String::new();
    for a in &file.agents {
        all.push_str(&format!(
            "agent {} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?}{}\n",
            a.name,
            a.provider,
            a.model,
            a.url,
            a.key,
            a.system,
            a.thinking,
            a.tool_calls,
            a.max_tokens,
            a.max_turns,
            // Only when there is one: a program with no price reads as it
            // did before prices existed.
            a.price
                .as_ref()
                .map(|p| format!(" price {p:?}"))
                .unwrap_or_default()
                + &a.cached_price
                    .map(|c| format!(" cached {c}"))
                    .unwrap_or_default(),
        ));
        // What the agent says it can hold and cannot do, when it says.
        if a.context.is_some() || a.no_tools {
            all.push_str(&format!(" limits {:?} {}\n", a.context, a.no_tools));
        }
        // What an agent is given, what its text reads, where its address is
        // kept and what it does on a failure: only when there is any, so a
        // program written before agents took inputs reads as it did.
        if !a.params.is_empty()
            || a.system_parts.is_some()
            || !a.given.is_empty()
            || a.url_var.is_some()
            || a.on_fail.is_some()
        {
            let inputs: Vec<String> = a
                .params
                .iter()
                .map(|p| format!("{}:{} {:?}", p.name, spelled(&p.ty, file), p.default))
                .collect();
            all.push_str(&format!(
                " takes [{}] system {:?} given {:?} at {:?} on fail {:?}\n",
                inputs.join(","),
                a.system_parts,
                a.given,
                a.url_var,
                a.on_fail.as_ref().map(|(acts, _)| acts),
            ));
        }
    }
    for (kind, sets) in [("tools", &file.tools), ("handlers", &file.handler_sets)] {
        for e in sets {
            // The name of the variable an address is kept in, like a key's:
            // where it points on this machine is not the program's.
            if let Some(var) = &e.url_var {
                all.push_str(&format!("{kind} {} at {var}\n", e.name));
            }
            all.push_str(&format!(
                "{kind} {} {:?} {:?} {:?}{}\n",
                e.name,
                e.url,
                e.key,
                e.names,
                // Only when there is one, as for a price.
                e.timeout
                    .as_ref()
                    .map(|t| format!(" timeout {t}"))
                    .unwrap_or_default()
                    + &if e.apis.is_empty() {
                        String::new()
                    } else {
                        // Spelled as it was before a tool could say what it
                        // answers, so a run begun then is still carried over.
                        let tools: Vec<String> = e
                            .apis
                            .iter()
                            .map(|t| {
                                format!(
                                    "ApiTool {{ name: {:?}, method: {:?}, path: {:?}, describe: {:?}, inputs: {:?}, line: {:?} }}{}{}",
                                    t.name,
                                    t.method,
                                    t.path,
                                    t.describe,
                                    t.inputs,
                                    t.line,
                                    t.output
                                        .as_ref()
                                        .map(|o| format!(" -> {}", spelled(o, file)))
                                        .unwrap_or_default(),
                                    match (t.once, t.has_input && t.inputs.is_empty()) {
                                        (true, true) => " once input{}",
                                        (true, false) => " once",
                                        (false, true) => " input{}",
                                        (false, false) => "",
                                    }
                                )
                            })
                            .collect();
                        format!(" api {:?} [{}]", e.header, tools.join(", "))
                    }
                    + &if e.contracts.is_empty() {
                        String::new()
                    } else {
                        format!(" contracts {:?}", e.contracts)
                    }
            ));
        }
    }
    for sig in &file.signals {
        all.push_str(&format!("signal {} {}\n", sig.name, spelled(&sig.ty, file)));
    }
    if let Some(team) = &file.team {
        all.push_str(&format!("team {:?}\n", team.goal));
        for m in &team.metrics {
            all.push_str(&format!(
                "metric {} {} {}\n",
                m.name,
                spelled(&m.ty, file),
                m.start
            ));
        }
        for (_, src, _) in &team.targets {
            all.push_str(&format!("target {src}\n"));
        }
    }
    for rule in &file.policy {
        all.push_str(&format!("policy {rule:?}\n"));
    }
    for h in &file.policy_gates {
        if let Hook::Gate(pattern, _, src) = h {
            all.push_str(&format!("policy gate {pattern} {src}\n"));
        }
    }
    for r in &file.rules {
        let params: Vec<String> = r
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, spelled(&p.ty, file)))
            .collect();
        all.push_str(&format!(
            "rule {}({}) = {}\n",
            r.name,
            params.join(", "),
            r.src
        ));
    }
    // What an `fn` gives is part of every step that asks it.
    for d in &file.fns {
        let params: Vec<String> = d
            .params
            .iter()
            .map(|p| format!("{}: {} = {:?}", p.name, spelled(&p.ty, file), p.default))
            .collect();
        all.push_str(&format!(
            "fn {}({}) -> {} {:?}\n",
            d.name,
            params.join(", "),
            spelled(&d.out, file),
            d.body
        ));
    }
    let (mut roles, mut context) = (file.roles.clone(), file.context.clone());
    roles.sort();
    context.sort();
    all.push_str(&format!("roles {roles:?} context {context:?}\n"));
    for t in &file.types {
        all.push_str(&format!(
            "type {}\n",
            spelled(&Type::Named(t.name.clone()), file)
        ));
    }
    for t in &file.texts {
        all.push_str(&format!("text {} {:?}\n", t.name, t.content));
    }
    key_of(&[&all])
}

/// Folds what is only known once the whole program is read into the
/// fingerprints: the full shape of each output, and the declarations.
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
                Step::Parallel(list, _) | Step::Seq(list) => steps(list, types),
                Step::Repeat(r) => steps(&mut r.steps, types),
                Step::Follow(f) => steps(&mut f.steps, types),
                Step::If(i) => {
                    steps(&mut i.then, types);
                    steps(&mut i.els, types);
                }
                _ => {}
            }
        }
    }
    let types = file.clone();
    file.decl = declarations(&types);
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

type Places = HashMap<String, (String, u32)>;

/// Everything of a workflow that a journal can point at, by its place, loops
/// left open: `1.2.1[].2` for a step, `1.2[]#3` for the third block there,
/// `1.2@frame` for a workflow's settings.
fn places(file: &File, steps: &[Step], addr: &str, idx: &str, out: &mut Places) {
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
            Step::Emit(e) => {
                out.insert(
                    format!("{addr}.{}{idx}", e.num),
                    (format!("emit {}", e.signal), e.def),
                );
            }
            Step::Post(po) => {
                out.insert(
                    format!("{addr}.{}{idx}", po.num),
                    (format!("post {}", po.metric), po.def),
                );
            }
            Step::Call(c) => {
                out.insert(
                    format!("{addr}.{}{idx}", c.num),
                    (
                        format!("call {}", c.tool),
                        key_of(&[&c.def.to_string(), &spelled(&c.out_type, file)]),
                    ),
                );
            }
            Step::Say(say) => {
                out.insert(
                    format!("{addr}.{}{idx}", say.num),
                    ("say".to_string(), say.def),
                );
            }
            Step::Wait(w) => {
                out.insert(
                    format!("{addr}.{}{idx}", w.num),
                    (format!("wait {}", w.time), w.def),
                );
            }
            Step::WaitSignal(w) => {
                out.insert(
                    format!("{addr}.{}{idx}", w.num),
                    (format!("wait for signal {}", w.signal), w.def),
                );
            }
            Step::Follow(f) => {
                out.insert(
                    format!("{addr}.{}{idx}", f.num),
                    (format!("follow until {}", f.until_src), f.def),
                );
                places(file, &f.look, addr, &format!("{idx}[]"), out);
                places(file, &f.steps, addr, &format!("{idx}[]"), out);
            }
            Step::Watch(w) => {
                out.insert(
                    format!("{addr}.{}{idx}", w.num),
                    (format!("watch {}", w.signal), w.def),
                );
                places(file, &w.look, addr, idx, out);
            }
            Step::Workflow(w) => {
                let a = format!("{addr}.{}{idx}", w.num);
                out.insert(
                    format!("{a}@frame"),
                    (format!("the settings of `{}`", w.name), w.frame),
                );
                out.insert(a.clone(), (w.name.clone(), w.def));
                places(file, &w.body.steps, &a, "", out);
            }
            // A spawned run is a run of its own: its steps are not this one's.
            Step::Run(r) if r.background => {}
            Step::Run(r) => {
                if let Some(target) = file.workflow(&r.target) {
                    let a = format!("{addr}.{}{idx}", r.num);
                    out.insert(
                        format!("{a}@frame"),
                        (format!("the settings of `{}`", target.name), target.frame),
                    );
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
                let label = format!("if {}", i.src);
                out.insert(
                    format!("{addr}{idx}#{}then", i.seq),
                    (label.clone(), i.def_then),
                );
                out.insert(format!("{addr}{idx}#{}else", i.seq), (label, i.def_else));
                places(file, &i.then, addr, idx, out);
                places(file, &i.els, addr, idx, out);
            }
            Step::Parallel(list, _) | Step::Seq(list) => places(file, list, addr, idx, out),
            Step::Ensure(en, _, seq, def) => {
                out.insert(
                    format!("{addr}{idx}#{seq}"),
                    (format!("ensure {}", en.src()), *def),
                );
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
    if j.ended().is_some() {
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
    let mut now: Places = HashMap::new();
    now.insert(
        "1@frame".into(),
        (format!("the settings of `{}`", wf.name), wf.frame),
    );
    now.insert(
        "@decl".into(),
        (
            "the declarations (agents, tools, handlers, types, imported texts)".into(),
            program.file.decl,
        ),
    );
    places(&program.file, &wf.body.steps, "1", "", &mut now);

    let mut problems: Vec<String> = vec![];
    let mut kept = 0;
    for ev in &j.events {
        let addr = ev["addr"].as_str().unwrap_or("");
        let path = ev["path"].as_str().unwrap_or("");
        let d = &ev["data"];
        let seq = d["seq"].as_u64().unwrap_or(0);
        let kind = ev["kind"].as_str().unwrap_or("");
        // What each kind of record points at, and where it keeps its fingerprint.
        let (place, field, what) = match kind {
            "run.started" => ("@decl".to_string(), "decl", "in force when the run began"),
            "workflow.started" => (
                format!("{}@frame", open_loops(addr)),
                "frame",
                "in force when it began",
            ),
            "task.done" | "ask.done" => (open_loops(addr), "def", "played"),
            // The run's own workflow is still open: it is the one changing.
            "workflow.done" if addr != "1" => (open_loops(addr), "def", "played"),
            "loop.expanded" | "repeat.round" => {
                (format!("{}#{seq}", open_loops(addr)), "def", "begun")
            }
            "branch.taken" => (
                format!(
                    "{}#{seq}{}",
                    open_loops(addr),
                    d["taken"].as_str().unwrap_or("")
                ),
                "def",
                "decided",
            ),
            // A workflow's own check, passed. A task's checks are part of the task.
            "ensure.passed" if d["seq"].is_u64() => {
                (format!("{}#{seq}", open_loops(addr)), "def", "passed")
            }
            _ => continue,
        };
        let Some(was) = d[field].as_u64() else {
            let p = "this run was recorded by an older Spina that kept no fingerprints: it cannot be carried over".to_string();
            if !problems.contains(&p) {
                problems.push(p);
            }
            continue;
        };
        let problem = match now.get(&place) {
            None => Some(format!(
                "`{path}` ({addr}) was {what}, and is no longer at that place in the program"
            )),
            Some((label, def)) if *def as u64 != was => Some(format!(
                "`{label}` ({addr}) was {what}, and has changed since"
            )),
            Some(_) => None,
        };
        match problem {
            Some(p) if !problems.contains(&p) => problems.push(p),
            Some(_) => {}
            None if matches!(kind, "task.done" | "ask.done") => kept += 1,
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
