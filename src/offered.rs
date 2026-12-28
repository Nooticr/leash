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

/// How many workflows started as tools may be open inside one another. One
/// that offers itself says its own (`depth`, `deep.rs`); this holds the others,
/// and a program whose ring the compiler could not see.
pub const DEPTH: usize = 8;

/// A workflow's path as the program writes it: the one workflow of a file
/// is named by the file's path (`workflows::design::make_banner`, not
/// `...::make_banner::make_banner`).
pub fn written(full: &str) -> &str {
    match full.rsplit_once("::") {
        Some((up, last)) if up.rsplit("::").next() == Some(last) => up,
        _ => full,
    }
}

/// The tool's own name: the last part of the workflow's path.
pub fn short(full: &str) -> &str {
    full.rsplit("::").next().unwrap_or(full)
}

/// Before the name of a workflow offered as a tool, where the engine has a
/// tool of that name (`workflow_calc`). It once stood before each of them, so
/// a call by such a name is read as one by the workflow's own.
pub const SHOWN: &str = "workflow_";

/// The name the model sees for a workflow offered as a tool: its own, as the
/// program and the words of its goal have it.
pub fn shown(name: &str) -> String {
    match crate::builtin::names().contains(&name) {
        true => format!("{SHOWN}{name}"),
        false => name.to_string(),
    }
}

/// The name a model wrote, read back: `workflow_calc` is the workflow `calc`.
/// Any other name is itself.
pub fn unshown(name: &str) -> Option<&str> {
    name.strip_prefix(SHOWN).filter(|n| !n.is_empty())
}

/// A tool's own name, from the name the model was shown.
pub fn own<'n>(file: &File, name: &'n str) -> &'n str {
    unshown(name)
        .filter(|n| file.offered_workflow(n).is_some())
        .unwrap_or(name)
}

/// The name the model is shown for a tool of a task: its own, but for a
/// workflow named as one of the engine's (`shown`). Beside a `prompt:`, which
/// goes to the model as it is written (`exact`), it is its own there too.
pub fn to_model(file: &File, name: &str, exact: bool) -> String {
    if !exact && !name.contains('.') && file.offered_workflow(name).is_some() {
        shown(name)
    } else {
        name.to_string()
    }
}

/// Said to the model after the `///` words of a workflow offered as a tool.
pub const STARTS: &str =
    "Calling it starts a workflow of this program: it may take a while, and may wait for a person's approval.";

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
    // Those a model reads of: not one that only answers a `remote` agent.
    let mut told: HashSet<String> = HashSet::new();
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
            let answers = t.questions.clone();
            for list in [&mut t.tools, &mut t.requires, &mut t.answer_from] {
                for name in list.iter_mut() {
                    if tools.contains(name.as_str()) {
                        continue;
                    }
                    let Some(full) = file_workflow(name) else {
                        continue;
                    };
                    if answers.as_ref() != Some(&*name) {
                        told.insert(full.clone());
                    }
                    found.push((full.clone(), t.line));
                    *name = short(&full).to_string();
                }
            }
            // It is one of its `tools`, and has the name it has there.
            if let Some(name) = &mut t.questions {
                if let Some(full) = file_workflow(name) {
                    *name = short(&full).to_string();
                }
            }
        };
        for w in &mut file.workflows {
            each_task(&mut w.body.steps, &mut settle);
        }
        // Those an agent brings with it, and those that sum up for it.
        for a in &mut file.agents {
            let sums = [
                &mut a.long_messages,
                &mut a.long_answers,
                &mut a.long_conversation,
            ];
            for c in sums.into_iter().flatten() {
                if let Some(full) = file_workflow(&c.by) {
                    found.push((full.clone(), c.line));
                    c.by = full;
                }
            }
            for name in &mut a.tools {
                if tools.contains(name.as_str()) {
                    continue;
                }
                if let Some(full) = file_workflow(name) {
                    told.insert(full.clone());
                    found.push((full.clone(), a.line));
                    *name = short(&full).to_string();
                }
            }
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
    // The tests name the workflow by its path, as the program does, or by
    // the name the model is shown: the tool is called by its own name.
    let paths: HashMap<String, String> = map
        .iter()
        .map(|(n, full)| (full.clone(), n.clone()))
        .collect();
    // `workflow_make_banner`, as models were once shown it, will do too.
    let rename = |n: &mut String| {
        if let Some(s) = paths.get(n.as_str()) {
            *n = s.clone();
        } else if let Some(s) = paths.get(&format!("{n}::{}", short(n))) {
            *n = s.clone();
        } else if let Some(s) = unshown(n).filter(|s| map.iter().any(|(m, _)| m == s)) {
            *n = s.to_string();
        }
    };
    for t in &mut file.tests {
        t.plays_mut(&mut |t| {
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
        });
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
        let Some(wf) = file.workflow(full) else {
            continue;
        };
        let mut inputs = vec![];
        let mut optional = vec![];
        let mut about = vec![];
        let mut own = vec![];
        for p in &wf.params {
            // Not for a model to say, nor to know of.
            if crate::secrets::within(&p.ty, file) {
                own.push(p.name.clone());
            }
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
            if let Some(d) = &p.doc {
                about.push((p.name.clone(), d.clone()));
            }
            inputs.push((p.name.clone(), p.ty.clone()));
        }
        if wf.from_task {
            errs.push(format!(
                "line {}: task `{full}` is offered as a tool: a task is the unit of work of an agent, not one it starts. Offer a workflow that runs it",
                wf.line
            ));
        }
        if let Some(at) = crate::ast::begins_again(&wf.body.steps) {
            errs.push(format!(
                "line {}: workflow `{full}` is offered as a tool, and ends with `begin again` (line {at}): it ends a whole run, and a tool is a part of the agent's. Offer a workflow that begins it with `spawn`",
                wf.line
            ));
        }
        let describe = match wf.doc.clone().or_else(|| wf.body.label.clone()) {
            Some(d) => d,
            None if !told.contains(full) => "Is called by the program, not by an agent.".into(),
            None => {
                errs.push(format!(
                    "line {}: workflow `{full}` is offered as a tool, and says nothing of what it does: write what it is for in `///` lines just above it (or a `label:`), which is what the agent is told",
                    wf.line
                ));
                String::new()
            }
        };
        // What a call must meet is told ahead, where its words are fixed ones.
        let held: Vec<String> = (wf.body.requires.iter())
            .filter_map(|r| match &r.says {
                Expr::Str(parts) => (parts.iter())
                    .map(|p| match p {
                        Part::Lit(t) => Some(t.as_str()),
                        _ => None,
                    })
                    .collect::<Option<String>>(),
                _ => None,
            })
            .collect();
        let describe = match held.is_empty() {
            true => describe,
            false => crate::expr::told_rules(&describe, held.iter().map(String::as_str).collect()),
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
            own,
            about,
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

fn tool_acts(
    file: &File,
    map: &[(String, String)],
    name: &str,
    seen: &mut HashSet<String>,
) -> Option<String> {
    if let Some((_, full)) = map.iter().find(|(n, _)| n == name) {
        return acts(file, map, full, seen)
            .map(|why| format!("`{name}` starts `{full}`, where {why}"));
    }
    let full = file.full_tool(name).unwrap_or_else(|| name.to_string());
    one_acts(file, &full).then(|| format!("`{full}` acts"))
}

/// Whether a tool, by its whole name, does more than read.
pub(crate) fn one_acts(file: &File, full: &str) -> bool {
    match file.contract(full) {
        Some(c) => crate::taint::acts(c),
        None => file.short_contract(full).map(|(a, _)| a).unwrap_or(true),
    }
}

fn steps_act(
    file: &File,
    map: &[(String, String)],
    steps: &[Step],
    seen: &mut HashSet<String>,
) -> Option<String> {
    for s in steps {
        let why = match s {
            Step::Task(t) => t.tools.iter().find_map(|n| {
                tool_acts(file, map, n, seen).map(|w| format!("task `{}` is offered {w}", t.name))
            }),
            Step::Call(c) => tool_acts(file, map, &c.tool, seen).map(|w| format!("it calls {w}")),
            Step::Run(r) if r.background => {
                Some(format!("it begins a run of `{}` (`spawn`)", r.target))
            }
            Step::Run(r) => acts(file, map, &r.target, seen),
            Step::Emit(e) => Some(format!("it says the signal `{}`", e.signal)),
            Step::Keep(k) => match &k.op {
                crate::ast::KeepOp::Stop { workflow, .. } => {
                    Some(format!("it stops a run of `{workflow}`"))
                }
                crate::ast::KeepOp::StopEvery { workflow, .. } => {
                    Some(format!("it stops every run of `{workflow}`"))
                }
                crate::ast::KeepOp::Tell { workflow, .. } => {
                    Some(format!("it speaks to the agents of a run of `{workflow}`"))
                }
                _ => None,
            },
            Step::Workflow(w) => steps_act(file, map, &w.body.steps, seen),
            _ => s
                .blocks()
                .into_iter()
                .find_map(|b| steps_act(file, map, b, seen)),
        };
        if why.is_some() {
            return why;
        }
    }
    None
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
                    let who =
                        t.by.as_ref()
                            .map(|b| b.name.as_str())
                            .or(agent)
                            .unwrap_or("");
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

/// Whether a run of this workflow is done at once, in steps that ask nobody
/// anything: no task, no question, no wait, and no call that a policy may
/// hold for a person. It is a tool like any other, and nothing is said of it
/// beside its own words.
pub fn at_once(file: &File, workflow: &Workflow) -> bool {
    fn all(f: &File, held: bool, steps: &[Step], seen: &mut Vec<String>) -> bool {
        steps.iter().all(|s| {
            let here = match s {
                Step::Let(..)
                | Step::Return(..)
                | Step::Yield(..)
                | Step::Break(_)
                | Step::Continue(_)
                | Step::Fail(..)
                | Step::Say(_)
                | Step::Noted(_)
                | Step::If(_)
                | Step::For(For {
                    more: None,
                    again: None,
                    ..
                })
                | Step::Repeat(_)
                | Step::Stages(_)
                | Step::Go(_)
                | Step::Parallel(..)
                | Step::Branches(_)
                | Step::Stop(_)
                | Step::Made(_)
                | Step::Seq(_) => true,
                Step::Ensure(e, ..) => !matches!(e, crate::ast::Ensure::Judge(..)),
                Step::Call(c) => !held && c.on_fail.is_none(),
                Step::Run(r) => named(f, held, &r.target, seen),
                _ => false,
            };
            here && s.blocks().into_iter().all(|b| all(f, held, b, seen))
        })
    }
    fn named(f: &File, held: bool, name: &str, seen: &mut Vec<String>) -> bool {
        if seen.iter().any(|n| n == name) {
            return true;
        }
        seen.push(name.to_string());
        let w = f.workflow(name);
        w.is_some_and(|w| all(f, held, &w.body.steps, seen))
    }
    let lines = format!("{:?}{:?}", file.policy, file.agent_policies);
    let held = lines.contains("Approve(") || !file.autonomy_rules.is_empty();
    all(file, held, &workflow.body.steps, &mut vec![])
}

/// What the model is told of a workflow offered as a tool: its `///` words,
/// then that calling it starts a workflow.
pub fn described(words: &str) -> String {
    let words = words.trim_end();
    if words.is_empty() {
        return STARTS.to_string();
    }
    let stop = if words.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{words}{stop} {STARTS}")
}

/// Whether a step's address is inside the workflow played at `child`
/// (`1.1.tool1`): the place itself, or anything below it.
pub fn under(addr: &str, child: &str) -> bool {
    addr == child
        || addr
            .strip_prefix(child)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

/// One workflow an agent started as a tool, as a run's journal says it.
#[derive(Debug, Clone)]
pub struct Called {
    /// The place the workflow's own steps are played at (`1.1.tool1`).
    pub child: String,
    /// The workflow's path (`workflows::design::make_banner`).
    pub workflow: String,
    /// The tool, as the policy names it (`workflow.make_banner`).
    pub tool: String,
    /// The call's key: every line of the journal for it carries it.
    pub key: String,
    /// The task whose agent started it: its path and its place.
    pub task: String,
    pub task_addr: String,
    pub agent: String,
    /// When it was started (ms since the epoch).
    pub at: u64,
    /// `running`, `waiting` (on a person), `done`, `failed`, `cancelled`.
    pub state: String,
    /// What it handed back, or why it failed.
    pub result: serde_json::Value,
    pub args: serde_json::Value,
    /// Made by the agent itself (`new_task`, `new_workflow`): `task` or
    /// `workflow`, empty for a workflow of the program. Its source is on
    /// the `task.made` or `workflow.made` line.
    pub made: String,
}

/// How a workflow played inside a task was begun, before the words for whom:
/// as a tool its agent called, or by the engine, to sum up what it reads
/// (`crate::condense`).
pub fn begun_by(key: &str) -> &'static str {
    match key.starts_with(crate::condense::KEY) {
        true => "started to sum up for",
        false => "started as a tool by",
    }
}

impl Called {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "workflow": self.workflow, "tool": self.tool, "key": self.key,
            "addr": self.child, "task": self.task, "task_addr": self.task_addr,
            "agent": self.agent, "started": self.at, "state": self.state,
            "result": self.result, "args": self.args, "made": self.made,
        })
    }
    /// The state, as a person reads it: `waiting on a person`.
    pub fn state_said(&self) -> String {
        match self.state.as_str() {
            "waiting" => "waiting on a person".into(),
            s => s.to_string(),
        }
    }
    /// The call on one line: which workflow, where, started by whom, how
    /// it stands and what it gave.
    pub fn said(&self) -> String {
        let task = self.task.rsplit('/').next().unwrap_or(&self.task);
        let agent = if self.agent.is_empty() {
            String::new()
        } else {
            format!(", agent {}", self.agent)
        };
        let result = match (self.state.as_str(), self.result_said()) {
            (_, r) if r.is_empty() => String::new(),
            ("done", r) => format!(": {r}"),
            (_, r) => format!(" ({r})"),
        };
        let by = self.agent.as_str();
        match self.made.as_str() {
            "workflow" => format!(
                "workflow {} at {}, written by agent {by} in task {task}, call {}: {}{result}",
                self.workflow,
                self.child,
                self.key,
                self.state_said()
            ),
            "task" => format!(
                "task {} at {}, made by agent {by} in task {task}, call {}: {}{result}",
                self.workflow
                    .strip_prefix("made_")
                    .unwrap_or(&self.workflow),
                self.child,
                self.key,
                self.state_said()
            ),
            _ => format!(
                "workflow {} at {}, {} task {task}{agent}, call {}: {}{result}",
                written(&self.workflow),
                self.child,
                begun_by(&self.key),
                self.key,
                self.state_said()
            ),
        }
    }
    /// What it gave, or why not, on one line and short.
    pub fn result_said(&self) -> String {
        let text = match &self.result {
            serde_json::Value::Null => return String::new(),
            serde_json::Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.chars().count() > 80 {
            format!("{}...", line.chars().take(80).collect::<String>())
        } else {
            line
        }
    }
}

/// Every workflow started as a tool in a run, in the order they were
/// started, each with where it stands.
pub fn calls(events: &[serde_json::Value]) -> Vec<Called> {
    let mut out: Vec<Called> = vec![];
    let run_end = events.iter().rev().find_map(|e| match e["kind"].as_str() {
        Some("run.failed") => Some("failed"),
        Some("run.cancelled") => Some("cancelled"),
        _ => None,
    });
    for (i, ev) in events.iter().enumerate() {
        let d = &ev["data"];
        let child = d["child"].as_str().unwrap_or("");
        match ev["kind"].as_str().unwrap_or("") {
            "workflow.called" => {
                if child.is_empty() || out.iter().any(|c| c.child == child) {
                    continue;
                }
                let task_addr = ev["addr"].as_str().unwrap_or("").to_string();
                // The agent: said on the line, or by the task's attempt.
                let agent = d["agent"].as_str().map(String::from).unwrap_or_else(|| {
                    events[..i]
                        .iter()
                        .rev()
                        .find(|e| e["kind"] == "task.started" && e["addr"] == task_addr.as_str())
                        .and_then(|e| e["data"]["agent"].as_str())
                        .unwrap_or("")
                        .to_string()
                });
                let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
                out.push(Called {
                    child: child.to_string(),
                    workflow: s(&d["workflow"]),
                    tool: s(&d["tool"]),
                    key: s(&d["key"]),
                    task: s(&ev["path"]),
                    task_addr,
                    agent,
                    at: ev["ts"].as_u64().unwrap_or(0),
                    state: "running".into(),
                    result: serde_json::Value::Null,
                    args: d["args"].clone(),
                    made: s(&d["made"]),
                });
            }
            "workflow.returned" => {
                if let Some(c) = out.iter_mut().find(|c| c.child == child) {
                    if d["ok"] == true {
                        c.state = "done".into();
                        c.result = d["output"].clone();
                    } else {
                        c.state = "failed".into();
                        c.result = d["reason"].clone();
                    }
                }
            }
            "workflow.waiting" => {
                if let Some(c) = out
                    .iter_mut()
                    .find(|c| c.child == child && c.state == "running")
                {
                    c.state = "waiting".into();
                }
            }
            // An answer inside it: it goes on.
            "ask.answered" | "ask.timeout" | "ask.rejected" | "task.attempt_resumed" => {
                let addr = ev["addr"].as_str().unwrap_or("");
                for c in out.iter_mut().filter(|c| c.state == "waiting") {
                    if under(addr, &c.child) || addr == c.task_addr {
                        c.state = "running".into();
                    }
                }
            }
            _ => {}
        }
    }
    // A run that ended with one still open ended it as it ended.
    if let Some(end) = run_end {
        for c in out
            .iter_mut()
            .filter(|c| matches!(c.state.as_str(), "running" | "waiting"))
        {
            c.state = end.into();
        }
    }
    out
}

/// Whether a call is of the workflow named: by its path, its last part, the
/// tool's name for the policy, or the name the model is shown.
pub fn is_of(c: &Called, name: &str) -> bool {
    let name = name.trim();
    let bare = unshown(name).unwrap_or(name);
    let bare = bare.strip_prefix(&format!("{SET}.")).unwrap_or(bare);
    c.workflow == bare || written(&c.workflow) == bare || short(&c.workflow) == bare
}

/// One call found across runs: the run's id and journal, and the call.
pub struct Found {
    pub run: String,
    pub journal: String,
    pub call: Called,
}

impl Found {
    pub fn json(&self) -> serde_json::Value {
        let mut v = self.call.json();
        v["run"] = serde_json::json!(self.run);
        v["journal"] = serde_json::json!(self.journal);
        v
    }
}

/// Every call of a workflow offered as a tool in the runs of a folder (all
/// of them, with no name), oldest first; `since` drops those started
/// before that moment (ms since the epoch).
pub fn across(runs: &std::path::Path, name: Option<&str>, since: Option<u64>) -> Vec<Found> {
    let mut out = vec![];
    for f in crate::steps::files(runs) {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let events: Vec<serde_json::Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|e| e.is_object() && e["kind"].is_string())
            .collect();
        if !events.iter().any(|e| e["kind"] == "workflow.called") {
            continue;
        }
        let run = events
            .iter()
            .find(|e| e["kind"] == "run.started")
            .and_then(|e| e["data"]["id"].as_str())
            .map(String::from)
            .unwrap_or_else(|| {
                f.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string()
            });
        for c in calls(&events) {
            if name.is_some_and(|n| !is_of(&c, n)) || since.is_some_and(|s| c.at < s) {
                continue;
            }
            out.push(Found {
                run: run.clone(),
                journal: f.to_string_lossy().to_string(),
                call: c,
            });
        }
    }
    out.sort_by_key(|f| f.call.at);
    out
}
