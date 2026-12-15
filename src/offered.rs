//! Workflows offered to agents as tools.
//!
//! A task's `tools:` may name a workflow of the program
//! (`tools: [read_products, workflows::design::make_banner]`). Its agent is
//! then offered a tool with the workflow's own name, its `///` words for a
//! description, its inputs for arguments and its result for an answer, and
//! decides during its task whether and when to start it. A call plays the
//! workflow inside the run, as `run` does, under the call's place in the
//! journal, and gives its result back to the agent.
//!
//! The compiler makes one set of tools of them, `workflow`: each is a tool
//! like any other from there on. The policy speaks of it as
//! `workflow.make_banner`, its arguments are held to the workflow's inputs,
//! its answer to its result; it acts unless every step of the workflow, and
//! of what it runs, acts on nothing (worked out here).

use crate::ast::*;
use std::collections::{HashMap, HashSet};

/// The name of the set: `approve tool_call workflow.make_banner by owner`.
pub const SET: &str = "workflow";

/// How many workflows started as tools may be open inside one another. A
/// workflow cannot offer itself, directly or not (the compiler refuses it):
/// this holds a program whose ring the compiler could not see.
pub const DEPTH: usize = 8;

/// The tool's own name: the last part of the workflow's path.
pub fn short(full: &str) -> &str {
    full.rsplit("::").next().unwrap_or(full)
}

fn each_task(steps: &mut [Step], f: &mut dyn FnMut(&mut Task)) {
    for s in steps {
        match s {
            Step::Task(t) => f(t),
            Step::Workflow(w) => each_task(&mut w.body.steps, f),
            _ => {
                for b in s.blocks_mut() {
                    each_task(b, f);
                }
            }
        }
    }
}

fn each_task_ref<'a>(steps: &'a [Step], f: &mut dyn FnMut(&'a Task)) {
    for s in steps {
        match s {
            Step::Task(t) => f(t),
            Step::Workflow(w) => each_task_ref(&w.body.steps, f),
            _ => {
                for b in s.blocks() {
                    each_task_ref(b, f);
                }
            }
        }
    }
}

/// The workflows offered as tools, by tool name: the full path of each.
pub fn offered(file: &File) -> Vec<(String, String)> {
    file.tools
        .iter()
        .find(|e| e.workflows)
        .map(|e| e.remote.clone())
        .unwrap_or_default()
}

/// Settles the workflows that tasks are offered as tools: each name in a
/// `tools:` list that is a workflow of the program (and no tool) becomes the
/// tool's own name, and the set `workflow` holds a contract for each. Read
/// once the whole program is: a second reading finds them settled.
pub fn link(file: &mut File) -> Vec<String> {
    let mut errs = vec![];
    // Tools of the program's own sets, by their own name.
    let tools: HashSet<String> = file
        .tools
        .iter()
        .filter(|e| !e.workflows)
        .flat_map(|e| e.names.clone())
        .collect();
    let workflows: HashSet<String> = file.workflows.iter().map(|w| w.name.clone()).collect();
    let mut map: Vec<(String, String)> = offered(file);
    let mut found: Vec<(String, usize)> = vec![];
    {
        let file_workflow = |name: &str| -> Option<String> {
            if workflows.contains(name) {
                return Some(name.to_string());
            }
            let (_, last) = name.rsplit_once("::")?;
            let longer = format!("{name}::{last}");
            workflows.contains(&longer).then_some(longer)
        };
        let mut settle = |t: &mut Task| {
            for list in [&mut t.tools, &mut t.requires, &mut t.answer_from] {
                for name in list.iter_mut() {
                    if tools.contains(name.as_str()) {
                        continue;
                    }
                    let Some(full) = file_workflow(name) else { continue };
                    found.push((full.clone(), t.line));
                    *name = short(&full).to_string();
                }
            }
        };
        for w in &mut file.workflows {
            each_task(&mut w.body.steps, &mut settle);
        }
    }
    for (full, line) in &found {
        let name = short(full).to_string();
        match map.iter().find(|(n, _)| *n == name) {
            Some((_, other)) if other != full => errs.push(format!(
                "line {line}: two workflows offered as tools are named `{name}` (`{other}` and `{full}`): a tool's name is the whole program's, so rename one of them"
            )),
            Some(_) => {}
            None => {
                if tools.contains(&name) {
                    errs.push(format!(
                        "line {line}: workflow `{full}` is offered as a tool, and a tool of the program is named `{name}` already: rename one of them"
                    ));
                }
                map.push((name, full.clone()));
            }
        }
    }
    // The tests name the workflow by its path, as the program does: the
    // tool is called by its own name.
    let paths: HashMap<String, String> = map
        .iter()
        .map(|(n, full)| (full.clone(), n.clone()))
        .collect();
    let rename = |n: &mut String| {
        if let Some(s) = paths.get(n.as_str()) {
            *n = s.clone();
        } else if let Some(s) = paths.get(&format!("{n}::{}", short(n))) {
            *n = s.clone();
        }
    };
    for t in &mut file.tests {
        for s in &mut t.steps {
            match s {
                TestStep::Task(_, attempts, _) => {
                    for a in attempts {
                        for (name, _) in &mut a.calls {
                            rename(name);
                        }
                    }
                }
                TestStep::Tool(name, _, _) => rename(name),
                _ => {}
            }
        }
    }
    file.tools.retain(|e| !e.workflows);
    if map.is_empty() {
        return errs;
    }
    let mut set = Endpoint {
        name: SET.to_string(),
        workflows: true,
        ..Default::default()
    };
    for (name, full) in &map {
        let Some(wf) = file.workflow(full) else { continue };
        let mut inputs = vec![];
        let mut optional = vec![];
        for p in &wf.params {
            if crate::expr::holds_agent(&p.ty, file) {
                if p.default.is_none() {
                    errs.push(format!(
                        "line {}: workflow `{full}` is offered as a tool, and its input `{}` holds an agent: who works is the program's to say, not a model's. Give it a default, or offer a workflow that takes no agent",
                        wf.line, p.name
                    ));
                }
                continue;
            }
            if p.default.is_some() {
                optional.push(p.name.clone());
            }
            inputs.push((p.name.clone(), p.ty.clone()));
        }
        if wf.from_task {
            errs.push(format!(
                "line {}: task `{full}` is offered as a tool: a task is the unit of work of an agent, not one it starts. Offer a workflow that runs it",
                wf.line
            ));
        }
        let describe = match wf.doc.clone().or_else(|| wf.body.label.clone()) {
            Some(d) => d,
            None => {
                errs.push(format!(
                    "line {}: workflow `{full}` is offered as a tool, and says nothing of what it does: write what it is for in `///` lines just above it (or a `label:`), which is what the agent is told",
                    wf.line
                ));
                String::new()
            }
        };
        let acts = acts(file, &map, full, &mut HashSet::new()).is_some();
        set.names.push(name.clone());
        set.remote.push((name.clone(), full.clone()));
        set.contracts.push(ApiTool {
            name: name.clone(),
            describe,
            inputs,
            has_input: true,
            optional,
            output: Some(wf.out_type.clone()),
            acts,
            reads: !acts,
            line: wf.line,
            ..Default::default()
        });
        set.line = set.line.max(wf.line);
    }
    file.tools.push(set);
    errs
}

/// Why a workflow acts, if it does: the first step of it (or of what it
/// runs) that acts on something outside the program. A workflow whose every
/// tool only reads, that begins no run and says no signal, acts on nothing.
pub fn acts(
    file: &File,
    map: &[(String, String)],
    full: &str,
    seen: &mut HashSet<String>,
) -> Option<String> {
    if !seen.insert(full.to_string()) {
        return None;
    }
    let wf = file.workflow(full)?;
    steps_act(file, map, &wf.body.steps, seen)
}

fn tool_acts(file: &File, map: &[(String, String)], name: &str, seen: &mut HashSet<String>) -> Option<String> {
    if let Some((_, full)) = map.iter().find(|(n, _)| n == name) {
        return acts(file, map, full, seen).map(|why| format!("`{name}` starts `{full}`, where {why}"));
    }
    let full = file.full_tool(name).unwrap_or_else(|| name.to_string());
    let does = match file.contract(&full) {
        Some(c) => crate::taint::acts(c),
        None => file.short_contract(&full).map(|(a, _)| a).unwrap_or(true),
    };
    does.then(|| format!("`{full}` acts"))
}

fn steps_act(file: &File, map: &[(String, String)], steps: &[Step], seen: &mut HashSet<String>) -> Option<String> {
    for s in steps {
        let why = match s {
            Step::Task(t) => t
                .tools
                .iter()
                .find_map(|n| tool_acts(file, map, n, seen).map(|w| format!("task `{}` is offered {w}", t.name))),
            Step::Call(c) => tool_acts(file, map, &c.tool, seen).map(|w| format!("it calls {w}")),
            Step::Run(r) if r.background => Some(format!("it begins a run of `{}` (`spawn`)", r.target)),
            Step::Run(r) => acts(file, map, &r.target, seen),
            Step::Emit(e) => Some(format!("it says the signal `{}`", e.signal)),
            Step::Workflow(w) => steps_act(file, map, &w.body.steps, seen),
            _ => s.blocks().into_iter().find_map(|b| steps_act(file, map, b, seen)),
        };
        if why.is_some() {
            return why;
        }
    }
    None
}

/// Rings of workflows that start one another as tools: a workflow offered
/// to a task it starts itself, directly or through what it runs, would
/// never end.
pub fn cycles(file: &File) -> Vec<String> {
    let map = offered(file);
    if map.is_empty() {
        return vec![];
    }
    fn next<'a>(file: &'a File, map: &'a [(String, String)], steps: &'a [Step], out: &mut Vec<String>) {
        for s in steps {
            match s {
                Step::Run(r) => out.push(r.target.clone()),
                Step::Workflow(w) => next(file, map, &w.body.steps, out),
                Step::Task(t) => {
                    for n in &t.tools {
                        if let Some((_, full)) = map.iter().find(|(x, _)| x == n) {
                            out.push(full.clone());
                        }
                    }
                }
                _ => {
                    for b in s.blocks() {
                        next(file, map, b, out);
                    }
                }
            }
        }
    }
    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    for w in &file.workflows {
        let mut out = vec![];
        next(file, &map, &w.body.steps, &mut out);
        let out = out
            .into_iter()
            .filter_map(|n| file.workflow(&n).map(|w| w.name.clone()))
            .collect();
        graph.insert(w.name.clone(), out);
    }
    let mut errs = vec![];
    for (_, full) in &map {
        let Some(wf) = file.workflow(full) else { continue };
        let mut stack = vec![(wf.name.clone(), vec![wf.name.clone()])];
        let mut seen = HashSet::new();
        while let Some((at, path)) = stack.pop() {
            for n in graph.get(&at).into_iter().flatten() {
                if *n == wf.name {
                    let mut ring = path.clone();
                    ring.push(n.clone());
                    errs.push(format!(
                        "line {}: workflow `{}` is offered as a tool to a task it starts itself ({}): it would never end",
                        wf.line,
                        wf.name,
                        ring.join(" -> ")
                    ));
                    stack.clear();
                    break;
                }
                if seen.insert(n.clone()) {
                    let mut p = path.clone();
                    p.push(n.clone());
                    stack.push((n.clone(), p));
                }
            }
        }
    }
    errs.sort();
    errs.dedup();
    errs
}

/// Which agent can start which workflow, by workflow of the program: for
/// `leash org` and the graph. The agent is the task's own (`by:`), else the
/// one the workflows around it name, else the program's only agent.
pub fn starts(file: &File) -> Vec<(String, String, String)> {
    let map = offered(file);
    let mut out = vec![];
    if map.is_empty() {
        return out;
    }
    fn walk<'a>(
        steps: &'a [Step],
        agent: Option<&'a str>,
        wf: &str,
        map: &[(String, String)],
        out: &mut Vec<(String, String, String)>,
    ) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    let who = t.by.as_ref().map(|b| b.name.as_str()).or(agent).unwrap_or("");
                    for n in &t.tools {
                        if let Some((_, full)) = map.iter().find(|(x, _)| x == n) {
                            let row = (wf.to_string(), who.to_string(), full.clone());
                            if !out.contains(&row) {
                                out.push(row);
                            }
                        }
                    }
                }
                Step::Workflow(w) => {
                    let a = w.body.agents.first().map(|a| a.name.as_str()).or(agent);
                    walk(&w.body.steps, a, wf, map, out);
                }
                _ => {
                    for b in s.blocks() {
                        walk(b, agent, wf, map, out);
                    }
                }
            }
        }
    }
    let sole = (file.agents.len() == 1).then(|| file.agents[0].name.as_str());
    for w in &file.workflows {
        let a = w.body.agents.first().map(|a| a.name.as_str()).or(sole);
        walk(&w.body.steps, a, &w.name, &map, &mut out);
    }
    out
}

/// The tasks offered a workflow as a tool, with it: for the passes that
/// look at each one.
pub fn offers<'a>(file: &'a File) -> Vec<(&'a Workflow, &'a Task, &'a Workflow)> {
    let map = offered(file);
    let mut out = vec![];
    if map.is_empty() {
        return out;
    }
    for w in &file.workflows {
        each_task_ref(&w.body.steps, &mut |t: &'a Task| {
            for n in &t.tools {
                if let Some(child) = map
                    .iter()
                    .find(|(x, _)| x == n)
                    .and_then(|(_, full)| file.workflow(full))
                {
                    out.push((w, t, child));
                }
            }
        });
    }
    out
}
