//! Tasks and workflows an agent makes while a run goes on (SPEC §4, *Tasks
//! and workflows an agent makes*).
//!
//! A task offered the engine's tools `new_task` or `new_workflow` may hand
//! part of its work to a task it describes, or to a workflow it writes in
//! Leash. Either way what the agent wrote is held to the compiler that holds
//! what a person writes: a task it describes is written out as a workflow of
//! one task and compiled; a workflow it writes is compiled in the context of
//! the program, as one more workflow of it, and refused for anything a
//! person could not write there, or anything the calling task could not do
//! itself. What compiles is played inside the run as a workflow offered as a
//! tool is (§4, *A workflow offered as a tool*): under a place of its own
//! below the task, as the run's role, journaled, replayed and under the
//! policy as `leash.new_task` and `leash.new_workflow`.

use crate::ast::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// `tools: [new_task]`: the agent describes a task, which is played.
pub const NEW_TASK: &str = "new_task";
/// `tools: [new_workflow]`: the agent writes a workflow, which is compiled
/// and played.
pub const NEW_WORKFLOW: &str = "new_workflow";
pub const NAMES: [&str; 2] = [NEW_TASK, NEW_WORKFLOW];

/// How deep what agents make may stand inside one another: a task of the
/// program makes something (1), and a task of that may make something (2),
/// no deeper.
pub const DEPTH: usize = 2;

/// How many tasks and workflows one task's agent may make, over all its
/// attempts, when the task says nothing (`makes: 4` says otherwise).
pub const MAKES: usize = 10;

/// What a task an agent describes is called when it gives no name.
pub const SUBTASK: &str = "subtask";

/// The longest source a workflow written by an agent may have.
pub const MAX_SOURCE: usize = 20_000;

/// Lines of what an agent wrote are numbered from here, so that an error of
/// the compiler can be told to be about it.
pub(crate) const SPAN: usize = 999 * crate::FILE_SPAN;

/// Whether a tool, by its full name, is one of these two.
pub fn is(full: &str) -> bool {
    full.strip_prefix("leash.")
        .is_some_and(|n| NAMES.contains(&n))
}

/// The two tools as the engine brings them: name, what the agent is told,
/// what it takes, what it answers, and which inputs may be left out.
pub type Entry = (
    &'static str,
    &'static str,
    Vec<(&'static str, Type)>,
    Type,
    Vec<&'static str>,
);

pub fn table() -> Vec<Entry> {
    let list = || Type::List(Box::new(Type::Text));
    vec![
        (
            NEW_TASK,
            "Hand part of your work to a task of its own, done by an agent, and read its answer (a text). Say its goal; the tools it may use, among your own; and checks its answer must pass, each a condition on `result` written as the program writes them, like \"result.words <= 80\" or \"result.contains(\\\"€\\\")\". A check that does not hold is told to the task, which tries again. You may name the agent that does it, among those you may hand work to, and give the task a short name.",
            vec![
                ("goal", Type::Text),
                ("tools", list()),
                ("checks", list()),
                ("agent", Type::Text),
                ("name", Type::Text),
            ],
            Type::Text,
            vec!["tools", "checks", "agent", "name"],
        ),
        (
            NEW_WORKFLOW,
            "Write a workflow in Leash, the language of this program, and run it: give its source, one `workflow name(inputs) -> Type { ... }` that uses the types, functions, agents and the tools of this program you may use yourself, and the values of its inputs as a JSON object in `args`. It is compiled as the program is: if it does not compile you are told why, and may send it again mended. Its result is the answer. It may not begin other runs, say signals, or declare anything but the workflow.",
            vec![("source", Type::Text), ("args", Type::Text)],
            Type::Text,
            vec!["args"],
        ),
    ]
}

/// Whether a program asks for either tool: then the program is kept as it
/// was read, for what agents write to be compiled with.
pub fn asked(file: &File) -> bool {
    file.tools
        .iter()
        .any(|e| e.builtin && e.names.iter().any(|n| NAMES.contains(&n.as_str())))
}

/// What the calling task lets what its agent makes have: never more than
/// it has itself.
#[derive(Debug, Clone, Default)]
pub struct Allowed {
    /// The tools it may be offered or `call`, by their names in `tools:`.
    pub tools: Vec<String>,
    /// The workflows of the program it may `run`: those offered to the task.
    pub workflows: Vec<String>,
    /// The agents it may name: the task's own and its `delegates`.
    pub agents: Vec<String>,
    /// Who does its tasks when it names nobody.
    pub agent: String,
    /// The task read text from outside: what its agent wrote is untrusted.
    pub untrusted: bool,
    /// A person reads each workflow written before it runs.
    pub approved: bool,
    /// Read back from a journal, where it ran: the compiler's word is all
    /// that is asked again, not the task's.
    pub replayed: bool,
}

impl Allowed {
    fn key(&self) -> String {
        format!(
            "{:?}|{:?}|{:?}|{}|{}|{}|{}",
            self.tools,
            self.workflows,
            self.agents,
            self.agent,
            self.untrusted,
            self.approved,
            self.replayed
        )
    }
}

/// A workflow an agent wrote, compiled: the program with it, and its name.
pub struct Made {
    pub file: &'static File,
    pub name: String,
}

/// The last part of a name, whatever path or set it is written with.
fn bare(n: &str) -> &str {
    let n = n.rsplit("::").next().unwrap_or(n);
    n.rsplit('.').next().unwrap_or(n)
}

/// Errors of the compiler, with the lines of what the agent wrote counted
/// from its first; those about the program itself are said as they are.
fn located(errs: Vec<String>) -> Vec<String> {
    errs.into_iter()
        .map(|e| {
            let Some((n, rest)) = e
                .strip_prefix("line ")
                .and_then(|r| r.split_once(':'))
                .and_then(|(n, rest)| n.parse::<usize>().ok().map(|n| (n, rest)))
            else {
                return e;
            };
            if (SPAN..SPAN + crate::FILE_SPAN).contains(&n) {
                format!("line {}:{rest}", n - SPAN)
            } else {
                format!("in the program, line {}:{rest}", n % crate::FILE_SPAN)
            }
        })
        .collect()
}

/// What a file declares besides one workflow: each is refused.
fn besides(f: &File) -> Vec<&'static str> {
    let mut out = vec![];
    let mut say = |cond: bool, what: &'static str| {
        if cond {
            out.push(what);
        }
    };
    say(!f.imports.is_empty(), "`import`");
    say(!f.uses.is_empty(), "`use` of another member");
    say(!f.models.is_empty(), "a model");
    say(!f.public.is_empty(), "`public`");
    say(!f.agents.is_empty(), "an `agent`");
    say(!f.skills.is_empty(), "a `skill`");
    say(!f.tools.is_empty(), "`tools` or an `api`");
    say(
        !f.handler_sets.is_empty() || !f.handlers.is_empty(),
        "`handlers`",
    );
    say(!f.roles.is_empty(), "`use roles`");
    say(!f.context.is_empty(), "`context`");
    say(!f.types.is_empty(), "a `type`");
    say(
        !f.traits.is_empty() || !f.impls.is_empty(),
        "a `trait` or an `impl`",
    );
    say(!f.rules.is_empty() || !f.rule_sets.is_empty(), "a `rule`");
    say(!f.rubrics.is_empty(), "a `rubric`");
    say(!f.failures.is_empty(), "`failures`");
    say(!f.sign_ins.is_empty(), "a sign-in");
    say(!f.screens.is_empty(), "a `screen`");
    say(!f.tls.is_empty(), "`tls`");
    say(!f.fns.is_empty(), "an `fn`");
    say(
        !f.policy.is_empty()
            || !f.autonomy_rules.is_empty()
            || !f.agent_policies.is_empty()
            || !f.data_lines.is_empty()
            || !f.policy_gates.is_empty(),
        "a `policy`",
    );
    say(!f.egress.is_empty(), "`egress`");
    say(!f.signals.is_empty(), "a `signal`");
    say(f.webhooks.iter().any(|h| h.heard.is_none()), "a `webhook`");
    say(!f.events.is_empty(), "an `events` block");
    say(
        !f.queues.is_empty() || !f.shared_notes.is_empty() || !f.locks.is_empty(),
        "a queue, shared notes or a lock",
    );
    say(
        f.tenant.is_some() || f.quota.is_some(),
        "a `tenant` or a `quota`",
    );
    say(f.zone.is_some(), "a `zone`");
    say(!f.shifts.is_empty(), "a `shift`");
    say(f.team.is_some(), "a `team`");
    say(
        !f.memories.is_empty() || !f.knowledge.is_empty() || !f.sessions.is_empty(),
        "a memory, knowledge or a session",
    );
    say(!f.tests.is_empty(), "a `test`");
    say(
        !f.evals.is_empty() || !f.eval_templates.is_empty() || !f.live_evals.is_empty(),
        "an `eval`",
    );
    say(!f.texts.is_empty(), "a text file");
    out
}

/// Looks at what the workflow does, step by step, against what the calling
/// task may let it do.
struct Walk<'x> {
    base: &'x File,
    allowed: Option<&'x Allowed>,
    errs: Vec<String>,
}

impl Walk<'_> {
    fn err(&mut self, line: usize, m: String) {
        self.errs.push(format!("line {line}: {m}"));
    }
    fn agent(&mut self, r: &AgentRef, line: usize) {
        let Some(a) = self.allowed else { return };
        if r.handed {
            return;
        }
        if !a.agents.iter().any(|n| n == &r.name) {
            self.err(
                line,
                format!(
                    "agent `{}` is not one this task may hand work to: it may name {}",
                    r.name,
                    a.agents
                        .iter()
                        .map(|n| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
        }
    }
    fn tool(&mut self, name: &str, line: usize) {
        let Some(a) = self.allowed else { return };
        if !a.tools.iter().any(|t| bare(t) == bare(name)) {
            let have = if a.tools.is_empty() {
                "it has none".to_string()
            } else {
                format!(
                    "it may use {}",
                    a.tools
                        .iter()
                        .map(|n| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            self.err(
                line,
                format!("`{name}` is not a tool the task that wrote this may use, so neither may what it writes: {have}"),
            );
        }
    }
    fn actions(&mut self, acts: &[Action], line: usize) {
        for act in acts {
            match act {
                Action::Escalate(r) => self.agent(r, line),
                Action::Call(_) => self.err(
                    line,
                    "`call` in an `on fail` is the application's, not an agent's".into(),
                ),
                _ => {}
            }
        }
    }
    fn body(&mut self, w: &Workflow) {
        let b = &w.body;
        let line = w.line;
        if !b.schedules.is_empty() {
            self.err(
                line,
                "a workflow written by an agent is played inside this run: it has no `schedule`"
                    .into(),
            );
        }
        let listens = !b.listens.is_empty() || !b.ready_listens.is_empty();
        if listens || !b.when_listens.is_empty() {
            self.err(line, "a workflow written by an agent is played inside this run: no signal or queue begins it".into());
        }
        if !b.exposes.is_empty() || !b.routes.is_empty() {
            self.err(
                line,
                "a workflow written by an agent is not reached from outside: no `expose`, no `route`".into(),
            );
        }
        if !b.notes.is_empty() {
            self.err(
                line,
                "a workflow written by an agent keeps nothing from one run to the next: no `notes`"
                    .into(),
            );
        }
        if b.access.is_some() {
            self.err(
                line,
                "a workflow written by an agent runs as the run's role: no `access`".into(),
            );
        }
        for r in &b.agents {
            self.agent(r, line);
        }
        for h in &b.hooks {
            match h {
                Hook::OnFail(acts, l) => self.actions(acts, *l),
                _ => self.err(
                    line,
                    "a workflow written by an agent says what to do when a task fails (`on fail`), and has no other hook".into(),
                ),
            }
        }
        self.steps(&b.steps);
    }
    fn steps(&mut self, steps: &[Step]) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    self.steps(&t.needs);
                    if let Some(r) = &t.by {
                        self.agent(r, t.line);
                    }
                    for n in t.tools.iter().chain(&t.requires).chain(&t.answer_from) {
                        // A workflow of the program offered as a tool: as
                        // `run` it, it must be one the task has.
                        if self.base.workflow(n).is_some() && !NAMES.contains(&bare(n)) {
                            self.run(n, t.line);
                        } else {
                            self.tool(n, t.line);
                        }
                    }
                    if let Some(acts) = &t.on_fail {
                        self.actions(acts, t.line);
                    }
                    for r in t.hands.iter().flat_map(|h| &h.to) {
                        self.agent(r, t.line);
                    }
                    if !t.delegates.is_empty() {
                        for d in &t.delegates {
                            self.agent(
                                &AgentRef {
                                    name: d.clone(),
                                    ..Default::default()
                                },
                                t.line,
                            );
                        }
                    }
                }
                Step::Workflow(w) => self.body(w),
                Step::Run(r) if r.background => self.err(
                    r.line,
                    format!("`spawn {}` begins a run of its own: a workflow written by an agent stays inside this run", r.target),
                ),
                Step::Run(r) => self.run(&r.target, r.line),
                Step::Call(c) => self.tool(&c.tool, c.line),
                Step::Emit(e) => self.err(
                    e.line,
                    format!("`emit {}` says a signal to the world outside the run: a workflow written by an agent does not", e.signal),
                ),
                Step::For(For { more: Some(m), .. }) => self.err(
                    m.line,
                    "a workflow written by an agent does not wait for a signal from outside the run".into(),
                ),
                Step::WaitSignal(_) => self.err(
                    0,
                    "a workflow written by an agent does not wait for a signal from outside the run".into(),
                ),
                Step::WaitHeld(w) => self.err(
                    w.line,
                    "a workflow written by an agent does not wait for what is done outside the run".into(),
                ),
                Step::Watch(_) => self.err(0, "a workflow written by an agent does not `watch`".into()),
                Step::Keep(k) => self.err(
                    k.line,
                    match &k.op {
                        crate::ast::KeepOp::Show { .. } => "a workflow written by an agent shows nothing of its own: the run it is played in does",
                        crate::ast::KeepOp::Stand { .. }
                        | crate::ast::KeepOp::Stop { .. }
                        | crate::ast::KeepOp::StopEvery { .. }
                        | crate::ast::KeepOp::Tell { .. } => "a workflow written by an agent neither looks at other runs, nor stops or speaks to them",
                        _ => "a workflow written by an agent keeps nothing beyond the run: no notes or queues",
                    }
                    .into(),
                ),
                Step::Hold(h) if h.whole => self.err(
                    h.line,
                    "a workflow written by an agent keeps nothing beyond the run: no `together`".into(),
                ),
                Step::Hold(h) => self.err(
                    h.line,
                    "a workflow written by an agent holds no lock: it would keep the runs of the program waiting".into(),
                ),
                Step::Post(p) => self.err(
                    p.line,
                    "a workflow written by an agent does not move the team's figures (`post`)".into(),
                ),
                _ => {
                    for b in s.blocks() {
                        self.steps(b);
                    }
                }
            }
        }
    }
    fn run(&mut self, target: &str, line: usize) {
        let Some(a) = self.allowed else { return };
        let full = self.base.workflow(target).map(|w| w.name.clone());
        let ok = full.as_ref().is_some_and(|f| a.workflows.contains(f));
        if !ok {
            self.err(
                line,
                format!(
                    "`{target}` is not a workflow the task that wrote this was offered, so what it writes may not run it{}",
                    if a.workflows.is_empty() {
                        String::new()
                    } else {
                        format!(
                            ": it may run {}",
                            a.workflows
                                .iter()
                                .map(|n| format!("`{}`", crate::offered::written(n)))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                ),
            );
        }
    }
}

/// `start x(...) -> job ... await job`, `spawn`, `emit` and `schedule`, found
/// in the words before anything is parsed: the parser makes some of them
/// into other steps.
fn words_refused(src: &str) -> Vec<String> {
    use crate::lexer::Tok;
    let Ok(toks) = crate::lexer::lex(src) else {
        return vec![];
    };
    let mut out = vec![];
    for (i, t) in toks.iter().enumerate() {
        let Tok::Ident(w) = &t.tok else { continue };
        let next_is_name = matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Ident(_)));
        let after_dot = i > 0 && matches!(toks[i - 1].tok, Tok::Sym("." | "?."));
        if after_dot || !next_is_name {
            continue;
        }
        let why = match w.as_str() {
            "start" => "`start` begins a workflow beside the one written: a workflow written by an agent plays its steps in turn",
            "spawn" => "`spawn` begins a run of its own: a workflow written by an agent stays inside this run",
            "emit" => "`emit` says a signal to the world outside the run: a workflow written by an agent does not",
            _ => continue,
        };
        let m = format!("line {}: {why}", t.line);
        if !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

/// The program as compiled with one workflow an agent wrote, kept for the
/// life of the process: the engine plays steps that hold on to the program,
/// and the same source compiled for the same task is the same program.
/// What is kept is bounded by what agents may make: so many a task, and a
/// cache of what was compiled once.
type Kept = Vec<(Arc<File>, String, String, &'static File, String)>;
static KEPT: Mutex<Kept> = Mutex::new(Vec::new());

/// Compiles a workflow an agent wrote in the context of the program `base`
/// (the program as read, before the compiler's passes), held to what the
/// calling task allows (`None`: read back from a journal, where it ran).
/// Answers the program with it, or what the compiler says, its lines
/// counted from the first of what the agent wrote.
pub fn compile(now: &File, src: &str, allowed: &Allowed) -> Result<Made, Vec<String>> {
    let Some(base) = now.made_base.as_ref() else {
        return Err(vec![
            "this program was not read with what agents make in mind: `use tools { new_task, new_workflow }` and load it again".into(),
        ]);
    };
    // Where it works and the locks it reads are those of the program as it
    // runs now (a kept version works in the program's folder).
    let key = format!("{}|{:?}|{:?}", allowed.key(), now.root, now.pins);
    {
        let kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, _, file, name)) = kept
            .iter()
            .find(|(b, s, k, _, _)| Arc::ptr_eq(b, base) && s == src && *k == key)
        {
            return Ok(Made {
                file,
                name: name.clone(),
            });
        }
    }
    let (mut file, name) = build(base, src, allowed).map_err(located)?;
    file.root = now.root.clone();
    file.pins = now.pins.clone();
    let file: &'static File = Box::leak(Box::new(file));
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).push((
        base.clone(),
        src.to_string(),
        key,
        file,
        name.clone(),
    ));
    Ok(Made { file, name })
}

fn build(base: &Arc<File>, src: &str, allowed: &Allowed) -> Result<(File, String), Vec<String>> {
    if src.len() > MAX_SOURCE {
        return Err(vec![format!(
            "the source is {} bytes long, and a workflow written by an agent is at most {MAX_SOURCE}: write a smaller one",
            src.len()
        )]);
    }
    if src.trim().is_empty() {
        return Err(vec![
            "the source is empty: write one `workflow name(inputs) -> Type { ... }`".into(),
        ]);
    }
    let refused = words_refused(src);
    if !refused.is_empty() {
        return Err(refused);
    }
    // Read on its own first: what it declares.
    let alone = crate::parser::parse_whole(src, SPAN, None)?;
    let other = besides(&alone);
    if !other.is_empty() {
        return Err(vec![format!(
            "what an agent writes is one workflow and nothing else: this declares {} too",
            other.join(", ")
        )]);
    }
    match alone.workflows.len() {
        1 => {}
        0 => {
            return Err(vec![
                "no workflow here: write one `workflow name(inputs) -> Type { ... }`".into(),
            ])
        }
        n => {
            return Err(vec![format!(
                "{n} workflows here: an agent writes one at a time"
            )])
        }
    }
    if alone.workflows[0].from_task {
        return Err(vec![format!(
            "line {}: a task of its own takes its agent from where it is run: write it inside a `workflow name(inputs) -> Type {{ ... }}`",
            alone.workflows[0].line
        )]);
    }
    // Read again as part of the program: its names are the program's.
    let declared: HashSet<String> = crate::parser::declared_list(base).into_iter().collect();
    let hidden = std::cell::RefCell::new(Vec::<(usize, String)>::new());
    let resolve = |name: &str, line: usize| -> Option<String> {
        let cand = crate::named_by_file(name, &declared)?;
        if cand.contains("::") && !base.public.contains(&cand) {
            hidden.borrow_mut().push((line, cand.clone()));
        }
        Some(cand)
    };
    let both = |n: &String| [n.clone(), bare(n).to_string()];
    crate::parser::declared_elsewhere(crate::parser::Declares {
        failures: base
            .failures
            .iter()
            .map(|n| (n.name.clone(), Some(n.acts.clone())))
            .collect(),
        queues: base.queues.iter().flat_map(|q| both(&q.name)).collect(),
        rules: base.rules.iter().flat_map(|r| both(&r.name)).collect(),
        memories: base.memories.iter().flat_map(|m| both(&m.name)).collect(),
        workflows: base.workflows.iter().flat_map(|w| both(&w.name)).collect(),
        roles: base.roles.iter().cloned().collect(),
    });
    let read = crate::parser::parse_module(src, SPAN, Some(&resolve));
    crate::parser::declared_elsewhere(Default::default());
    let mut f = read.map_err(|e| vec![e])?;
    if let Some((line, name)) = hidden.into_inner().first() {
        let (home, _) = name.rsplit_once("::").unwrap_or(("", name));
        return Err(vec![format!(
            "line {line}: `{name}` is private to `{home}`: what an agent writes stands at the program's top, and reaches only what is `public`"
        )]);
    }
    let mut wf = f.workflows.remove(0);
    if base.workflow(&wf.name).is_some() {
        return Err(vec![format!(
            "line {}: the program has a workflow named `{}` already: give this one a name of its own",
            wf.line, wf.name
        )]);
    }
    let mut walk = Walk {
        base,
        allowed: (!allowed.replayed).then_some(allowed),
        errs: vec![],
    };
    walk.body(&wf);
    for p in &wf.params {
        if crate::expr::holds_agent(&p.ty, base) {
            walk.err(
                wf.line,
                format!("input `{}` holds an agent: who works is said by name in the workflow, among the agents this task may hand work to", p.name),
            );
        }
    }
    if !walk.errs.is_empty() {
        return Err(walk.errs);
    }
    {
        let a = allowed;
        // Its tasks are done by the calling task's agent unless it says.
        if wf.body.agents.is_empty()
            && !a.agent.is_empty()
            && base.agents.iter().any(|x| x.name == a.agent)
        {
            wf.body.agents.push(AgentRef {
                name: a.agent.clone(),
                ..Default::default()
            });
        }
        // What it is given was written by an agent that read text from
        // outside: it is held to that inside.
        if a.untrusted {
            for p in &mut wf.params {
                p.untrusted = true;
            }
        }
    }
    let name = wf.name.clone();
    let mut file: File = (**base).clone();
    file.workflows.push(wf);
    let errs = crate::verify(&mut file);
    if !errs.is_empty() {
        return Err(errs);
    }
    for a in &mut file.agents {
        if let Some(n) = &a.system_ref {
            a.system = file
                .texts
                .iter()
                .find(|t| &t.name == n)
                .map(|t| t.content.clone());
        }
    }
    crate::migrate::seal(&mut file);
    file.made_base = Some(base.clone());
    // A task that read text from outside writes a workflow that acts only
    // when a person reads each one first.
    if allowed.untrusted && !allowed.approved && !allowed.replayed {
        let map = crate::offered::offered(&file);
        if let Some(why) = crate::offered::acts(&file, &map, &name, &mut HashSet::new()) {
            return Err(vec![format!(
                "the task that wrote this read text from outside the program, and this workflow acts ({why}): text from outside does not write what acts unless a person reads it first (`approve tool_call leash.new_workflow by <role>` in the policy)"
            )]);
        }
    }
    Ok((file, name))
}

/// A text as the program writes it between quotes: nothing in it is read
/// as a value.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn is_name(s: &str) -> bool {
    let mut c = s.chars();
    c.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A task an agent described, as the arguments of `new_task` say it.
#[derive(Debug, Clone)]
pub struct Described {
    pub name: String,
    pub goal: String,
    pub tools: Vec<String>,
    pub checks: Vec<String>,
    pub agent: String,
}

impl Described {
    /// Read from the call's arguments; `agent` is the caller's own when
    /// the call names none.
    pub fn of(args: &serde_json::Value, agent: &str) -> Result<Described, String> {
        let list = |k: &str| -> Vec<String> {
            args[k]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let d = Described {
            name: args["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(SUBTASK)
                .to_string(),
            goal: args["goal"].as_str().unwrap_or("").trim().to_string(),
            tools: list("tools"),
            checks: list("checks")
                .into_iter()
                .filter(|c| !c.is_empty())
                .collect(),
            agent: args["agent"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(agent)
                .to_string(),
        };
        if d.goal.is_empty() {
            return Err("`goal` is empty: say what the task must do".into());
        }
        if !is_name(&d.name) {
            return Err(format!(
                "`name` is `{}`: a task's name is one word of letters, digits and _",
                d.name
            ));
        }
        if let Some(t) = d
            .tools
            .iter()
            .find(|t| !t.split(['.', ':']).filter(|p| !p.is_empty()).all(is_name))
        {
            return Err(format!("`{t}` is not the name of a tool"));
        }
        if !is_name(&d.agent) {
            return Err(format!("`{}` is not the name of an agent", d.agent));
        }
        if let Some(c) = d.checks.iter().find(|c| c.contains(['\n', '\r'])) {
            return Err(format!(
                "the check `{c}` holds a line break: write each check on one line"
            ));
        }
        Ok(d)
    }

    /// The workflow it stands for, written as a person would write it: one
    /// task, its checks, its result handed back.
    pub fn source(&self) -> String {
        let mut s = format!(
            "workflow made_{name}() -> Text {{\n  agent: {agent}\n  task {name} -> result: Text {{\n    goal: {goal}\n",
            name = self.name,
            agent = self.agent,
            goal = quoted(&self.goal)
        );
        if !self.tools.is_empty() {
            s.push_str(&format!("    tools: [{}]\n", self.tools.join(", ")));
        }
        if self.checks.is_empty() {
            s.push_str("    ensure result.exists else \"something is handed in\"\n");
        }
        for c in &self.checks {
            s.push_str(&format!("    ensure {c}\n"));
        }
        s.push_str("  }\n  return result\n}\n");
        s
    }

    /// What the compiler said of the workflow it stands for, as the agent
    /// wrote it: by check, where a check is at fault.
    pub fn said(&self, errs: &[String]) -> Vec<String> {
        // The checks are on lines 5 (or 6, after `tools`) onwards.
        let first = if self.tools.is_empty() { 5 } else { 6 };
        errs.iter()
            .map(|e| {
                let at = e
                    .strip_prefix("line ")
                    .and_then(|r| r.split_once(':'))
                    .and_then(|(n, rest)| n.parse::<usize>().ok().map(|n| (n, rest.trim())));
                let (line, rest) = match at {
                    Some((n, rest)) => (Some(n), rest.to_string()),
                    None => (None, e.clone()),
                };
                // By its line, else by a name the error quotes.
                let quoted: Vec<&str> = rest
                    .split('`')
                    .skip(1)
                    .step_by(2)
                    .map(|q| q.trim_start_matches('.'))
                    .filter(|q| !q.is_empty())
                    .collect();
                let check = line
                    .filter(|n| *n >= first && *n < first + self.checks.len())
                    .map(|n| n - first)
                    .or_else(|| {
                        self.checks
                            .iter()
                            .position(|c| quoted.iter().any(|q| c.contains(q)))
                    });
                match check {
                    Some(i) => format!("the check `{}`: {rest}", self.checks[i]),
                    None => rest,
                }
            })
            .collect()
    }

    /// The task is what it says, and nothing a check could add: one task,
    /// with as many checks as were given.
    pub fn holds(&self, file: &File, name: &str) -> bool {
        let Some(w) = file.workflow(name) else {
            return false;
        };
        let tasks: Vec<&Task> = w
            .body
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Task(t) => Some(t),
                _ => None,
            })
            .collect();
        w.body.steps.len() == 2
            && tasks.len() == 1
            && tasks[0].ensures.len() == self.checks.len().max(1)
            && tasks[0].name == self.name
    }
}

/// How deep the task at this place stands among things agents made: 0 for
/// a task of the program.
pub fn depth(addr: &str) -> usize {
    addr.split('.')
        .filter(|p| {
            p.starts_with("made") && p[4..].chars().all(|c| c.is_ascii_digit()) && p.len() > 4
        })
        .count()
}

/// The workflows agents made in a run, from its journal: for the passes
/// that read a run back (audit, status), compiled again from the source on
/// record.
pub fn of_journal(now: &File, data: &serde_json::Value) -> Option<Made> {
    let allowed = Allowed {
        agent: data["agent"].as_str().unwrap_or("").to_string(),
        untrusted: data["untrusted"] == true,
        replayed: true,
        ..Default::default()
    };
    compile(now, data["source"].as_str()?, &allowed).ok()
}

/// What the person asked to approve a workflow is shown: its source.
pub fn shown(full: &str, args: &serde_json::Value) -> Option<String> {
    match full {
        "leash.new_workflow" => args["source"].as_str().map(String::from),
        "leash.new_task" => Described::of(args, "").ok().map(|d| d.source()),
        _ => None,
    }
}

/// Where a workflow an agent wrote is kept for a person to read and add
/// to the program: `workflows/<name>.leash`, with the name it is given and,
/// when it named no agent, the one that did its tasks (`agent`).
pub fn adopted(
    src: &str,
    name: Option<&str>,
    agent: Option<&str>,
) -> Result<(String, String), String> {
    use crate::lexer::Tok;
    let f = crate::parser::parse_file(src)
        .map_err(|e| format!("the source on record does not read: {e}"))?;
    let wf = f
        .workflows
        .first()
        .ok_or("the source on record holds no workflow")?;
    let old = wf.name.clone();
    let new = name.unwrap_or(&old).to_string();
    if !is_name(&new) {
        return Err(format!(
            "`{new}` is not a workflow's name: one word of letters, digits and _"
        ));
    }
    let toks = crate::lexer::lex(src).map_err(|e| e.to_string())?;
    let mut edits: Vec<(usize, usize, String)> = vec![];
    if new != old {
        // The name after `workflow`, and nothing else.
        let at = toks
            .windows(2)
            .find(|w| {
                matches!(&w[0].tok, Tok::Ident(k) if k == "workflow")
                    && matches!(&w[1].tok, Tok::Ident(n) if *n == old)
            })
            .map(|w| (w[1].start, w[1].end))
            .ok_or("the workflow's name was not found in its source")?;
        edits.push((at.0, at.1, new.clone()));
    }
    // Who did its tasks, said where a person reads it.
    if let Some(a) = agent.filter(|a| !a.is_empty() && wf.body.agents.is_empty()) {
        let arrow = toks.iter().position(|t| t.tok == Tok::Sym("->"));
        if let Some(open) = arrow.and_then(|i| toks[i..].iter().find(|t| t.tok == Tok::Sym("{"))) {
            edits.push((open.end, open.end, format!("\n  agent: {a}")));
        }
    }
    let mut text = src.to_string();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (from, to, with) in edits {
        text.replace_range(from..to, &with);
    }
    Ok((new, text))
}

/// A text written as it is, with no value in it: what a test gives a call.
fn literal(e: &Expr) -> Option<String> {
    match e {
        Expr::Lit(serde_json::Value::String(s)) => Some(s.clone()),
        Expr::Str(parts) => parts
            .iter()
            .map(|p| match p {
                Part::Lit(s) => Some(s.clone()),
                _ => None,
            })
            .collect::<Option<Vec<String>>>()
            .map(|v| v.concat()),
        _ => None,
    }
}

fn task_names(steps: &[Step], out: &mut HashSet<String>) {
    for s in steps {
        match s {
            Step::Task(t) => {
                out.insert(t.name.clone());
            }
            Step::Workflow(w) => task_names(&w.body.steps, out),
            _ => {
                for b in s.blocks() {
                    task_names(b, out);
                }
            }
        }
    }
}

/// The tasks a test may script beside the program's own: those the
/// agents it scripts make (`new_task(name: "draft", ...)`, else
/// `subtask`; the tasks of a `new_workflow(source: ...)` it gives).
pub fn test_tasks(file: &File) -> HashSet<String> {
    let mut out = HashSet::new();
    if !asked(file) {
        return out;
    }
    out.insert(SUBTASK.to_string());
    for t in file.tests.iter().flat_map(|t| t.plays()) {
        for s in &t.steps {
            let TestStep::Task(_, attempts, _) = s else {
                continue;
            };
            for (tool, args) in attempts.iter().flat_map(|a| &a.calls) {
                let arg = |k: &str| {
                    args.iter()
                        .find(|(n, _)| n == k)
                        .and_then(|(_, e)| literal(e))
                };
                match bare(tool) {
                    NEW_TASK => {
                        if let Some(n) = arg("name") {
                            out.insert(n.trim().to_string());
                        }
                    }
                    NEW_WORKFLOW => {
                        if let Some(f) =
                            arg("source").and_then(|s| crate::parser::parse_file(&s).ok())
                        {
                            for w in &f.workflows {
                                task_names(&w.body.steps, &mut out);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}
