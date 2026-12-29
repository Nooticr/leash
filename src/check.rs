//! What the compiler refuses. Each rule here is a promise the runtime can then
//! keep without trusting an agent: a task with no definition of "ready", a
//! failure nobody hears about, a tool or a role that does not exist.

/// Marks the scope a `repeat` opens: its `round` is the loop's own.
const ROUND_COUNTER: &str = "\u{0}round";

use crate::ast::*;
use crate::parser::habits;
use std::collections::{HashMap, HashSet};

/// What one run has to do with another.
#[derive(Clone, Copy)]
enum Reach {
    See,
    Tell,
    Stop,
}

#[derive(Clone)]
struct Inherited<'a> {
    has_agent: bool,
    /// The agent that performs the tasks that name none: the first a
    /// workflow above names.
    agent: Option<&'a str>,
    /// Every agent the workflows above name, each with what it is given: a
    /// task or an `escalate to` reaches them by name alone.
    bound: Vec<&'a str>,
    /// A task written on its own: its agents are those of whoever runs it,
    /// and are looked at there.
    open: bool,
    has_fail: bool,
    can_decide: bool,
    autonomy: Autonomy,
    access: Option<&'a Access>,
    /// The workflow that says so, or that no other around it speaks for.
    of: &'a str,
}

struct Checker<'a> {
    /// The lines of the `calls { ... }` whose policy was read already.
    calls_held: HashSet<usize>,
    /// Set while reading an `ensure`, the one place a `check` may stand.
    in_ensure: bool,
    /// The line of `name = match ...`, while its arms are read as an `if`.
    named_at: Option<usize>,
    f: &'a File,
    errs: Vec<String>,
    tools: HashSet<&'a str>,
    types: HashSet<&'a str>,
    /// Where the checker stands: the agents the workflows around have given
    /// their inputs, and whether this is a task of its own, whose agents
    /// are those of whoever runs it. What an agent named alone in an
    /// expression rests on.
    around: (Vec<String>, bool),
    /// The inputs of the workflow being read that are agents, and those
    /// among them whose own `on fail` its tasks rest on.
    handed: HashSet<String>,
    /// The loops around, innermost last: the names each gives a value to,
    /// and whether it is a `for ... parallel`, whose items have no order.
    loops: Vec<(HashSet<String>, bool)>,
    /// What a `break` or a `continue` would leave, innermost last: `None`
    /// for a `for` or a `repeat` it may leave, or why it may not (a
    /// `parallel` block, a `for ... parallel`, a `follow`).
    leave: Vec<Option<&'static str>>,
    /// The `stages` whose steps are looked at, and how much of `leave` is
    /// around them: a `go to` stands in no block of its own.
    stands_in: Vec<(&'a Stages, usize)>,
    /// What gives up on steps it has begun, around the step looked at (a
    /// way of a `race` that did not come in): an `undo` has no place there.
    given_up: Option<&'static str>,
    /// Inside so many `follow`s and `watch`es.
    looking: usize,
    /// Whether the step looked at stands in an `undo`.
    undoing: bool,
    /// Where each task stands, by its name: what can be read there, and the
    /// loops around. A test's `task` lines read the same.
    stands: HashMap<&'a str, Vec<Stand>>,
}

/// What can be read where a task stands, and the loops around it.
type Stand = (Scopes, Vec<(HashSet<String>, bool)>);

type Scopes = Vec<HashSet<String>>;

/// Whether what a sign-in says of someone may be a value of this type.
fn claimed(ty: &Type, f: &File) -> bool {
    match ty.solid() {
        Type::List(inner) => crate::endpoint::in_an_address(inner.solid(), f),
        ty => crate::endpoint::in_an_address(ty, f),
    }
}

/// The names under which the questions of these steps are answered.
fn asks_in(steps: &[Step]) -> Vec<String> {
    let mut out = vec![];
    for s in steps {
        match s {
            Step::Ask(a) => out.push(a.out_name.clone()),
            // A person who has the floor in it, or gives it, is asked.
            Step::Task(t) if t.people().is_some() => out.push(t.name.clone()),
            _ => {}
        }
        out.extend(s.blocks().into_iter().flat_map(asks_in));
    }
    out
}

/// What a condition on a signal may read: the signal, and what came with it.
fn with_it(name: &str) -> HashSet<String> {
    HashSet::from([name.to_string(), crate::attributes::key(name)])
}

/// Why a `poll` is not one: a task is looked at while it is waited for.
fn misses(poll: &str, waited: &str) -> Option<String> {
    let (least, most) = crate::span::POLL;
    let each = crate::expr::fine_ms(poll).filter(|ms| (least..=most).contains(ms));
    let Some(each) = each else {
        return Some("`poll` is between 100ms and 1h".into());
    };
    let whole = crate::expr::fine_ms(waited)?;
    (each >= whole).then(|| {
        format!("its task is looked at every {poll} (`poll`) and waited for {waited} (`timeout`): it would be given up before the first look")
    })
}

/// " (did you mean `x`?)" when a known name is one or two keystrokes away.
pub fn near<'c>(name: &str, known: impl Iterator<Item = &'c str>) -> String {
    fn distance(a: &str, b: &str) -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut before: Vec<usize> = vec![];
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut next = vec![i; b.len() + 1];
            for j in 1..=b.len() {
                next[j] = (row[j - 1] + usize::from(a[i - 1] != b[j - 1]))
                    .min(row[j] + 1)
                    .min(next[j - 1] + 1);
                // Two letters the wrong way round are one slip.
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    next[j] = next[j].min(before[j - 2] + 1);
                }
            }
            before = std::mem::replace(&mut row, next);
        }
        row[b.len()]
    }
    let known: Vec<&str> = known.filter(|k| *k != name).collect();
    // `digest::digest`, or `tidy::digest`, of a file that stands beside
    // `main.leash`.
    let last = name.rsplit_once("::").map(|(_, last)| last);
    if let Some(k) = last.filter(|l| known.contains(l)) {
        return format!(
            " (`{k}` is declared at the program's top, and has no path before its name: a file is a module only in a folder)"
        );
    }
    let best = (known.into_iter())
        .map(|k| (distance(name, k), k))
        .filter(|(d, k)| *d <= 2 && *d < k.chars().count().max(name.chars().count()))
        .min();
    match best {
        Some((_, k)) => format!(" (did you mean `{k}`?)"),
        None => String::new(),
    }
}

/// The events near what was written: the one meant, those of the same thing,
/// or what an event is about.
fn events_like(kind: &str) -> String {
    let (of, what) = kind.split_once('.').unwrap_or((kind, ""));
    let same = |k: &&str| k.split_once('.').is_some_and(|(o, _)| o == of);
    let ends = |k: &&str| {
        let last = k.rsplit('.').next().unwrap_or("");
        last == what || last == of
    };
    let of_it: Vec<&str> = EVENT_KINDS.iter().copied().filter(|k| same(k)).collect();
    let near = near(kind, EVENT_KINDS.iter().copied());
    // Of a thing with few events, they are all said: `tool.failed` is no
    // slip of the pen for `tool.called`.
    if !near.is_empty() && !(1..=12).contains(&of_it.len()) {
        return near;
    }
    let named: Vec<&str> = match of_it.is_empty() {
        true => EVENT_KINDS.iter().copied().filter(|k| ends(k)).collect(),
        false => of_it,
    };
    if named.is_empty() {
        let mut about: Vec<&str> = EVENT_KINDS
            .iter()
            .filter_map(|k| k.split('.').next())
            .collect();
        about.sort_unstable();
        about.dedup();
        return format!(
            ": an event is `<of what>.<what>`, as in `task.failed`; they are of {}",
            about.join(", ")
        );
    }
    let named: Vec<String> = named.iter().map(|k| format!("`{k}`")).collect();
    format!(". It writes {}", named.join(", "))
}

/// Every kind of event a run can write. A hook or a test that names another
/// would wait for something that never happens.
pub const EVENT_KINDS: [&str; 202] = [
    "account.asked",
    "tool.resent",
    crate::changing::KIND,
    "run.shown",
    "run.looked",
    "run.stopped",
    "runs.stopped",
    "run.spoken",
    "once.claimed",
    "once.found",
    "task.reused",
    "memory.read",
    "memory.written",
    "conversation.joined",
    "memory.recalled",
    "memory.forgotten",
    "knowledge.retrieved",
    "data.masked",
    "data.denied",
    "spotlight.applied",
    "rule.applied",
    "policy.applied",
    "limit.window",
    "clock.read",
    "rule.proposed",
    "output.fixed",
    "output.taken",
    "run.migrated",
    "run.spawned",
    "said",
    "wait.started",
    "wait.done",
    "call.failed",
    "fork.held",
    "call.done",
    "signal.emitted",
    "signal.sent",
    "signal.unsent",
    "signal.waiting",
    "until.waiting",
    "when.began",
    "until.held",
    "until.timeout",
    "signal.received",
    "signal.timeout",
    "follow.started",
    "follow.looked",
    "follow.done",
    "watch.looked",
    "watch.done",
    "metric.posted",
    "figures.read",
    "note.written",
    "uuid.made",
    "now.read",
    "events.counted",
    "random.drawn",
    "turn.given",
    "least.given",
    "worked.counted",
    "run.described",
    "step.marked",
    "present.read",
    "run.named",
    "version.read",
    "env.read",
    "text.sealed",
    "text.unsealed",
    "text.signed",
    "mark.checked",
    "payment.signed",
    "mandate.signed",
    "lock.waiting",
    "lock.taken",
    "lock.timeout",
    "lock.released",
    "lock.kept",
    "together.kept",
    "notes.read",
    "undo.ready",
    "undo.begun",
    "undo.stands",
    "undo.done",
    "undo.failed",
    "queue.put",
    "queue.taken",
    "queue.aside",
    "queue.released",
    "queue.looked",
    "queue.marked",
    "queue.handed",
    "queue.refused",
    "queue.counted",
    "queue.closed",
    "branch.taken",
    "repeat.round",
    "ask.timeout",
    "ask.escalated",
    "ask.moved",
    "work.moved",
    "ask.reached",
    "ask.claimed",
    "ask.begun",
    "ask.passed",
    "ask.released",
    "ask.noted",
    "ask.drafted",
    "ask.shared",
    "ask.suspended",
    "ask.resumed",
    "approval.skipped",
    "approval.queued",
    "approval.edited",
    "approval.decided",
    "run.started",
    "run.done",
    "run.forked",
    "run.failed",
    "run.cancelled",
    "run.paused",
    "run.resumed",
    "workflow.started",
    "workflow.done",
    "workflow.failed",
    "workflow.cancelled",
    "workflow.called",
    "workflow.returned",
    "workflow.waiting",
    "task.made",
    "workflow.made",
    "made.refused",
    "task.started",
    "task.attempt_failed",
    "task.attempt_interrupted",
    "task.attempt_resumed",
    "task.paused",
    "task.told",
    "task.escalated",
    "task.handed",
    "agent.rests",
    "service.rests",
    "task.done",
    "task.failed",
    "turn.asked",
    "agent.turn",
    "tool.called",
    "tool.returned",
    "tool.denied",
    "tool.broken",
    "tools.together",
    "task.backoff",
    "gate.blocked",
    "output.rejected",
    "ensure.passed",
    "ensure.failed",
    "should.asked",
    "should.unmet",
    "judge.voted",
    "judge.sampled",
    "task.candidate",
    "candidate.dropped",
    "fail.given",
    "candidate.picked",
    "loop.expanded",
    "item.failed",
    "item.came",
    "item.skipped",
    "loop.broke",
    "loop.tripped",
    "loop.enough",
    "loop.grew",
    "loop.closed",
    "listen.begun",
    "listen.round",
    "listen.over",
    "stage.begun",
    "stages.over",
    "branch.begun",
    "branch.skipped",
    "branch.stopped",
    "stop.said",
    "branch.settled",
    "branch.ended",
    "block.left",
    "race.won",
    "race.failed",
    "race.settled",
    "way.failed",
    "tries.spent",
    "turn.dropped",
    "context.summed",
    "context.trimmed",
    "item.ended",
    "ask.waiting",
    "ask.answered",
    "ask.done",
    "ask.rejected",
    "notify.sent",
    "hook.fired",
    "handler.called",
    "handler.failed",
    "budget.exceeded",
];

pub fn check(f: &File) -> Vec<String> {
    let mut c = Checker {
        calls_held: HashSet::new(),
        in_ensure: false,
        named_at: None,
        f,
        errs: vec![],
        tools: HashSet::new(),
        types: HashSet::new(),
        around: (vec![], false),
        handed: HashSet::new(),
        loops: vec![],
        leave: vec![],
        stands_in: vec![],
        given_up: None,
        looking: 0,
        undoing: false,
        stands: HashMap::new(),
    };
    for e in &f.tools {
        for n in e.names.iter().filter(|n| *n != EVERY) {
            if n == "submit" {
                c.errs.push(format!("line {}: `submit` is the name agents hand their result in with: a tool cannot take it", e.line));
            }
            let other = |name: &str| crate::brings::package_of(f, name).map(String::from);
            let from = other(&e.name).map(|p| (p, e)).or_else(|| {
                let mut before = f.tools.iter().filter(|x| x.names.contains(n));
                before.find_map(|x| other(&x.name).map(|p| (p, x)))
            });
            if !c.tools.insert(n) {
                if let Some((p, e)) = from {
                    let set = e.name.split_once("::").map_or("", |(_, s)| s);
                    c.errs.push(format!("line {}: tool `{n}` is declared twice, once by the package `{p}`: a tool's name is the whole program's. Give the package's another name here: `package {p} from ... {{ tools: [{set}({n} as {p}_{n})] }}`", e.line));
                    continue;
                }
                c.errs
                    .push(format!("line {}: tool `{n}` is declared twice: a tool's name is the whole program's, whichever file or set holds it, so give one of them another name (`use: [{n} as {}_{n}]` keeps the name its server knows it by)", e.line, e.name));
            }
        }
    }
    let mut texts = HashSet::new();
    for t in &f.texts {
        if !texts.insert(&t.name) || f.context.contains(&t.name) {
            c.err(
                t.line,
                format!("`{}` is already the name of something else", t.name),
            );
        }
    }
    // Before the agents: an input of one may be of a declared type.
    for t in &f.types {
        if matches!(
            t.name.as_str(),
            "Text"
                | "Int"
                | "Bool"
                | "Url"
                | "Audio"
                | "Image"
                | "Video"
                | "Document"
                | "Model3D"
                | "File"
                | "Approval"
                | "List"
                | "Map"
        ) {
            c.err(
                t.line,
                format!(
                    "`{}` is a type of the language: this one needs another name",
                    t.name
                ),
            );
        }
        // (The type of a set of `notes` is declared by them, and they say so.)
        if !c.types.insert(&t.name) && !t.name.ends_with(".notes") {
            c.errs.push(format!(
                "line {}: type `{}` is declared twice",
                t.line, t.name
            ));
        }
    }
    c.agents();
    for (line, m) in crate::skills::check(f) {
        c.err(line, m);
    }
    c.screens();
    for (line, m) in crate::tls::problems(f) {
        c.err(line, m);
    }
    c.with_what_tests_list(|c| c.tests());
    c.schedules();
    c.exposes();
    c.routes();
    c.webhooks();
    c.events_out();
    c.program_policy();
    c.of_its_runs();
    for (line, m) in crate::keep::check(f) {
        c.err(line, m);
    }
    for set in &f.shared_notes {
        for n in &set.notes {
            c.ty(&n.ty, n.line);
        }
    }
    for l in &f.locks {
        for (_, t) in &l.params {
            c.ty(t, l.line);
        }
    }
    for (line, m) in crate::lock::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::guards::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::memory::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::autonomy::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::policy_scope::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::once::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::reuse::check(f) {
        c.err(line, m);
    }
    for (line, m) in crate::data_policy::check(f)
        .into_iter()
        .chain(crate::egress::check(f))
        .chain(crate::hardening::check(f))
        .chain(crate::by_provider::check(f))
    {
        c.err(line, m);
    }
    for t in &f.types {
        if t.held.is.is_some() && !t.asks() && t.from.is_none() && t.held.known.is_empty() {
            let is = t
                .held
                .is
                .as_ref()
                .map(crate::expr::type_name)
                .unwrap_or_default();
            c.err(t.line, format!("`type {0} = {is}` says nothing that its values are held to: write what, `type {0} = {is} {{ require it ... else \"...\" }}`, or `{is}` where `{0}` is meant", t.name));
        }
        // What a caller may name a file of this machine by is told by its
        // type, and no condition looks into a file.
        fn of_the_engine(t: &Type) -> bool {
            match t {
                Type::List(i) | Type::Map(i) | Type::Optional(i) => of_the_engine(i),
                Type::Tuple(parts) => parts.iter().any(of_the_engine),
                Type::Agent | Type::Approval => true,
                t => crate::sent::is_file(t),
            }
        }
        if let Some(is) = t.held.is.as_ref().filter(|t| of_the_engine(t)) {
            let is = crate::expr::type_name(is);
            c.err(t.line, format!("`type {0} = {is}`: a file, an agent and an approval are held to nothing here. In a record they are, `type {0} {{ all: {is}  require ... }}`", t.name));
        }
        let bare = t.fields.is_empty() && t.choices.is_empty() && t.held.is.is_none();
        if let Some(from) = t.from.as_ref().filter(|_| bare) {
            c.err(t.line, format!("`type {} from {from:?}`: the file is read with the program's folder, and this program was given as a text alone", t.name));
        }
        // A type that is one of a few texts: each said once, none of them empty.
        let mut said = HashSet::new();
        for choice in t.choices.iter().chain(&t.held.known) {
            if choice.trim().is_empty() {
                c.err(
                    t.line,
                    format!("type `{}`: a choice cannot be an empty text", t.name),
                );
            } else if !said.insert(choice) {
                c.err(t.line, format!("type `{}` says {choice:?} twice", t.name));
            }
        }
        let mut fields = HashSet::new();
        for (name, ty) in &t.fields {
            c.ty(ty, t.line);
            if !fields.insert(name) {
                c.err(
                    t.line,
                    format!("type `{}` has two fields named `{name}`", t.name),
                );
            }
        }
    }
    c.recursive_types();
    c.errs.extend(crate::secrets::misplaced(f));
    // After the types: a rule may be about one of them.
    c.rules();
    c.team();
    c.tenant_decl();
    c.apis();
    c.dbs();
    c.contracts();
    let mut seen = HashSet::new();
    for w in &f.workflows {
        if !seen.insert(&w.name) {
            c.errs.push(format!(
                "line {}: workflow `{}` is declared twice",
                w.line, w.name
            ));
        }
        let mut scopes: Scopes = vec![f
            .context
            .iter()
            .cloned()
            .chain(f.texts.iter().map(|t| t.name.clone()))
            .chain(
                f.team
                    .iter()
                    .flat_map(|t| t.metrics.iter().map(|m| m.name.clone())),
            )
            // The day and the moment the run began, the same however often it is played.
            .chain(["today".to_string(), "started".to_string()])
            // The profile of the client business the run is for.
            .chain(f.tenant.iter().map(|_| "tenant".to_string()))
            .chain(w.body.notes.iter().map(|n| n.name.clone()))
            // The shared notes, each read by its name (`care.last_run`).
            .chain(f.shared_notes.iter().map(|s| s.name.clone()))
            // The signals that began the run, for a workflow that listens.
            .chain((!w.body.listens.is_empty()).then(|| "received".to_string()))
            .collect()];
        scopes.push(w.params.iter().map(|p| p.name.clone()).collect());
        for p in crate::attributes::given(w) {
            scopes[1].insert(crate::attributes::key(p));
        }
        let mut params = HashSet::new();
        for p in &w.params {
            c.ty(&p.ty, w.line);
            c.not_a_global(&p.name, w.line);
            if !params.insert(&p.name) {
                c.err(
                    w.line,
                    format!("workflow `{}` has two inputs named `{}`", w.name, p.name),
                );
            }
            if p.ty == Type::Agent {
                // Named where it works, it must say one thing.
                let last = |n: &str| n.rsplit("::").next().unwrap_or(n).to_string();
                if f.agents.iter().any(|a| last(&a.name) == p.name) {
                    c.err(
                        w.line,
                        format!(
                            "`{}`, an input of `{}`, is also the name of an agent: give the input another name",
                            p.name, w.name
                        ),
                    );
                }
            }
            // A default is a plain value: it cannot read what does not exist yet.
            if let Some(d) = &p.default {
                let before = c.errs.len();
                c.names(d, &vec![], &mut vec![], w.line);
                c.a_default_reads(before, &p.name, &w.params);
            }
        }
        c.handed = w
            .params
            .iter()
            .filter(|p| p.ty == Type::Agent)
            .map(|p| p.name.clone())
            .collect();
        // A workflow that names nobody is still started as someone: with
        // no `on fail` anywhere, a task is tried three times, then the run
        // fails with its reason and whoever started it is told (§11).
        // A task of its own takes its agent and its failure policy from the
        // workflow that runs it: that is checked where it is run.
        let inh = Inherited {
            has_agent: w.from_task,
            agent: None,
            bound: vec![],
            open: w.from_task,
            has_fail: w.from_task,
            can_decide: w.from_task,
            autonomy: Autonomy::Auto,
            access: None,
            of: "",
        };
        c.workflow(w, &mut scopes, inh);
    }
    // After the workflows: a script reads what stands where its task does.
    c.with_what_tests_list(|c| c.test_names());
    for (line, why) in crate::deep::rings(f) {
        c.err(line, why);
    }
    c.errs
}

impl<'a> Checker<'a> {
    /// `against brain: [a, b]`: an input of the workflow that holds an
    /// agent, no other way given to it, and agents that exist and need
    /// nothing handed to them.
    fn against(&mut self, ev: &'a EvalDecl, ag: &'a Against, what: &str) {
        if let Some(w) = self.f.workflow(&ev.workflow) {
            match w.params.iter().find(|p| p.name == ag.input) {
                None => self.err(
                    ev.line,
                    format!(
                        "{what}: `against {}`, and `{}` has no such input (it takes {})",
                        ag.input,
                        ev.workflow,
                        if w.params.is_empty() {
                            "none".to_string()
                        } else {
                            w.params
                                .iter()
                                .map(|p| format!("`{}`", p.name))
                                .collect::<Vec<_>>()
                                .join(", ")
                        }
                    ),
                ),
                Some(p) if !matches!(p.ty, Type::Agent) => self.err(
                    ev.line,
                    format!(
                        "{what}: `against {}` hands agents to an input of type `Agent`, and `{}` is a {}",
                        ag.input,
                        ag.input,
                        crate::expr::type_name(&p.ty)
                    ),
                ),
                Some(_) => {}
            }
        }
        if ev.args.iter().any(|(n, _)| n == &ag.input) {
            self.err(
                ev.line,
                format!(
                    "{what}: `{}` is given by `against`; take it out of `run`",
                    ag.input
                ),
            );
        }
        if ag.agents.len() < 2 {
            self.err(
                ev.line,
                format!("{what}: `against` sets two agents or more side by side"),
            );
        }
        let mut seen = HashSet::new();
        for name in &ag.agents {
            if !seen.insert(name) {
                self.err(ev.line, format!("{what}: `against` names `{name}` twice"));
            }
            match self.f.agent(name) {
                None => {
                    let hint = near(name, self.f.agents.iter().map(|a| a.name.as_str()));
                    self.err(
                        ev.line,
                        format!("{what}: `against` names `{name}`, which is not an agent{hint}"),
                    );
                }
                Some(a) if a.required() > 0 => self.err(
                    ev.line,
                    format!(
                        "{what}: `against` names `{name}`, which takes inputs (`{}`): give them defaults, or name it in the `run` as `{name}(...)`",
                        a.signature()
                    ),
                ),
                Some(_) => {}
            }
        }
    }
}

impl<'a> Checker<'a> {
    /// An `eval live` reads the runs of a workflow that exists, with an agent
    /// of the program, and says each criterion once.
    fn live_evals(&mut self) {
        let mut seen = HashSet::new();
        for ev in &self.f.live_evals {
            let what = format!("eval live \"{}\"", ev.name);
            if !seen.insert(&ev.name) {
                self.err(ev.line, format!("{what} is declared twice"));
            }
            if !ev.workflow.is_empty() && self.f.workflow(&ev.workflow).is_none() {
                self.err(ev.line, format!("{what}: no workflow `{}`", ev.workflow));
            }
            if !self.f.agents.iter().any(|a| a.name == ev.judge) {
                self.err(
                    ev.line,
                    format!("{what}: no agent `{}` to judge with", ev.judge),
                );
            }
            let mut names = HashSet::new();
            for c in &ev.criteria {
                if !names.insert(&c.name) {
                    self.err(
                        ev.line,
                        format!("{what}: score \"{}\" is given twice", c.name),
                    );
                }
                if c.criterion.trim().is_empty() {
                    self.err(
                        ev.line,
                        format!("{what}: score \"{}\" asks nothing", c.name),
                    );
                }
            }
        }
    }

    /// An eval names a workflow it may start, inputs it has, a role of the
    /// program, questions the program asks, and scores read on `case` and
    /// `result` alone.
    fn evals(&mut self, asks: &HashSet<&str>) {
        let mut seen = HashSet::new();
        for ev in &self.f.evals {
            let what = format!("eval \"{}\"", ev.name);
            if !seen.insert(&ev.name) {
                self.err(ev.line, format!("{what} is declared twice"));
            }
            if !ev.role.is_empty() {
                self.role(&ev.role, ev.line);
            }
            match self.f.workflow(&ev.workflow) {
                None => self.err(ev.line, format!("{what}: no workflow `{}`", ev.workflow)),
                Some(w) => {
                    if let Some(why) = w.not_startable() {
                        self.err(ev.line, format!("{what}: {why}"));
                    }
                    for (arg, _) in &ev.args {
                        if !w.params.iter().any(|p| &p.name == arg) {
                            self.err(
                                ev.line,
                                format!("{what}: `{}` has no input `{arg}`", ev.workflow),
                            );
                        }
                    }
                }
            }
            if let Some(ag) = &ev.against {
                self.against(ev, ag, &what);
            }
            for (n, _, _) in &ev.answers {
                if !asks.contains(n.as_str()) {
                    self.err(ev.line, format!("{what}: nothing asks `{n}`"));
                }
            }
            let mut names = HashSet::new();
            for sc in &ev.scores {
                if !names.insert(&sc.name) {
                    self.err(
                        ev.line,
                        format!("{what}: score \"{}\" is given twice", sc.name),
                    );
                }
            }
            // What each expression may read: the case, and for a score the
            // run's result, besides what every step can read.
            // An agent is a value of the whole program: an eval hands one to
            // the workflow to compare two models on the same cases.
            let globals: HashSet<String> = self
                .f
                .texts
                .iter()
                .map(|t| t.name.clone())
                .chain(self.f.agents.iter().map(|a| a.name.clone()))
                .collect();
            let read = |e: &Expr, allowed: &[&str], line: usize, me: &mut Self| {
                let mut out = vec![];
                crate::expr::reads(e, &mut vec![], &mut out);
                let mut strange = false;
                for n in out {
                    if !allowed.contains(&n.as_str()) && !globals.contains(&n) && n != "none" {
                        strange = true;
                        me.err(
                            line,
                            format!("{what}: `{n}` is not known here (an eval reads `case`, and a score `result` too, and what a `run ... -> name` says)"),
                        );
                    }
                }
                // The functions it calls are there, with what they take.
                if !strange {
                    let here = allowed.iter().map(|n| n.to_string());
                    let scopes = vec![here.chain(globals.iter().cloned()).collect()];
                    me.names(e, &scopes, &mut vec![], line);
                }
            };
            for (_, e) in &ev.args {
                read(e, &["case"], ev.line, self);
            }
            for (_, _, v) in &ev.answers {
                if let Some(e) = v {
                    read(e, &["case"], ev.line, self);
                }
            }
            match &ev.cases {
                EvalCases::List(e) => read(e, &[], ev.line, self),
                EvalCases::File(_) => {}
                EvalCases::Run(m) => {
                    let its = format!("{what}: `cases from run {}(...)`", m.workflow);
                    self.played_beside(m, &its);
                    for (_, e) in &m.args {
                        read(e, &[], m.line, self);
                    }
                    let gives = self.f.workflow(&m.workflow).map(|w| w.out_type.clone());
                    if let Some(ty) = gives.filter(|t| !matches!(t, Type::List(_) | Type::Json)) {
                        self.err(
                            m.line,
                            format!(
                                "{its}: the cases are a list, `-> List<Case>`, and it gives {}",
                                crate::expr::a_type(&ty)
                            ),
                        );
                    }
                }
            }
            // What a workflow says of a run has a name, which what stands
            // below it reads.
            let mut may = vec!["case", "result"];
            for m in &ev.measures {
                let its = format!("{what}: `run {}(...) -> {}`", m.workflow, m.name);
                if may.contains(&m.name.as_str()) || globals.contains(&m.name) {
                    self.err(
                        m.line,
                        format!(
                            "{its}: `{}` is taken: give what it says another name",
                            m.name
                        ),
                    );
                }
                self.played_beside(m, &its);
                for (_, e) in &m.args {
                    read(e, &may, m.line, self);
                }
                may.push(&m.name);
            }
            for sc in &ev.scores {
                read(&sc.cond, &may, sc.line, self);
                if let Some(e) = &sc.because {
                    read(e, &may, sc.line, self);
                }
            }
        }
    }

    /// A workflow an eval plays besides the one it measures is there, may be
    /// begun, and is given what it needs.
    fn played_beside(&mut self, m: &Measure, its: &str) {
        if let Some(role) = &m.role {
            self.role(role, m.line);
        }
        match self.f.workflow(&m.workflow) {
            None => {
                let all = self.f.workflows.iter().map(|w| w.name.as_str());
                let hint = near(&m.workflow, all);
                self.err(m.line, format!("{its}: no workflow `{}`{hint}", m.workflow));
            }
            Some(w) => {
                if let Some(why) = w.not_startable() {
                    self.err(m.line, format!("{its}: {why}"));
                }
                self.inputs_given(w, &m.args, m.line, its);
            }
        }
    }

    /// What a workflow is begun with holds what it needs, and nothing it does
    /// not have.
    fn inputs_given(&mut self, w: &Workflow, args: &[(String, Expr)], line: usize, what: &str) {
        let names = || w.params.iter().map(|p| p.name.as_str());
        for (arg, _) in args {
            if !w.params.iter().any(|p| &p.name == arg) {
                let hint = near(arg, names());
                self.err(
                    line,
                    format!("{what}: `{}` has no input `{arg}`{hint}", w.name),
                );
            }
        }
        for p in &w.params {
            let may_miss = p.default.is_some() || matches!(p.ty, Type::Optional(_));
            if !may_miss && !args.iter().any(|(n, _)| n == &p.name) {
                self.err(line, format!("{what}: `{}` needs `{}`", w.name, p.name));
            }
        }
    }

    /// Why `previous(...)` cannot stand here, if it cannot: it takes one
    /// name, one the loop around it gives a value to, in a loop whose
    /// rounds or items come one after the other.
    fn previous_refused(&self, args: &[Expr]) -> Option<String> {
        let [Expr::Var(n)] = args else {
            return Some("`previous` takes one name: `previous(note)`".into());
        };
        // The nearest loop around that gives the name a value.
        match self.loops.iter().rev().find(|(b, _)| b.contains(n)) {
            _ if self.loops.is_empty() => Some(format!("`previous({n})` is what `{n}` was a round or an item before: it stands inside a `repeat` or a `for`")),
            Some((_, true)) => Some(format!("`previous({n})`: the items of a `for ... parallel` come in no order, so none is the one before (take `parallel` away to chain them)")),
            None => Some(format!("`previous({n})`: no step of the loops around gives `{n}` a value (one inside an `if` or a loop of its own is gone when the round or the item ends)")),
            _ => None,
        }
    }

    /// The policy speaks of tools, roles and prices that exist: a line that
    /// could never apply protects nothing and is refused.
    fn program_policy(&mut self) {
        let known = |c: &Self, pattern: &str| crate::whole::speaks_of(c.f, pattern);
        // The program's gates, and those of the policy of an agent: the
        // second kind is looked at for its tools by `policy_scope::check`.
        let mut gates: Vec<(&'a Hook, usize, bool)> = self
            .f
            .policy_gates
            .iter()
            .zip(&self.f.policy_gate_lines)
            .map(|(h, l)| (h, *l, true))
            .collect();
        for ap in &self.f.agent_policies {
            gates.extend(ap.gates.iter().map(|(h, l)| (h, *l, false)));
        }
        for (h, line, program) in gates {
            let line = &line;
            if let Hook::Gate(pattern, cond, _) = h {
                // Read at every tool call of every workflow: only what
                // exists everywhere, the context and the imported texts, the
                // team's figures, and the engine's clock of business hours.
                let scopes: Scopes = vec![self
                    .f
                    .context
                    .iter()
                    .cloned()
                    .chain(self.f.texts.iter().map(|t| t.name.clone()))
                    .chain(
                        self.f
                            .team
                            .iter()
                            .flat_map(|t| t.metrics.iter().map(|m| m.name.clone())),
                    )
                    .chain(crate::policy_scope::hours_in(cond))
                    .chain(self.f.tenant.iter().map(|_| "tenant".to_string()))
                    .collect()];
                let before = self.errs.len();
                self.names(cond, &scopes, &mut vec![], *line);
                self.a_gate_reads(before, pattern, "the context, the imported texts, the team's figures and `business_hours(...)`: it stands before every run");
                if program && !known(self, pattern) {
                    self.err(*line, format!("policy: `{pattern}` matches no declared tool (write `set.tool` or `set.*`)"));
                }
            }
        }
        for rule in &self.f.policy {
            match rule {
                Policy::VerifiedOnly(_)
                | Policy::IdempotentRetries(_)
                | Policy::KeepJournals(..)
                | Policy::KeepLast(..)
                | Policy::KeepState(..)
                | Policy::SignJournals(..) => {}
                Policy::Migrate(_, only, line) => {
                    let mut seen = HashSet::new();
                    for w in only {
                        if self.f.workflow(w).is_none() {
                            let hint = near(w, self.f.workflows.iter().map(|x| x.name.as_str()));
                            self.err(
                                *line,
                                format!("policy: `migrate waiting runs ... for {w}`: no workflow of that name{hint}"),
                            );
                        } else if !seen.insert(w.clone()) {
                            self.err(
                                *line,
                                format!("policy: `migrate waiting runs` names `{w}` twice"),
                            );
                        }
                    }
                }
                // Looked at with the policy of agents (`policy_scope::check`).
                Policy::Counted(_) | Policy::Duty(_) => {}
                Policy::Redact(kinds, _, line) => {
                    for k in kinds {
                        if crate::redact::Kind::of(k).is_none() {
                            let all: Vec<&str> =
                                crate::redact::KINDS.iter().map(|k| k.word()).collect();
                            self.err(
                                *line,
                                format!(
                                    "policy: `redact {k}`: the engine knows {}",
                                    all.join(", ")
                                ),
                            );
                        }
                    }
                }
                // Its tool and its role are looked at with the duty it may
                // carry (`policy_scope::check`), once.
                Policy::Approve(..) => {}
                Policy::LimitCalls(pattern, n, line) => {
                    if !known(self, pattern) {
                        self.err(*line, format!("policy: `{pattern}` matches no declared tool (write `set.tool` or `set.*`)"));
                    }
                    if *n < 0 {
                        self.err(*line, "policy: a limit is zero or more".into());
                    }
                }
                Policy::LimitTotal(tool, input, n, line, money) => {
                    match self.f.contract(tool).filter(|_| known(self, tool)) {
                        None if !known(self, tool) => self.err(
                            *line,
                            format!("policy: `{tool}` is no declared tool (write `set.tool.input`)"),
                        ),
                        None => self.err(
                            *line,
                            format!("policy: `{tool}` has no contract, so there is no `{input}` to add up: give it one"),
                        ),
                        Some(c) => match c.inputs.iter().find(|(i, _)| i == input) {
                            Some((_, t)) => {
                                if let Err(why) = crate::policy_scope::total_fits(t, money) {
                                    self.err(*line, format!("policy: `{input}` of `{tool}` {why}"));
                                }
                            }
                            None => {
                                let hint = near(input, c.inputs.iter().map(|(i, _)| i.as_str()));
                                self.err(
                                    *line,
                                    format!("policy: `{tool}` takes no `{input}`{hint}"),
                                )
                            }
                        },
                    }
                    if *n < 0 {
                        self.err(*line, "policy: a limit is zero or more".into());
                    }
                }
                Policy::LimitTurns(n, line) => {
                    if *n < 1 {
                        self.err(*line, "policy: a run needs at least one turn".into());
                    }
                }
                Policy::LimitTokens(side, n, line) => {
                    if *n < 1 {
                        self.err(
                            *line,
                            format!(
                                "policy: `limit tokens` is at least 1 ({} tokens)",
                                side.word()
                            ),
                        );
                    }
                }
                Policy::LimitRun(which, n, line) => {
                    if n.is_some_and(|n| n < 1) {
                        self.err(
                            *line,
                            format!(
                                "policy: `limit {}` is at least 1, or `unlimited`",
                                which.word()
                            ),
                        );
                    }
                }
                Policy::LimitMoney(_, currency, _, _, line) => {
                    let priced: Vec<&str> = self
                        .f
                        .agents
                        .iter()
                        .filter_map(|a| a.price.as_ref().map(|p| p.2.as_str()))
                        .collect();
                    if !priced.contains(&currency.as_str()) {
                        self.err(
                            *line,
                            format!("policy: no agent has a `price` in {currency}, so this limit could never be measured"),
                        );
                    }
                    // Money that is not counted cannot be limited.
                    if let Some(a) = self.f.agents.iter().find(|a| a.price.is_none()) {
                        self.err(
                            *line,
                            format!("policy: agent `{}` has no `price`: what it spends would escape the limit", a.name),
                        );
                    }
                }
            }
        }
    }

    /// A rule is a plain condition on what it is given: no tool, no model,
    /// nothing read from around it, and never itself.
    fn rules(&mut self) {
        let mut seen = HashSet::new();
        for n in &self.f.failures {
            if !seen.insert(&n.name) {
                self.err(n.line, format!("`failures {}` is declared twice", n.name));
            }
        }
        let until = crate::keep::until_rules(self.f);
        let made: HashSet<&str> = (self.f.made()).map(|(_, m)| m.rule.as_str()).collect();
        let mut seen = HashSet::new();
        for r in &self.f.rules {
            if !seen.insert(&r.name) {
                self.err(r.line, format!("rule `{}` is declared twice", r.name));
            }
            if crate::math::reserved(&r.name) {
                self.err(
                    r.line,
                    format!(
                        "`{}` is a function of the language: choose another name",
                        r.name
                    ),
                );
            }
            for p in &r.params {
                self.ty(&p.ty, r.line);
            }
            let mut scopes: Scopes = vec![r.params.iter().map(|p| p.name.clone()).collect()];
            // What is sent may be a text the program has in a file.
            if made.contains(r.name.as_str()) {
                scopes.push(self.f.texts.iter().map(|t| t.name.clone()).collect());
            }
            // A rule that says when carried work is ready may read the
            // application through a tool: it is asked of items, not of runs.
            self.in_ensure = until.contains(&r.name);
            self.names(&r.body, &scopes, &mut vec![], r.line);
            self.in_ensure = false;
        }
        self.fns_and_enums();
        fn asks<'b>(e: &'b Expr, out: &mut Vec<&'b str>) {
            match e {
                Expr::Rule(n, args) => {
                    out.push(n);
                    args.iter().for_each(|a| asks(a, out));
                }
                Expr::Binary(l, _, r) => {
                    asks(l, out);
                    asks(r, out);
                }
                Expr::Not(o) | Expr::Neg(o) | Expr::Field(o, _) => asks(o, out),
                Expr::Call(o, _, args) => {
                    asks(o, out);
                    for a in args {
                        let (Arg::Lambda(_, x) | Arg::Expr(x)) = a;
                        asks(x, out);
                    }
                }
                Expr::List(items) | Expr::Tuple(items) => items.iter().for_each(|a| asks(a, out)),
                _ => {}
            }
        }
        for r in &self.f.rules {
            // Follow what it asks; coming back to itself would never end.
            let (mut todo, mut met) = (vec![], HashSet::new());
            asks(&r.body, &mut todo);
            let mut circular = false;
            while let Some(n) = todo.pop() {
                if n == r.name {
                    circular = true;
                    break;
                }
                if met.insert(n) {
                    if let Some(next) = self.f.rule(n) {
                        asks(&next.body, &mut todo);
                    }
                }
            }
            if circular {
                self.err(r.line, format!("rule `{}` asks itself", r.name));
            }
        }
    }

    /// A shop (`ucp:`): what pays says what is paid, so that the policy, its
    /// limits and whoever approves see the amount, and the engine holds the
    /// shop to it.
    fn shop(&mut self, e: &'a Endpoint) {
        for t in &e.contracts {
            if t.inputs.iter().any(|(n, _)| n == "meta") {
                self.err(
                    t.line,
                    format!(
                        "tool `{}` takes `meta`: the engine writes it for a shop (`ucp:`), leave it out",
                        t.name
                    ),
                );
            }
        }
        let paying = e
            .names
            .iter()
            .find(|n| e.remote_name(n) == crate::ucp::COMPLETE);
        let contract = e
            .contracts
            .iter()
            .find(|t| e.remote_name(&t.name) == crate::ucp::COMPLETE);
        self.mandate(e, contract);
        let line = match (contract, paying) {
            (Some(t), _)
                if t.inputs
                    .contains(&(crate::ucp::TOTAL.to_string(), Type::Money)) =>
            {
                return
            }
            (Some(t), _) => t.line,
            (None, Some(_)) => e.line,
            _ => return,
        };
        self.err(
            line,
            "`complete_checkout` pays: write what it takes, with `total: Money` among it (`tool complete_checkout(id: Text, total: Money, checkout: Payment) -> Checkout once by id \"...\"`). The policy, its limits and who approves read it, and the engine completes the checkout only if the shop asks just that".into(),
        );
    }

    /// A purchase that is signed for: `complete_checkout` shows what is
    /// bought, and a person is always asked.
    fn mandate(&mut self, e: &'a Endpoint, pays: Option<&'a ApiTool>) {
        const TERMS: &str = crate::ap2::TERMS;
        let shown = pays.and_then(|t| t.inputs.iter().find(|(n, _)| n == TERMS));
        let Some(m) = &e.mandate else {
            if let (Some(t), Some(_)) = (pays, shown) {
                self.err(t.line, format!("tool `{}` takes `{TERMS}`, which is for whoever approves and is never sent: it goes with a `mandate {{ ... }}`", t.name));
            }
            return;
        };
        let Some(t) = pays else {
            self.err(
                m.line,
                format!(
                    "`{}` signs for what is bought (`mandate`), and has no `complete_checkout`",
                    e.name
                ),
            );
            return;
        };
        let lists = |ty: &Type| match ty.solid() {
            Type::Named(n) => self
                .f
                .type_decl(n)
                .is_some_and(|d| d.fields.iter().any(|(f, _)| f == "line_items")),
            _ => false,
        };
        if !shown.is_some_and(|(_, ty)| lists(ty)) {
            self.err(
                t.line,
                format!("tool `{}` is signed for (`mandate`): write `{TERMS}: Checkout` among what it takes, a type with the shop's `line_items`. Whoever approves sees it, the engine holds the shop's signed checkout to it, and it is not sent", t.name),
            );
        }
        let full = format!("{}.{}", e.name, t.name);
        if !crate::policy_scope::needs(self.f, None, &full).is_empty() {
            return;
        }
        let rules = crate::autonomy::rules_for(self.f, &full);
        let alone = rules.iter().flat_map(|r| &r.arms).find(|arm| {
            matches!(
                arm.level,
                crate::ast::Level::Auto | crate::ast::Level::Notify
            )
        });
        let asks = rules
            .iter()
            .flat_map(|r| &r.arms)
            .any(|arm| matches!(arm.level, crate::ast::Level::Ask(_)));
        if let Some(arm) = alone {
            self.err(arm.line, format!("`{full}` is signed for (`mandate`), which says that a person agreed: no call of it goes alone. Have one asked each time (`approve tool_call {full} by buyer`), or take the `mandate` away"));
        } else if !asks {
            self.err(t.line, format!("`{full}` is signed for (`mandate`), which says that a person agreed: the policy asks one each time (`approve tool_call {full} by buyer`)"));
        }
    }

    /// What the program says of its tools, and, under `tools verified only`,
    /// that it says it of every one of them.
    fn contracts(&mut self) {
        // `leash` is the set the engine's own tools live in: a set of the
        // program's under that name would be answered by the engine.
        let taken: Vec<usize> = self
            .f
            .tools
            .iter()
            .filter(|e| !e.builtin)
            .chain(&self.f.handler_sets)
            .filter(|e| e.name == crate::builtin::SET)
            .map(|e| e.line)
            .collect();
        for line in taken {
            self.err(
                line,
                "`leash` is the name of the engine's own tools (`use tools { ... }`): give this set another name".into(),
            );
        }
        // A handler is the application's code, called for a hook: it is not
        // a tool, and a contract on it would hold nothing.
        for h in &self.f.handler_sets {
            if let Some(t) = h.contracts.first() {
                self.err(
                    t.line,
                    format!(
                        "`{}` is in `handlers {}`: a contract is for a tool of a `tools` or `api` block",
                        t.name, h.name
                    ),
                );
            }
        }
        for e in &self.f.tools {
            if let Some(l) = &e.login {
                let how = if l.digest { "digest" } else { "basic" };
                for (there, other) in [
                    (e.key.is_some(), "key"),
                    (e.oauth.is_some(), "oauth"),
                    (e.header.is_some(), "header"),
                    (e.query.is_some(), "query"),
                    (e.cookie.is_some(), "cookie"),
                ] {
                    if there {
                        self.err(
                            l.line,
                            format!("`{}` has both `{how}` and `{other}`: a service is asked with a name and a password, or with a key", e.name),
                        );
                    }
                }
                if e.command.is_some() {
                    self.err(
                        l.line,
                        format!("`{}` is started on this machine: it is not signed in to, it is given its keys with `env: [...]`", e.name),
                    );
                }
            }
            if let Some(s) = &e.signed {
                let word = s.word;
                for (there, other) in [
                    (e.key.is_some(), "key"),
                    (e.oauth.is_some(), "oauth"),
                    (e.login.as_ref().is_some_and(|l| l.digest), "digest"),
                    (e.login.as_ref().is_some_and(|l| !l.digest), "basic"),
                    (e.header.is_some(), "header"),
                    (e.query.is_some(), "query"),
                    (e.cookie.is_some(), "cookie"),
                    (e.x402.is_some(), "x402"),
                ] {
                    if there {
                        self.err(
                            s.line,
                            format!("`{}` has both `{word}` and `{other}`: its requests are signed, or they carry a key", e.name),
                        );
                    }
                }
                if e.command.is_some() {
                    self.err(
                        s.line,
                        format!("`{}` is started on this machine: no request is signed for it, it is given its keys with `env: [...]`", e.name),
                    );
                }
                if let Some(why) = crate::clouds::unsaid(s, e.url.as_deref()) {
                    self.err(s.line, format!("`{}`: {why}", e.name));
                }
            }
            if e.per_run() {
                self.each_their_own(e, e.line);
            }
            if let Some(o) = &e.oauth {
                if o.each {
                    self.each_their_own(e, o.line);
                }
                if o.discovers {
                    self.says_who(e, o.line);
                }
                if e.key.is_some() {
                    self.err(
                        o.line,
                        format!(
                            "`{}` has both `key` and `oauth`: a service is sent a key of the program's, or the token of a sign-in",
                            e.name
                        ),
                    );
                }
                if e.command.is_some() {
                    self.err(
                        o.line,
                        format!(
                            "`{}` is started on this machine: it is not signed in to, it is given its keys with `env: [...]`",
                            e.name
                        ),
                    );
                }
            }
            if let Some(x) = &e.x402 {
                let mut pays = false;
                for t in e.apis.iter().chain(&e.contracts) {
                    let Some((_, ty)) = t.inputs.iter().find(|(n, _)| n == crate::x402::PAY) else {
                        continue;
                    };
                    pays = true;
                    if *ty != Type::Money {
                        self.err(
                            t.line,
                            format!(
                                "tool `{}`: `pay` is the most a call may cost (`x402`), so it is a Money",
                                t.name
                            ),
                        );
                    }
                }
                if !pays {
                    self.err(
                        x.line,
                        format!(
                            "`{}` is paid by the call, and none of its tools says what a call may cost: give one `pay: Money` (`tool quote(symbol: Text, pay: Money) -> Quote ...`). The policy, its limits and who approves read it",
                            e.name
                        ),
                    );
                }
            }
            if e.ucp.is_some() {
                self.shop(e);
            } else if let Some(m) = &e.mandate {
                self.err(
                    m.line,
                    format!("`{}` has a `mandate` and is no shop: `ucp: \"https://...\"` says that it is one, and who buys", e.name),
                );
            }
            let mut names = HashSet::new();
            for t in &e.contracts {
                if !names.insert(&t.name) {
                    self.err(
                        t.line,
                        format!("tools `{}` has two tools named `{}`", e.name, t.name),
                    );
                }
                // The agent is shown the program's words for the tool, never
                // the server's: so the words must be there.
                if t.describe.trim().is_empty() {
                    self.err(
                        t.line,
                        format!(
                            "tool `{}` does not say what it does, in quotes after its type (`-> Text \"What it gives\"`) or as `describe: \"...\"` in its `{{ }}`: it is what the agent is told of it, in place of what the server says",
                            t.name
                        ),
                    );
                }
                if !t.has_input {
                    self.err(
                        t.line,
                        format!(
                            "tool `{}` has no `input {{ ... }}`: what it takes, and nothing else (`input {{}}` for a tool that takes nothing)",
                            t.name
                        ),
                    );
                }
            }
            for (line, why) in crate::hosts::of_a_server(self.f, e) {
                self.err(line, why);
            }
            for t in &e.contracts {
                self.call_of_a_server(e, t);
            }
            for t in e.contracts.iter().filter(|t| t.is_asked()) {
                match t.is_resource() {
                    true => self.resource(e, t),
                    false => self.asked(e, t),
                }
            }
            for t in e.apis.iter().chain(&e.contracts) {
                if let Some(by) = &t.once_by {
                    let mut path = by.split('.');
                    let first = path.next().unwrap_or(by);
                    let mut of = t.inputs.iter().find(|(n, _)| n == first).map(|(_, ty)| ty);
                    if of.is_none() {
                        self.err(
                            t.line,
                            format!(
                                "tool `{}` is done `once by {by}`, and takes no `{first}`{}",
                                t.name,
                                near(first, t.inputs.iter().map(|(n, _)| n.as_str()))
                            ),
                        );
                    }
                    // `once by bill.number`: a field of what it is given,
                    // which is there in every call.
                    for name in path {
                        let Some(ty) = of else { break };
                        let d = match self.f.under(ty) {
                            Type::Named(n) => self.f.type_decl(n),
                            _ => None,
                        };
                        let fields = d.map_or(&[][..], |d| &d.fields[..]);
                        of = fields.iter().find(|(f, _)| f == name).map(|(_, ty)| ty);
                        if of.is_none() {
                            let has = near(name, fields.iter().map(|(f, _)| f.as_str()));
                            self.err(
                                t.line,
                                format!(
                                    "tool `{}` is done `once by {by}`: `{}` has no field `{name}`{has}",
                                    t.name,
                                    crate::expr::type_name(ty)
                                ),
                            );
                        }
                    }
                }
                let mut given = HashSet::new();
                for (name, ty) in &t.inputs {
                    if !given.insert(name) {
                        self.err(
                            t.line,
                            format!("tool `{}` has two inputs named `{name}`", t.name),
                        );
                    }
                    self.ty(ty, t.line);
                    // What it is where a call leaves it out: a plain value.
                    let Some((_, d)) = t.defaults.iter().find(|(n, _)| n == name) else {
                        continue;
                    };
                    let held = crate::expr::plain_value(d, self.f)
                        .map_err(|m| format!("is a plain value: {m}"))
                        .and_then(|v| crate::expr::conform(&v, ty, self.f));
                    if let Err(m) = held {
                        self.err(
                            t.line,
                            format!("tool `{}`: the default of `{name}`: {m}", t.name),
                        );
                    }
                }
                if let Some(ty) = &t.output {
                    self.ty(ty, t.line);
                }
                self.made(e, t);
            }
        }
        let Some(line) = self.f.policy.iter().find_map(|r| match r {
            Policy::VerifiedOnly(line) => Some(*line),
            _ => None,
        }) else {
            return;
        };
        // A test calls a tool when it scripts an agent calling it. A tool no
        // agent is offered is only ever called by the engine (a `call`, a
        // `check`): for that one, a test that says what it answers will do.
        // Saying what a tool answers, and never having anyone call it, tests
        // nothing.
        fn offered<'x>(steps: &'x [Step], out: &mut HashSet<&'x str>) {
            for s in steps {
                match s {
                    Step::Task(t) => out.extend(t.tools.iter().map(String::as_str)),
                    Step::Workflow(w) => offered(&w.body.steps, out),
                    other => other.blocks().into_iter().for_each(|b| offered(b, out)),
                }
            }
        }
        let mut agents_have = HashSet::new();
        for w in &self.f.workflows {
            offered(&w.body.steps, &mut agents_have);
        }
        let steps = || {
            let runs = self.f.tests.iter().flat_map(|t| t.plays());
            runs.flat_map(|t| &t.steps)
        };
        let scripted: HashSet<&str> = steps()
            .flat_map(|s| match s {
                TestStep::Task(_, attempts, _) => attempts
                    .iter()
                    .flat_map(|a| a.calls.iter().map(|(n, _)| n.as_str()))
                    .collect(),
                _ => vec![],
            })
            .collect();
        let answered: HashSet<&str> = steps()
            .filter_map(|s| match s {
                TestStep::Tool(n, _, _) => Some(n.as_str()),
                _ => None,
            })
            .collect();
        let tested = |name: &str| {
            scripted.contains(name) || (answered.contains(name) && !agents_have.contains(name))
        };
        let mut missing = vec![];
        // The engine's own tools are verified by being the engine's: nothing
        // is served, and they are tested with it.
        for e in self.f.tools.iter().filter(|e| !e.builtin && !e.workflows) {
            let api = !e.apis.is_empty();
            if e.all {
                missing.push(format!("`{}.*` is all its server lists (`use: all`), and nobody has read what that is: name the tools in `use: [...]`, each with a contract", e.name));
            }
            for name in e.names.iter().filter(|n| *n != EVERY) {
                let full = format!("{}.{name}", e.name);
                let contract = e.apis.iter().chain(&e.contracts).find(|t| &t.name == name);
                let mut lacks = vec![];
                match contract {
                    None => lacks.push(
                        "a contract (`tool name { describe: \"...\" input { ... } output: Type }`)"
                            .to_string(),
                    ),
                    Some(t) => {
                        if t.describe.trim().is_empty() {
                            lacks.push("a `describe`".to_string());
                        }
                        if t.output.is_none() {
                            lacks.push("an `output` type".to_string());
                        }
                    }
                }
                if !api
                    && !e.cli
                    && !e.hub
                    // Nothing its server says of a resource is told to an agent.
                    && !contract.is_some_and(ApiTool::is_asked)
                    && !self.f.locking
                    && !self.f.lock.as_ref().is_some_and(|l| l.contains_key(&full))
                {
                    lacks.push("an entry in tools.lock (`leash tools lock`)".to_string());
                }
                if !tested(name) {
                    lacks.push(if agents_have.contains(name.as_str()) {
                        format!("a test in which an agent calls it (`task ... calls {name}(...)`)")
                    } else {
                        format!("a test that says what it answers (`tool {name} returns ...`)")
                    });
                }
                if !lacks.is_empty() {
                    missing.push(format!("`{full}` lacks {}", lacks.join(", ")));
                }
            }
        }
        if !missing.is_empty() {
            self.err(
                line,
                format!(
                    "policy `tools verified only`: {} tool(s) are not verified:\n    {}",
                    missing.len(),
                    missing.join("\n    ")
                ),
            );
        }
    }

    /// `body { ... }` written out, and `headers { ... }` of one tool: they are
    /// of a request that has them, and each input goes somewhere.
    fn made(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        if t.made.is_empty() {
            return;
        }
        let f = self.f;
        let mut no = |line: usize, why: String| {
            self.err(line, format!("tool `{}`: {why}", t.name));
        };
        if e.proto.is_some() || e.a2a.is_some() {
            no(t.line, "`headers { ... }` made of its inputs are of a request of HTTP, which this is not: `trace: Text as header \"x-trace\"` sends an input as one".into());
            return;
        }
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        for (i, m) in t.made.iter().enumerate() {
            let Some(name) = &m.header else { continue };
            let as_one = |(_, p, c): &(String, Place, String)| *p == Place::Header && same(c, name);
            let why = if !crate::endpoint::header_name(name) {
                "that is no name of a header: letters, digits and `-`, as in \"X-Run\"".into()
            } else if crate::parser::a_header_of_ours(name) || crate::endpoint::holds_a_key(name) {
                "the engine writes that one: a key is `key: VARIABLE` in the `api` (or `oauth`, or `header:` where it goes in another), and the rest follows from the call".into()
            } else if (e.headers.iter().map(|h| &h.name))
                .chain(&e.header)
                .any(|h| same(h, name))
            {
                format!("`{}` says that one in every request already", e.name)
            } else if t.sent_as.iter().any(as_one) {
                "one of its inputs is that header already".into()
            } else if (t.made[..i].iter()).any(|o| o.header.as_ref().is_some_and(|o| same(o, name)))
            {
                "it is there twice".into()
            } else {
                continue;
            };
            no(m.line, format!("`headers {{ {name:?}: ... }}`: {why}"));
        }
        // `ORG_ID`, as in the headers of the `api`.
        for m in t.made.iter().filter(|m| m.header.is_some()) {
            let known = |n: &String| t.inputs.iter().any(|(i, _)| i == n);
            let of_env = |n: &&String| {
                !known(n)
                    && n.len() > 1
                    && n.chars()
                        .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
            };
            if let Some(n) = m.reads.iter().find(of_env) {
                no(m.line, format!("a header that a variable of the environment holds is the same in every request: it stands beside the `url`, `headers {{ {:?}: {n} }}`", m.header.as_deref().unwrap_or("")));
            }
        }
        let Some(body) = t.shaped() else { return };
        let asks = |word: &String| t.with_method(word).only_asks();
        if let Some(word) = self.methods_of(t).iter().find(|w| asks(w)) {
            let name = t.method_in.as_deref().unwrap_or("");
            self.err(body.line, format!("tool `{}`: where `{name}` is {word:?} its request has no body, and this one is written out: a tool of its own does that", t.name));
            return;
        }
        let mut no = |line: usize, why: String| {
            self.err(line, format!("tool `{}`: {why}", t.name));
        };
        if t.only_asks() {
            no(body.line, format!("a `{}` has no body: what it asks for goes in its path, `get \"/search?q={{words}}\"`", t.method));
            return;
        }
        if t.json {
            no(body.line, "`as json`: the body is written out, and is a JSON if it is no text: leave `as json` out".into());
        }
        if t.parts {
            no(body.line, "`as parts`: each part is an input of the tool, under its own name: leave the body out, `post \"/upload\" as parts`".into());
        }
        let in_path = t.holes().unwrap_or_default();
        for (n, ty) in &t.inputs {
            let there = in_path.iter().any(|h| h.name == *n);
            if crate::sent::holds_a_file(ty, f) {
                no(body.line, format!("`{n}` is a file, which no body that is written out holds: `body {n}` sends it alone, and `as parts` beside the others"));
            } else if let Some((Place::Own, name)) = t.sent(n).filter(|_| !there) {
                no(body.line, format!("`{n}: {} as {name:?}` names a field of the body, and this one is written out: `body {{ {name:?}: {n} }}`", crate::expr::type_name(ty)));
            } else if !there && !t.told(n) && t.sent(n).is_none() && !crate::hosts::aside(e, t, n) {
                no(body.line, format!("`{n}` goes nowhere: neither the path nor the body names it. Name it there, or say where it goes, `{n}: {} as query {n:?}`", crate::expr::type_name(ty)));
            }
        }
    }

    /// `interface: oci`: where the service is, whose request it is, and what
    /// its models take.
    fn oracle(&mut self, a: &AgentDecl) {
        use crate::live::oracle::{Form, COMPARTMENT};
        let whose = |h: &crate::ast::Header| h.name.eq_ignore_ascii_case(COMPARTMENT);
        let said = a.parameters.iter().find(|(k, _)| k == "apiFormat");
        let form = Form::of(&a.model, said.map(|(_, v)| v));
        let why = if a.url.is_none() && a.url_var.is_none() {
            "it needs the `url` of the service in one's region: `url: \"https://inference.generativeai.us-chicago-1.oci.oraclecloud.com\"`".to_string()
        } else if !a.headers.iter().any(whose) {
            format!("each request says whose compartment it is of: `headers {{ {COMPARTMENT:?}: OCI_COMPARTMENT }}`")
        } else if let Err(why) = form {
            why
        } else if form == Ok(Form::Cohere) && a.thinking.is_some() {
            "a model of Cohere is told how to think in its newer form alone: `parameters: { apiFormat: \"COHEREV2\" }`".into()
        } else if let Some(t) = (a.thinking.as_deref()).filter(|t| matches!(*t, "xhigh" | "max")) {
            format!("`thinking` is off, low, medium or high there, not `{t}`")
        } else {
            return;
        };
        self.err(
            a.line,
            format!("agent `{}`: `interface: oci`: {why}", a.name),
        );
    }

    /// `provider: remote  interface: oci`: an agent that Oracle's cloud runs
    /// stands at an endpoint of its own, and is given words.
    fn oracle_runs(&mut self, a: &AgentDecl) {
        use crate::live::hosted::PLACE;
        let place = "https://agent-runtime.generativeai.us-chicago-1.oci.oraclecloud.com/20240531/agentEndpoints/ocid1.genaiagentendpoint...";
        let file = |p: &&crate::ast::Param| crate::sent::holds_a_file(&p.ty, self.f);
        let why = if a.url.as_ref().is_some_and(|u| !u.contains(PLACE)) {
            format!("its `url` is that of the agent's endpoint: \"{place}\"")
        } else if let Some(p) = a.params.iter().find(file) {
            format!(
                "such an agent is given words, and `{}` holds a file",
                p.name
            )
        } else if a.poll.is_some() {
            "it answers in the request itself, and there is nothing to `poll`".into()
        } else {
            return;
        };
        self.err(
            a.line,
            format!("agent `{}`: `interface: oci`: {why}", a.name),
        );
    }

    /// `as xml "order"` and `as "text/csv"`: why a body cannot be written so.
    fn body_words(&self, t: &ApiTool) -> Option<String> {
        let of = |b: &String| t.inputs.iter().find(|(n, _)| n == b).map(|(_, ty)| ty);
        let whole = t.whole.as_ref().and_then(of);
        let how = match (&t.xml, &t.media) {
            (Some(root), _) => format!("`as xml {root:?}`"),
            (None, Some(media)) => format!("`as {media:?}`"),
            _ => return None,
        };
        if t.bodiless() || t.only_asks() {
            return Some(format!("{how}: a `{}` has no body", t.method));
        }
        let a_text = |ty: &Type| matches!(self.f.solid(ty), Type::Text | Type::Url);
        if let Some(root) = &t.xml {
            let holds_a_file = |(n, ty): &&(String, Type)| {
                crate::sent::holds_a_file(ty, self.f) && t.whole.as_ref().is_none_or(|b| b == n)
            };
            if !crate::xml::values::a_name(root) {
                return Some(format!(
                    "{how}: that is no name of an element, which is a letter, then letters, digits, `-`, `_`, `.` and `:`, as in `as xml \"order\"`; what the tool does is said after it"
                ));
            }
            // What it is made of is known when its type is: see `types`.
            if t.shaped().is_some() {
                return None;
            }
            if whole.is_some_and(a_text) {
                return Some(format!(
                    "{how} writes a value as XML, and `{0}` is a text: one that is XML already is sent as `body {0} as \"application/xml\"`",
                    t.whole.as_deref().unwrap_or("")
                ));
            }
            if whole.is_some_and(|ty| matches!(ty.solid(), Type::List(_))) {
                return Some(format!(
                    "{how}: a list is an element for each item, and a document is one element: without `body {0}` it is `<{root}><{0}>…</{0}><{0}>…</{0}></{root}>`",
                    t.whole.as_deref().unwrap_or("")
                ));
            }
            if let Some((n, _)) = t.inputs.iter().find(holds_a_file) {
                return Some(format!("{how}: `{n}` is a file, which goes in no element: `as parts` sends it beside the others"));
            }
            return None;
        }
        let media = t.media.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let (kind, _) = media.split_once(';').unwrap_or((&media, ""));
        let kind = kind.trim();
        let plain = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
        };
        if !kind
            .split_once('/')
            .is_some_and(|(a, b)| plain(a) && plain(b))
            || !media.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
        {
            return Some(format!("{how}: the type of a body is written \"application/xml\", \"text/csv\" or the like; what the tool does is said after it, or before its request"));
        }
        if kind == "application/x-www-form-urlencoded" || kind == "multipart/form-data" {
            let word = if kind.starts_with('m') {
                "parts"
            } else {
                "form"
            };
            return Some(format!("{how}: that is a form, `as {word}`"));
        }
        if t.shaped().is_some() || whole.is_some_and(|ty| a_text(ty) || crate::sent::is_file(ty)) {
            return None;
        }
        if crate::xml::values::is_its_type(kind) {
            return Some(format!(
                "{how}: what it sends is written as XML with `as xml \"order\"`, one element of that name; a text that is XML already is one input, `body document as {:?}`",
                t.media.as_deref().unwrap_or("")
            ));
        }
        (!kind.contains("json")).then(|| {
            format!(
                "{how}: a value is sent as JSON, and that is none: `body NAME` with an input that is a `Text` or a `File` sends what it holds",
            )
        })
    }

    /// What an input says of where it goes (`as "page[size]"`, `as header
    /// "If-Match"`) is somewhere it can go, and nothing else is there.
    fn sent_as(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        let in_path = t.holes().unwrap_or_default();
        let bodied = !t.bodiless() && t.whole.is_none() && t.shaped().is_none();
        // Where each input is written, and the name it has there.
        let mut there = HashSet::new();
        for (name, ty) in &t.inputs {
            let own = t.whole.as_ref() == Some(name) || in_path.iter().any(|h| h.name == name);
            let said = t.sent(name);
            let (place, called) = said.unwrap_or((Place::Own, name));
            let is_a_query = place == Place::Query || (place == Place::Own && !bodied);
            let low = called.to_ascii_lowercase();
            // A map of them: `Map<Text, Text>`, or a JSON that is one.
            let a_map = matches!(place, Place::Queries | Place::Headers);
            let of_words = match ty.solid() {
                Type::Map(v) => match v.solid() {
                    Type::Json => true,
                    Type::List(of) if place == Place::Queries => {
                        crate::endpoint::in_an_address(of.solid(), self.f)
                    }
                    v => crate::endpoint::in_an_address(v, self.f),
                },
                Type::Json => true,
                _ => false,
            };
            // One that goes in what is worked out has no other name.
            let inside = place == Place::Own && (t.told(name) || t.shaped().is_some());
            let again = match place {
                _ if own || a_map || inside => false,
                Place::Header => !there.insert((0, low)),
                Place::Cookie => !there.insert((3, called.to_string())),
                _ if is_a_query => !there.insert((1, called.to_string())),
                _ => !there.insert((2, called.to_string())),
            };
            let secret = *ty.solid() == Type::Secret;
            let one_line = || secret || crate::endpoint::in_an_address(ty.solid(), self.f);
            // `{?page_size}`, which the service calls `pageSize`.
            let mut its = in_path.iter().filter(|h| h.name == name).peekable();
            let named_there = matches!(place, Place::Query | Place::Own)
                && its.peek().is_some()
                && its.all(|h| h.in_query());
            let why = match place {
                _ if said.is_some() && own && named_there => continue,
                _ if said.is_some() && own => {
                    "is in the path, or is the whole body: that is where it goes".to_string()
                }
                Place::Queries | Place::Headers if !of_words => {
                    let one = match place {
                        Place::Queries => "as query \"page\"",
                        _ => "as header \"X-Lang\"",
                    };
                    format!("is one value and has no name there: `{one}`; a map (`Map<Text, Text>`) brings the names with it")
                }
                Place::Queries | Place::Headers => continue,
                _ if called.trim().is_empty() => "has no name there".to_string(),
                _ if again => format!("is another of its inputs called \"{called}\" there"),
                Place::Own => continue,
                Place::Query if crate::sent::holds_a_file(ty, self.f) => {
                    "is a file, which an address does not hold".to_string()
                }
                Place::Query => continue,
                Place::Header if !crate::endpoint::header_name(called) => {
                    "is no name of a header: letters, digits and `-`, as in \"If-Match\"".to_string()
                }
                Place::Header if crate::parser::a_header_of_ours(called) => {
                    "is a header the engine writes: a key is `key: VARIABLE` in the `api`, and the rest follows from the call".to_string()
                }
                Place::Header
                    if (e.headers.iter().map(|h| &h.name))
                        .chain(&e.header)
                        .any(|h| h.eq_ignore_ascii_case(called)) =>
                {
                    format!("is a header that `{}` says in every request already", e.name)
                }
                Place::Cookie if e.proto.is_some() || e.a2a.is_some() => {
                    "is of a request of HTTP, which this is not: `as header \"x-name\"`".to_string()
                }
                Place::Cookie if !crate::endpoint::cookie_name(called) => {
                    "is no name of a cookie: letters, digits, `-` and `_`, as in \"session_id\"".to_string()
                }
                Place::Cookie if e.cookie.as_deref() == Some(called) => {
                    format!("is the cookie of the key (`cookie: \"{called}\"` in `{}`), which is the engine's to give", e.name)
                }
                Place::Cookie
                    if (e.headers.iter().map(|h| h.name.as_str()))
                        .chain(t.sent_as.iter().filter(|(_, p, _)| *p == Place::Header).map(|(_, _, c)| c.as_str()))
                        .any(|h| h.eq_ignore_ascii_case("cookie")) =>
                {
                    "is one of the cookies of the request, and a header `Cookie` says them all: write each as an input".to_string()
                }
                Place::Header | Place::Cookie if !one_line() => {
                    "is one line of text: the input is a text, a number, a yes or no, or one of a few words".to_string()
                }
                Place::Header | Place::Cookie => continue,
            };
            self.err(
                t.line,
                format!(
                    "tool `{}`: `{name}: {} as {}` {why}",
                    t.name,
                    crate::expr::type_name(ty),
                    place.said(called)
                ),
            );
        }
    }

    /// What a tool of an MCP server says of its inputs: which are a header of
    /// the request (`as header "X-Run"`), and which is all that the server's
    /// tool is given (`body args`).
    fn call_of_a_server(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        let lined = |(_, place, _): &&(String, Place, String)| *place != Place::Own;
        if let Some((n, place, called)) = t.sent_as.iter().find(lined) {
            if e.url.is_none() && e.url_var.is_none() {
                self.err(
                    t.line,
                    format!(
                        "tool `{}`: `{n}` is sent `as {}`, and `{}` has no `url`: a header goes with a request to an address",
                        t.name,
                        place.said(called),
                        e.name
                    ),
                );
            } else {
                self.sent_as(e, t);
            }
        }
        let Some(body) = &t.whole else { return };
        let of = t.inputs.iter().find(|(n, _)| n == body).map(|(_, ty)| ty);
        let beside = t
            .inputs
            .iter()
            .map(|(n, _)| n)
            .find(|n| *n != body && t.sent(n).is_none() && !crate::hosts::aside(e, t, n));
        let fields = match of.map(|ty| self.f.under(ty)) {
            Some(Type::Json | Type::Map(_)) => true,
            Some(Type::Named(d)) => self.f.type_decl(d).is_some_and(|d| d.choices.is_empty()),
            _ => false,
        };
        let why = if matches!(t.method.as_str(), "resource" | "list") {
            let what = &t.method;
            format!("a `{what}` is asked for by its address or its name, and is given nothing")
        } else if e.command.is_none() && e.url.is_none() && e.url_var.is_none() {
            format!("`{}` is no MCP server", e.name)
        } else if e.ucp.is_some() {
            "a shop (`ucp`) is told by the engine who buys: write what the tool takes".to_string()
        } else if of.is_none() {
            let names = t.inputs.iter().map(|(n, _)| n.as_str());
            format!("it has no input `{body}`{}", near(body, names))
        } else if !fields {
            format!("`{body}` has no fields: it is a record, a `Map` or a `Json`, whose names are those that the server asks for")
        } else if let Some(n) = beside {
            format!("`{n}` has no place beside it: it is a field of `{body}`, or a header (`{n}: Text as header \"X-Name\"`)")
        } else {
            return;
        };
        self.err(
            t.line,
            format!(
                "tool `{}`: `body {body}` is all that its server is given, and {why}",
                t.name
            ),
        );
    }

    /// What a path (or an address) leaves open must be something the tool is
    /// given, and something that can stand there.
    fn holes(&mut self, t: &'a ApiTool, what: &str) {
        let read = crate::uri_template::read(&t.path);
        let wrong = match &read {
            Err(why) => Some(why.clone()),
            Ok(all) => crate::uri_template::misplaced(all),
        };
        if let Some(why) = wrong {
            self.err(t.line, format!("tool `{}`: its {what}: {why}", t.name));
            return;
        }
        for hole in t.holes().unwrap_or_default() {
            let name = hole.name;
            match t.inputs.iter().find(|(n, _)| n == name) {
                None => self.err(
                    t.line,
                    format!(
                        "tool `{}`: its {what} takes `{{{name}}}`, which is not one of its inputs{}",
                        t.name,
                        near(name, t.inputs.iter().map(|(n, _)| n.as_str()))
                    ),
                ),
                // Some services take the key there: `/bot{token}/send`.
                Some((_, Type::Secret)) if what == "path" && hole.is_plain() => {}
                Some((_, ty)) => {
                    if let Some(why) = self.no_hole(&hole, ty, what) {
                        self.err(t.line, format!("tool `{}`: {why}", t.name));
                    }
                }
            }
        }
    }

    /// Why a value of this type cannot stand in an address there.
    fn no_hole(&self, h: &crate::uri_template::Hole, ty: &Type, what: &str) -> Option<String> {
        use crate::uri_template::Op;
        let name = h.name;
        if h.op == Op::Fragment && what == "path" {
            return Some(format!(
                "`{{#{name}}}` is what stands after a `#`, which no request sends"
            ));
        }
        let ty = match ty {
            Type::Optional(of) if h.op.leaves_out() => of,
            // A default stands for it, and none is no word of an address.
            Type::Optional(of) if h.is_plain() => {
                let maybe =
                    "or, where it may be left out, one of `{/x}`, `{?x}`, `{&x}`, `{.x}`, `{;x}`";
                let fits = crate::endpoint::in_an_address(of, self.f);
                return Some(format!(
                    "`{{{name}}}` goes in the {what}, so it is a Text, an Int, a Number, a Bool or one of a few words{}",
                    if fits { format!(", {maybe}") } else { String::new() }
                ));
            }
            ty => ty,
        };
        let of = match self.f.solid(ty) {
            Type::List(of) => Some((of, "list")),
            Type::Map(of) => Some((of, "map")),
            _ => None,
        };
        let one = |ty: &Type| {
            // An amount is two words, the number and its currency.
            let more = matches!(ty.solid(), Type::Money);
            crate::endpoint::in_an_address(ty, self.f) && (h.in_query() || !more)
        };
        match of {
            Some((_, a)) if h.first.is_some() => Some(format!(
                "`{{{name}:{}}}` is the beginning of a text, and `{name}` is a {a}",
                h.first.unwrap_or(0)
            )),
            Some((of, _)) if one(of) => None,
            Some((_, a)) => Some(format!(
                "`{name}` goes in the {what}, so it is a {a} of texts, of numbers, of yes or no or of one of a few words"
            )),
            None if h.each => Some(format!(
                "`{{{name}*}}` is each item of a list, or of a map, and `{name}` is neither: `{{{name}}}`"
            )),
            None if one(ty) => None,
            None => Some(format!(
                "`{{{name}}}` goes in the {what}, so it is a Text, an Int, a Number, a Bool or one of a few words"
            )),
        }
    }

    /// A tool that reads a resource of its MCP server: an address, made of
    /// what the tool is given and nothing else, and nothing done by it.
    fn resource(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        let named = t.path.split('{').next().unwrap_or("");
        // (`{+uri}`: the whole address is what the tool is given.)
        if t.whole_address().is_none() && !crate::net::has_a_scheme(named) {
            self.err(
                t.line,
                format!(
                    "tool `{}`: `{}` is no address of a resource: it begins with a scheme, as its server lists it (`docs://{{name}}`, `file:///README.md`), or is one input whole (`{{+uri}}`)",
                    t.name, t.path
                ),
            );
        }
        self.holes(t, "address");
        let Some(holes) = t.holes() else { return };
        for (name, _) in &t.inputs {
            if !holes.iter().any(|h| h.name == name)
                && !crate::hosts::aside(e, t, name)
                && t.sent(name).is_none()
            {
                self.err(
                    t.line,
                    format!(
                        "tool `{}` takes `{name}`, and its address does not: a resource is read by its address (`{}`) and is told nothing else",
                        t.name, t.path
                    ),
                );
            }
        }
        if t.once || t.acts {
            self.err(
                t.line,
                format!(
                    "tool `{}` reads a resource, which does nothing: leave out `{}`",
                    t.name,
                    if t.once { "once" } else { "acts" }
                ),
            );
        }
        if e.remote.iter().any(|(n, _)| n == &t.name) {
            self.err(
                t.line,
                format!(
                    "tool `{}`: its server knows a resource by its address, which `resource` says; the name is the program's, without `as`",
                    t.name
                ),
            );
        }
    }

    /// A tool that asks its MCP server for a prompt, or for a list of what
    /// it has.
    fn asked(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        let (name, what) = (&t.name, &t.method);
        let f = self.f;
        let words = |ty: &Type| matches!(f.under(ty), Type::Named(d) if f.type_decl(d).is_some_and(|d| !d.choices.is_empty()));
        let mut no = |why: String| self.err(t.line, format!("tool `{name}`: {why}"));
        if t.once || t.acts {
            let word = if t.once { "once" } else { "acts" };
            no(format!(
                "a `{what}` is only read, and does nothing: leave out `{word}`"
            ));
        }
        if e.remote.iter().any(|(n, _)| n == name) {
            no(match what.as_str() {
                "prompt" => "its server knows a prompt by the name that `prompt` says; the name of the tool is the program's, without `as`".into(),
                _ => "a list has no name at its server; the name of the tool is the program's, without `as`".into(),
            });
        }
        let out = t.output.as_ref().map(Type::solid);
        // One that says where the request goes, or is a header of it, is not
        // for the server's prompt.
        let aside = |n: &String| {
            crate::hosts::aside(e, t, n)
                || matches!(t.sent(n), Some((p, _)) if p != Place::Own)
                || t.whole.as_ref() == Some(n)
        };
        if what == "list" {
            if let Some((n, _)) = t.inputs.iter().find(|(n, _)| !aside(n)) {
                no(format!("a list is asked for whole, and takes no `{n}`"));
            }
            if !matches!(out, None | Some(Type::List(_) | Type::Json)) {
                no("it answers a list: `-> List<T>`, where `T` is a type of what you need of each (`name: Text`, `description: Text?`), or `-> Json`".into());
            }
            return;
        }
        for (n, ty) in t.inputs.iter().filter(|(n, _)| !aside(n)) {
            if !words(ty.solid())
                && !matches!(
                    ty.solid(),
                    Type::Text | Type::Int | Type::Number | Type::Bool | Type::Url | Type::Duration
                )
            {
                no(format!(
                    "what a prompt is given is text: `{n}` is `{}`; give it as a `Text` (`{n}.to_json`)",
                    crate::expr::type_name(ty)
                ));
            }
        }
    }

    /// What an `api` that speaks gRPC (`proto`) says of its service.
    fn grpc(&mut self, e: &'a Endpoint) {
        let mut no = |why: &str| {
            self.err(
                e.line,
                format!("api `{}` speaks gRPC (`proto`): {why}", e.name),
            )
        };
        if let Some(u) = &e.url {
            let rest = u.split_once("://").map_or("", |(_, r)| r);
            if rest.trim_end_matches('/').contains(['/', '?', '#']) {
                no("its `url` is a host and its port alone, `\"https://shop.example.com:443\"`: each tool says which call it is");
            }
        }
        if e.query.is_some() {
            no("a call has no address of its own for a key to go in: `key` alone sends `authorization: Bearer`, and `header` names another place");
        }
        if e.cookie.is_some() {
            no("a call has no cookies: `key` alone sends `authorization: Bearer`, and `header` names another place");
        }
        if e.login.as_ref().is_some_and(|l| l.digest) {
            no("`digest` is worked out from a request of HTTP: `basic { ... }`, `key` or `oauth { ... }` say who asks");
        }
        if let Some(s) = &e.signed {
            no(&format!("`{}` signs a request of HTTP: `basic {{ ... }}`, `key` or `oauth {{ ... }}` say who asks", s.word));
        }
        if e.x402.is_some() {
            no("`x402` pays for a request of HTTP");
        }
        for h in &e.headers {
            if h.name.to_ascii_lowercase().starts_with("grpc-") {
                no(&format!(
                    "the engine says `{}` itself, as every name that begins with `grpc-`",
                    h.name
                ));
            }
        }
    }

    /// What an `api` that is an agent (`a2a`) says of it.
    fn agent_api(&mut self, e: &'a Endpoint) {
        let Some(a) = &e.a2a else { return };
        let f = self.f;
        let mut no = |why: &str| self.err(a.line, format!("api `{}`: {why}", e.name));
        if !a.said {
            no("`call_back` is told how a task of an agent goes on: the api says that it is one, `a2a: yes`");
            return;
        }
        if e.proto.is_some() || e.document.is_some() {
            no("`a2a` says that each tool is a call of Agent2Agent, and `proto` and `openapi` that it is one of another service: an api is of one kind");
        }
        if e.cookie.is_some() {
            no("an agent is told the key in a header, `Authorization: Bearer` or the one its card names (`header` says another), and never in a cookie");
        }
        if e.query.is_some() {
            no("an agent is told the key in a header, `Authorization: Bearer` or the one its card names (`header` says another), and never in its address");
        }
        let Some(path) = &a.call_back else { return };
        match crate::webhook::find(f, path) {
            None => {
                let all = f.webhooks.iter().map(|h| h.path.as_str());
                let hint = near(path, all.filter(|p| !p.is_empty()));
                no(&format!(
                    "`call_back: {path:?}`: there is no webhook of that path{hint}. It hears how a task goes on: `webhook {path:?} from a2a key CALL_BACK_KEY as <a role> {{ on \"completed\", \"failed\" t: RemoteTask emit <a signal>(t) }}`"
                ));
            }
            Some(h) if h.from != crate::webhook::AGENTS => no(&format!(
                "`call_back: {path:?}`: the webhook there is of `{}`: one that an agent calls is `from a2a`",
                h.from
            )),
            Some(_) => {}
        }
        let begins = |t: &ApiTool| {
            use crate::a2a::calls::Does;
            matches!(Does::named(&t.path), Some(Does::Send | Does::SetCall))
        };
        if !e.apis.iter().any(begins) {
            no("`call_back` goes with a task as it is begun (\"SendMessage\"), or is set for one under way (\"CreateTaskPushNotificationConfig\"), and no tool does either");
        }
    }

    /// A tool of an agent: a call of the protocol, with what it takes and
    /// gives.
    fn agent_call(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        let mut seen = HashSet::new();
        for (name, ty) in &t.inputs {
            if !seen.insert(name) {
                self.err(
                    t.line,
                    format!("tool `{}` has two inputs named `{name}`", t.name),
                );
            }
            self.ty(ty, t.line);
        }
        if t.method != "rpc" {
            let said = match t.method.as_str() {
                "" => "it says no call".to_string(),
                m => format!("not `{m}`"),
            };
            self.err(
                t.line,
                format!("tool `{}`: api `{}` is an agent (`a2a`), and so each of its tools is a call of Agent2Agent, `rpc \"SendMessage\"`: {said}", t.name, e.name),
            );
            return;
        }
        for why in crate::a2a::calls::misfits(self.f, e, t) {
            self.err(t.line, format!("tool `{}`: {why}", t.name));
        }
        self.sent_as(e, t);
    }

    /// A tool that is one call of a gRPC service: there is such a call, and
    /// what the tool takes and answers is what the call does.
    fn rpc(&mut self, e: &'a Endpoint, t: &'a ApiTool) {
        let mut seen = HashSet::new();
        for (name, ty) in &t.inputs {
            if !seen.insert(name) {
                self.err(
                    t.line,
                    format!("tool `{}` has two inputs named `{name}`", t.name),
                );
            }
            self.ty(ty, t.line);
        }
        let Some(p) = &e.proto else {
            self.err(
                t.line,
                format!(
                    "tool `{}`: `rpc` is a call of a service that speaks gRPC, which its `.proto` describes: api `{}` names that file, `proto: \"orders.proto\"`",
                    t.name, e.name
                ),
            );
            return;
        };
        let mut why = vec![];
        if t.method != "rpc" {
            why.push(format!(
                "api `{}` speaks gRPC (`proto`), and so each of its tools is a call, `rpc \"shop.v1.Orders/GetOrder\"`, not `{}`: what is asked by plain HTTP goes in an api of its own",
                e.name, t.method
            ));
        } else if let Some(read) = &p.read {
            if t.body_as().is_some() {
                why.push("`as form`, `as parts`, `as xml` and the like are ways to write the body of a request of HTTP: here it is a message".into());
            }
            if crate::endpoint::gives_reply(t.output.as_ref()) {
                why.push("a call answers a message, and no `HttpReply`".into());
            } else {
                why.extend(read.fits(self.f, t, &|n| crate::hosts::aside(e, t, n)));
            }
            if let Some(b) = t.whole.as_ref().filter(|b| !seen.contains(b)) {
                let near = near(b, t.inputs.iter().map(|(n, _)| n.as_str()));
                why.push(format!("`body {b}`: it has no input `{b}`{near}"));
            }
            for (n, _) in &t.inputs {
                if t.whole.is_some() && t.whole.as_ref() != Some(n) && t.sent(n).is_none() {
                    why.push(format!("`{n}`: the message is `{}` whole, and there is no other place for it (`as header \"x-name\"` is one)", t.whole.as_deref().unwrap_or("")));
                }
            }
            if (t.sent_as.iter()).any(|(_, p, _)| matches!(p, Place::Query | Place::Queries)) {
                why.push("`as query`: a call has no address with a query".into());
            }
        } else {
            why.push(format!(
                "`proto: {:?}` is read from the program's folder, and this program was not read from one",
                p.path
            ));
        }
        for why in why {
            self.err(t.line, format!("tool `{}`: {why}", t.name));
        }
        self.sent_as(e, t);
    }

    /// An `api` says, for each of its tools, a request that can be made.
    fn apis(&mut self) {
        for e in self.f.tools.iter().filter(|e| {
            let said =
                e.header.is_some() || e.proto.is_some() || e.document.is_some() || e.a2a.is_some();
            (!e.apis.is_empty() || said) && !e.db
        }) {
            let given = e.apis.iter().any(|t| t.addressed_by().is_some());
            let has_url = e.url.is_some() || e.url_var.is_some();
            if !has_url && (!given || e.apis.iter().any(|t| t.addressed_by().is_none())) {
                let document = match &e.document {
                    Some(d) => format!(", which `{}` does not say (`servers`)", d.path),
                    None => String::new(),
                };
                self.err(
                    e.line,
                    format!(
                        "api `{}` has no `url`: where its requests go{document}",
                        e.name
                    ),
                );
            }
            if given && has_url {
                self.err(
                    e.line,
                    format!("api `{}` has a `url`, and a tool whose whole address comes with the call: write that tool in an api of its own, with no `url`", e.name),
                );
            }
            if let Some(q) = &e.query {
                let said = format!("api `{}`: `query: \"{q}\"`", e.name);
                if e.key.is_none() && e.oauth.is_none() {
                    self.err(
                        e.line,
                        format!("{said} says under which name the key goes in the address, and there is no key: `key: SERVICE_KEY`; what is the same in every request is written in the path, `get \"/search?lang=en\"`"),
                    );
                } else if e.header.is_some() {
                    self.err(
                        e.line,
                        format!("{said}: the key goes in a header or in the address, not in both"),
                    );
                } else if q.is_empty()
                    || q.contains(|c: char| c.is_whitespace() || "=&?#".contains(c))
                {
                    self.err(
                        e.line,
                        format!("{said}: the name alone, as in `query: \"api_key\"`"),
                    );
                }
                for t in e
                    .apis
                    .iter()
                    .filter(|t| t.inputs.iter().any(|(n, _)| n == q))
                {
                    self.err(
                        t.line,
                        format!("{said}, and tool `{}` has an input of that name: the key is the engine's to give", t.name),
                    );
                }
            }
            if let Some(c) = &e.cookie {
                let said = format!("api `{}`: `cookie: \"{c}\"`", e.name);
                let why = if e.key.is_none() && e.oauth.is_none() {
                    "says which cookie the key is, and there is no key: `key: SERVICE_KEY`; a cookie that comes with the call is an input, `session: Text as cookie \"session\"`"
                } else if e.header.is_some() || e.query.is_some() {
                    "the key goes in one place: a header, the address or a cookie"
                } else if !crate::endpoint::cookie_name(c) {
                    "its name alone, letters, digits, `-` and `_`, as in `cookie: \"session_id\"`"
                } else if e
                    .headers
                    .iter()
                    .any(|h| h.name.eq_ignore_ascii_case("cookie"))
                {
                    "`headers` says the cookies of every request already"
                } else {
                    ""
                };
                if !why.is_empty() {
                    let sep = if why.starts_with("says") { " " } else { ": " };
                    self.err(e.line, format!("{said}{sep}{why}"));
                }
            }
            for (line, why) in crate::hosts::problems(self.f, e) {
                self.err(line, why);
            }
            if given
                && e.hosts.is_empty()
                && (e.key.is_some() || e.way_in().is_some() || e.x402.is_some())
            {
                self.err(
                    e.line,
                    format!("api `{}`: a key goes to the one service it is for, and here the address comes with each call: whoever gives it would be sent the key. Say at which hosts it may be, and the key goes to those alone: `hosts: [\"*.partner.example\"]`", e.name),
                );
            }
            if e.proto.is_some() {
                self.grpc(e);
            }
            if e.a2a.is_some() {
                self.agent_api(e);
            }
            if let Some(t) = &e.poll {
                let waited = e.timeout.as_deref().unwrap_or("60s");
                if e.a2a.is_none() {
                    self.err(e.line, format!("api `{}`: `poll` is how often an agent is asked how a task stands (`a2a: yes`). Another service is asked again by the program: `repeat up to 20 until order.done {{ call look(id: id) -> order: Order  wait 10s }}`", e.name));
                } else if let Some(why) = misses(t, waited) {
                    self.err(e.line, format!("api `{}`: {why}", e.name));
                }
            }
            let mut names = HashSet::new();
            for t in &e.apis {
                if !names.insert(&t.name) {
                    self.err(
                        t.line,
                        format!("api `{}` has two tools named `{}`", e.name, t.name),
                    );
                }
                if e.a2a.is_some() {
                    self.agent_call(e, t);
                    continue;
                }
                if e.proto.is_some() || t.method == "rpc" {
                    self.rpc(e, t);
                    continue;
                }
                for why in crate::openapi::called::misfits(self.f, t) {
                    let id = t.operation.as_ref().map_or("", |o| &o.id);
                    let name = &t.name;
                    self.err(t.line, format!("tool `{name}`: operation \"{id}\": {why}"));
                }
                if t.operation.as_ref().is_some_and(|o| !o.wrong.is_empty()) {
                    continue;
                }
                if t.method == crate::ast::Operation::WORD {
                    // Once for them all.
                    let first = (e.apis.iter()).find(|x| x.method == t.method);
                    if first.is_some_and(|x| x.name != t.name) {
                        continue;
                    }
                    let why = match &e.document {
                        None => format!(
                            "`operation` is a request that the OpenAPI document of its service describes: api `{}` names that file, `openapi: \"service.yaml\"`",
                            e.name
                        ),
                        Some(d) => format!(
                            "`openapi: {:?}` is read from the program's folder, and this program was not read from one",
                            d.path
                        ),
                    };
                    self.err(t.line, format!("tool `{}`: {why}", t.name));
                    continue;
                }
                if t.method.is_empty() || t.method == "sql" {
                    self.err(
                        t.line,
                        format!(
                            "tool `{}`: its request is `get`, `post`, `put`, `patch`, `delete`, `head` or `options` (or another, `method \"PROPFIND\"`) and a path, like `get \"/contacts/{{id}}\"`",
                            t.name
                        ),
                    );
                } else if let Some(to) = t.addressed_by() {
                    let of = t.inputs.iter().find(|(n, _)| n == to);
                    if of.is_some_and(|(_, ty)| !matches!(ty, Type::Url)) {
                        self.err(
                            t.line,
                            format!("tool `{}`: `{{{to}}}` is the whole address of its request, so `{to}` is a `Url`", t.name),
                        );
                    }
                } else if !t.path.is_empty()
                    && !(t.path.starts_with(['/', '?'])
                        || t.path.starts_with("{/")
                        || t.path.starts_with("{?"))
                {
                    self.err(
                        t.line,
                        format!("tool `{}`: the path starts with `/`, or with `?` when nothing but a query follows the `url` (or is `{{to}}` alone, a `Url` the tool is given, in an api with no `url`)", t.name),
                    );
                }
                // `method "{verb}"`: as each of them, until one is wrong.
                if t.method_in.is_some() {
                    for word in self.each_method(t) {
                        let before = self.errs.len();
                        self.with_its_method(&t.with_method(&word));
                        let name = t.method_in.as_deref().unwrap_or("");
                        for e in &mut self.errs[before..] {
                            e.push_str(&format!(" (where `{name}` is {word:?})"));
                        }
                        if self.errs.len() > before {
                            break;
                        }
                    }
                } else {
                    self.with_its_method(t);
                }
                let mut seen = HashSet::new();
                for (name, ty) in &t.inputs {
                    if !seen.insert(name) {
                        self.err(
                            t.line,
                            format!("tool `{}` has two inputs named `{name}`", t.name),
                        );
                    }
                    self.ty(ty, t.line);
                }
                self.sent_as(e, t);
                self.holes(t, "path");
            }
        }
    }

    /// The words that `method "{verb}"` may be: those of the type of its input.
    fn methods_of(&self, t: &ApiTool) -> Vec<String> {
        let of = |name: &String| t.inputs.iter().find(|(n, _)| n == name);
        match t.method_in.as_ref().and_then(of) {
            Some((_, ty)) => match self.f.solid(ty) {
                Type::Named(n) => (self.f.type_decl(n))
                    .filter(|d| d.fields.is_empty())
                    .map_or(vec![], |d| d.choices.clone()),
                _ => vec![],
            },
            None => vec![],
        }
    }

    /// The same, and what is wrong with them said.
    fn each_method(&mut self, t: &ApiTool) -> Vec<String> {
        let Some(name) = &t.method_in else {
            return vec![];
        };
        let all = self.methods_of(t);
        let why = if !t.inputs.iter().any(|(n, _)| n == name) {
            let names = t.inputs.iter().map(|(n, _)| n.as_str());
            format!("it has no input `{name}`{}", near(name, names))
        } else if all.is_empty() {
            format!("`{name}` is one of the methods that the program names, `type Verb = \"GET\" | \"DELETE\"`, so that no call makes a request of another kind")
        } else if let Some((word, no)) =
            (all.iter()).find_map(|w| Some((w, crate::endpoint::no_method(w)?)))
        {
            format!("`{name}` may be {word:?}, which {no}")
        } else {
            return all;
        };
        self.err(
            t.line,
            format!("tool `{}`: `method \"{{{name}}}\"`: {why}", t.name),
        );
        vec![]
    }

    /// What a tool sends goes with its method: a `get` has no body, and a
    /// `head` is answered with none.
    fn with_its_method(&mut self, t: &ApiTool) {
        if t.method == "head" && !crate::endpoint::gives_reply(t.output.as_ref()) {
            self.err(
                        t.line,
                        format!("tool `{}`: a `head` is answered with no body, and its status and headers are read of the whole reply: `-> HttpReply`", t.name),
                    );
        }
        if let Some(body) = &t.whole {
            let of = t.inputs.iter().find(|(n, _)| n == body);
            let in_path = t.holes().unwrap_or_default();
            let why = match of {
                _ if t.only_asks() => {
                    format!("a `{}` has no body", t.method)
                }
                None => {
                    let names = t.inputs.iter().map(|(n, _)| n.as_str());
                    let hint = match body.as_str() {
                        "form" => {
                            ": to send its inputs as the fields of a form, `as form`".to_string()
                        }
                        _ => near(body, names),
                    };
                    format!("it has no input `{body}`{hint}")
                }
                _ if in_path.iter().any(|h| h.name == body) => {
                    format!("`{body}` is in its path already")
                }
                Some((_, Type::Optional(_))) => {
                    format!("`{body}` may be none, and the request has a body")
                }
                _ => String::new(),
            };
            if !why.is_empty() {
                self.err(
                            t.line,
                            format!("tool `{}`: `body {body}` sends one of its inputs as the whole body of its request, and {why}", t.name),
                        );
            }
        }
        if t.json && (t.whole.is_some() || t.only_asks()) {
            let why = match &t.whole {
                Some(b) => format!("the body is `{b}` alone, a JSON if it is no text"),
                None => format!("a `{}` has no body", t.method),
            };
            self.err(t.line, format!("tool `{}`: `as json`: {why}", t.name));
        }
        if t.parts && (t.whole.is_some() || t.bodiless()) {
            let why = match &t.whole {
                Some(b) => format!("the body is `{b}` alone"),
                None => format!("a `{}` has no body", t.method),
            };
            self.err(t.line, format!("tool `{}`: `as parts`: {why}", t.name));
        }
        if t.form.is_some() {
            let whole = t.whole.as_ref();
            let whole = whole.and_then(|b| t.inputs.iter().find(|(n, _)| n == b));
            let named = |ty: &Type| {
                !matches!(
                    ty.solid(),
                    Type::List(_)
                        | Type::Int
                        | Type::Bool
                        | Type::Number
                        | Type::Money
                        | Type::Duration
                )
            };
            let why = if t.bodiless() {
                format!("a `{}` has no body", t.method)
            } else if let Some((n, _)) = whole.filter(|(_, ty)| !named(ty)) {
                format!("`{n}` has no fields with names")
            } else {
                String::new()
            };
            if !why.is_empty() {
                self.err(t.line, format!("tool `{}`: `as form`: {why}", t.name));
            }
        }
        if let Some(why) = self.body_words(t) {
            self.err(t.line, format!("tool `{}`: {why}", t.name));
        }
        // A file goes in a body: its path is of no use elsewhere.
        let in_path = t.holes().unwrap_or_default();
        let bodied = !t.bodiless();
        for (name, ty) in &t.inputs {
            let alone = |t: &Type| match t.solid() {
                Type::List(i) => crate::sent::is_file(i),
                t => crate::sent::is_file(t),
            };
            let named = in_path.iter().any(|h| h.name == name);
            if named || !crate::sent::holds_a_file(ty, self.f) {
                continue;
            }
            let why = if !bodied {
                format!("is a file, which is sent in the body of a request, and a `{}` has none. (The address of a file is a `Url`, and its name a `Text`.)", t.method)
            } else if let Some(b) = t.whole.as_ref().filter(|b| *b != name) {
                format!("is a file, and the body of the request is `{b}` alone (`body {b}`): what else it takes goes in the address, which holds no file. Without `body {b}`, its inputs go as the parts of a form, the file with them")
            } else if !alone(ty) {
                "holds a file inside another value: a file is sent as an input of its own"
                    .to_string()
            } else {
                continue;
            };
            self.err(t.line, format!("tool `{}`: `{name}` {why}", t.name));
        }
    }

    /// A `db` says where its database is, and each of its tools is a query
    /// that only reads, takes what it names, and keeps to one tenant's rows.
    fn dbs(&mut self) {
        let f = self.f;
        for e in f.tools.iter().filter(|e| e.db) {
            match (&e.url, &e.key) {
                (None, None) => self.err(
                    e.line,
                    format!(
                        "db `{}` has no `url`: the variable that holds its connection string (`url: SHOP_DB`), or a file (`url: \"sqlite:data/shop.db\"`)",
                        e.name
                    ),
                ),
                (Some(u), _) => match crate::db::kind(u) {
                    Err(m) => self.err(e.line, format!("db `{}`: {m}", e.name)),
                    // Written out, a connection string is in the program's
                    // source, and a server's holds its password one way or
                    // another (`user:pass@`, `?password=`): only a file may.
                    Ok(crate::db::Kind::Sqlite) => {}
                    Ok(_) => self.err(
                        e.line,
                        format!(
                            "db `{}`: a connection string to a server is a secret: put it in a variable and write its name (`url: SHOP_DB`); only an SQLite file is written out",
                            e.name
                        ),
                    ),
                },
                _ => {}
            }
            // Which database, when the program says (its file, or `kind:`):
            // else the queries are read as each of the three.
            let named = e.db_kind.as_deref().and_then(crate::db::kind_named);
            let written = e.url.as_deref().and_then(|u| crate::db::kind(u).ok());
            if let (Some(n), Some(w)) = (named, written) {
                if n != w {
                    self.err(
                        e.line,
                        format!(
                            "db `{}`: `kind: {}` and its connection string, which is {}'s",
                            e.name,
                            e.db_kind.as_deref().unwrap_or(""),
                            crate::db::name(w)
                        ),
                    );
                }
            }
            let kind = written.or(named);
            let mut names = HashSet::new();
            for t in &e.apis {
                if !names.insert(&t.name) {
                    self.err(
                        t.line,
                        format!("db `{}` has two tools named `{}`", e.name, t.name),
                    );
                }
                if t.method != "sql" {
                    self.err(
                        t.line,
                        format!(
                            "tool `{}` of db `{}` is a query: `sql \"select ...\"`",
                            t.name, e.name
                        ),
                    );
                    continue;
                }
                let writes = t.once || t.acts;
                let sql = match writes {
                    true => crate::db::changes(&t.path, kind),
                    false => crate::db::read_only(&t.path, kind),
                };
                let counts = writes && !crate::db::returning(&t.path, kind);
                if let (true, true, Some(o)) = (sql.is_ok(), counts, &t.output) {
                    if !matches!(f.under(o), Type::Int) {
                        self.err(
                            t.line,
                            format!(
                                "tool `{}` of db `{}` answers how many rows it changed: `-> Int`, not `{}`. For the rows themselves, its query ends with `returning id, name`",
                                t.name,
                                e.name,
                                crate::expr::type_name(o)
                            ),
                        );
                    }
                }
                if let Err(m) = sql {
                    self.err(t.line, format!("tool `{}` of db `{}`: {m}", t.name, e.name));
                }
                if t.output.is_none() {
                    self.err(
                        t.line,
                        format!(
                            "tool `{}` of db `{}` says what it answers: `-> List<Row>` for rows, `-> Row?` for one, `-> Int` for one value or for how many rows were changed",
                            t.name, e.name
                        ),
                    );
                }
                let named = crate::db::placeholders(&t.path, kind);
                for n in &named {
                    if n == "tenant" && !t.inputs.iter().any(|(i, _)| i == "tenant") {
                        continue;
                    }
                    if !t.inputs.iter().any(|(i, _)| i == n) {
                        self.err(
                            t.line,
                            format!(
                                "tool `{}`: its query takes `{{{n}}}`, which is not one of its inputs (`{{tenant}}` is the engine's)",
                                t.name
                            ),
                        );
                    }
                }
                for (n, ty) in &t.inputs {
                    if n == "tenant" {
                        self.err(
                            t.line,
                            format!(
                                "tool `{}`: `tenant` is not an input: `{{tenant}}` is given by the engine, never by whoever calls the tool",
                                t.name
                            ),
                        );
                    }
                    if !named.contains(n) {
                        self.err(
                            t.line,
                            format!("tool `{}`: its input `{n}` is not in its query", t.name),
                        );
                    }
                    if !crate::db::bindable(ty, f) {
                        self.err(
                            t.line,
                            format!(
                                "tool `{}`: `{n}` is bound in a query, so it is a Text, an Int, a Number, a Bool, a Url or one of a type's choices, or a list or a record, which goes in as its JSON (or one of these, optional)",
                                t.name
                            ),
                        );
                    }
                }
                // A database the tenants share holds every tenant's rows: a
                // query that does not say whose reads them all.
                if !e.key_per_tenant && !e.no_tenant && !named.iter().any(|n| n == "tenant") {
                    self.err(
                        t.line,
                        format!(
                            "tool `{}` of db `{}`: its query does not name `{{tenant}}`, and the database is shared: keep it to the tenant's rows (`where workspace_id = {{tenant}}`), give each tenant its own (`url: VAR per tenant`), or say the data is no tenant's (`tenant: none`){}",
                            t.name,
                            e.name,
                            if kind.is_none() && crate::db::placeholders(&t.path, Some(crate::db::Kind::Postgres)).iter().any(|n| n == "tenant") {
                                " (one of the databases its query may be for reads `{tenant}` as part of a comment: say which it is with `kind: postgres`, `mysql` or `sqlite`)"
                            } else {
                                ""
                            }
                        ),
                    );
                }
            }
        }
    }

    /// The profile of the tenants and what a server lets each use: its tool
    /// exists, its fields are data a file can hold, its defaults fit, and its
    /// numbers are numbers a server can keep.
    fn tenant_decl(&mut self) {
        if let Some(q) = &self.f.quota {
            if q.concurrent.is_some_and(|c| c < 1) {
                self.err(q.line, "`quota`: `concurrent` is 1 or more".to_string());
            }
            if q.runs.iter().any(|(_, n)| *n < 1) {
                self.err(
                    q.line,
                    "`quota`: `runs` is 1 or more in a window".to_string(),
                );
            }
            if let Some(name) = &q.weight_of {
                let field = self.f.tenant.as_ref().and_then(|t| {
                    let mut all = t.fields.iter();
                    all.find(|p| &p.name == name).map(|p| p.ty.clone())
                });
                if field != Some(Type::Int) {
                    self.err(
                        q.line,
                        format!("`quota`: `weight tenant.{name}` reads a whole number of the tenant's profile: `tenant Shop {{ {name}: Int = 1 }}`"),
                    );
                } else if self.f.tenant.as_ref().is_some_and(|t| t.tool.is_some()) {
                    self.err(
                        q.line,
                        format!("`quota`: `weight tenant.{name}` is read before a run begins, from `tenants/<id>.json`, and this profile is served by a tool: write the weight as a number"),
                    );
                }
            }
        }
        if let Some((z, line)) = &self.f.zone {
            if let Err(m) = crate::zone::parse(z) {
                self.err(*line, format!("`zone`: {m}"));
            }
        }
        let Some(d) = &self.f.tenant else {
            return;
        };
        if let Some(tool) = &d.tool {
            let known = self
                .f
                .tools
                .iter()
                .any(|e| e.names.iter().any(|n| &format!("{}.{n}", e.name) == tool));
            if !known {
                self.err(
                    d.line,
                    format!(
                        "`tenant {}`: `from tool {tool}` is no tool of the program",
                        d.name
                    ),
                );
            }
        }
        for p in &d.fields {
            self.ty(&p.ty, d.line);
            if matches!(p.ty.solid(), Type::Agent) {
                self.err(
                    d.line,
                    format!(
                        "`tenant {}`: `{}` is an agent: a profile is data an operator writes",
                        d.name, p.name
                    ),
                );
            }
            if let Some(def) = &p.default {
                let globals = std::collections::HashMap::new();
                let env = crate::expr::Env {
                    file: self.f,
                    globals: &globals,
                    scopes: &[],
                    agents: &[],
                };
                match crate::expr::eval(def, &env, &[], &mut crate::host::NoHost) {
                    Ok(v) => {
                        if let Err(m) = crate::expr::conform(&v, &p.ty, self.f) {
                            self.err(
                                d.line,
                                format!("`tenant {}`: the default of `{}`: {m}", d.name, p.name),
                            );
                        }
                        // The profile's `zone` is the time zone of its runs' day.
                        if p.name == crate::zone::FIELD && matches!(p.ty.solid(), Type::Text) {
                            if let Some(z) = v.as_str().filter(|z| !z.trim().is_empty()) {
                                if let Err(m) = crate::zone::parse(z.trim()) {
                                    self.err(
                                        d.line,
                                        format!("`tenant {}`: the default of `zone`: {m}", d.name),
                                    );
                                }
                            }
                        }
                    }
                    Err(m) => self.err(
                        d.line,
                        format!(
                            "`tenant {}`: the default of `{}` is a plain value: {m}",
                            d.name, p.name
                        ),
                    ),
                }
            }
        }
    }

    /// Signals, who listens to them, and the team's figures.
    fn team(&mut self) {
        let mut seen = HashSet::new();
        for s in &self.f.signals {
            if !seen.insert(&s.name) {
                self.err(s.line, format!("signal `{}` is declared twice", s.name));
            }
            self.ty(&s.ty, s.line);
        }
        let mut typed: Vec<(&String, &Type)> = vec![];
        for (name, ty, line) in &self.f.context_types {
            self.ty(ty, *line);
            match typed.iter().find(|(n, _)| *n == name) {
                Some((_, t)) if *t != ty => self.err(
                    *line,
                    format!(
                        "`use context`: `{name}` is a `{}` in one place, and a `{}` here",
                        crate::expr::type_name(t),
                        crate::expr::type_name(ty)
                    ),
                ),
                _ => typed.push((name, ty)),
            }
        }
        if let Some(team) = &self.f.team {
            let mut names = HashSet::new();
            for m in &team.metrics {
                if !names.insert(&m.name) {
                    self.err(
                        m.line,
                        format!("the team has two metrics named `{}`", m.name),
                    );
                }
                if self.f.texts.iter().any(|t| t.name == m.name) || self.f.context.contains(&m.name)
                {
                    self.err(
                        m.line,
                        format!(
                            "`{}` is already an imported text or a context value",
                            m.name
                        ),
                    );
                }
                // A figure, a word or a flag: something a person reads at a glance.
                if !matches!(m.ty, Type::Int | Type::Text | Type::Bool) {
                    self.err(
                        m.line,
                        format!("metric `{}` is an Int, a Text or a Bool", m.name),
                    );
                } else if crate::expr::conform(&m.start, &m.ty, self.f).is_err() {
                    self.err(
                        m.line,
                        format!(
                            "metric `{}` starts from {}, which is not {}",
                            m.name,
                            m.start,
                            crate::expr::a_type(&m.ty)
                        ),
                    );
                }
            }
            let scopes: Scopes = vec![team.metrics.iter().map(|m| m.name.clone()).collect()];
            for (e, _, line) in &team.targets {
                self.names(e, &scopes, &mut vec![], *line);
            }
        }
        fn nested<'b>(steps: &'b [Step], out: &mut Vec<&'b Listen>) {
            for s in steps {
                if let Step::Workflow(w) = s {
                    out.extend(&w.body.listens);
                    nested(&w.body.steps, out);
                }
                for b in s.blocks() {
                    nested(b, out);
                }
            }
        }
        for w in &self.f.workflows {
            for l in &w.body.ready_listens {
                let Some((name, cond, src)) = &l.skip else {
                    continue;
                };
                let what = format!("`on ready {} skip {name} when {src}`", l.queue);
                self.of_an_item(&l.queue, name, cond, &mut vec![], &what, l.line);
            }
            let mut inner = vec![];
            nested(&w.body.steps, &mut inner);
            for l in inner {
                self.err(l.line, "a signal begins a run: `on signal` goes in a workflow of the file, not in one nested in another".into());
            }
            for l in &w.body.when_listens {
                self.when_listen(w, l);
            }
            for l in &w.body.listens {
                let Some(sig) = self.f.signal(&l.signal) else {
                    let hint = near(&l.signal, self.f.signals.iter().map(|s| s.name.as_str()));
                    self.err(
                        l.line,
                        format!("`on signal {}`: no signal of that name{hint}", l.signal),
                    );
                    continue;
                };
                if !self.f.roles.contains(&l.role) {
                    let hint = near(&l.role, self.f.roles.iter().map(|r| r.as_str()));
                    self.err(
                        l.line,
                        format!(
                            "`on signal {}`: role `{}` is not declared{hint}",
                            l.signal, l.role
                        ),
                    );
                } else if w
                    .body
                    .access
                    .as_ref()
                    .is_some_and(|a| !a.run.is_empty() && !a.run.contains(&l.role))
                {
                    self.err(
                        l.line,
                        format!(
                            "`on signal {}`: `{}` may not run `{}` (see its `access`)",
                            l.signal, l.role, w.name
                        ),
                    );
                }
                if !l.and.is_empty() {
                    self.on_several(w, l);
                    continue;
                }
                // The signal is what the workflow is given: one, or the list of
                // those gathered in a window.
                let given = if l.gather.is_some() {
                    Type::List(Box::new(sig.ty.clone()))
                } else {
                    sig.ty.clone()
                };
                match w.params.first() {
                    Some(p) if p.ty == given => {}
                    _ if l.gather.is_some() => self.err(
                        l.line,
                        format!(
                            "`{}` gathers `{}`: its first input must be the list of them, a {}",
                            w.name,
                            l.signal,
                            crate::expr::type_name(&given)
                        ),
                    ),
                    _ => self.err(
                        l.line,
                        format!(
                            "`{}` listens to `{}`: its first input must be the signal, a {}",
                            w.name,
                            l.signal,
                            crate::expr::type_name(&sig.ty)
                        ),
                    ),
                }
                if let (Some((cond, src)), Some(p)) = (&l.enough, w.params.first()) {
                    self.names(cond, &vec![with_it(&p.name)], &mut vec![], l.line);
                    let mut read = vec![];
                    crate::expr::reads(cond, &mut vec![], &mut read);
                    let its = |r: &String| *r == p.name || *r == crate::attributes::key(&p.name);
                    if !read.iter().any(its) {
                        self.err(l.line, format!(
                            "`on signal {} ... gather ... until {src}` does not read `{}`: it says when there is enough of what is gathered (`until {}.len >= 100`)",
                            l.signal, p.name, p.name));
                    }
                }
                if l.cap.is_some() && l.gather.is_none() {
                    self.err(
                        l.line,
                        format!("`on signal {} ... at most N per hour`: what comes over the cap is gathered into the next run, so it needs `gather` (`gather 2m at most 6 per hour`)", l.signal),
                    );
                }
                if let Some((bound, cond, _)) = &l.skip {
                    self.names(cond, &vec![with_it(bound)], &mut vec![], l.line);
                }
                if let Some((bound, cond, _)) = &l.urgent {
                    if l.gather.is_none() {
                        self.err(
                            l.line,
                            format!("`on signal {} ... urgent`: without `gather` every signal begins its run at once already; `urgent` says which do not wait for the window (`gather 2m urgent e when ...`)", l.signal),
                        );
                    }
                    self.names(cond, &vec![with_it(bound)], &mut vec![], l.line);
                }
                if let Some(p) = w.params.iter().skip(1).find(|p| p.default.is_none()) {
                    self.err(
                        l.line,
                        format!("`{}` is begun by a signal: nobody is there to give `{}`, give it a default", w.name, p.name),
                    );
                }
                if !self.f.context.is_empty() {
                    self.err(
                        l.line,
                        format!(
                            "a run begun by a signal is given no context, and this program uses `{}`",
                            self.f.context.join(", ")
                        ),
                    );
                }
            }
        }
    }

    /// `wait for signal a and b where ... -> x, y`: the condition says which of
    /// each belong together.
    fn reads_each(&mut self, w: &crate::ast::WaitSignal, cond: &Expr) {
        if w.and.is_empty() {
            return;
        }
        // One of them that it does not read goes with any of the others.
        let mut read = vec![];
        crate::expr::reads(cond, &mut vec![], &mut read);
        for (signal, name) in w.each() {
            let its = |r: &String| r == name || *r == crate::attributes::key(name);
            if !read.iter().any(its) {
                self.err(w.line, format!(
                    "`wait for signal {}`: `where {}` does not read `{name}`: which `{signal}` belongs to the others is not said, and any would do",
                    w.signals(), w.cond_src));
            }
        }
    }

    /// `on signal a and b where ... within 3d`: one run for one of each, which
    /// is given them in that order.
    fn on_several(&mut self, w: &Workflow, l: &Listen) {
        let what = format!("`on signal {}`", l.said());
        let mut seen: Vec<&str> = vec![];
        for (i, name) in l.signals().enumerate() {
            let Some(sig) = self.f.signal(name) else {
                let hint = near(name, self.f.signals.iter().map(|s| s.name.as_str()));
                self.err(l.line, format!("{what}: no signal `{name}`{hint}"));
                continue;
            };
            if seen.contains(&name) {
                self.err(l.line, format!("{what}: `{name}` is there twice: a run is given one of each. For several of one signal in one run: `on signal {name} as {} gather 2m`", l.role));
            }
            seen.push(name);
            let ty = crate::expr::type_name(&sig.ty);
            match w.params.get(i) {
                Some(p) if p.ty == sig.ty => {}
                Some(p) => self.err(l.line, format!(
                    "{what}: `{}` is given `{name}` as its input {} (`{}`), which must be a {ty}: the inputs are the signals, in the order they are named",
                    w.name, i + 1, p.name)),
                None => self.err(l.line, format!(
                    "{what}: `{}` has no input for `{name}`: the inputs are the signals, in the order they are named, this one a {ty}",
                    w.name)),
            }
        }
        if let Some(p) = w
            .params
            .iter()
            .skip(seen.len())
            .find(|p| p.default.is_none())
        {
            self.err(
                l.line,
                format!(
                    "`{}` is begun by signals: nobody is there to give `{}`, give it a default",
                    w.name, p.name
                ),
            );
        }
        if w.body.listens.len() > 1 {
            self.err(l.line, format!(
                "{what}: a workflow that begins with several signals listens once: put what the others begin in a workflow of its own"));
        }
        let beside = [
            ("gather", l.gather.is_some()),
            ("at most", l.cap.is_some()),
            ("skip", l.skip.is_some()),
            ("urgent", l.urgent.is_some()),
        ];
        if let Some((word, _)) = beside.iter().find(|(_, there)| *there) {
            let instead = match *word {
                "skip" => ": say in its `where` which of them belong together",
                _ => ": each run is begun by one of each, as soon as they are there",
            };
            self.err(l.line, format!("{what} takes no `{word}`{instead}"));
        }
        if let Some(d) = &l.within {
            if !crate::expr::duration_ms(d).is_some_and(|ms| ms >= 1000) {
                self.err(l.line, format!("{what}: `within {d}` is a second at least"));
            }
        }
        if let Some((cond, src)) = &l.joins {
            let mut known = HashSet::new();
            for (p, _) in w.params.iter().zip(l.signals()) {
                known.extend(with_it(&p.name));
            }
            self.names(cond, &vec![known], &mut vec![], l.line);
            // One of them that it does not read goes with any of the others.
            let mut read = vec![];
            crate::expr::reads(cond, &mut vec![], &mut read);
            for (p, name) in w.params.iter().zip(l.signals()) {
                if !read
                    .iter()
                    .any(|r| r == &p.name || *r == crate::attributes::key(&p.name))
                {
                    self.err(l.line, format!(
                        "{what}: `where {src}` does not read `{}`: which `{name}` belongs to the others is not said, and any would do",
                        p.name));
                }
            }
        }
        if !self.f.context.is_empty() {
            self.err(
                l.line,
                format!(
                    "a run begun by a signal is given no context, and this program uses `{}`",
                    self.f.context.join(", ")
                ),
            );
        }
    }

    /// A schedule starts a whole run with nobody there: it belongs to a
    /// workflow of the file, one that needs nothing it is not given.
    fn schedules(&mut self) {
        fn nested<'b>(steps: &'b [Step], out: &mut Vec<&'b Schedule>) {
            for s in steps {
                if let Step::Workflow(w) = s {
                    out.extend(&w.body.schedules);
                    nested(&w.body.steps, out);
                }
                for b in s.blocks() {
                    nested(b, out);
                }
            }
        }
        for w in &self.f.workflows {
            let mut inner = vec![];
            nested(&w.body.steps, &mut inner);
            for s in inner {
                self.err(
                    s.line,
                    "a schedule starts a run: it goes in a workflow of the file, not in one nested in another".into(),
                );
            }
            for s in &w.body.schedules {
                if matches!(s.when, When::Start) && self.f.tenant.is_some() {
                    self.err(
                        s.line,
                        "schedule: `at start` is one run for a server, and this program serves tenants: a run of each would begin at once, however many there are. Give it a moment of its own (`cron`, `every`, with `spread`)".into(),
                    );
                }
                if let Err(m) = crate::schedule::validate(s) {
                    self.err(s.line, format!("schedule: {m}"));
                }
                if !self.f.roles.contains(&s.role) {
                    let hint = near(&s.role, self.f.roles.iter().map(|r| r.as_str()));
                    self.err(
                        s.line,
                        format!("schedule: role `{}` is not declared{hint}", s.role),
                    );
                } else if w
                    .body
                    .access
                    .as_ref()
                    .is_some_and(|a| !a.run.is_empty() && !a.run.contains(&s.role))
                {
                    self.err(
                        s.line,
                        format!(
                            "schedule: `{}` may not run `{}` (see its `access`)",
                            s.role, w.name
                        ),
                    );
                }
                // What the run is given is written with the schedule: plain
                // values, each for an input the workflow has.
                for (name, value) in &s.inputs {
                    match w.params.iter().find(|p| &p.name == name) {
                        None => {
                            let known: Vec<&str> =
                                w.params.iter().map(|p| p.name.as_str()).collect();
                            self.err(
                                s.line,
                                format!(
                                    "schedule: `{}` has no input `{name}` (it takes: {})",
                                    w.name,
                                    known.join(", ")
                                ),
                            );
                        }
                        Some(p) if p.ty == Type::Agent => {
                            self.agent_value(
                                value,
                                &vec![],
                                s.line,
                                &format!("schedule: `{name}`"),
                            );
                        }
                        Some(_) => {
                            let before = self.errs.len();
                            self.names(value, &vec![], &mut vec![], s.line);
                            if self.errs.len() > before {
                                self.err(
                                    s.line,
                                    format!("schedule: `{name}` is given a value written out: nothing exists yet when a run starts on its own"),
                                );
                            }
                        }
                    }
                    if s.inputs.iter().filter(|(n, _)| n == name).count() > 1 {
                        self.err(s.line, format!("schedule: `{name}` is given twice"));
                    }
                }
                if let Some(p) = w
                    .params
                    .iter()
                    .find(|p| p.default.is_none() && !s.inputs.iter().any(|(n, _)| n == &p.name))
                {
                    self.err(
                        s.line,
                        format!(
                            "schedule: nobody is there to give `{}` when `{}` starts on its own: write `schedule ... with ({}: value)`, or give every input a default",
                            p.name, w.name, p.name
                        ),
                    );
                }
                if let Some(cond) = &s.cond {
                    self.schedule_when(w, s, cond);
                }
                if !self.f.context.is_empty() {
                    self.err(
                        s.line,
                        format!(
                            "schedule: a run that starts on its own is given no context, and this program uses `{}`",
                            self.f.context.join(", ")
                        ),
                    );
                }
            }
        }
    }

    /// A schedule's `when` is asked before any run exists, for every tenant,
    /// at every moment: it reads only what is there without a run (the
    /// tenant's profile, `today`, the notes on the board) and calls nothing,
    /// so that saying no costs a read and not a run.
    fn schedule_when(&mut self, w: &Workflow, s: &Schedule, cond: &Expr) {
        let mut allowed: Vec<String> = vec!["today".into()];
        if self.f.tenant.is_some() {
            allowed.push("tenant".into());
        }
        allowed.extend(w.body.notes.iter().map(|n| n.name.clone()));
        let kept = self.f.shared_notes.iter().filter(|n| !n.per_run);
        allowed.extend(kept.map(|n| n.name.clone()));
        let mut read = vec![];
        crate::expr::reads(cond, &mut vec![], &mut read);
        for n in read.iter().filter(|n| !allowed.contains(n)) {
            self.err(
                s.line,
                format!(
                    "schedule: `when` reads `{n}`, which does not exist before a run: it may read {}",
                    allowed
                        .iter()
                        .map(|a| format!("`{a}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
        }
        fn calls(e: &Expr, f: &File, out: &mut Vec<String>) {
            match e {
                Expr::Rule(name, args) => {
                    if !out.contains(name) {
                        out.push(name.clone());
                        // An `fn` calls no tool and no agent: the
                        // language keeps them pure. A rule's body is read.
                        if let Some(r) = f.rule(name) {
                            calls(&r.body, f, out);
                        }
                    }
                    args.iter().for_each(|x| calls(x, f, out));
                }
                Expr::Agent(r) => {
                    out.push(format!("agent {}", r.name));
                }
                Expr::Check(t, _) => out.push(format!("check {t}")),
                Expr::Lit(_) | Expr::Var(_) => {}
                Expr::Str(parts) => {
                    for p in parts {
                        if let Part::Expr(x) = p {
                            calls(x, f, out);
                        }
                    }
                }
                Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => calls(o, f, out),
                Expr::Binary(l, _, r) => {
                    calls(l, f, out);
                    calls(r, f, out);
                }
                Expr::List(items) | Expr::Tuple(items) => {
                    items.iter().for_each(|x| calls(x, f, out))
                }
                Expr::Struct(_, items) => {
                    for i in items {
                        match i {
                            StructItem::Spread(x) | StructItem::Field(_, x) => calls(x, f, out),
                        }
                    }
                }
                Expr::Call(o, _, args) => {
                    calls(o, f, out);
                    for a in args {
                        match a {
                            Arg::Expr(x) | Arg::Lambda(_, x) => calls(x, f, out),
                        }
                    }
                }
                Expr::If(..) | Expr::Match(..) => {
                    for (x, _) in e.inner() {
                        calls(x, f, out);
                    }
                }
            }
        }
        let mut called = vec![];
        calls(cond, self.f, &mut called);
        for c in &called {
            if c.starts_with("check ") || c.starts_with("agent ") {
                self.err(
                    s.line,
                    format!("schedule: `when` asks for `{c}`: it is asked for every tenant at every moment, before any run, and may call no tool and no agent"),
                );
            } else if self.f.rule(c).is_some() && self.f.func(c).is_none() {
                self.err(
                    s.line,
                    format!("schedule: `when` uses the rule `{c}`: a rule may read the application through a tool; write the condition with an `fn`, or in the `when` itself"),
                );
            }
        }
    }

    /// The signal that begins the run of a test: one its workflow listens for.
    fn begun_by_signal(&mut self, t: &TestDecl, s: &crate::ast::Emit) {
        let of = |w: &Workflow, s: &crate::ast::Emit| {
            let mut all = w.body.listens.iter();
            all.any(|l| l.signals().any(|x| x == s.signal))
        };
        let hears = |w: &Workflow| of(w, s);
        if self.f.signal(&s.signal).is_none() {
            let near = near(&s.signal, self.f.signals.iter().map(|x| x.name.as_str()));
            let m = format!("test \"{}\": no signal `{}`{near}", t.name, s.signal);
            self.err(s.line, m);
        } else if !self.f.workflow(&t.workflow).is_some_and(hears) {
            let m = format!(
                "test \"{}\": `{}` does not listen for `{}`: `on signal {} as ...`, written in it, has a run begin for each",
                t.name, t.workflow, s.signal, s.signal
            );
            self.err(s.line, m);
        }
    }

    /// A run that begins with several signals is given each of them.
    fn all_said(&mut self, t: &TestDecl, w: &Workflow) {
        let Some(first) = &t.said else { return };
        let said: Vec<&str> = std::iter::once(first)
            .chain(&t.also)
            .map(|s| s.signal.as_str())
            .collect();
        let several = w.body.listens.iter().find(|l| !l.and.is_empty());
        let wanted: Vec<&str> = several.map(|l| l.signals().collect()).unwrap_or_default();
        let form = |all: &[&str]| {
            all.iter()
                .map(|s| format!("{s}(...)"))
                .collect::<Vec<_>>()
                .join(" and ")
        };
        if several.is_none() && said.len() > 1 {
            self.err(t.line, format!(
                "test \"{}\": a run of `{}` begins with one signal: write a `run` for each, with `then` before the second",
                t.name, w.name));
        } else if let Some(l) = several.filter(|_| wanted != said) {
            self.err(t.line, format!(
                "test \"{}\": `{}` begins once all of them have come, `on signal {}`: `run {} from signal {}`",
                t.name, w.name, l.said(), w.name, form(&wanted)));
        }
    }

    /// A call that a test has a service send: to an address there is, of an
    /// event that is heard there, and for a run, of what it listens for.
    fn hook_of_test(&mut self, t: &TestDecl, call: &HookCall) {
        let at = format!("test \"{}\"", t.name);
        let path = &call.path;
        let Some(hook) = crate::webhook::of_call(self.f, call) else {
            let known = self.f.webhooks.iter().filter(|h| h.heard.is_none());
            let near = match call.block {
                Some(_) => String::new(),
                None => near(path, known.map(|h| h.path.as_str())),
            };
            let why = crate::webhook::nobody(self.f, call);
            self.err(call.line, format!("{at}: {why}{near}"));
            return;
        };
        let what = hook.what();
        if let crate::ast::HookBody::File(file) = &call.body {
            if let Err(why) = crate::webhook::beside(self.f, file) {
                self.err(call.line, format!("{at}: {why}"));
                return;
            }
        }
        let events: Vec<&str> = hook
            .lines
            .iter()
            .flat_map(|l| l.events.iter().map(String::as_str))
            .collect();
        if let Some(h) = crate::webhook::event_header(hook) {
            if call.event.is_empty() {
                self.err(
                    call.line,
                    format!("{at}: `{path}` is told what happened in the header `{h}`, and not in the call itself: name the event after the address, `webhook \"{path}\" \"{}\" {{ ... }}`", events.first().unwrap_or(&"...")),
                );
                return;
            }
        }
        if !call.event.is_empty() && !hook.lines.iter().any(|l| l.names(&call.event)) {
            let near = near(&call.event, events.into_iter());
            self.err(
                call.line,
                format!("{at}: no line of {what} hears `{}`{near}", call.event),
            );
            return;
        }
        let begins = t.hook.as_ref().is_some_and(|h| std::ptr::eq(h, call));
        let says: Vec<&str> = hook.lines.iter().map(|l| l.signal.as_str()).collect();
        let hears = |s: &&str| {
            let mut all = self.f.listeners(s).into_iter();
            all.any(|(w, _)| w.name == t.workflow)
        };
        if begins && !says.iter().any(hears) {
            self.err(
                call.line,
                format!(
                    "{at}: `{}` listens for no signal that {what} says ({})",
                    t.workflow,
                    says.join(", ")
                ),
            );
        }
    }

    /// A webhook is a door to another service: it says whose calls it takes,
    /// what they are signed with, and which signal each event says.
    fn webhooks(&mut self) {
        let mut seen: Vec<&str> = vec![];
        for h in &self.f.webhooks {
            let what = h.what();
            if h.heard.is_none() {
                self.its_door(h, &mut seen);
            }
            if !self.f.roles.contains(&h.role) {
                let hint = near(&h.role, self.f.roles.iter().map(|r| r.as_str()));
                self.err(
                    h.line,
                    format!("{what}: role `{}` is not declared{hint}", h.role),
                );
            }
            if h.lines.is_empty() {
                self.err(
                    h.line,
                    match h.heard {
                        Some(_) => format!("{what}: it says nothing of what it hears: `on any p: Parcel emit parcel_arrived(p)`"),
                        None => format!("{what}: it hears nothing: `on \"issues\" i: IssueEvent emit issue_changed(i)`"),
                    },
                );
            }
            // A line after one that takes every call of its event is never
            // read.
            let mut taken: Vec<&str> = vec![];
            let mut all = false;
            for l in &h.lines {
                let left: Vec<&String> = l
                    .events
                    .iter()
                    .filter(|e| !taken.contains(&e.as_str()))
                    .collect();
                if all || (!l.events.is_empty() && left.is_empty()) {
                    self.err(
                        l.line,
                        format!("{what}: a line above hears everything this one would: an event goes to the first line that names it and whose `where` holds"),
                    );
                }
                if let Some(e) = l.events.iter().find(|e| e.trim().is_empty()) {
                    self.err(
                        l.line,
                        format!("{what}: \"{e}\" names no event: `on any` hears whatever comes"),
                    );
                }
                let there = match h.from == crate::webhook::AGENTS {
                    true => crate::a2a::calls::all_news(),
                    false => vec![],
                };
                for e in (l.events.iter()).filter(|e| !there.is_empty() && !there.contains(e)) {
                    let hint = near(e, there.iter().map(String::as_str));
                    self.err(
                        l.line,
                        format!("{what}: \"{e}\" is nothing an agent calls back about{hint}. It says how far its task is, \"artifact\" for something it hands over and \"message\" for an answer with no task: \"{}\"", there.join("\", \"")),
                    );
                }
                if l.cond.is_none() {
                    all = all || l.events.is_empty();
                    taken.extend(l.events.iter().map(|e| e.as_str()));
                }
                self.ty(&l.ty, l.line);
                if self.f.signal(&l.signal).is_none() {
                    let hint = near(&l.signal, self.f.signals.iter().map(|s| s.name.as_str()));
                    self.err(
                        l.line,
                        format!("`emit {}`: no signal of that name{hint}", l.signal),
                    );
                }
                let scope = vec![with_it(&l.bind)];
                if let Some((cond, _)) = &l.cond {
                    self.names(cond, &scope, &mut vec![], l.line);
                }
                self.names(&l.value, &scope, &mut vec![], l.line);
                for (_, x) in l.said.iter().flat_map(|s| s.exprs()) {
                    self.names(x, &scope, &mut vec![], l.line);
                }
            }
        }
    }

    /// Where another service calls, whose calls are taken and what shows that
    /// they are its own.
    fn its_door<'h>(&mut self, h: &'h crate::ast::Webhook, seen: &mut Vec<&'h str>) {
        let what = h.what();
        let own = crate::accounts::path_ok(self.f, &h.path);
        if let Err(m) = crate::endpoint::path_ok(&h.path).and(own) {
            self.err(h.line, format!("{what}: {m}"));
        }
        let door = crate::mcp::PATH;
        if h.path == door || h.path.starts_with(&format!("{door}/")) {
            self.err(
                    h.line,
                    format!("{what}: `{door}` is where a program's tools are called: give the webhook another path"),
                );
        }
        if seen.contains(&h.path.as_str()) {
            self.err(
                h.line,
                format!("{what}: another webhook is already there: one path, one service"),
            );
        }
        seen.push(&h.path);
        for w in &self.f.workflows {
            for e in &w.body.exposes {
                if h.path == e.path || h.path.starts_with(&format!("{}/", e.path)) {
                    self.err(
                            h.line,
                            format!("{what}: `{}` is exposed at \"{}\", and what comes after its path is its own: give the webhook another path", w.name, e.path),
                        );
                }
            }
        }
        if h.trail && h.from != crate::webhook::EVENTS {
            self.err(h.line, format!("{what}: `trail: shared` goes on from where an event says it has been, and only a CloudEvent says that: `from cloudevents`"));
        }
        let known = crate::webhook::SENDERS;
        let own = matches!(h.from.as_str(), "header" | "token");
        if !own && !known.contains(&h.from.as_str()) {
            let hint = near(&h.from, known.iter().copied());
            self.err(
                    h.line,
                    format!(
                        "{what}: `{}` is not a service whose signature is known by name{hint}. These are: {}. For another that signs the body with HMAC-SHA256: `from header \"X-Acme-Signature\"`; for one that sends the key itself: `from token \"X-Gitlab-Token\"`",
                        h.from,
                        known.map(|k| format!("`{k}`")).join(", ")
                    ),
                );
        }
        if !own && (h.event.is_some() || h.id.is_some()) {
            self.err(
                    h.line,
                    format!("{what}: where `{}` says the event and the delivery is known: `event:` and `id:` are for `from header` and `from token`", h.from),
                );
        }
        for (word, name) in [
            (
                if h.from == "token" {
                    "from token"
                } else {
                    "from header"
                },
                own.then_some(&h.header),
            ),
            ("event", h.event.as_ref()),
            ("id", h.id.as_ref()),
        ] {
            let Some(name) = name else { continue };
            let plain = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !plain {
                self.err(
                        h.line,
                        format!("{what}: `{word}` takes the name of a header, letters, digits and `-`: \"X-Acme-Signature\""),
                    );
            }
        }
        if !h
            .key
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            self.err(
                    h.line,
                    format!("{what}: `key` is the NAME of a variable on the server, in capitals (`GITHUB_SECRET`), never the key itself"),
                );
        }
    }

    /// What an `events` block says of a message broker, whichever it is.
    fn at_broker(&mut self, d: &crate::ast::EventsDecl) {
        let what = format!("events {}", d.name);
        if let Some(g) = &d.group {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
            if g.is_empty() || g.len() > 100 || !g.chars().all(plain) {
                self.err(
                    d.line,
                    format!("{what}: `group` is a name of letters, digits, `-` and `_`: `group: \"desks\"`"),
                );
            } else if d.hears == 0 {
                self.err(
                    d.line,
                    format!("{what}: `group` says which servers share what comes, and the block hears nothing: `hear \"parcels/#\" as ...`"),
                );
            }
        }
        for s in &d.sends {
            let Some(to) = &s.to else {
                if let Some(b) = &s.bind {
                    self.err(
                        s.line,
                        format!("{what}: `send {} {b}`: `{b}` is the value in the place it goes to, and none is said: `to \"orders/{{{b}.id}}\"`", s.signal),
                    );
                }
                continue;
            };
            let scope: Vec<HashSet<String>> = s.bind.iter().map(|b| with_it(b)).collect();
            self.names(to, &scope, &mut vec![], s.line);
        }
        for s in &d.sends {
            let scope: Vec<HashSet<String>> = s.bind.iter().map(|b| with_it(b)).collect();
            for (i, (n, v)) in s.headers.iter().enumerate() {
                self.names(v, &scope, &mut vec![], s.line);
                let fine = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
                let why = match () {
                    _ if n.is_empty() || !n.chars().all(fine) => {
                        "the name of a header is letters, digits, `-`, `_` and `.`"
                    }
                    _ if s.headers[..i].iter().any(|(x, _)| x.eq_ignore_ascii_case(n)) => {
                        "it is there twice"
                    }
                    _ if n.eq_ignore_ascii_case("content-type") => {
                        "the engine says that one; a `Text` that is no JSON says what it is in the `attributes` of its signal, `\"datacontenttype\": \"text/csv\"`"
                    }
                    _ if n.eq_ignore_ascii_case("authorization") => {
                        "the key of the block goes there: `key: EVENTS_KEY`"
                    }
                    _ if d.header.as_ref().is_some_and(|h| h.eq_ignore_ascii_case(n)) => {
                        "the key of the block goes there (`header`)"
                    }
                    _ if n.to_ascii_lowercase().starts_with("ce-") => {
                        "what a CloudEvent says of itself is said by its signal"
                    }
                    _ => continue,
                };
                self.err(
                    s.line,
                    format!("{what}: `send {}`, header \"{n}\": {why}", s.signal),
                );
            }
        }
        let f = self.f;
        let ears = || (f.webhooks.iter()).filter(|h| h.of(&d.name));
        let mut seen: Vec<&str> = vec![];
        for h in ears() {
            for t in h.heard.iter().flat_map(|x| &x.topics) {
                if seen.contains(&t.as_str()) {
                    self.err(
                        h.line,
                        format!("{what}: \"{t}\" is heard already: what differs is said by the lines in one `hear`"),
                    );
                }
                seen.push(t);
            }
        }
        // What a run says, the program's own workflows are told at once: heard
        // again from the broker, it would begin them twice.
        let kind = d.url.as_deref().and_then(crate::broker::kind_of);
        for s in &d.sends {
            let Some(place) = s.to.as_ref().and_then(crate::bus::fixed) else {
                continue;
            };
            let back = ears().find(|h| {
                h.lines
                    .iter()
                    .any(|l| l.signal == s.signal && l.events.is_empty())
                    && h.heard.iter().flat_map(|x| &x.topics).any(|t| match kind {
                        Some(k) => crate::broker::fits(k, t, &place),
                        None => *t == place,
                    })
            });
            if back.is_some() {
                self.err(
                    s.line,
                    format!("{what}: `{0}` goes to \"{place}\", where the program hears it and says `{0}` again: whoever listens for it here would be told twice. Let what is heard be a signal of another name", s.signal),
                );
            }
        }
    }

    /// `data: avro`: each value of the block is of a type that says how it goes
    /// so.
    fn in_bytes(&mut self, d: &EventsDecl) {
        let what = format!("events {}", d.name);
        let registry = d.registry.is_some() || d.registry_var.is_some();
        let Some(sort) = d.data else {
            if registry {
                self.err(d.line, format!("{what}: `registry` is where the schemas of its values are numbered, and these go as JSON: `data: avro` or `data: protobuf` says what they go in. (JSON that has such a number before it is heard without a registry)"));
            }
            return;
        };
        let f = self.f;
        let why = |ty: &Type| -> Option<String> {
            let own = crate::coded::of(f, ty);
            if own.is_some_and(|w| w.sort() == sort) {
                return None;
            }
            let name = crate::expr::type_name(ty);
            Some(match own {
                Some(w) => format!("`data: {}`, and `{name}` is read from a schema of {}: a block has its values in one or the other", sort.word(), w.sort().name()),
                None => format!(
                    "`data: {}`, and `{name}` does not say how it goes in {}: a type read from such a schema does, {}",
                    sort.word(),
                    sort.name(),
                    sort.declared(match ty.solid() {
                        Type::Named(n) => n.rsplit("::").next().unwrap_or(n),
                        _ => "Parcel",
                    })
                ),
            })
        };
        for s in &d.sends {
            if let Some(m) = f.signal(&s.signal).and_then(|x| why(&x.ty)) {
                self.err(s.line, format!("{what}: `send {}`: {m}", s.signal));
            }
        }
        for l in (f.webhooks.iter().filter(|h| h.of(&d.name))).flat_map(|h| &h.lines) {
            // (What it was written by says what it is.)
            if registry && sort == crate::coded::Sort::Avro && l.ty == Type::Json {
                continue;
            }
            if let Some(m) = why(&l.ty) {
                self.err(l.line, format!("{what}: `{}: ...`: {m}", l.bind));
            }
        }
    }

    /// An `events` block: signals there are, each once, from a source that is
    /// said.
    fn events_out(&mut self) {
        let mut seen: Vec<&str> = vec![];
        let says = match self.f.events.is_empty() {
            true => vec![],
            false => crate::workspace::facts(self.f).says,
        };
        for d in &self.f.events {
            let what = format!("events {}", d.name);
            if seen.contains(&d.name.as_str()) {
                self.err(d.line, format!("{what}: there is another of that name"));
            }
            seen.push(&d.name);
            let plain =
                |t: &str| !t.is_empty() && !t.chars().any(|c| c.is_whitespace() || c.is_control());
            if !plain(&d.source) && !(d.source.is_empty() && d.form == Form::Plain) {
                self.err(
                    d.line,
                    format!("{what}: `source` says which program its events are from, as an address with no blank in it: `source: \"https://shop.example\"`"),
                );
            }
            if d.sends.is_empty() && d.hears == 0 {
                self.err(
                    d.line,
                    format!("{what}: it sends nothing: `send order_placed`"),
                );
            }
            if d.trail && d.form == Form::Plain && !d.sends.is_empty() {
                self.err(d.line, format!("{what}: with `trail: shared` an event says where its signal has been, and `form: plain` sends the value alone. `form: headers` has the value as its body too, and what the event says of itself in headers"));
            }
            // Of a variable, the server says it as it begins.
            if let Some(m) = d
                .url
                .as_deref()
                .and_then(|u| crate::bus::misfit(self.f, d, u))
            {
                self.err(d.line, format!("{what}: {m}"));
            }
            self.at_broker(d);
            self.in_bytes(d);
            for (line, why) in crate::asyncapi::misfits(self.f, d) {
                self.err(line, format!("{what}: {why}"));
            }
            if let Some(k) = &d.key {
                let name = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
                if !k.chars().all(name) {
                    self.err(
                        d.line,
                        format!("{what}: `key` is the NAME of a variable, in capitals (`EVENTS_KEY`), never the key itself"),
                    );
                }
            }
            if let Some(door) = &d.door {
                self.door_of_events(d, door, &what);
            }
            if let Some(h) = &d.header {
                let name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
                if h.is_empty() || !h.chars().all(name) {
                    self.err(
                        d.line,
                        format!("{what}: `header` takes the name of a header, letters, digits and `-`: \"X-Api-Key\""),
                    );
                } else if d.key.is_none() && d.door.is_none() {
                    self.err(
                        d.line,
                        format!("{what}: `header` says where the key goes, and there is none: `key: EVENTS_KEY`"),
                    );
                }
            }
            for (i, s) in d.sends.iter().enumerate() {
                let (signal, kind, line) = (&s.signal, &s.kind, &s.line);
                if self.f.signal(signal).is_none() {
                    let hint = near(signal, self.f.signals.iter().map(|s| s.name.as_str()));
                    self.err(*line, format!("{what}: no signal `{signal}`{hint}"));
                } else if d.sends[..i].iter().any(|s| &s.signal == signal) {
                    self.err(*line, format!("{what}: `{signal}` is sent already"));
                }
                // What goes out is what the runs say.
                let mut said = says.iter().filter(|x| &x.signal == signal);
                let from_outside = |x: &&crate::workspace::Says| {
                    x.workflow.starts_with("events ") || x.workflow.starts_with("webhook ")
                };
                if let Some(x) = said.next().filter(from_outside) {
                    if said.all(|x| from_outside(&x)) {
                        self.err(*line, format!("{what}: `{signal}` would never be sent: what goes out is what a run says with `emit`, and this signal is said by `{}` alone. Have a workflow take what came and say it: `workflow pass(it: ...) {{ on signal came as ...  emit {signal}(...) }}`", x.workflow));
                    }
                }
                if kind.as_ref().is_some_and(|k| !plain(k)) {
                    self.err(
                        *line,
                        format!("{what}: `send {signal} as` names the type of its events, with no blank in it: `as \"com.example.order.placed\"`"),
                    );
                }
            }
        }
    }

    /// An `events` block that signs in where it sends to. What it sends is said
    /// by the program, after the run went on: in nobody's name but its own.
    fn door_of_events(&mut self, d: &EventsDecl, door: &Endpoint, what: &str) {
        let (word, line) = door.way_in().unwrap_or(("oauth", d.line));
        for (there, other) in [(d.key.is_some(), "key"), (d.header.is_some(), "header")] {
            if there {
                self.err(line, format!("{what} has both `{word}` and `{other}`: it is sent with a key, or signed in to"));
            }
        }
        if door.per_run() {
            self.err(line, format!("{what}: `per run`: what a run says is sent once the run went on, or is over, and its keys are gone by then. An `api` is asked with a key of the run: a `tool` of one can send it"));
        }
        if door.oauth.as_ref().is_some_and(|o| o.each) {
            self.err(line, format!("{what}: `account: per person`: what a run says is sent in the program's name, whoever it ran for. A `tool` of an `api` acts on a person's own account"));
        }
        if let Some(n) = crate::hosts::of_sign_in(door).first() {
            self.err(line, format!("{what}: `{{{n}}}`, in the address where it signs in: that is one place, the same for all that is sent, or each tenant's own (`token: SIGN_IN_URL per tenant`)"));
        }
        let at = d.url.as_deref().unwrap_or("");
        let kind = crate::broker::kind_of(at);
        if door.each_signed() && kind == Some(crate::broker::Kind::Ws) {
            self.err(line, format!("{what}: `{word}` signs each request, and a WebSocket is one that stays open: `basic`, `oauth` or `key`"));
        }
        // (A queue of Amazon's says itself which service and region it is of.)
        let why = door.signed.as_ref().filter(|_| kind.is_none());
        if let Some(why) = why.and_then(|s| crate::clouds::unsaid(s, d.url.as_deref())) {
            self.err(line, format!("{what}: {why}"));
        }
    }

    /// A model, or an agent of another program, that is signed in to. It is
    /// asked in the program's name, whoever the run is for.
    fn door_of_agent(&mut self, a: &AgentDecl, door: &Endpoint) {
        let Some((word, line)) = door.way_in() else {
            return;
        };
        let what = format!("agent `{}`", a.name);
        let ways = [
            a.key.is_some(),
            door.oauth.is_some(),
            door.login.is_some(),
            door.signed.is_some(),
        ];
        if ways.iter().filter(|w| **w).count() > 1 {
            let both = match a.key.is_some() {
                true => format!("both `key` and `{word}`"),
                false => "two ways to sign in".into(),
            };
            self.err(
                line,
                format!("{what} has {both}: it is asked with a key, or signed in to in one way"),
            );
        }
        if a.provider == "local" {
            self.err(line, format!("{what} is `local`: its model runs on this machine, and there is nobody to sign in to"));
        } else if a.url.is_none()
            && a.url_var.is_none()
            && ["anthropic", "openai"].contains(&a.provider.as_str())
        {
            self.err(line, format!("{what} has `{word}` and no `url`: its maker's own service is asked with a `key`. Of a model served elsewhere, say where: `url: \"https://...\"`"));
        }
        if door.per_run() {
            self.err(line, format!("{what}: `per run`: a model is asked in the program's name, or in each tenant's (`{}: VARIABLE per tenant`)", if word == "oauth" { "secret" } else { "password" }));
        }
        if door.oauth.as_ref().is_some_and(|o| o.each || o.discovers) {
            self.err(line, format!("{what}: a model is asked in the program's name: `account: per person` and `issuer: discover` are for a set of tools"));
        }
        if let Some(n) = crate::hosts::of_sign_in(door).first() {
            self.err(line, format!("{what}: `{{{n}}}`, in the address where it signs in: that is one place, the same for all that it is asked, or each tenant's own (`token: SIGN_IN_URL per tenant`)"));
        }
        if a.does.is_some() && door.each_signed() {
            self.err(line, format!("{what}: `{word}` signs each request, and those of an agent with `does` are not: `oauth`, `basic` or `key`"));
        }
        let why = door.signed.as_ref();
        if let Some(why) = why.and_then(|s| crate::clouds::unsaid(s, a.url.as_deref())) {
            self.err(line, format!("{what}: {why}"));
        }
    }

    /// An endpoint is a door to the outside: it says who may come through,
    /// as whom, and it opens on a workflow that a stranger can start.
    /// What an endpoint and a route both say: as whom its callers act, who
    /// may call, how often and from which pages.
    fn door(&mut self, w: &Workflow, e: &Expose, what: &str) {
        if !self.f.roles.contains(&e.role) {
            let hint = near(&e.role, self.f.roles.iter().map(|r| r.as_str()));
            self.err(
                e.line,
                format!("{what}: role `{}` is not declared{hint}", e.role),
            );
        } else if w
            .body
            .access
            .as_ref()
            .is_some_and(|a| !a.run.is_empty() && !a.run.contains(&e.role))
        {
            self.err(
                e.line,
                format!(
                    "{what}: `{}` may not run `{}` (see its `access`)",
                    e.role, w.name
                ),
            );
        }
        if let Some(why) = w.not_startable() {
            self.err(e.line, format!("{what}: {why}"));
        }
        if let Some(s) = &e.signed_in {
            self.signed_in(w, e, s, what);
        }
        self.page_sign_in(e, what);
        match (&e.key, e.open) {
            _ if e.signed_in.is_some() => {}
            (None, false) => self.err(
                e.line,
                format!("{what}: say who may call it: `key: NAME_OF_A_VARIABLE` (callers present the token that variable holds), `signed_in: \"https://login.example.com\" for \"desk\"` (each presents the token of who signed in there), or `open: yes` for anyone who can reach the server"),
            ),
            (Some(_), true) => self.err(
                e.line,
                format!("{what}: it has a `key` and is `open`: one or the other"),
            ),
            (Some(k), false) if !k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') => self.err(
                e.line,
                format!("{what}: `key` is the NAME of a variable on the server, in capitals (`SDR_KEY`), never the token itself"),
            ),
            _ => {}
        }
        if let Some((n, per)) = &e.limit {
            if *n < 1 {
                self.err(e.line, format!("{what}: `limit` is at least 1 request"));
            }
            if !["second", "minute", "hour", "day"].contains(&per.as_str()) {
                self.err(
                    e.line,
                    format!("{what}: `limit` is per `second`, `minute`, `hour` or `day`, not per `{per}`"),
                );
            }
        }
        for o in e.origins.iter().filter(|o| *o != "*") {
            let rest = o.strip_prefix("https://").or(o.strip_prefix("http://"));
            if rest
                .is_none_or(|r| r.is_empty() || r.contains('/') || r.contains(char::is_whitespace))
            {
                self.err(
                    e.line,
                    format!("{what}: an origin is where a page comes from, `https://app.example.com`, with no path: \"{o}\" is not one (`origins: any` allows every page)"),
                );
            }
        }
        // A stranger gives values, not the program's own workers.
        for p in &w.params {
            if crate::expr::holds_agent(&p.ty, self.f) && p.default.is_none() {
                self.err(
                    e.line,
                    format!(
                        "{what}: `{}` takes `{}`, which holds an agent: a caller from outside does not choose who works, so the input has a default (`{}: {} = ...`)",
                        w.name,
                        p.name,
                        p.name,
                        crate::expr::type_name(&p.ty)
                    ),
                );
            }
        }
        if !self.f.context.is_empty() {
            self.err(
                e.line,
                format!(
                    "{what}: a run begun from outside is given no context, and this program uses `{}`",
                    self.f.context.join(", ")
                ),
            );
        }
    }

    /// `route`: a plain address of the web. Its path and its body give the
    /// workflow its inputs, and what the workflow returns is the answer.
    fn routes(&mut self) {
        let all: Vec<(&Workflow, &Route)> = crate::endpoint::routes(self.f);
        for (n, (w, r)) in all.iter().enumerate() {
            let line = r.door.line;
            let what = format!("route {} \"{}\"", r.method, r.path);
            let input = |name: &str| w.params.iter().find(|p| p.name == name);
            let takes = || match w.params.is_empty() {
                true => "it takes nothing".to_string(),
                false => format!(
                    "it takes `{}`",
                    w.params
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join("`, `")
                ),
            };
            let own = crate::accounts::path_ok(self.f, &r.path);
            if let Err(m) = crate::endpoint::route_path_ok(r).and(own) {
                self.err(line, format!("{what}: {m}"));
                continue;
            }
            self.door(w, &r.door, &what);
            let mut wrong = crate::aloud::wrong(self.f, w, &r.door);
            wrong.extend(crate::aloud::wrong_route(self.f, w, r));
            for why in wrong {
                self.err(line, format!("{what}: {why}"));
            }
            let mut said: Vec<&str> = vec![];
            for (name, _) in r.parts().filter(|(_, is)| *is) {
                match input(name) {
                    None => self.err(
                        line,
                        format!("{what}: `{{{name}}}` is no input of `{}` ({})", w.name, takes()),
                    ),
                    Some(_) if said.contains(&name) => {
                        self.err(line, format!("{what}: `{{{name}}}` is there twice"))
                    }
                    Some(p) if matches!(p.ty, Type::Optional(_))
                        || !crate::endpoint::in_an_address(&p.ty, self.f) => self.err(
                        line,
                        format!(
                            "{what}: `{name}` is {}, and a part of a path is one word: a text, a number, a yes or no, or one of a few words",
                            crate::expr::type_name(&p.ty)
                        ),
                    ),
                    Some(_) => {}
                }
                said.push(name);
            }
            let bodied = !matches!(r.method.as_str(), "get" | "delete");
            if let Some(b) = &r.body {
                match input(b) {
                    _ if !bodied => self.err(
                        line,
                        format!("{what}: a `{}` has no body: its inputs are in the path and in the query (`?{b}=...`)", r.method),
                    ),
                    None => self.err(
                        line,
                        format!("{what}: `body: {b}` names no input of `{}` ({})", w.name, takes()),
                    ),
                    Some(_) if said.contains(&b.as_str()) => {
                        self.err(line, format!("{what}: `{b}` is in the path already"))
                    }
                    Some(_) => {}
                }
            }
            for (name, _) in r.door.signed_in.iter().flat_map(|s| &s.claims) {
                if said.contains(&name.as_str())
                    || r.body.as_ref() == Some(name)
                    || r.headers.iter().any(|(n, _)| n == name)
                {
                    self.err(
                        line,
                        format!("{what}: `{name}` is read from the token its caller signed in with (`claims`), and from the request too: a caller could say another"),
                    );
                }
            }
            for name in &r.scripts {
                let text = self.f.texts.iter().find(|t| t.name == *name);
                let why = match text {
                    None => format!("names no imported text: `import \"{name}.js\" as {name}`, at the top of the file"),
                    Some(_) if r.reply != Reply::Html => "runs in a page, and this route answers with none: `reply: html`".to_string(),
                    Some(t) if crate::endpoint::ends_a_script(&t.content) => "has `</script` or `<!--` in it, which ends a script in a page: write it `<\\/script`".to_string(),
                    Some(_) => continue,
                };
                self.err(line, format!("{what}: `scripts: {name}` {why}"));
            }
            for (name, header) in &r.headers {
                let p = input(name);
                let why = if p.is_none() {
                    format!("names no input of `{}` ({})", w.name, takes())
                } else if said.contains(&name.as_str()) {
                    "is given already: in the path, or by another header".to_string()
                } else if r.body.as_ref() == Some(name) {
                    "is the whole body already".to_string()
                } else if !crate::endpoint::header_name(header) {
                    "is no name of a header: letters, digits and `-`, as in \"User-Agent\""
                        .to_string()
                } else if crate::endpoint::holds_a_key(header) {
                    "holds a key, and an input is on the record of the run: `key: VARIABLE` holds callers to one".to_string()
                } else if p.is_some_and(|p| !crate::endpoint::in_an_address(p.ty.solid(), self.f)) {
                    "is one line of text: the input is a text, a number, a yes or no, or one of a few words".to_string()
                } else {
                    said.push(name);
                    continue;
                };
                self.err(
                    line,
                    format!("{what}: `headers: {{ {name}: \"{header}\" }}` {why}"),
                );
            }
            for p in &w.params {
                // A file comes in a form, as a page sends one.
                if crate::sent::holds_a_file(&p.ty, self.f) && !bodied {
                    self.err(
                        line,
                        format!("{what}: `{}` holds a file, which an address does not: make it a `route post`, which has a body", p.name),
                    );
                    continue;
                }
                // In a query, a value is a text.
                let held =
                    said.contains(&p.name.as_str()) || p.default.is_some() || r.door.knows(&p.name);
                let ty = match p.ty.solid() {
                    Type::List(inner) => inner.solid(),
                    t => t,
                };
                if !bodied
                    && !held
                    && !crate::endpoint::in_an_address(ty, self.f)
                    && *ty != Type::Json
                {
                    self.err(
                        line,
                        format!(
                            "{what}: `{}` is {}, which an address does not hold: make it a `route post`, which has a body",
                            p.name,
                            crate::expr::type_name(&p.ty)
                        ),
                    );
                }
            }
            let out = w.out_type.solid();
            let page = matches!(out, Type::Text)
                || matches!(out, Type::Named(n) if n == crate::endpoint::REPLY);
            if r.reply != Reply::Json && !page {
                self.err(
                    line,
                    format!(
                        "{what}: it answers with {}, so `{}` returns a `Text`, or a `{}`: it returns {}",
                        if r.reply == Reply::Html { "a page (`reply: html`)" } else { "a text (`reply: text`)" },
                        w.name,
                        crate::endpoint::REPLY,
                        crate::expr::type_name(&w.out_type)
                    ),
                );
            }
            if let Some(d) = &r.door.wait {
                if crate::expr::duration_ms(d).is_none_or(|ms| ms > 600_000) {
                    self.err(
                        line,
                        format!("{what}: `wait` is at most 10m: whoever asks holds a connection open (`wait: 0s` answers at once, and the run goes on)"),
                    );
                }
            }
            // Two at one address, whatever their inputs are called.
            let shape = |r: &Route| {
                let parts: Vec<String> = r
                    .parts()
                    .map(|(p, is)| if is { "{}".to_string() } else { p.to_string() })
                    .collect();
                (r.method.clone(), parts)
            };
            if let Some((o, _)) = all[..n].iter().find(|(_, o)| shape(o) == shape(r)) {
                self.err(
                    line,
                    format!("{what}: `{}` has a route there already: one method and one path, one workflow", o.name),
                );
            }
            let words: String = r
                .parts()
                .take_while(|(_, is)| !is)
                .map(|(p, _)| format!("/{p}"))
                .collect();
            for (o, e) in crate::endpoint::all(self.f) {
                if words == e.path || words.starts_with(&format!("{}/", e.path)) {
                    self.err(
                        line,
                        format!("{what}: `{}` is exposed at \"{}\", and what comes after its path is its own: give the route another path", o.name, e.path),
                    );
                }
            }
            if self.f.webhooks.iter().any(|h| h.path == r.path) {
                self.err(
                    line,
                    format!("{what}: a webhook is there: give the route another path"),
                );
            }
        }
    }

    fn exposes(&mut self) {
        fn nested<'b>(steps: &'b [Step], out: &mut Vec<&'b Expose>) {
            for s in steps {
                if let Step::Workflow(w) = s {
                    out.extend(&w.body.exposes);
                    out.extend(w.body.routes.iter().map(|r| &r.door));
                    nested(&w.body.steps, out);
                }
                for b in s.blocks() {
                    nested(b, out);
                }
            }
        }
        let mut seen: Vec<(&str, &str)> = vec![];
        let door = crate::mcp::PATH;
        let tools = self
            .f
            .workflows
            .iter()
            .any(|w| w.body.exposes.iter().any(|e| e.mcp));
        for w in &self.f.workflows {
            let mut inner = vec![];
            nested(&w.body.steps, &mut inner);
            for e in inner {
                self.err(
                    e.line,
                    "an endpoint begins a run: `expose` and `route` go in a workflow of the file, not in one nested in another".into(),
                );
            }
            for e in &w.body.exposes {
                let what = format!("expose \"{}\"", e.path);
                let own = crate::accounts::path_ok(self.f, &e.path);
                if let Err(m) = crate::endpoint::path_ok(&e.path).and(own) {
                    self.err(e.line, format!("{what}: {m}"));
                }
                if tools && (e.path == door || e.path.starts_with(&format!("{door}/"))) {
                    self.err(
                        e.line,
                        format!("{what}: `{door}` is where the program's tools are called (`mcp: yes`): give the endpoint another path"),
                    );
                }
                let twin = self
                    .f
                    .workflows
                    .iter()
                    .flat_map(|w| &w.body.exposes)
                    .find(|o| o.mcp && o.path != e.path && o.line < e.line && o.name() == e.name());
                if let (true, Some(o)) = (e.mcp, twin) {
                    self.err(
                        e.line,
                        format!("{what}: as a tool it is `{}`, and so is \"{}\": give one of them another path", e.name(), o.path),
                    );
                }
                if e.mcp && crate::mcp::BESIDE.contains(&e.name().as_str()) {
                    self.err(
                        e.line,
                        format!("{what}: `{}` is a tool beside the program's own (so are `{}`): give the endpoint another path, or `mcp: no`", e.name(), crate::mcp::BESIDE.join("`, `")),
                    );
                }
                for (path, other) in &seen {
                    let (a, b) = (path.trim_end_matches('/'), e.path.trim_end_matches('/'));
                    if a == b {
                        self.err(
                            e.line,
                            format!("{what}: `{other}` is already exposed there: one path, one workflow"),
                        );
                    } else if a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/")) {
                        self.err(
                            e.line,
                            format!("{what}: it and \"{path}\" (`{other}`) are one inside the other: what comes after an endpoint's path is its own (`/runs`, `/socket`)"),
                        );
                    }
                }
                seen.push((&e.path, &w.name));
                self.door(w, e, &what);
                if let Some(why) = e.ag_ui.then(|| crate::ag_ui::wrong(self.f, w, e)).flatten() {
                    self.err(e.line, why);
                }
                if let Some(why) = e
                    .chat
                    .then(|| crate::ag_ui::forgets(self.f, w, e))
                    .flatten()
                {
                    self.err(e.line, why);
                }
                for why in crate::aloud::wrong(self.f, w, e) {
                    self.err(e.line, format!("{what}: {why}"));
                }
                for d in &e.files {
                    let parts = std::path::Path::new(d).components();
                    if !parts
                        .into_iter()
                        .any(|c| matches!(c, std::path::Component::Normal(_)))
                    {
                        self.err(
                            e.line,
                            format!("{what}: `files` names folders whose files a caller may be handed, `files: \"reports\"`: \"{d}\" would be all there is"),
                        );
                    }
                }
                if let Some(d) = &e.wait {
                    match crate::expr::duration_ms(d) {
                        Some(ms) if (1_000..=600_000).contains(&ms) => {}
                        _ => self.err(
                            e.line,
                            format!("{what}: `wait` is between 1s and 10m: a caller that waits holds a connection open"),
                        ),
                    }
                }
            }
        }
    }

    /// `signed_in: … for …  claims: { … }`: where its callers sign in, and
    /// the inputs that are read from what they signed in with.
    fn signed_in(&mut self, w: &Workflow, e: &Expose, s: &SignedIn, what: &str) {
        let line = s.line.max(e.line);
        if s.issuer == Told::default() {
            let word = match s.introspect {
                Some(_) if s.claims.is_empty() => "`introspect` asks about",
                _ => "`claims` are read from",
            };
            self.err(
                line,
                format!("{what}: {word} the token of who signed in: say where that is, `signed_in: \"https://login.example.com\" for \"desk\"`"),
            );
            return;
        }
        let other = match (&e.key, e.open) {
            (Some(k), _) => Some(format!("`key: {k}`")),
            (_, true) => Some("`open: yes`".to_string()),
            _ => None,
        };
        if let Some(other) = other {
            self.err(
                line,
                format!("{what}: it has `signed_in` and {other}: one or the other (two endpoints may run one workflow)"),
            );
        }
        if let Told::Text(at) = &s.issuer {
            let far = at.strip_prefix("https://").is_some_and(|r| !r.is_empty());
            let near = at.starts_with("http://") && crate::net::is_local(at);
            if !far && !near || at.contains(['?', '#', '{']) || at.contains(char::is_whitespace) {
                self.err(
                    line,
                    format!("{what}: `signed_in` begins with the address of the sign-in as its tokens name it (their `iss`), on `https://`: \"{at}\" is not one"),
                );
            }
        }
        if s.audience == Told::default() {
            self.err(
                line,
                format!("{what}: `for` names this program as the sign-in knows it (its tokens' `aud`), and is not empty: else a token for another program opens it"),
            );
        }
        if let Some(i) = &s.introspect {
            self.introspect(i, what);
        }
        let mut had: Vec<&str> = vec![];
        for (name, claim) in &s.claims {
            let p = w.params.iter().find(|p| p.name == *name);
            let why = match p {
                None => format!("names no input of `{}`{}", w.name, near(name, w.params.iter().map(|p| p.name.as_str()))),
                Some(_) if had.contains(&name.as_str()) => "is there twice".to_string(),
                Some(p) if claim == SignedIn::BEARER => {
                    let may_lack = p.default.is_some() || matches!(p.ty, Type::Optional(_));
                    if *p.ty.solid() != Type::Secret {
                        format!("is {}: the token somebody signed in with is a `Secret`, which is kept with no run and shown nowhere: `{name}: Secret`", crate::expr::type_name(&p.ty))
                    } else if e.page && !may_lack {
                        format!("may be none: who signs in on the page (`page: yes`) has a session, and no token: `{name}: Secret?`")
                    } else {
                        had.push(name);
                        continue;
                    }
                }
                Some(p) if *p.ty.solid() == Type::Secret => format!("is a `Secret`, and what a token says of someone is none. The token itself is `claims: {{ {name}: bearer }}`"),
                Some(_) if claim.trim().is_empty() => "names no claim: `\"sub\"` is who they are".to_string(),
                Some(p) if !claimed(&p.ty, self.f) => format!(
                    "is {}: what a sign-in says of someone is a text, a number, a yes or no, one of a few words, or a list of these",
                    crate::expr::type_name(&p.ty)
                ),
                Some(_) => {
                    had.push(name);
                    continue;
                }
            };
            let said = match claim.as_str() {
                SignedIn::BEARER => "bearer".into(),
                claim => format!("\"{claim}\""),
            };
            self.err(
                line,
                format!("{what}: `claims: {{ {name}: {said} }}` {why}"),
            );
        }
    }

    /// `introspect: { client: DESK_CLIENT  secret: DESK_SECRET }`.
    fn introspect(&mut self, i: &Introspect, what: &str) {
        let what = format!("{what}: `introspect`");
        const FORM: &str = "`introspect: { client: DESK_CLIENT  secret: DESK_SECRET }`";
        if i.client == Told::default() || i.secret.is_empty() {
            self.err(
                i.line,
                format!("{what} says as whom the place is asked, with the name and the secret it gave this program: {FORM}"),
            );
        }
        let capitals = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        if !i.secret.chars().all(capitals) {
            self.err(
                i.line,
                format!("{what}: `secret` is the NAME of a variable on the server, in capitals (`DESK_SECRET`): `{}` is not one", i.secret),
            );
        }
        if let Some(Told::Text(at)) = &i.at {
            let far = at.strip_prefix("https://").is_some_and(|r| !r.is_empty());
            let near = at.starts_with("http://") && crate::net::is_local(at);
            if !far && !near || at.contains(['#', '{']) || at.contains(char::is_whitespace) {
                self.err(
                    i.line,
                    format!("{what}: `at` is the address where the place is asked about a token, on `https://`: \"{at}\" is not one"),
                );
            }
        }
        if let Some(d) = &i.keep {
            if !crate::expr::duration_ms(d).is_some_and(|ms| (0..=600_000).contains(&ms)) {
                self.err(
                    i.line,
                    format!("{what}: `keep` is at most 10m: a token that was taken back is good here for that long"),
                );
            }
        }
    }

    /// `page: yes { client: PAGE_CLIENT  secret: PAGE_SECRET }`: how people
    /// sign in to the page that the engine draws.
    fn page_sign_in(&mut self, e: &Expose, what: &str) {
        let o = &e.opens;
        if !o.signs_in() {
            return;
        }
        if e.signed_in.is_none() {
            self.err(
                e.line,
                format!("{what}: `client`, `secret`, `scopes` and `lasts` are of a page that people sign in to: say where, `signed_in: \"https://login.example.com\" for \"desk\"`"),
            );
            return;
        }
        let capitals = |v: &str| {
            v.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        };
        if let Some(v) = o.secret.as_deref().filter(|v| !capitals(v)) {
            self.err(
                e.line,
                format!("{what}: `secret` is the NAME of a variable on the server, in capitals (`PAGE_SECRET`): `{v}` is not one"),
            );
        }
        if o.client == Some(Told::default()) {
            self.err(
                e.line,
                format!("{what}: `client` is empty: it is the page's name where people sign in"),
            );
        }
        for s in &o.scopes {
            if s.is_empty() || s.contains(char::is_whitespace) {
                self.err(
                    e.line,
                    format!("{what}: `scopes` holds one scope a text (`scopes: [\"groups\"]`): \"{s}\" is not one"),
                );
            }
        }
        if let Some(d) = &o.lasts {
            let day = 86_400_000;
            if !crate::expr::duration_ms(d).is_some_and(|ms| (60_000..=30 * day).contains(&ms)) {
                self.err(
                    e.line,
                    format!("{what}: `lasts` is between 1m and 30d: how long someone who signed in on the page stays so"),
                );
            }
        }
    }

    fn err(&mut self, line: usize, msg: String) {
        let msg = crate::attributes::in_words(msg);
        self.errs.push(format!("line {line}: {msg}"));
    }

    fn ty(&mut self, t: &Type, line: usize) {
        match t {
            Type::Optional(inner) if matches!(**inner, Type::Approval) => self.err(
                line,
                "an Approval is a person's yes or no: there is always one".into(),
            ),
            Type::List(inner) | Type::Map(inner) | Type::Optional(inner) => self.ty(inner, line),
            Type::Tuple(parts) => {
                for p in parts {
                    if crate::expr::holds_agent(p, self.f) {
                        self.err(
                            line,
                            "an agent is not kept in a tuple: give it a field of a type, where it has a name".into(),
                        );
                    }
                    self.ty(p, line);
                }
            }
            // `Page<Lead>`: the type it is made from, and what it is given.
            Type::Named(n) if self.f.applied.contains_key(n) => {
                let (base, args) = self.f.applied[n].clone();
                match self.f.type_decl(&base).filter(|d| d.origin.is_none()) {
                    None => {
                        let hint = habits::a_type(&base)
                            .unwrap_or_else(|| near(&base, self.types.iter().copied()));
                        self.err(line, format!("type `{base}` is not declared{hint}"))
                    }
                    Some(d) if d.params.is_empty() => self.err(
                        line,
                        format!("`{base}` takes no type: it is written `{base}`, not `{n}`"),
                    ),
                    Some(d) if d.params.len() != args.len() => self.err(
                        line,
                        format!(
                            "`{base}` takes {} type(s) (`{base}<{}>`), and is given {}",
                            d.params.len(),
                            d.params.join(", "),
                            args.len()
                        ),
                    ),
                    Some(_) => {}
                }
                for a in &args {
                    self.ty(a, line);
                }
            }
            Type::Named(n) if !self.types.contains(n.as_str()) => {
                let hint = habits::a_type(n).unwrap_or_else(|| near(n, self.types.iter().copied()));
                if self.f.trait_decl(n).is_some() {
                    self.err(
                        line,
                        format!("`{n}` is a trait, not a type: a value is of one type. To take any type that answers to it, write `fn name<T: {n}>(x: T)`"),
                    )
                } else {
                    self.err(line, format!("type `{n}` is not declared{hint}"))
                }
            }
            // A type that takes types is no type until it is given them.
            Type::Named(n) => {
                if let Some(d) = self.f.type_decl(n).filter(|d| !d.params.is_empty()) {
                    self.err(
                        line,
                        format!(
                            "`{n}` takes {} type(s): write which, `{n}<{}>`",
                            d.params.len(),
                            d.params
                                .iter()
                                .map(|_| "Text")
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    fn role(&mut self, r: &str, line: usize) {
        if !self.f.roles.iter().any(|x| x == r) {
            self.err(
                line,
                format!(
                    "role `{r}` is not declared (`use roles {{ ... }}`){}",
                    near(r, self.f.roles.iter().map(String::as_str))
                ),
            );
        }
    }

    /// An imported text and a context value are read everywhere: a step, an
    /// input or a loop that took their name would replace them without a word.
    fn not_a_global(&mut self, name: &str, line: usize) {
        if self.f.texts.iter().any(|t| t.name == name) || self.f.context.iter().any(|c| c == name) {
            self.err(
                line,
                format!(
                    "`{name}` is already an imported text or a context value: choose another name"
                ),
            );
        }
        // The day and the moment the run began are the language's own, and
        // so is `tenant` where the program has a tenant profile.
        if matches!(name, "today" | "started") || (name == "tenant" && self.f.tenant.is_some()) {
            self.err(
                line,
                format!("`{name}` is the language's own (when the run began): choose another name"),
            );
        }
        if self.f.metric(name).is_some() {
            self.err(
                line,
                format!("`{name}` is one of the team's metrics: choose another name (to change it, `post {name} = ...`)"),
            );
        }
        if self.f.memory(name).is_some()
            || self.f.session(name).is_some()
            || self.f.knowledge_of(name).is_some()
        {
            self.err(
                line,
                format!("`{name}` is a memory, a session or a knowledge source of the program: choose another name"),
            );
        }
    }

    fn bind(&mut self, scopes: &mut Scopes, name: &str, line: usize) {
        self.not_a_global(name, line);
        // One name, one thing, all through the workflow: what its tasks
        // rest on is read by that name.
        if self.handed.contains(name) && !scopes.last().unwrap().contains(name) {
            self.err(
                line,
                format!(
                    "`{name}` is the agent this workflow is handed: give this value another name"
                ),
            );
        }
        // `_` names nothing, however often it is written.
        if name == "_" {
            return;
        }
        if !scopes.last_mut().unwrap().insert(name.to_string()) {
            self.err(
                line,
                format!("`{name}` is already defined in this workflow"),
            );
        }
    }

    /// A signal a test looks for, and what it should carry.
    fn said_signal(&mut self, test: &str, c: &CallSeen, line: usize) {
        let sig = &c.tool;
        let Some(ty) = self.f.signal(sig).map(|s| s.ty.clone()) else {
            let hint = near(sig, self.f.signals.iter().map(|s| s.name.as_str()));
            self.err(
                line,
                format!("test \"{test}\": `expect emitted {sig}`: no signal of that name{hint}"),
            );
            return;
        };
        let known = vec![HashSet::from(
            ["result", "today", "started"].map(String::from),
        )];
        for (n, x) in &c.args {
            // `emitted incident("till")`: the whole of what it carries.
            if n.is_empty() {
                self.names(x, &known, &mut vec![], line);
                continue;
            }
            let fields: Vec<&str> = match &ty {
                Type::Named(t) => self.f.type_decl(t).map_or(vec![], |t| {
                    t.fields.iter().map(|(f, _)| f.as_str()).collect()
                }),
                _ => vec![],
            };
            if !fields.contains(&n.as_str()) {
                let hint = near(n, fields.iter().copied());
                self.err(
                    line,
                    format!(
                        "test \"{test}\": signal `{sig}` carries `{}`, which has no `{n}`{hint}",
                        crate::expr::type_name(&ty)
                    ),
                );
            }
            self.names(x, &known, &mut vec![], line);
        }
    }

    /// The calls a test looks for: each to a tool there is, by inputs it has.
    fn seen(&mut self, e: &Expectation, line: usize) {
        for c in e.seen() {
            let name = c.tool.as_str();
            // A function of the application: when it was called is known,
            // and not with what.
            if self.f.handlers.contains(&c.tool) {
                if !c.args.is_empty() {
                    self.err(
                        line,
                        format!("`{name}` is a function of the application, and the run gives it no inputs: `expect called {name}`"),
                    );
                }
                continue;
            }
            if self.f.offered_workflow(name).is_some() || self.f.workflow(name).is_some() {
                self.err(
                    line,
                    format!("`{name}` is a workflow, and no tool: `expect event workflow.done in {name}` says it was played, `expect begun {name}` that it was begun as a run of its own"),
                );
                continue;
            }
            if matches!(name, "load_skill" | "read_skill_file") {
                let one = self.f.skills.first().map_or("refunds", |s| s.name.as_str());
                self.err(
                    line,
                    format!("`{name}` is how an agent asks for a skill, and no tool of the program: `expect loaded {one}`, `expect !loaded {one}`, `expect read {one} \"<file>\"`"),
                );
                continue;
            }
            if !self.tools.contains(name) {
                let known = self.tools.iter().copied();
                let known = known.chain(self.f.handlers.iter().map(String::as_str));
                let alone = name.rsplit('.').next().unwrap_or(name);
                let hint = match self.tools.contains(alone) {
                    true => format!(": a tool is named without its set, `{alone}`"),
                    false => near(name, known),
                };
                self.err(
                    line,
                    format!("`expect called {name}`: no tool or handler of that name{hint}"),
                );
                continue;
            }
            let inputs: Option<Vec<String>> = self
                .f
                .contract(name)
                .filter(|t| t.has_input || !t.inputs.is_empty())
                .map(|t| t.inputs.iter().map(|(n, _)| n.clone()).collect());
            for (n, x) in &c.args {
                if let Some(known) = inputs.as_ref().filter(|i| !i.contains(n)) {
                    let hint = near(n, known.iter().map(String::as_str));
                    self.err(line, format!("`{name}` has no input `{n}`{hint}"));
                }
                self.names(
                    x,
                    &vec![HashSet::from(
                        ["result", "today", "started"].map(String::from),
                    )],
                    &mut vec![],
                    line,
                );
            }
        }
    }

    fn event_kind(&mut self, kind: &str, line: usize) {
        if !EVENT_KINDS.contains(&kind) {
            self.err(
                line,
                format!("`{kind}` is not an event a run writes{}", events_like(kind)),
            );
        }
    }

    /// A hook lives inside a workflow: it cannot see the run begin or end
    /// around it, an answer recorded from outside, or what hooks themselves do.
    fn hookable(&mut self, kind: &str, line: usize) {
        self.event_kind(kind, line);
        let hint = match kind {
            "run.started" => "use `before workflow`",
            "run.done" => "use `on finalize`",
            "run.failed" => "use `on error`",
            "run.cancelled" | "workflow.cancelled" => "use `on cancel`",
            "ask.answered" | "hook.fired" | "handler.called" | "handler.failed" | "run.spawned"
            | "run.migrated" | "run.paused" | "run.resumed" | "task.paused" | "task.told" => "no hook can see it",
            "approval.decided" => {
                "it is written by the run a queued call is handed to: listen for the signal `approval_decided`"
            }
            _ => return,
        };
        self.err(line, format!("`on event {kind}` would never fire: {hint}"));
    }

    /// A type may hold itself (a tree, a chain) as long as a value of it
    /// can end: through a field that may be none, a list, or a shape of an
    /// enum that does not hold it. One that cannot has no value at all.
    fn recursive_types(&mut self) {
        // A name no type has is an error of its own (`ty`), and no ring.
        fn ends(t: &Type, done: &HashSet<&str>, f: &File) -> bool {
            match t {
                Type::List(_) | Type::Map(_) | Type::Optional(_) => true,
                Type::Tuple(parts) => parts.iter().all(|p| ends(p, done, f)),
                Type::Named(n) => done.contains(n.as_str()) || f.type_decl(n).is_none(),
                _ => true,
            }
        }
        // The types a value of which can be written out, found by going
        // round until no new one is.
        let mut done: HashSet<&str> = HashSet::new();
        loop {
            let before = done.len();
            for t in &self.f.types {
                let all = |fields: &[(String, Type)]| {
                    fields.iter().all(|(_, ty)| ends(ty, &done, self.f))
                };
                let can = if !t.choices.is_empty() {
                    true
                } else if !t.variants.is_empty() {
                    t.variants.iter().any(|v| all(&v.fields))
                } else if let Some(is) = &t.held.is {
                    ends(is, &done, self.f)
                } else {
                    all(&t.fields)
                };
                if can {
                    done.insert(&t.name);
                }
            }
            if done.len() == before {
                break;
            }
        }
        for t in self.f.types.iter().filter(|t| t.origin.is_none()) {
            if done.contains(t.name.as_str()) {
                continue;
            }
            // Said of the type that holds itself, not of one that only
            // holds such a type.
            let own = |ty: &Type| -> bool {
                fn named<'t>(t: &'t Type, out: &mut Vec<&'t str>) {
                    match t {
                        Type::Tuple(parts) => parts.iter().for_each(|p| named(p, out)),
                        Type::Named(n) => out.push(n),
                        _ => {}
                    }
                }
                let mut out = vec![];
                named(ty, &mut out);
                out.iter()
                    .any(|n| !done.contains(n) && self.f.type_decl(n).is_some())
            };
            let through: Vec<&str> = t
                .fields
                .iter()
                .chain(t.variants.iter().flat_map(|v| v.fields.iter()))
                .filter(|(_, ty)| own(ty))
                .map(|(f, _)| f.as_str())
                .collect();
            if t.held.is.is_some() {
                self.errs.push(format!(
                    "line {}: type `{}` is said by itself: what stands after the `=` is a type that is known without it",
                    t.line, t.name
                ));
                continue;
            }
            let way = if t.variants.is_empty() {
                format!(
                    "let `{}` be none (`?`) or a list",
                    through
                        .first()
                        .copied()
                        .unwrap_or("the field that holds it")
                )
            } else {
                "give it a shape that does not hold it".to_string()
            };
            self.errs.push(format!(
                "line {}: type `{}` contains itself with no way to end: every value of it would hold another. To hold itself, {way}",
                t.line, t.name
            ));
        }
    }

    /// A line of a test that says the task goes to another agent, or what one
    /// that was given the floor says. Of several tasks of the name, one that
    /// may is enough.
    fn changes_hands(&mut self, n: &str, a: &ScriptAttempt, t: &TestDecl) {
        let all = crate::memory::tasks(self.f);
        let tasks: Vec<&Task> = all.into_iter().filter(|t| t.name == n).collect();
        if tasks.is_empty() {
            return;
        }
        let of = |m: String| format!("test \"{}\": {m}", t.name);
        if let Some((to, _)) = &a.hands {
            let may: Vec<_> = (tasks.iter())
                .filter_map(|t| Some((t, t.hands.as_ref()?)))
                .collect();
            if may.is_empty() {
                let m = of(format!("task `{n}` never goes to another agent: one that may says to whom (`handoffs: [{to}]`)"));
                return self.err(t.line, m);
            }
            // Another workflow may have a task of this name that a person leads.
            let led = |h: &Hands| h.leader.as_ref().map(|(role, _)| role.clone());
            let role = may.iter().find_map(|(_, h)| led(h));
            let may: Vec<_> = may.into_iter().filter(|(_, h)| led(h).is_none()).collect();
            let goes = |(t, h): &(&&Task, &Hands)| {
                let agents = t.by.iter().chain(&h.to);
                let mut names = agents
                    .map(|r| &r.name)
                    .chain(h.people.iter().map(|(r, _)| r));
                names.any(|n| n == to) || t.by.is_none()
            };
            if let Some(role) = role.filter(|_| !may.iter().any(goes)) {
                let m = of(format!("task `{n}` hands nothing over: a `{role}` says who speaks next, `answer {n} with {to} \"...\" as {role}`"));
                return self.err(t.line, m);
            }
            let known: Vec<&AgentRef> = (may.iter())
                .flat_map(|(t, h)| t.by.iter().chain(&h.to))
                .collect();
            let people: Vec<&str> = (may.iter())
                .flat_map(|(_, h)| h.people.iter().map(|(role, _)| role.as_str()))
                .collect();
            let sure = !known.iter().any(|r| r.handed) && may.iter().all(|(t, _)| t.by.is_some());
            let a_person = people.contains(&to.as_str());
            if !a_person
                && (self.f.agent(to).is_none() || sure && !known.iter().any(|r| r.name == *to))
            {
                let names = known.iter().map(|r| r.name.as_str()).chain(people);
                let hint = near(to, names.clone());
                let list: Vec<String> = names.map(|n| format!("`{n}`")).collect();
                let m = of(format!(
                    "task `{n}` cannot go to `{to}`: it goes from hand to hand among {}{hint}",
                    list.join(", ")
                ));
                self.err(t.line, m);
            }
        }
        let led = |t: &&Task| t.hands.as_ref().is_some_and(|h| h.led);
        if a.says.is_some() && !tasks.iter().any(led) {
            let m = of(format!("`says` is what an agent answers that was given the floor, in a task with `speakers:`. What `{n}` hands in is `returns`"));
            self.err(t.line, m);
        }
    }

    /// An agent named where it works (`agent:`, `agents:`, `by:`): it
    /// exists, and it is given what it takes. Named with nothing, it is the
    /// agent as a workflow above gave it its inputs, or with its defaults.
    /// One handed to the workflow comes as it was given.
    fn agent_use(&mut self, r: &AgentRef, scopes: &Scopes, inh: &Inherited<'a>) {
        if r.handed {
            self.held(r, scopes, "agent");
            return;
        }
        if self.agent_given(r, scopes) && r.args.is_empty() {
            self.agent_ready(&r.name, inh, r.line, &format!("`{}`", r.name));
        }
    }

    /// A name that is no agent of the program, where an agent works: a
    /// value that holds one. It exists here, and is named alone: the agent
    /// comes with what it was given where it was made.
    fn held(&mut self, r: &AgentRef, scopes: &Scopes, what: &str) {
        if !scopes.iter().any(|s| s.contains(&r.name)) && self.f.func(&r.name).is_some() {
            self.err(
                r.line,
                format!(
                    "`{0}` is an `fn`: where an agent works, name the agent or a value that holds one. Give what `{0}` works out a name first (`let who = {0}(...)`), then name `who`",
                    r.name
                ),
            );
        } else if !scopes.iter().any(|s| s.contains(&r.name)) {
            let known: Vec<&str> = self
                .f
                .agents
                .iter()
                .map(|a| a.name.as_str())
                .chain(scopes.iter().flatten().map(String::as_str))
                .collect();
            let hint = near(&r.name, known.into_iter());
            let why = match self.later(&r.name, r.line) {
                Some(line) => format!(
                    "`agent: {0}`: who works here is settled before the first step, and `{0}` is worked out by one (line {line}): give it to each task that is to use it, `by: {0}`",
                    r.name
                ),
                None => format!("{what} `{}` is not declared{hint}", r.name),
            };
            self.err(r.line, why);
        } else if !r.args.is_empty() {
            self.err(
                r.line,
                format!(
                    "`{}` holds an agent, which comes with what it was given: it is named alone",
                    r.name
                ),
            );
        }
    }

    /// The line of the step that works out this value, in the workflow whose
    /// `agent:` names it at `line`.
    fn later(&self, name: &str, line: usize) -> Option<usize> {
        fn of(steps: &[Step], name: &str) -> Option<usize> {
            steps.iter().find_map(|s| match s {
                Step::Let(n, _, line, _) if n == name => Some(*line),
                Step::Made(m) if m.name == name => Some(m.line),
                Step::Hold(h) if h.who.as_deref() == Some(name) => Some(h.line),
                s => s.blocks().into_iter().find_map(|b| of(b, name)),
            })
        }
        self.f
            .workflows
            .iter()
            .filter(|w| w.body.agents.iter().any(|a| a.line == line))
            .find_map(|w| of(&w.body.steps, name))
    }

    /// An agent named alone in an expression has what it needs: a workflow
    /// around gave it its inputs, or every one of them has a default.
    fn agent_alone(&mut self, name: &str, line: usize) {
        let Some(a) = self.f.agent(name) else { return };
        let (bound, open) = &self.around;
        if a.required() > 0 && !bound.iter().any(|b| b == name) && !open {
            self.err(
                line,
                format!(
                    "agent `{name}` takes inputs and nothing here gives them: write `{}`",
                    a.signature()
                ),
            );
        }
    }

    /// `senior(company, effort: "high")` in an expression: the agent is
    /// declared, and given what it takes.
    fn agent_made(
        &mut self,
        name: &str,
        args: &[Expr],
        given: &[Option<String>],
        scopes: &Scopes,
        locals: &mut Vec<String>,
        line: usize,
    ) {
        let Some(a) = self.f.agent(name) else {
            let why = self.own_step(name).unwrap_or_else(|| {
                let hint = near(name, self.f.agents.iter().map(|a| a.name.as_str()));
                format!("agent `{name}` is not declared{hint}")
            });
            self.err(line, why);
            return;
        };
        for x in args {
            self.names(x, scopes, locals, line);
        }
        if args.is_empty() {
            self.agent_alone(name, line);
            return;
        }
        if a.params.is_empty() {
            return self.err(line, crate::expr::an_agent_works(name));
        }
        match crate::link::in_order(&format!("agent `{name}`"), args, given, &a.params) {
            Err(errs) => errs.into_iter().for_each(|e| self.err(line, e)),
            Ok(ordered) if ordered.len() < a.required() || ordered.len() > a.params.len() => self
                .err(
                    line,
                    format!(
                        "agent `{name}` takes {} input(s), got {}: it is `{}`",
                        a.params.len(),
                        ordered.len(),
                        a.signature()
                    ),
                ),
            Ok(_) => {}
        }
    }

    /// The agent exists, and what it is given can be read here and is as
    /// many values as it takes. Whether it is declared.
    fn agent_given(&mut self, r: &AgentRef, scopes: &Scopes) -> bool {
        let Some(a) = self.f.agent(&r.name) else {
            if self.f.func(&r.name).is_some() {
                self.err(
                    r.line,
                    format!(
                        "`{0}` is an `fn`: where an agent works, name the agent or a value that holds one. Give what `{0}` works out a name first (`let who = {0}(...)`), then name `who`",
                        r.name
                    ),
                );
                return false;
            }
            let hint = near(&r.name, self.f.agents.iter().map(|a| a.name.as_str()));
            self.err(r.line, format!("agent `{}` is not declared{hint}", r.name));
            return false;
        };
        for x in &r.args {
            self.names(x, scopes, &mut vec![], r.line);
        }
        if !r.args.is_empty() && (r.args.len() < a.required() || r.args.len() > a.params.len()) {
            self.err(
                r.line,
                format!(
                    "agent `{}` takes {} input(s), got {}: it is `{}`",
                    r.name,
                    a.params.len(),
                    r.args.len(),
                    a.signature()
                ),
            );
        }
        true
    }

    /// A value that must be an agent, where nothing is running yet (a
    /// default, a schedule's input, a test's): given plain values, with
    /// nothing left for someone else to give. That it is an agent is the
    /// type checker's to say.
    fn agent_value(&mut self, e: &Expr, scopes: &Scopes, line: usize, what: &str) {
        let before = self.errs.len();
        self.names(e, scopes, &mut vec![], line);
        if self.errs.len() > before {
            self.err(line, format!("{what} names an agent, given values written out: `senior`, or `senior(\"Nord\")`"));
        }
    }

    /// An agent named with nothing in brackets has what it needs: a workflow
    /// above gave it its inputs, or every one of them has a default.
    fn agent_ready(&mut self, name: &str, inh: &Inherited<'a>, line: usize, what: &str) {
        let Some(a) = self.f.agent(name) else {
            return;
        };
        if a.required() > 0 && !inh.bound.contains(&name) && !inh.open {
            self.err(
                line,
                format!(
                    "{what}: agent `{name}` takes inputs and nothing here gives them: write `{}`, or name it with its inputs on a workflow above (`agents: [...]`)",
                    a.signature()
                ),
            );
        }
    }

    /// Whoever a failed task is handed up to has what it needs, where the
    /// task stands. One written with its values was looked at where it is
    /// written; one handed to the workflow comes as it was given.
    /// What a step says is to happen when a time of its item passes: the
    /// role and the signal are the program's.
    fn late_names(&mut self, k: &crate::ast::Keep, scopes: &Scopes) {
        for l in k.lates() {
            if let Some((role, m)) = &l.notify {
                if !self.f.roles.contains(role) {
                    let hint = near(role, self.f.roles.iter().map(|r| r.as_str()));
                    self.err(
                        k.line,
                        format!("`else notify {role}`: role `{role}` is not declared{hint}"),
                    );
                }
                self.names(m, scopes, &mut vec![], k.line);
            }
        }
        for (signal, v) in k.later_signals() {
            if self.f.signal(signal).is_none() {
                let hint = near(signal, self.f.signals.iter().map(|s| s.name.as_str()));
                self.err(
                    k.line,
                    format!("`emit {signal}`: no signal of that name{hint}"),
                );
            }
            self.names(v, scopes, &mut vec![], k.line);
        }
    }

    /// `long_answers: digest over 8000 characters`: a workflow of the program
    /// that is given a text and returns one.
    fn sums_up(&mut self, a: &AgentDecl, what: &str, c: &crate::condense::Condense) {
        let form = "`workflow digest(said: Text) -> Text { ... }`";
        if a.no_tools && what == "long_answers" {
            self.err(
                c.line,
                format!(
                    "agent `{}`: `{what}` is of what its tools answer, and it says `tools: none`",
                    a.name
                ),
            );
        }
        let Some(w) = self.f.workflow(&c.by) else {
            let hint = near(&c.by, self.f.workflows.iter().map(|w| w.name.as_str()));
            return self.err(
                c.line,
                format!("agent `{}`: `{what}: {}` names a workflow of the program, which is given what is long and returns what is read in its place: {form}{hint}", a.name, c.by),
            );
        };
        if let Err(why) = crate::condense::told(self.f, w) {
            self.err(
                c.line,
                format!("agent `{}`: `{what}: {}`: {why}: {form}", a.name, c.by),
            );
        }
    }

    fn escalations(&mut self, acts: &[Action], inh: &Inherited<'a>, line: usize) {
        for act in acts {
            if let Action::Escalate(r) = act {
                if !r.handed && r.args.is_empty() {
                    self.agent_ready(&r.name, inh, line, &format!("`escalate to {}`", r.name));
                }
            }
        }
    }

    /// `escalate to senior(company)`: what it gives can be read where the
    /// policy is written, and is as many values as the agent takes.
    fn escalation_values(&mut self, acts: &[Action], scopes: &Scopes) {
        for act in acts {
            if let Action::Escalate(r) = act {
                if r.handed && !scopes.iter().any(|s| s.contains(&r.name)) {
                    let known: Vec<&str> = self.f.agents.iter().map(|a| a.name.as_str()).collect();
                    self.err(
                        r.line,
                        format!(
                            "`escalate to {}`: no agent of that name (there is: {})",
                            r.name,
                            known.join(", ")
                        ),
                    );
                } else if r.handed {
                    self.held(r, scopes, "agent");
                } else if !r.args.is_empty() {
                    self.agent_given(r, scopes);
                }
            }
        }
    }

    /// What a hook tells people names things that exist. `known` is what
    /// could be read where the hook is played.
    /// `of` is what it reads of a failure: nothing, where none has happened.
    fn words(&mut self, acts: &[Action], known: &Scopes, line: usize, reads: &str, of: &[&str]) {
        for act in acts {
            let mut read = vec![];
            let what = match act {
                Action::Notify(who, msg) | Action::Ask(who, msg, _) => {
                    for p in msg {
                        if let Part::Expr(e) = p {
                            crate::expr::reads(e, &mut vec![], &mut read);
                        }
                    }
                    match act {
                        Action::Notify(..) => format!("`notify {who}`: its message"),
                        _ => format!("`ask {who}`: its message"),
                    }
                }
                Action::Emit(e) => {
                    e.exprs()
                        .for_each(|x| crate::expr::reads(x, &mut vec![], &mut read));
                    format!("`emit {}`: what it sends", e.signal)
                }
                Action::Kind(_, _, Some(w)) => {
                    crate::expr::reads(&w.cond, &mut vec![], &mut read);
                    format!("`on fail ... when {}`: its condition", w.src)
                }
                Action::Wait(_) | Action::For(_) | Action::Backoff(_) => {
                    for p in act.pauses() {
                        if let Lasts::Times(e, _) | Lasts::Until(e) = &p.how {
                            crate::expr::reads(e, &mut vec![], &mut read);
                        }
                    }
                    "`on fail`: how long it waits".to_string()
                }
                _ => continue,
            };
            read.sort();
            read.dedup();
            for name in read {
                // What a failure says of itself, for a program that has no
                // name of its own by it (SPEC section 7, failure kinds).
                if known.iter().any(|s| s.contains(&name)) || of.contains(&name.as_str()) {
                    continue;
                }
                if crate::failure::NAMES.contains(&name.as_str()) || name == crate::failure::STOPPED
                {
                    let there = match of {
                        [] => "nothing has failed where it is played: `on fail { notify ... }` reads it, and so do `on error` and `on finalize`".to_string(),
                        _ => format!(
                            "here it reads {} of what happened, and an `on fail` the rest",
                            of.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(" and ")
                        ),
                    };
                    self.err(line, format!("{what} reads `{name}`: {there}"));
                    continue;
                }
                let of_it = [
                    "error",
                    "err",
                    "reason",
                    "why",
                    "message",
                    "exception",
                    "failure_message",
                ];
                let told = of.contains(&crate::failure::REASON);
                let kind = ["failure_kind", "failure_type", "kind"].contains(&name.as_str());
                let hint = match of_it.contains(&name.as_str()) && told {
                    _ if kind && of.contains(&"failure") => " (what kind of failure it is, `auth` say, is `failure`)".into(),
                    true if !of.contains(&"failure") => " (what it failed or was stopped for is `failure_reason`)".into(),
                    true => " (why it failed is `failure_reason`, and what kind of failure it is, `failure`)".into(),
                    false => near(&name, known.iter().flatten().map(String::as_str)),
                };
                self.err(
                    line,
                    format!("{what} reads `{name}`, and nothing by that name exists here{hint}: {reads}"),
                );
            }
        }
    }

    /// `early: yes`: a question put as its workflow begins has nothing to
    /// read but what the workflow is given, and no clock before its turn.
    fn early_asks(&mut self, name: &str, body: &'a crate::ast::Body) {
        let mut made = HashSet::new();
        Self::bound_names(&body.steps, &mut made);
        made.extend(body.notes.iter().map(|n| n.name.clone()));
        for s in &body.steps {
            if !matches!(s, Step::Workflow(_)) {
                s.blocks().into_iter().for_each(|b| self.no_early(b));
            }
            let Step::Ask(a) = s else { continue };
            if !a.early {
                continue;
            }
            let named = a.named().filter_map(|(_, p)| p.who.as_ref());
            for e in named.chain(a.seen()).chain(a.press.exprs()) {
                let mut read = vec![];
                crate::expr::reads(e, &mut vec![], &mut read);
                crate::expr::work_read(e, &mut read);
                if let Some(n) = read.iter().find(|n| made.contains(*n)) {
                    self.err(a.line, format!("`early: yes` puts `{}` as `{name}` begins, and it reads `{n}`, which is not known yet then: an early question reads what the workflow is given", a.out_name));
                }
            }
            let clock = a.timeout.is_some()
                || a.backup.is_some()
                || a.release.is_some()
                || a.suspend.is_some()
                || !a.moves.is_empty();
            if clock {
                self.err(a.line, format!("`{}` is put before its turn (`early: yes`), so no time runs out on it: leave out its `timeout`, `else ... after`, `pass to`, `release` and `suspend`, or `early`", a.out_name));
            }
        }
    }

    fn no_early(&mut self, steps: &'a [Step]) {
        for s in steps {
            match s {
                Step::Ask(a) if a.early => self.err(a.line, format!("`early: yes` puts a question as its workflow begins, and whether `{}` is asked at all is not known then: it stands among the steps of the workflow itself, in no block of it", a.out_name)),
                Step::Workflow(_) => continue,
                _ => {}
            }
            for b in s.blocks() {
                self.no_early(b);
            }
        }
    }

    /// Every name the steps of a workflow give a value to, however deep.
    fn bound_names(steps: &[Step], out: &mut HashSet<String>) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    out.insert(t.out_name.clone());
                }
                Step::Workflow(w) => {
                    out.extend(w.out_name.clone());
                    Self::bound_names(&w.body.steps, out);
                }
                Step::Run(r) => {
                    out.insert(r.out_name.clone());
                }
                Step::Ask(a) => {
                    out.insert(a.out_name.clone());
                }
                Step::Call(c) => {
                    out.insert(c.out_name.clone());
                }
                Step::Keep(k) => {
                    if let crate::ast::KeepOp::Take { bind, .. }
                    | crate::ast::KeepOp::Look { bind, .. }
                    | crate::ast::KeepOp::Recall { bind, .. }
                    | crate::ast::KeepOp::Count { bind, .. }
                    | crate::ast::KeepOp::Stand { bind, .. }
                    | crate::ast::KeepOp::Stop {
                        bind: Some(bind), ..
                    }
                    | crate::ast::KeepOp::StopEvery {
                        bind: Some(bind), ..
                    }
                    | crate::ast::KeepOp::Tell {
                        bind: Some(bind), ..
                    } = &k.op
                    {
                        out.insert(bind.clone());
                    }
                    if let crate::ast::KeepOp::Move(m) = &k.op {
                        out.extend(m.bind.clone());
                    }
                }
                Step::Let(name, ..) => {
                    out.insert(name.clone());
                }
                Step::For(f) => {
                    out.extend(f.bind.clone());
                    out.extend(f.isolated.clone());
                    out.extend(f.again.as_ref().and_then(|a| a.work.clone()));
                    out.insert(f.var.clone());
                }
                Step::If(i) => out.extend(i.bind.clone()),
                Step::Race(r) => {
                    out.extend(r.bind.clone());
                    out.extend(r.isolated.clone());
                }
                Step::Repeat(r) => out.extend(r.bind.clone()),
                Step::Listen(l) => out.extend(l.bind.clone()),
                Step::Stages(g) => out.extend(g.bind.clone()),
                Step::Hold(h) => {
                    out.extend(h.bind.clone());
                    out.extend(h.who.clone());
                }
                Step::Made(u) => {
                    out.insert(u.name.clone());
                }
                _ => {}
            }
            for b in s.blocks() {
                Self::bound_names(b, out);
            }
        }
    }

    /// `moderation { ... }` and `injection_scan { ... }`: one backend each, an
    /// address or a tool, a protocol the engine speaks.
    fn screens(&mut self) {
        let mut seen: HashSet<&str> = HashSet::new();
        for s in &self.f.screens {
            if !seen.insert(&s.which) {
                self.err(
                    s.line,
                    format!(
                        "`{}` is declared twice: a program has one backend for it",
                        s.which
                    ),
                );
            }
            let what = &s.which;
            if what == "web_search" {
                self.search_block(s);
                continue;
            }
            match (s.url.is_some() || s.url_var.is_some(), &s.tool) {
                (true, Some(_)) => self.err(s.line, format!("`{what}` has both `url` and `tool`: its answer comes from one")),
                (false, None) => self.err(s.line, format!("`{what}` needs a backend: `url: \"https://…\"` (with `key: NAME`), or `tool: set.tool`")),
                _ => {}
            }
            if let Some(u) = &s.url {
                if !(u.starts_with("https://") || crate::net::is_local(u)) {
                    self.err(s.line, format!("`{what}`: `url` is an https address (or this machine's), since the key goes with it"));
                }
            }
            if let Some(p) = &s.protocol {
                let ok = match p.as_str() {
                    "json" => true,
                    "openai" => what == "moderation",
                    _ => false,
                };
                if !ok {
                    self.err(s.line, format!("`{what}`: `protocol` is `json` (any service that answers `{{\"flagged\": true}}`){}", if what == "moderation" { " or `openai` (the OpenAI moderation protocol, which many gateways speak)" } else { "" }));
                }
            }
            if s.tool.is_some() && (s.protocol.is_some() || s.model.is_some() || s.key.is_some()) {
                self.err(s.line, format!("`{what}`: a `tool` is called as it is declared: `protocol`, `model` and `key` are for a `url`"));
            }
            if s.model.is_some()
                && s.protocol.as_deref().unwrap_or(if what == "moderation" {
                    "openai"
                } else {
                    "json"
                }) != "openai"
            {
                self.err(
                    s.line,
                    format!("`{what}`: `model` is sent with the `openai` protocol only"),
                );
            }
            if let Some(t) = &s.tool {
                match self.f.contract(&self.f.full_tool(t).unwrap_or_else(|| t.clone())) {
                    None => self.err(s.line, format!("`{what}`: tool `{t}` is not declared with a contract (`tool name(text: Text) -> Text …`)")),
                    Some(c) => {
                        let one_text = c.inputs.len() == 1 && c.inputs[0].0 == "text" && c.inputs[0].1 == Type::Text;
                        if !one_text || c.output != Some(Type::Text) {
                            self.err(s.line, format!("`{what}`: tool `{t}` takes `text: Text` and answers a `Text` (`ok`, or what it found)"));
                        }
                    }
                }
            }
        }
    }

    /// `web_search { url: … key: NAME protocol: brave }`: a service by its
    /// address, and the protocol it speaks, which the program names.
    fn search_block(&mut self, s: &crate::house::Screen) {
        if let Some(t) = &s.tool {
            if s.url.is_some()
                || s.url_var.is_some()
                || s.protocol.is_some()
                || s.key.is_some()
                || s.model.is_some()
            {
                self.err(s.line, "`web_search` has a `tool`, or a `url` with its `protocol` and `key`: its results come from one".to_string());
            }
            if !s.allow.is_empty() || !s.deny.is_empty() || s.most.is_some() {
                self.err(s.line, format!("`web_search`: `allow`, `deny` and `most` are for a search service or a provider's own search: tool `{t}` answers what it finds"));
            }
            match self.f.contract(&self.f.full_tool(t).unwrap_or_else(|| t.clone())) {
                None => self.err(s.line, format!("`web_search`: tool `{t}` is not declared with a contract (`tool name(query: Text) -> Text …`)")),
                Some(c) => {
                    let query = c.inputs.iter().any(|(n, ty)| n == "query" && *ty == Type::Text);
                    let rest_optional = c.inputs.iter().all(|(n, ty)| n == "query" || matches!(ty, Type::Optional(_)));
                    if !query || !rest_optional || c.output != Some(Type::Text) {
                        self.err(s.line, format!("`web_search`: tool `{t}` takes `query: Text` (any other input optional) and answers a `Text`"));
                    }
                }
            }
            return;
        }
        if !s.allow.is_empty() && !s.deny.is_empty() {
            self.err(
                s.line,
                "`web_search` has an `allow` or a `deny`: only these sites, or all but these"
                    .to_string(),
            );
        }
        for site in s.allow.iter().chain(&s.deny) {
            if let Some(why) = crate::web::site_problem(site) {
                self.err(s.line, format!("`web_search`: {why}"));
            }
        }
        // The search a model's provider makes: no service is asked.
        if s.protocol.as_deref() == Some(crate::by_provider::PROVIDER) {
            let given = [
                ("url", s.url.is_some() || s.url_var.is_some()),
                ("key", s.key.is_some()),
                ("model", s.model.is_some()),
                ("timeout", s.timeout.is_some()),
            ];
            for (name, _) in given.iter().filter(|(_, given)| *given) {
                self.err(s.line, format!("`web_search`: with `protocol: anthropic` the model searches as it answers, with the agent's own key: there is no service to give a `{name}` for. The block takes `allow`, `deny` and `most`"));
            }
            return;
        }
        if s.most.is_some() {
            self.err(s.line, "`web_search`: `most` is for the search a model's provider makes (`protocol: anthropic`); calls to a search service are limited by the policy (`limit tool_call leash.web_search to 5`)".to_string());
        }
        if s.url.is_none() && s.url_var.is_none() {
            self.err(s.line, "`web_search` needs a search service: `url: \"https://…\"` (or the NAME of a variable that holds it) with its `protocol`, or `tool: set.tool`; or `protocol: anthropic` alone, for the search Anthropic's models make themselves".to_string());
        }
        if s.model.is_some() {
            self.err(
                s.line,
                "`web_search` holds `url`, `key`, `protocol`, `allow`, `deny` and `timeout`, or a `tool`"
                    .to_string(),
            );
        }
        if let Some(u) = &s.url {
            if !(u.starts_with("https://") || crate::net::is_local(u)) {
                self.err(s.line, "`web_search`: `url` is an https address (or this machine's), since the key goes with it".to_string());
            }
        }
        match s.protocol.as_deref() {
            Some(p) if crate::web::PROTOCOLS.contains(&p) => {}
            Some(p) => self.err(
                s.line,
                format!(
                    "`web_search`: `protocol` is {}, or `anthropic` with no `url` (it is `{p}`)",
                    crate::web::PROTOCOLS.map(|p| format!("`{p}`")).join(", ")
                ),
            ),
            None => self.err(
                s.line,
                format!(
                    "`web_search` says which protocol its service speaks: `protocol: {}`",
                    crate::web::PROTOCOLS.join(" | ")
                ),
            ),
        }
    }

    fn agents(&mut self) {
        let mut seen = HashSet::new();
        let asked: Vec<&str> = crate::memory::asks(self.f)
            .iter()
            .map(|a| a.out_name.as_str())
            .collect();
        for a in &self.f.agents {
            if let Some(key) = a.key.as_deref().filter(|k| asked.contains(k)) {
                self.err(
                    a.line,
                    format!("agent `{}`: `key: {key}` names a variable of the environment, not the `{key}` a person is asked for: an answer is written in the run's record, where a key must never be. Set the key before the run (`MY_API_KEY=... leash run ...`, or a `.env` file beside the program)", a.name),
                );
            }
            if !seen.insert(&a.name) {
                self.err(a.line, format!("agent `{}` is declared twice", a.name));
            }
            if let Some(door) = &a.door {
                self.door_of_agent(a, door);
            }
            // What it is given: each input once, of a type that exists, with
            // a plain value for a default.
            let mut inputs = HashSet::new();
            for p in &a.params {
                self.ty(&p.ty, a.line);
                self.not_a_global(&p.name, a.line);
                if !inputs.insert(&p.name) {
                    self.err(
                        a.line,
                        format!("agent `{}` has two inputs named `{}`", a.name, p.name),
                    );
                }
                if let Some(d) = &p.default {
                    let before = self.errs.len();
                    self.names(d, &vec![], &mut vec![], a.line);
                    self.a_default_reads(before, &p.name, &a.params);
                }
            }
            // Its text reads its inputs and the imported texts: an agent is
            // declared outside every workflow and sees none of their values.
            if let Some(parts) = &a.system_parts {
                let scope: Scopes = vec![a
                    .params
                    .iter()
                    .map(|p| p.name.clone())
                    .chain(self.f.texts.iter().map(|t| t.name.clone()))
                    .collect()];
                let before = self.errs.len();
                self.parts(parts, &scope, a.line);
                if self.errs.len() > before {
                    let inputs = if a.params.is_empty() {
                        format!("give it an input, `agent {}(name: Text) {{ ... }}`", a.name)
                    } else {
                        format!("its inputs are `{}`", a.signature())
                    };
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: its `system` text reads only what the agent is given: {inputs}; write `\\{{` for a brace that is not a value",
                            a.name
                        ),
                    );
                }
            }
            // A persona reads what the agent is given, as its `system` does.
            for p in a.house.persona.iter().filter(|p| p.field != "language") {
                let scope: Scopes = vec![a
                    .params
                    .iter()
                    .map(|q| q.name.clone())
                    .chain(self.f.texts.iter().map(|t| t.name.clone()))
                    .collect()];
                let before = self.errs.len();
                self.parts(&p.parts, &scope, p.line);
                if self.errs.len() > before {
                    self.err(
                        p.line,
                        format!(
                            "agent `{}`: {} gives its persona `{}` words that read only what the agent is given ({}); write `\\{{` for a brace that is not a value",
                            a.name,
                            p.origin,
                            p.field,
                            a.signature()
                        ),
                    );
                }
            }
            if let Some((acts, line)) = &a.on_fail {
                self.policy(acts, *line, None);
                // What it tells people, and what it gives whoever it hands
                // the task up to, reads what the agent itself is given.
                let scope: Scopes = vec![a
                    .params
                    .iter()
                    .map(|p| p.name.clone())
                    .chain(self.f.context.iter().cloned())
                    .chain(self.f.texts.iter().map(|t| t.name.clone()))
                    .chain(["today".to_string(), "started".to_string()])
                    .chain(self.f.tenant.iter().map(|_| "tenant".to_string()))
                    .collect()];
                self.escalation_values(acts, &scope);
                self.words(
                    acts,
                    &scope,
                    *line,
                    &format!(
                        "an agent's `on fail` reads what the agent is given (`{}`)",
                        a.signature()
                    ),
                    &crate::failure::NAMES,
                );
                if acts
                    .iter()
                    .any(|x| matches!(x, Action::Escalate(n) if n.name == a.name))
                {
                    self.err(
                        *line,
                        format!("agent `{}` escalates to itself: name the agent that takes what it could not do", a.name),
                    );
                } else if let Some(ring) = self.escalation_ring(&a.name) {
                    self.err(
                        *line,
                        format!(
                            "agent `{}` escalates in a ring ({}): the task would never reach a person",
                            a.name,
                            ring.join(" -> ")
                        ),
                    );
                }
            }
            let gives = |setting: &str| a.given.iter().any(|(k, _)| k == setting);
            if let Some(t) = &a.timeout {
                if a.does.is_some() {
                    self.err(
                        a.line,
                        format!("agent `{}`: `timeout` is how long one answer of a model may take, and one with `does` has its own limit: `within:` on the task holds the whole of it", a.name),
                    );
                } else if !crate::expr::duration_ms(t)
                    .is_some_and(|ms| (1_000..=86_400_000).contains(&ms))
                {
                    self.err(
                        a.line,
                        format!("agent `{}`: `timeout` is between 1s and 24h", a.name),
                    );
                }
            }
            if a.quiet.is_some() {
                if let Some(why) = a.answers_whole() {
                    self.err(
                        a.line,
                        format!("agent `{}`: `quiet` is how long a model may say nothing while it answers: {why}", a.name),
                    );
                }
            }
            if let Some(t) = &a.poll {
                let waited = a.timeout.as_deref().unwrap_or("10m");
                if a.provider != "remote" {
                    self.err(
                        a.line,
                        format!("agent `{}`: `poll` is how often an agent of another program (`provider: remote`) is asked how its task stands: a model answers in the request itself", a.name),
                    );
                } else if let Some(why) = misses(t, waited) {
                    self.err(a.line, format!("agent `{}`: {why}", a.name));
                }
            }
            // What the model is sent as the file itself: no more than its
            // provider takes. Who writes down what it hears: a model that
            // hears.
            if let Some(takes) = &a.takes {
                let can = crate::seen::can_take(&a.provider);
                for w in takes.iter().filter(|w| !can.contains(&w.as_str())) {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: the `{}` provider is not sent {} as itself (`takes: [{w}]`); it takes {}",
                            a.name,
                            a.provider,
                            match w.as_str() {
                                "image" => "a picture",
                                "pdf" => "a PDF",
                                "audio" => "a recording",
                                _ => "a video",
                            },
                            if can.is_empty() {
                                "no file".to_string()
                            } else {
                                can.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", ")
                            }
                        ),
                    );
                }
            }
            if let Some(h) = &a.hears {
                match self.f.agent(h) {
                    None => self.err(
                        a.line,
                        format!("agent `{}`: `hears: {h}` names no agent", a.name),
                    ),
                    Some(ear) if ear.does != Some(crate::catalogue::Kind::SpeechToText) => self.err(
                        a.line,
                        format!(
                            "agent `{}`: `hears: {h}` names an agent that does not write down speech; it is one with `does: speech_to_text`",
                            a.name
                        ),
                    ),
                    Some(_) => {}
                }
            }
            if let (Some(one), Some(all)) = (a.max_file, a.max_turn_files) {
                if one > all {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: `max_file` is more than `max_turn_files`: one file could not be shown",
                            a.name
                        ),
                    );
                }
            }
            // A model that hears, speaks or draws is asked one thing a
            // task, over the address of its kind: it is told nothing else.
            use crate::catalogue::Kind;
            let kind = a.does.unwrap_or(Kind::Text);
            if let Some(does) = a.does {
                if !matches!(a.provider.as_str(), "local" | "openai") {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}` {}: such a model is `provider: local` (served on this machine) or `provider: openai` (a server that speaks that API), not `{}`",
                            a.name,
                            does.says(),
                            a.provider
                        ),
                    );
                }
                let theirs = [
                    (
                        "system",
                        a.system.is_some() || a.system_parts.is_some() || a.system_ref.is_some(),
                    ),
                    ("thinking", a.thinking.is_some() || gives("thinking")),
                    ("tool_calls", a.tool_calls.is_some()),
                    ("interface", a.interface.is_some()),
                    ("tools", a.no_tools),
                    ("context", a.context.is_some()),
                    ("long_messages", a.long_messages.is_some()),
                    ("long_answers", a.long_answers.is_some()),
                    ("long_conversation", a.long_conversation.is_some()),
                    ("max_tokens", a.max_tokens.is_some() || gives("max_tokens")),
                ];
                for (setting, _) in theirs.iter().filter(|(_, set)| *set) {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}` {}: it is given its task and nothing else, so `{setting}` would not be heard",
                            a.name,
                            does.says()
                        ),
                    );
                }
            }
            for (setting, said, wanted) in [
                ("voice", &a.voice, Kind::TextToSpeech),
                ("size", &a.size, Kind::TextToImage),
                ("language", &a.language, Kind::SpeechToText),
            ] {
                if said.is_some() && kind != wanted {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: `{setting}` is for a model that {} (`does: {}`), and this one {}",
                            a.name,
                            wanted.says(),
                            wanted.word(),
                            kind.says()
                        ),
                    );
                }
            }
            if let Some(size) = &a.size {
                let whole = |n: &str| n.parse::<u32>().is_ok_and(|n| (16..=8192).contains(&n));
                if !size
                    .split_once('x')
                    .is_some_and(|(w, h)| whole(w) && whole(h))
                {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: `size` is a width and a height in points: `size: \"512x512\"`",
                            a.name
                        ),
                    );
                }
            }
            if a.provider == "local" && gives("model") {
                self.err(
                    a.line,
                    format!(
                        "agent `{}` is `local`: its model is fetched and served before a run begins, so it is written out, not given by an input",
                        a.name
                    ),
                );
            }
            if a.port.is_some() && a.provider != "local" {
                self.err(
                    a.line,
                    format!(
                        "agent `{}`: `port` is for `provider: local`, whose model the engine serves; this one is reached at its `url`",
                        a.name
                    ),
                );
            }
            match a.provider.as_str() {
                "anthropic" | "openai" if a.model.is_empty() && !gives("model") => {
                    self.err(a.line, format!("agent `{}` needs a `model`", a.name))
                }
                "anthropic" | "openai" => {}
                "http" if a.url.is_none() && a.url_var.is_none() && !gives("url") => self.err(
                    a.line,
                    format!("agent `{}` is `http`: it needs a `url`", a.name),
                ),
                "http" => {}
                // A model run on this machine: a file, or one from the hub.
                "local" if a.model.is_empty() && a.source.is_none() => self.err(
                    a.line,
                    format!(
                        "agent `{}` is `local`: its `model` is one of the catalogue (`hub::text::qwen_0_5b`; `leash models` lists them), any model of the hub (`hub::text(\"owner/name\", \"q4_k_m\")`) or a file (`\"models/x.gguf\"`)",
                        a.name
                    ),
                ),
                "local" if a.url.is_some() || a.url_var.is_some() || gives("url") => self.err(
                    a.line,
                    format!(
                        "agent `{}` is `local`: the engine starts its server, so it has no `url` (an `openai` agent does)",
                        a.name
                    ),
                ),
                "local" => {
                    if let Some(port) = a.port {
                        if let Some(other) = self.f.agents.iter().find(|o| {
                            o.name != a.name && o.port == Some(port) && o.line < a.line
                        }) {
                            self.err(
                                a.line,
                                format!(
                                    "agent `{}`: port {port} is already agent `{}`'s: two model servers cannot listen on one port",
                                    a.name, other.name
                                ),
                            );
                        }
                    }
                }
                // A workflow another engine exposes: the whole task goes
                // to it, and it works with what is its own.
                "remote" => {
                    if a.url.is_none() && a.url_var.is_none() && !gives("url") {
                        self.err(
                            a.line,
                            format!("agent `{}` is `remote`: it needs the `url` of the endpoint its tasks are handed to", a.name),
                        );
                    }
                    let theirs = [
                        ("model", !a.model.is_empty() || a.model_ref.is_some() || gives("model")),
                        ("system", a.system.is_some() || a.system_parts.is_some() || a.system_ref.is_some()),
                        ("thinking", a.thinking.is_some() || gives("thinking")),
                        ("tool_calls", a.tool_calls.is_some()),
                        ("interface", a.interface.is_some() && !a.hosted()),
                        ("tools", a.no_tools),
                        ("context", a.context.is_some()),
                        ("long_messages", a.long_messages.is_some()),
                        ("long_answers", a.long_answers.is_some()),
                        ("long_conversation", a.long_conversation.is_some()),
                        ("max_tokens", a.max_tokens.is_some() || gives("max_tokens")),
                        ("serve", a.serve.is_some()),
                    ];
                    for (setting, _) in theirs.iter().filter(|(_, set)| *set) {
                        self.err(
                            a.line,
                            format!(
                                "agent `{}` is `remote`: `{setting}` is said by the workflow on the other side, which has its own agents; here it takes `url`, `key` (or `oauth`, `basic`, `digest`, `aws`, `oci`), `interface: oci` (an agent that Oracle's cloud runs), `headers`, `timeout`, `poll`, `max_turns`, `price` and `on fail`",
                                a.name
                            ),
                        );
                    }
                }
                "" => self.err(
                    a.line,
                    format!(
                        "agent `{}` needs a `provider`: anthropic, openai, local, http or remote",
                        a.name
                    ),
                ),
                other => self.err(
                    a.line,
                    format!(
                        "agent `{}`: unknown provider `{other}`{}",
                        a.name,
                        match near(other, ["anthropic", "openai", "local", "http", "remote"].into_iter()) {
                            h if h.is_empty() => " (anthropic, openai, local, http or remote)".to_string(),
                            h => h,
                        }
                    ),
                ),
            }
            if let Some(name) = &a.system_ref {
                if !self.f.texts.iter().any(|t| &t.name == name) {
                    let hint = near(name, self.f.texts.iter().map(|t| t.name.as_str()));
                    self.err(a.line, format!("agent `{}`: `system: {name}` names no imported text (`import \"file.md\" as {name}`){hint}", a.name));
                }
                let of = self.f.texts.iter().find(|t| &t.name == name);
                if let Some(ty) = of.and_then(|t| t.ty.as_ref()) {
                    self.err(a.line, format!("agent `{}`: `system: {name}` takes a text, and `{name}` is imported as a {}: `system: \"... {{{name}}}\"` writes it out in one", a.name, crate::expr::type_name(ty)));
                }
            }
            // What the agent says it holds and cannot do must agree with
            // the rest of what it says.
            if let (Some(n), Some(m)) = (a.context, a.max_tokens) {
                if m >= n {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: `max_tokens: {m}` leaves no room to read in a `context` of {n} tokens",
                            a.name
                        ),
                    );
                }
            }
            if let (Some(n), Some(serve)) = (a.context, a.serve.as_deref()) {
                if let Some(m) = crate::serve_local::context_of(serve).filter(|m| *m != n) {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: `context: {n}`, and its `serve` starts the server with --ctx-size {m}: say one or the other (without `serve`, the engine starts it with `context`)",
                            a.name
                        ),
                    );
                }
            }
            for (what, c) in crate::condense::of(a) {
                self.sums_up(a, what, c);
            }
            if let Some(why) = crate::desks::cannot_bring(a) {
                self.err(a.line, why);
            }
            for (i, n) in a.tools.iter().enumerate() {
                if a.tools[..i].contains(n) {
                    self.err(
                        a.line,
                        format!("agent `{}`: `tools` names `{n}` twice", a.name),
                    );
                }
                let set = set_of_every(n);
                let known = self.tools.contains(n.as_str())
                    || set.is_some_and(|s| self.f.tools.iter().any(|e| e.name == s));
                if !known {
                    let hint = near(n, self.tools.iter().copied());
                    self.err(
                        a.line,
                        format!("agent `{}`: `tools`: no tool `{n}`{hint}", a.name),
                    );
                }
            }
            for k in &a.knows {
                if self.f.knowledge_of(&k.source).is_none() {
                    let hint = near(&k.source, self.f.knowledge.iter().map(|k| k.name.as_str()));
                    self.err(
                        k.line,
                        format!(
                            "agent `{}`: `knows`: no `knowledge {}`{hint}",
                            a.name, k.source
                        ),
                    );
                }
            }
            if a.no_tools && a.tool_calls.as_deref() == Some("native") {
                self.err(
                    a.line,
                    format!(
                        "agent `{}`: `tools: none` says it calls no tools, and `tool_calls: native` says it calls them its own way",
                        a.name
                    ),
                );
            }
            if a.no_tools
                && a.does.is_none()
                && !matches!(a.provider.as_str(), "openai" | "local" | "remote" | "")
            {
                self.err(
                    a.line,
                    format!(
                        "agent `{}`: `tools: none` is for a model of the `openai` or `local` door, which is asked for its result directly; `{}` is not",
                        a.name, a.provider
                    ),
                );
            }
            match a.tool_calls.as_deref() {
                None | Some("native") => {}
                Some("json") if a.provider == "openai" => {}
                Some("json") => self.err(
                    a.line,
                    format!(
                        "agent `{}`: `tool_calls: json` is for the `openai` door",
                        a.name
                    ),
                ),
                Some(other) => self.err(
                    a.line,
                    format!(
                        "agent `{}`: tool_calls is `native` or `json`, not `{other}`",
                        a.name
                    ),
                ),
            }
            match a.interface.as_deref() {
                Some(i) if !matches!(i, "chat" | "responses" | "oci") => self.err(
                    a.line,
                    format!(
                        "agent `{}`: `interface` is `chat` (OpenAI's chat completions, as unsaid), `responses` (its Responses API) or `oci` (Oracle's Generative AI service), not `{i}`",
                        a.name
                    ),
                ),
                Some(i) if !matches!(a.provider.as_str(), "openai" | "remote") => self.err(
                    a.line,
                    format!(
                        "agent `{}`: `interface: {i}` is for `provider: openai`, whose servers have two: `{}` has one",
                        a.name, a.provider
                    ),
                ),
                Some("oci") if a.provider == "openai" => self.oracle(a),
                Some("oci") => self.oracle_runs(a),
                _ => {}
            }
            if let Some(t) = &a.thinking {
                if !["off", "low", "medium", "high", "xhigh", "max"].contains(&t.as_str()) {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: thinking is off, low, medium, high, xhigh or max, not `{t}`{}",
                            a.name,
                            near(t, ["off", "low", "medium", "high", "xhigh", "max"].into_iter())
                        ),
                    );
                }
                if t == "off" && a.provider == "anthropic" && crate::live::always_thinks(&a.model) {
                    self.err(
                        a.line,
                        format!(
                            "agent `{}`: {} thinks on every call, so `thinking: off` cannot be kept; use `thinking: low`",
                            a.name, a.model
                        ),
                    );
                }
            }
        }
    }

    /// A test may only script what exists: a typo in a task name would
    /// otherwise make a test pass for the wrong reason.
    /// What reads the tests, with the tools they speak for of a set that is
    /// all its server lists: a test's server has those.
    fn with_what_tests_list(&mut self, f: impl FnOnce(&mut Self)) {
        let mut added = vec![];
        if crate::whole::sets(self.f).len() == 1 {
            let steps = self.f.tests.iter().flat_map(|t| t.plays());
            for s in steps.flat_map(|t| &t.steps) {
                if let TestStep::Tool(n, _, _) = s {
                    if self.tools.insert(n) {
                        added.push(n.as_str());
                    }
                }
            }
        }
        f(self);
        for n in added {
            self.tools.remove(n);
        }
    }

    fn tests(&mut self) {
        fn flow_names<'s>(steps: &'s [Step], out: &mut HashSet<&'s str>) {
            for s in steps {
                match s {
                    Step::Workflow(w) => {
                        out.insert(&w.name);
                        flow_names(&w.body.steps, out);
                    }
                    Step::For(_)
                    | Step::If(_)
                    | Step::Repeat(_)
                    | Step::Follow(_)
                    | Step::Watch(_)
                    | Step::Parallel(..)
                    | Step::Branches(_)
                    | Step::Race(_)
                    | Step::Listen(_)
                    | Step::Stages(_)
                    | Step::Hold(_)
                    | Step::Undo(_)
                    | Step::Seq(_) => {
                        for b in s.blocks() {
                            flow_names(b, out);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut flows: HashSet<&str> = self.f.workflows.iter().map(|w| w.name.as_str()).collect();
        for w in &self.f.workflows {
            flow_names(&w.body.steps, &mut flows);
        }
        fn names<'s>(steps: &'s [Step], tasks: &mut HashSet<&'s str>, asks: &mut HashSet<&'s str>) {
            for s in steps {
                match s {
                    Step::Task(t) => {
                        tasks.insert(&t.name);
                    }
                    Step::Ask(a) => {
                        asks.insert(&a.out_name);
                    }
                    // A call the policy guards asks a person too.
                    Step::Call(c) => {
                        asks.insert(&c.out_name);
                    }
                    // A proposal is put to a person.
                    Step::Keep(Keep {
                        op: crate::ast::KeepOp::Propose { name, .. },
                        ..
                    }) => {
                        asks.insert(name);
                    }
                    Step::Workflow(w) => names(&w.body.steps, tasks, asks),
                    Step::For(_)
                    | Step::If(_)
                    | Step::Repeat(_)
                    | Step::Follow(_)
                    | Step::Watch(_)
                    | Step::Parallel(..)
                    | Step::Branches(_)
                    | Step::Race(_)
                    | Step::Listen(_)
                    | Step::Stages(_)
                    | Step::Hold(_)
                    | Step::Undo(_)
                    | Step::Seq(_) => {
                        for b in s.blocks() {
                            names(b, tasks, asks);
                        }
                    }
                    _ => {}
                }
            }
        }
        let (mut tasks, mut asks) = (HashSet::new(), HashSet::new());
        for w in &self.f.workflows {
            names(&w.body.steps, &mut tasks, &mut asks);
        }
        self.evals(&asks);
        self.live_evals();
        let made_tasks = crate::made::test_tasks(self.f);
        let mut seen = HashSet::new();
        for t in &self.f.tests {
            if !seen.insert(&t.name) {
                self.err(t.line, format!("test \"{}\" is declared twice", t.name));
            }
            if !t.plays().flat_map(|t| &t.steps).any(|s| match s {
                TestStep::Expect(..) => true,
                // That somebody is not let is something expected.
                TestStep::Answer(.., Some(by)) => by.refused.is_some(),
                TestStep::ItemHand(h) => h.by.refused.is_some(),
                TestStep::Away(a) => a.by.as_ref().is_some_and(|b| b.refused.is_some()),
                _ => false,
            }) {
                self.err(t.line, format!("test \"{}\" expects nothing", t.name));
            }
        }
        for t in &self.f.tests {
            let mut above: Vec<&str> = vec![];
            for run in t.plays() {
                if run.which == WhichRun::Above && !above.contains(&run.workflow.as_str()) {
                    self.err(
                        run.line,
                        format!(
                            "test \"{}\": `run above {}`: there is no run of `{}` above it",
                            t.name, run.workflow, run.workflow
                        ),
                    );
                }
                above.push(&run.workflow);
            }
        }
        for t in self.f.tests.iter().flat_map(|t| t.plays()) {
            let mut took: Vec<&str> = vec![];
            for s in &t.steps {
                let TestStep::Trial(name, agent, line) = s else {
                    continue;
                };
                if took.contains(&name.as_str()) {
                    self.err(
                        *line,
                        format!(
                            "test \"{}\": trial `{name}` takes one agent for a run",
                            t.name
                        ),
                    );
                }
                took.push(name);
                if let Err(m) = crate::trial::takes(self.f, name, agent) {
                    self.err(*line, format!("test \"{}\": {m}", t.name));
                }
            }
            // A test that names no role runs as nobody in particular, as a
            // program with no roles is run.
            if !t.role.is_empty() {
                self.role(&t.role, t.line);
            }
            match self.f.workflow(&t.workflow) {
                None => self.err(
                    t.line,
                    format!("test \"{}\": no workflow `{}`", t.name, t.workflow),
                ),
                Some(w) => {
                    if let Some(why) = w.not_startable().filter(|_| t.which == WhichRun::New) {
                        self.err(t.line, format!("test \"{}\": {why}", t.name));
                    }
                    if let Some(call) = &t.hook {
                        self.hook_of_test(t, call);
                    }
                    for s in t.said.iter().chain(&t.also) {
                        self.begun_by_signal(t, s);
                    }
                    self.all_said(t, w);
                    for (arg, value) in &t.args {
                        match w.params.iter().find(|p| &p.name == arg) {
                            None => self.err(
                                t.line,
                                format!(
                                    "test \"{}\": `{}` has no input `{arg}`",
                                    t.name, t.workflow
                                ),
                            ),
                            // An agent handed to the workflow, as a
                            // workflow that ran it would hand it.
                            Some(p) if p.ty == Type::Agent => {
                                self.agent_value(
                                    value,
                                    &vec![],
                                    t.line,
                                    &format!("test \"{}\": `{arg}`", t.name),
                                );
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
            for s in &t.steps {
                match s {
                    TestStep::Task(n, _, _)
                    | TestStep::Judge(n, _, _, _, _)
                    | TestStep::Pick(n, _, _, _)
                    | TestStep::Trusted(n, _)
                        if !tasks.contains(n.as_str()) && !made_tasks.contains(n.as_str()) =>
                    {
                        self.err(
                            t.line,
                            format!("test \"{}\": `task {n}`: no task `{n}`", t.name),
                        )
                    }
                    // What the engine works out itself is not said for it.
                    // What touches the machine's files may be: a test then
                    // reads and writes nothing.
                    TestStep::Tool(n, _, _)
                        if self.f.offered_workflow(n).is_none()
                            && !crate::recorded::said_for(self.f, n) =>
                    {
                        self.err(
                            t.line,
                            format!("`tool {n} returns`: `{n}` is the engine's own tool and answers for itself, in a test too"),
                        );
                    }
                    TestStep::Tool(n, _, _) if self.f.offered_workflow(n).is_some() => {
                        self.err(
                            t.line,
                            format!("test \"{}\": `tool {n} returns`: `{n}` is a workflow offered as a tool, and is played, not stood in for: script its tasks as any others", t.name),
                        );
                    }
                    // Of a set that is all its server lists: what the test
                    // speaks for is what the server has.
                    TestStep::Tool(n, _, _)
                        if !self.tools.contains(n.as_str())
                            && !crate::whole::sets(self.f).is_empty() =>
                    {
                        let sets = crate::whole::sets(self.f);
                        if sets.len() > 1 {
                            self.err(t.line, format!("test \"{}\": `tool {n}`: the sets {} are all their servers list (`use: all`), and nothing says which of them has `{n}`: write a contract for it in its set, `tool {n}(...) -> ...`", t.name, sets.iter().map(|s| format!("`{s}`")).collect::<Vec<_>>().join(" and ")))
                        }
                    }
                    TestStep::Tool(n, _, _) if !self.tools.contains(n.as_str()) => self.err(
                        t.line,
                        format!("test \"{}\": `tool {n}`: no tool `{n}`", t.name),
                    ),
                    TestStep::GivenKept(n, _, _)
                        if self.f.memory(n).is_none()
                            && self.f.session(n).is_none()
                            && !matches!(self.f.once_of(n), Some(Some(_))) =>
                    {
                        self.err(
                            t.line,
                            format!(
                                "test \"{}\": `given {n}(...)`: no memory, session or tool done `once by` an input of that name{}",
                                t.name,
                                near(
                                    n,
                                    self.f
                                        .memories
                                        .iter()
                                        .map(|m| m.name.as_str())
                                        .chain(self.f.sessions.iter().map(|s| s.name.as_str()))
                                )
                            ),
                        );
                    }
                    TestStep::Given(n, _)
                        if n.split_once('.').is_some_and(|(s, _)| self.f.per_run(s)) =>
                    {
                        let set = n.split('.').next().unwrap_or(n);
                        self.err(
                            t.line,
                            format!("test \"{}\": `given {n}`: no run leaves `{set}` to another, each begins with its own as it is declared (`notes {set} per run`). What a run is to begin with is an input of its workflow", t.name),
                        )
                    }
                    TestStep::Given(n, _)
                        if !self.f.context.contains(n)
                            && self.f.metric(n).is_none()
                            && crate::memory::made(self.f, n).is_none()
                            && crate::memory::given_by(self.f, n).is_none()
                            && !n.split_once('.').is_some_and(|(set, name)| {
                                self.f.note_decl("", Some(set), name).is_some()
                            })
                            && !self
                                .f
                                .workflow(&t.workflow)
                                .is_some_and(|w| w.body.notes.iter().any(|x| &x.name == n)) =>
                    {
                        if let Some(how) = said_by(&self.f.workflows, n) {
                            self.err(t.line, format!("test \"{}\": `{n}` is {how}", t.name));
                            continue;
                        }
                        self.err(
                            t.line,
                            format!(
                                "test \"{}\": `{n}` is neither in `use context`, nor one of the team's metrics, nor something the program makes (`let {n} = uuid()`, `random(1, 6)`, `in_turn(team)`, `run_id()`, `this_run()`, `env(\"NAME\")`, `unseal(text, key: BOX_KEY)`) or is given (`hold desk(one of team) -> {n}`){}",
                                t.name,
                                if self.f.workflow(&t.workflow).is_some_and(|w| !w.body.notes.is_empty()) {
                                    format!(" (nor a note of `{}`)", t.workflow)
                                } else {
                                    String::new()
                                }
                            ),
                        )
                    }
                    TestStep::GivenRun(g) => {
                        let name = &g.workflow;
                        match self.f.workflow(name) {
                            None => {
                                let hint = near(name, self.f.workflows.iter().map(|w| w.name.as_str()));
                                self.err(g.line, format!("test \"{}\": `given {name}(...) {}`: `{name}` is no workflow{hint}", t.name, g.state));
                            }
                            Some(w) if w.body.shows.is_none() && g.shows.is_some() => self.err(
                                g.line,
                                format!("test \"{}\": `{name}` shows nothing: it has no `shows` in its settings", t.name),
                            ),
                            _ => {}
                        }
                    }
                    TestStep::Sends(b, _, line) => match self.f.events.iter().find(|d| d.name == *b) {
                        None => {
                            let all = self.f.events.iter().map(|d| d.name.as_str());
                            let hint = near(b, all);
                            self.err(*line, format!("test \"{}\": `events {b}`: no `events` block of that name{hint}", t.name))
                        }
                        Some(d) if !crate::bus::waited_for(self.f).any(|e| d.sends(&e.signal).is_some()) => self.err(
                            *line,
                            format!("test \"{}\": no step waits until `events {b}` has sent something, so none hears that it fails: `emit {}(...) sent within 10s`", t.name, d.sends.first().map_or("it", |s| s.signal.as_str())),
                        ),
                        Some(_) => {}
                    },
                    TestStep::GivenQueue(q, _, line) if self.f.queue(q).is_none() => self.err(
                        *line,
                        format!(
                            "test \"{}\": `given queue {q} has ...`: no queue of that name{}",
                            t.name,
                            near(q, self.f.queues.iter().map(|x| x.name.as_str()))
                        ),
                    ),
                    TestStep::GivenDb(d) => {
                        for m in crate::db::tried::given_wrong(self.f, d) {
                            self.err(d.line, format!("test \"{}\": {m}", t.name));
                        }
                    }
                    TestStep::GivenHeld(on, time, line) => {
                        for m in crate::lock::given_wrong(self.f, on, time.as_deref()) {
                            self.err(*line, format!("test \"{}\": {m}", t.name));
                        }
                    }
                    TestStep::Signs(s) => {
                        let c = crate::ast::Connect {
                            set: s.set.clone(),
                            why: None,
                        };
                        self.connects(&c, s.line);
                    }
                    TestStep::ItemHand(h) => {
                        match self.f.queue(&h.queue) {
                            None => {
                                let all = self.f.queues.iter().map(|x| x.name.as_str());
                                let hint = near(&h.queue, all);
                                self.err(
                                    h.line,
                                    format!(
                                        "test \"{}\": `{} {}`: no queue of that name{hint}",
                                        t.name, h.what, h.queue
                                    ),
                                )
                            }
                            Some(q) if q.people.is_empty() => self.err(
                                h.line,
                                format!(
                                    "test \"{}\": `{} {}`: no person works the items of `{}`. A queue says who does: `queue {}: ... by {} for clerk`",
                                    t.name, h.what, h.queue, h.queue, h.queue, q.by
                                ),
                            ),
                            _ => {}
                        }
                        if let Some(role) = &h.by.role {
                            self.role(role, h.line);
                        }
                    }
                    TestStep::Signal(s) if self.f.signal(&s.signal).is_none() => self.err(
                        s.line,
                        format!("test \"{}\": no signal `{}`", t.name, s.signal),
                    ),
                    TestStep::Webhook(call) => self.hook_of_test(t, call),
                    TestStep::Cancel(role, _) => {
                        self.role(role, t.line);
                        if let Some(w) = self.f.workflow(&t.workflow) {
                            if let Err(why) = crate::runtime::may_cancel(w, role, &t.role) {
                                self.err(t.line, format!("test \"{}\": {why}", t.name));
                            }
                        }
                    }
                    TestStep::RuleSet {
                        rule,
                        role,
                        scope,
                        line,
                        ..
                    } => {
                        match crate::autonomy::rule(self.f, rule) {
                            Err(m) => self.err(*line, format!("test \"{}\": {m}", t.name)),
                            Ok(r) => {
                                if let Err(m) = crate::autonomy::parse_scope(self.f, r, scope) {
                                    self.err(
                                        *line,
                                        format!("test \"{}\": rule {rule}: {m}", t.name),
                                    );
                                }
                            }
                        }
                        if let Some(r) = role {
                            self.role(r, *line);
                        }
                    }
                    TestStep::Always(n, _, _, _, line)
                        if !tasks.contains(n.as_str()) && !asks.contains(n.as_str()) =>
                    {
                        self.err(
                            *line,
                            format!(
                                "test \"{}\": `answer {n}`: no task or ask `{n}` to answer",
                                t.name
                            ),
                        )
                    }
                    TestStep::AnswerQueued(tool, _, edits, line) => {
                        let full = self.f.full_tool(tool).unwrap_or_else(|| tool.clone());
                        // An input the tool does not take is a slip of the
                        // test's, told here and not when it is played.
                        if let Some(c) = self.f.contract(&full) {
                            for (name, _) in edits {
                                if !c.inputs.iter().any(|(n, _)| n == name) {
                                    self.err(
                                        *line,
                                        format!("test \"{}\": `answer queued {tool}`: `{full}` takes no `{name}`", t.name),
                                    )
                                }
                            }
                        }
                        if !crate::policy_scope::queues(self.f, &full) {
                            self.err(
                                *line,
                                format!("test \"{}\": `answer queued {tool}`: the policy queues no call to `{full}` (`queued` on its `approve` line or on an `ask` arm)", t.name),
                            )
                        }
                    }
                    TestStep::Answer(n, ..)
                        if !tasks.contains(n.as_str()) && !asks.contains(n.as_str()) =>
                    {
                        // The question about a call is known by the task
                        // whose agent makes it.
                        let full = self.f.full_tool(n);
                        let by: Vec<String> = crate::memory::tasks(self.f)
                            .iter()
                            .filter(|_| full.is_some())
                            .filter(|k| k.tools.iter().any(|t| self.f.full_tool(t) == full))
                            .map(|k| format!("`answer {} with approve`", k.name))
                            .collect();
                        // What a workflow offered as a tool asks itself goes
                        // by the name of its own `ask`.
                        let own: Vec<String> = (self.f.offered_workflow(n))
                            .map(|w| asks_in(&w.body.steps))
                            .unwrap_or_default()
                            .iter()
                            .map(|a| format!("`answer {a} with ...`"))
                            .collect();
                        let hint = match (by.is_empty(), full.is_some()) {
                            _ if !own.is_empty() => format!(
                                ": what `{n}` asks is answered by the name its `ask` gives the answer, {}{}",
                                own.join(" or "),
                                match by.is_empty() {
                                    true => String::new(),
                                    false => format!(", and a question about the call itself by the task whose agent makes it, {}", by.join(" or ")),
                                }
                            ),
                            (false, _) => format!(
                                ": a question about a call to `{n}` is answered by the name of the task whose agent makes it, {}",
                                by.join(" or ")
                            ),
                            (true, true) => format!(
                                ": `{n}` is a tool, and a question about a call is answered by the name of the task or the `call` step that makes it"
                            ),
                            _ => String::new(),
                        };
                        self.err(
                            t.line,
                            format!(
                                "test \"{}\": `answer {n}`: no task or ask `{n}` to answer{hint}",
                                t.name
                            ),
                        )
                    }
                    TestStep::Expect(e, line) => {
                        let e = match e {
                            Expectation::Count(of, _) => &**of,
                            e => e,
                        };
                        match e {
                            Expectation::Begun(CallSeen { tool: w, .. })
                                if self.f.workflow(w).is_none() =>
                            {
                                self.err(*line, format!("test \"{}\": `expect begun {w}`: no such workflow", t.name));
                            }
                            Expectation::Begun(c) => {
                                let w = self.f.workflow(&c.tool);
                                for (n, x) in &c.args {
                                    if let Some(w) =
                                        w.filter(|w| w.params.iter().all(|p| p.name != *n))
                                    {
                                        let known = w.params.iter().map(|p| p.name.as_str());
                                        let hint = near(n, known);
                                        self.err(
                                            *line,
                                            format!("`{}` has no input `{n}`{hint}", c.tool),
                                        );
                                    }
                                    let known = ["result", "today", "started"].map(String::from);
                                    let known = vec![HashSet::from(known)];
                                    self.names(x, &known, &mut vec![], *line);
                                }
                            }
                            Expectation::Emitted(c) => self.said_signal(&t.name, c, *line),
                            Expectation::Notified(role, _) => self.role(role, *line),
                            Expectation::Count(..) => {}
                            Expectation::Told(task, _) if !tasks.contains(task.as_str()) => {
                                self.err(*line, format!("test \"{}\": `expect told {task}`: no task of that name", t.name))
                            }
                            Expectation::Told(..) => {}
                            Expectation::Reached { workflow, which, .. } => {
                                if self.f.workflow(workflow).is_none() {
                                    let hint = near(workflow, self.f.workflows.iter().map(|w| w.name.as_str()));
                                    self.err(*line, format!("test \"{}\": `{workflow}` is no workflow{hint}", t.name));
                                }
                                if let Some(which) = which {
                                    self.names(which, &vec![HashSet::new()], &mut vec![], *line);
                                }
                            }
                            Expectation::Rule(name, _) => {
                                if let Err(m) = crate::autonomy::rule(self.f, name) {
                                    self.err(*line, format!("test \"{}\": `expect rule {name}`: {m}", t.name));
                                }
                            }
                            Expectation::Called(_)
                            | Expectation::CalledTimes(..)
                            | Expectation::NotCalled(_) => self.seen(e, *line),
                            Expectation::Loaded(n) | Expectation::ReadSkill(n, _)
                                if self.f.skill(n).is_none() =>
                            {
                                self.err(
                                    *line,
                                    format!(
                                        "test \"{}\": `expect loaded/read {n}`: no skill `{n}`{}",
                                        t.name,
                                        near(n, self.f.skills.iter().map(|s| s.name.as_str()))
                                    ),
                                )
                            }
                            Expectation::Asked(n, task) => {
                                if self.f.agent(n).is_none() {
                                    self.err(
                                        *line,
                                        format!(
                                            "test \"{}\": `expect asked {n}`: no agent `{n}`{}",
                                            t.name,
                                            near(n, self.f.agents.iter().map(|a| a.name.as_str()))
                                        ),
                                    )
                                }
                                if let Some(st) = task.as_ref().filter(|s| !tasks.contains(s.as_str())) {
                                    self.err(
                                        *line,
                                        format!(
                                            "test \"{}\": `expect asked {n} in {st}`: no task `{st}`{}",
                                            t.name,
                                            near(st, tasks.iter().map(|s| &**s))
                                        ),
                                    );
                                }
                            }
                            Expectation::ReadSkill(n, path)
                                if self.f.skill(n).is_some_and(|s| s.file(path).is_none()) =>
                            {
                                self.err(
                                    *line,
                                    format!("test \"{}\": `expect read {n} \"{path}\"`: the skill has no such file", t.name),
                                )
                            }
                            Expectation::Event(kind, step) => {
                                self.event_kind(kind, *line);
                                if let Some(st) = step {
                                    if !tasks.contains(st.as_str())
                                        && !asks.contains(st.as_str())
                                        && !flows.contains(st.as_str())
                                    {
                                        self.err(
                                            *line,
                                            format!(
                                                "`expect event {kind} in {st}`: no step `{st}`"
                                            ),
                                        );
                                    }
                                }
                            }
                            Expectation::Expr(x, _)
                            | Expectation::Snapshot { of: x, .. }
                            | Expectation::Rows { are: x, .. } => {
                                if let Expectation::Rows { db, sql, .. } = e {
                                    for m in crate::db::tried::looked_wrong(self.f, t, db, sql) {
                                        self.err(*line, format!("test \"{}\": {m}", t.name));
                                    }
                                }
                                // The run's result, and the team's figures
                                // as the run left them.
                                // The day and the moment the run began.
                                let mut known = HashSet::from([
                                    "result".to_string(),
                                    "today".to_string(),
                                    "started".to_string(),
                                ]);
                                known.extend(self.f.team.iter().flat_map(|t| t.metrics.iter().map(|m| m.name.clone())));
                                // What the workflow kept, and the work carried.
                                known.extend(self.f.workflow(&t.workflow).into_iter().flat_map(|w| w.body.notes.iter().map(|n| n.name.clone())));
                                known.extend(self.f.queues.iter().map(|q| q.name.clone()));
                                known.extend(self.f.shared_notes.iter().map(|s| s.name.clone()));
                                // What is remembered, as each subject's value.
                                known.extend(self.f.memories.iter().map(|m| m.name.clone()));
                                known.extend(self.f.sessions.iter().map(|m| m.name.clone()));
                                let scopes = vec![known];
                                self.names(x, &scopes, &mut vec![], *line);
                                // `expect result == "zzz"` where the result is
                                // one of a few texts: never true (and its `!=`
                                // never false), so refused like anywhere else.
                                let out = self.f.workflow(&t.workflow).map(|w| w.out_type.clone());
                                if let Some(out) = out {
                                    let mut parts = vec![x];
                                    while let Some(e) = parts.pop() {
                                        let Expr::Binary(l, op, r) = e else { continue };
                                        if matches!(*op, "&&" | "||") {
                                            parts.push(l);
                                            parts.push(r);
                                            continue;
                                        }
                                        if !matches!(*op, "==" | "!=") {
                                            continue;
                                        }
                                        for (side, other) in [(l, r), (r, l)] {
                                            if matches!(&**side, Expr::Var(v) if v == "result") {
                                                if let Some(bad) = self.not_a_choice(other, &out) {
                                                    self.err(*line, format!("test \"{}\": {bad}", t.name));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Expectation::Outcome(_)
                            | Expectation::EndedFor(..)
                            | Expectation::Said(_)
                            | Expectation::Loaded(_)
                            | Expectation::ReadSkill(..) => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        // Two snapshots kept in one file would each overwrite the other.
        let mut seen: HashMap<String, (String, usize)> = HashMap::new();
        for (file, test, line) in crate::snapshot::files(self.f) {
            if let Some((other, _)) = seen.get(&file) {
                self.err(
                    line,
                    format!(
                        "test \"{test}\": this snapshot would be kept in `snapshots/{file}`, as another snapshot of test \"{other}\" is: give it a name of its own (`expect snapshot \"...\" of ...`) or rename the test"
                    ),
                );
            } else {
                seen.insert(file, (test, line));
            }
        }
    }

    /// The tools the task, or the `call`, of this name may call.
    fn called_in(&self, name: &str) -> Vec<String> {
        fn walk(steps: &[Step], name: &str, out: &mut Vec<String>) {
            for s in steps {
                match s {
                    Step::Task(t) if t.name == name => out.extend(t.tools.iter().cloned()),
                    Step::Call(c) if c.out_name == name => out.push(c.tool.clone()),
                    Step::Workflow(w) => walk(&w.body.steps, name, out),
                    _ => s.blocks().into_iter().for_each(|b| walk(b, name, out)),
                }
            }
        }
        let mut out = vec![];
        for w in &self.f.workflows {
            walk(&w.body.steps, name, &mut out);
        }
        out
    }

    /// Every name a value of a test reads is one it can read there. Found
    /// only when the test is played, a name nobody declared would fail it
    /// far from where it is written, or never: a `tool` line may answer no
    /// call.
    fn test_names(&mut self) {
        let f = self.f;
        (self.around, self.handed) = ((vec![], false), HashSet::new());
        // What a value written out in a test can name: the imported texts,
        // and an agent, which is its name.
        let plain: HashSet<String> = f
            .texts
            .iter()
            .map(|t| t.name.clone())
            .chain(f.agents.iter().map(|a| a.name.clone()))
            .collect();
        let made = crate::made::test_tasks(f);
        for t in f.tests.iter().flat_map(|t| t.plays()) {
            let written = |x: &str| {
                format!(
                    ": a text is written in quotes, `\"{x}\"`, and nothing of the run is read here"
                )
            };
            let mut values: Vec<(&Expr, usize)> = vec![];
            for (name, e) in &t.args {
                let of = f
                    .workflow(&t.workflow)
                    .and_then(|w| w.params.iter().find(|p| &p.name == name));
                // One that is an agent was looked at with the inputs.
                if of.is_some_and(|p| p.ty != Type::Agent) {
                    values.push((e, t.line));
                }
            }
            if let Some(fork) = t.fork() {
                values.extend(fork.set.iter().map(|(_, e)| (e, fork.line)));
            }
            let calls = t.steps.iter().filter_map(|s| match s {
                TestStep::Webhook(call) => Some(call),
                _ => None,
            });
            for call in t.hook.iter().chain(calls) {
                values.extend(call.said().map(|e| (e, call.line)));
            }
            for s in t.said.iter().chain(&t.also) {
                values.extend(s.exprs().map(|e| (e, s.line)));
            }
            for s in &t.steps {
                if let TestStep::Answer(n, _, _, Some(when), _) = s {
                    if let Some(mut stands) = self.stands.get(n.as_str()).cloned() {
                        // And what the call it is about is given.
                        let mut given = plain.clone();
                        for tool in self.called_in(n) {
                            let inputs = f.contract(&tool).map(|c| &c.inputs);
                            given.extend(inputs.into_iter().flatten().map(|(n, _)| n.clone()));
                        }
                        for (scopes, _) in &mut stands {
                            scopes.push(given.clone());
                        }
                        self.test_reads(t, when, t.line, &stands, |_| {
                            format!(
                                ": the `when` of an answer reads what stands where `{n}` is asked, and the inputs of the call it is asked about"
                            )
                        });
                    }
                }
                if let TestStep::Answer(.., Some(by)) = s {
                    if let Some(role) = &by.role {
                        self.role(role, t.line);
                    }
                }
                match s {
                    TestStep::Given(_, e) | TestStep::Answer(_, _, Some(e), ..) => {
                        values.push((e, t.line))
                    }
                    TestStep::GivenKept(_, k, e) => values.extend([(k, t.line), (e, t.line)]),
                    TestStep::GivenHeld(on, _, line) => {
                        values.extend(on.args.iter().map(|a| (a, *line)))
                    }
                    TestStep::ItemHand(h) => values.extend(h.exprs().map(|e| (e, h.line))),
                    TestStep::GivenRun(g) => {
                        values.push((&g.which, g.line));
                        for e in g.shows.iter().chain(&g.returns).chain(&g.why) {
                            values.push((e, g.line));
                        }
                    }
                    TestStep::Signal(s) => values.extend(s.exprs().map(|e| (e, s.line))),
                    TestStep::Sends(_, says, line) => {
                        values.extend(says.iter().flatten().map(|e| (e, *line)))
                    }
                    TestStep::GivenQueue(_, e, line) | TestStep::Tenant(_, Some(e), line) => {
                        values.push((e, *line))
                    }
                    TestStep::GivenDb(d) => values.push((&d.text, d.line)),
                    TestStep::Tool(n, says, when) => {
                        values.extend(says.iter().map(|s| (s.expr(), t.line)));
                        let Some(when) = when else { continue };
                        // The arguments of the call, by name: those of the
                        // tool's contract, or whichever it is called with.
                        let mut known = plain.clone();
                        let takes: Vec<&str> = match f.contract(n) {
                            Some(c) => c.inputs.iter().map(|(n, _)| n.as_str()).collect(),
                            None => {
                                let mut read = vec![];
                                crate::expr::reads(when, &mut vec![], &mut read);
                                known.extend(read);
                                vec![]
                            }
                        };
                        known.extend(takes.iter().map(|n| n.to_string()));
                        let said = format!(
                            ": the `when` of a tool reads what it is called with ({})",
                            takes.join(", ")
                        );
                        self.test_reads(t, when, t.line, &[(vec![known], vec![])], |_| {
                            said.clone()
                        });
                    }
                    TestStep::Task(n, attempts, when) => {
                        // A task an agent makes stands where it is made: no
                        // line of the program says what is read there.
                        if made.contains(n) {
                            continue;
                        }
                        let Some(mut stands) = self.stands.get(n.as_str()).cloned() else {
                            continue;
                        };
                        for a in attempts {
                            self.changes_hands(n, a, t);
                        }
                        for (tool, args) in attempts.iter().flat_map(|a| &a.calls) {
                            let own = |t: &Task, name: &str| {
                                let mut given = t.fixed.iter().filter(|x| x.tool == *tool);
                                given.any(|x| x.args.iter().any(|(k, _)| k == name))
                            };
                            let mut of = crate::memory::tasks(self.f).into_iter();
                            let Some(task) = of.find(|t| t.name == *n) else {
                                continue;
                            };
                            // What it takes, where the program says: a call
                            // with another name is refused, and a test that
                            // wrote it so would show that and nothing else.
                            let takes: Option<Vec<&str>> = match self.f.offered_workflow(tool) {
                                Some(w) => Some(w.params.iter().map(|i| i.name.as_str()).collect()),
                                None => (self.f.contract(tool))
                                    .filter(|t| t.has_input || !t.inputs.is_empty())
                                    .map(|t| t.inputs.iter().map(|(n, _)| n.as_str()).collect()),
                            };
                            let strange = |n: &str| takes.as_ref().is_some_and(|k| !k.contains(&n));
                            for (name, _) in args.iter().filter(|(n, _)| strange(n)) {
                                let known = takes.iter().flatten().copied();
                                let hint = near(name, known);
                                self.err(
                                    t.line,
                                    format!("test \"{}\": `{n}` calls `{tool}`, which has no input `{name}`{hint}", t.name),
                                );
                            }
                            for (name, _) in args.iter().filter(|(name, _)| own(task, name)) {
                                self.err(
                                    t.line,
                                    format!("test \"{}\": `{n}` gives `{tool}` its `{name}` itself, and its agent does not: leave it out of `calls {tool}(...)`; `expect called {tool}({name}: ...)` says what it was given", t.name),
                                );
                            }
                        }
                        for (scopes, _) in &mut stands {
                            scopes.push(plain.clone());
                        }
                        let given = attempts
                            .iter()
                            .flat_map(|a| {
                                let args = a.calls.iter().flat_map(|(_, args)| args);
                                args.map(|(_, e)| e).chain(a.values())
                            })
                            .chain(when);
                        for e in given {
                            self.test_reads(t, e, t.line, &stands, |_| {
                                format!(": a line of `{n}` reads what the task can read where it stands")
                            });
                        }
                    }
                    _ => {}
                }
            }
            let here = [(vec![plain.clone()], vec![])];
            for (e, line) in values {
                self.test_reads(t, e, line, &here, written);
            }
        }
    }

    /// A value of a test read where it stands, or in one of the places it
    /// may (two tasks of one name): it is refused when it reads in none.
    /// `why` is said of a name nothing resembles.
    fn test_reads(
        &mut self,
        t: &TestDecl,
        e: &Expr,
        line: usize,
        places: &[Stand],
        why: impl Fn(&str) -> String,
    ) {
        let before = std::mem::take(&mut self.errs);
        let mut first: Option<Vec<String>> = None;
        for (scopes, loops) in places {
            self.loops = loops.clone();
            self.names(e, scopes, &mut vec![], line);
            let found = std::mem::take(&mut self.errs);
            if found.is_empty() {
                first = None;
                break;
            }
            // Of several places, the one where something resembles it.
            let near = |f: &[String]| f.iter().any(|m| m.contains("did you mean"));
            if first.as_ref().is_none_or(|f| near(&found) && !near(f)) {
                first = Some(found);
            }
        }
        self.loops = vec![];
        self.errs = before;
        for m in first.into_iter().flatten() {
            let at = format!("line {line}: ");
            let m = m.strip_prefix(&at).unwrap_or(&m);
            let m = match m.split_once(" is read before anything produces it") {
                Some((name, "")) => {
                    format!("{name} is not defined here{}", why(name.trim_matches('`')))
                }
                Some((name, hint)) => format!("{name} is not defined here{hint}"),
                None => m.to_string(),
            };
            let m = format!("test \"{}\": {m}", t.name);
            crate::about::note(&format!("line {line}: {m}"), e);
            self.err(line, m);
        }
    }

    /// What a gate does not know, said with what it does.
    fn a_gate_reads(&mut self, before: usize, pattern: &str, reads: &str) {
        let hint = ". What a run has worked out is held by an `if` around the call, or by `require` before it";
        for e in &mut self.errs[before..] {
            let said = "` is read before anything produces it";
            if let Some(i) = e.find(said) {
                e.truncate(i + 1);
                e.push_str(&format!(
                    " is not known to `gate tool_call {pattern}`, which reads {reads}{hint}"
                ));
            }
        }
    }

    /// The default of one input that reads another, said as that.
    fn a_default_reads(&mut self, before: usize, input: &str, all: &[Param]) {
        for e in &mut self.errs[before..] {
            let Some((head, _)) = e.split_once("` is read before anything produces it") else {
                continue;
            };
            let Some((at, name)) = head.rsplit_once('`') else {
                continue;
            };
            if all.iter().any(|p| p.name == name) {
                *e = format!(
                    "{at}`{input}` has a default that reads `{name}`, another input: a default is worked out before any is given. What reads it is worked out where it is used (`{{{name} / 2}}` in a text), or in a first step (`let {input} = ...`)"
                );
            }
        }
    }

    /// A `where` over a signal reads it by the name that stands after `->`,
    /// further on in the line: said where another was not found.
    fn the_signal_is(&mut self, these: std::ops::Range<usize>, name: &str, how: &str) {
        for e in &mut self.errs[these] {
            // (Whatever other name was guessed to be meant.)
            let said = "` is read before anything produces it";
            if let Some(i) = e.find(said) {
                e.truncate(i + said.len());
                e.push_str(&format!(": the signal is `{name}` here, {how}"));
            }
        }
    }

    /// The `until` of a `repeat` that reads what the whole loop gives.
    fn a_round_is(&mut self, before: usize, name: &str) {
        let said = format!("`{name}` is read before anything produces it");
        for e in &mut self.errs[before..] {
            if let Some(i) = e.find(&said) {
                e.truncate(i);
                e.push_str(&format!("`{name}` is what the loop gives once it has ended: `until` is asked after each round, of what that round has made, by the name it has in there"));
            }
        }
    }

    /// `for s in answer.sentences as it comes`: right after the task that
    /// gives `answer`, over pieces of it as they are written, and doing with
    /// them nothing that waits for the whole.
    fn as_it_comes(&mut self, f: &'a For, before: Option<&'a Step>) {
        if !f.coming {
            return;
        }
        fn root(e: &Expr) -> Option<&str> {
            match e {
                Expr::Var(n) => Some(n),
                Expr::Field(o, _) => root(o),
                _ => None,
            }
        }
        let Some(of) = root(&f.iter) else {
            return self.err(f.line, "`as it comes` goes through the answer as it is written, with nothing worked out of it: `answer.sentences`, `answer.lines`, `answer.paragraphs`, or a list that is the answer or a field of it (`plan.steps`)".into());
        };
        let t = match before {
            Some(Step::Task(t)) if t.out_name == of => t,
            _ => {
                return self.err(f.line, format!("`as it comes` begins while an agent is writing `{of}`: the loop stands right after the task that gives it, `write(question) -> {of}`"));
            }
        };
        // A field at a time, and at the end what a text is cut into.
        let (mut names, mut e) = (vec![], &f.iter);
        while let Expr::Field(o, name) = e {
            names.insert(0, name.as_str());
            e = o;
        }
        let mut ty = Some(&t.out_type);
        for (i, name) in names.iter().enumerate() {
            let field = match ty.map(|t| self.f.under(t)) {
                Some(Type::Named(n)) => self
                    .f
                    .type_decl(n)
                    .and_then(|d| d.fields.iter().find(|(k, _)| k == name).map(|(_, ty)| ty)),
                _ => None,
            };
            let cut = matches!(*name, "sentences" | "lines" | "paragraphs");
            if field.is_none()
                && !(cut
                    && i + 1 == names.len()
                    && ty.map(|t| self.f.under(t)) == Some(&Type::Text))
            {
                // Of `.sentences.sort`, the second.
                let name = names.get(i + 1).filter(|_| cut).unwrap_or(name);
                self.err(f.line, format!("`.{name}` is worked out of the whole of `{of}`, and `as it comes` begins while it is being written: go through `.sentences`, `.lines` or `.paragraphs` of a text, or a list that is the answer or a field of it"));
                break;
            }
            ty = field;
        }
        if t.best.is_some() {
            self.err(f.line, format!("`{}` writes several answers and one of them is picked: there is none to go through `as it comes`", t.name));
        }
        if let Some((_, src)) = t.fixes.first() {
            self.err(f.line, format!("`fix: {src}` changes the answer of `{}` once it is whole: a loop `as it comes` would have begun on another. Do it in the loop, to each piece", t.name));
        }
        if let Some((line, what)) = self.too_early(&f.steps, &mut HashSet::new()) {
            self.err(line, format!("{what}, and what comes has passed no check yet: the `ensure`s of `{}` are of the whole answer. Do it in a loop after this one, without `as it comes`", t.name));
        }
    }

    /// What these steps do that cannot be done on a word no check has seen:
    /// what is done once and not taken back, and what a person is asked.
    fn too_early(&self, steps: &'a [Step], seen: &mut HashSet<&'a str>) -> Option<(usize, String)> {
        let once = |n: &str| self.f.is_once(n);
        for s in steps {
            let found = match s {
                Step::Call(c) if once(&c.tool) => {
                    Some((c.line, format!("`{}` is done `once`", c.tool)))
                }
                Step::Task(t) => t
                    .tools
                    .iter()
                    .find(|n| once(n))
                    .map(|n| {
                        (
                            t.line,
                            format!("`{}` may call `{n}`, that is done `once`", t.name),
                        )
                    })
                    .or_else(|| {
                        let asks = t.people().is_some();
                        asks.then(|| (t.line, format!("a person takes part in `{}`", t.name)))
                    }),
                Step::Ask(a) => Some((a.line, "a person is asked here".to_string())),
                Step::WaitSignal(w) => Some((w.line, format!("`{}` is waited for here", w.signal))),
                Step::Run(r) if seen.insert(&r.target) => self
                    .f
                    .workflow(&r.target)
                    .and_then(|w| self.too_early(&w.body.steps, seen))
                    .map(|(_, what)| (r.line, format!("in `{}`, {what}", r.target))),
                Step::Workflow(w) => self.too_early(&w.body.steps, seen),
                _ => None,
            };
            let within = || s.blocks().into_iter().find_map(|b| self.too_early(b, seen));
            if let Some(found) = found.or_else(within) {
                return Some(found);
            }
        }
        None
    }

    /// A name that a block before this line gives, and keeps: the way of an
    /// `if`, a loop.
    fn stays_inside(&self, name: &str, line: usize) -> Option<String> {
        fn gives(s: &Step) -> Option<&str> {
            Some(match s {
                Step::Task(t) => &t.out_name,
                Step::Ask(a) => &a.out_name,
                Step::Call(c) => &c.out_name,
                Step::Let(n, ..) => n,
                _ => return None,
            })
        }
        fn within<'s>(list: &'s [Step], name: &str, kind: &'s str) -> Option<&'s str> {
            list.iter().find_map(|s| {
                if !kind.is_empty() && gives(s) == Some(name) {
                    return Some(kind);
                }
                match s {
                    Step::If(i) => {
                        let both = within(&i.then, name, "if");
                        both.or_else(|| within(&i.els, name, "if"))
                    }
                    Step::For(f) if f.again.is_some() => within(&f.steps, name, "try"),
                    Step::For(f) => within(&f.steps, name, "for"),
                    Step::Race(r) => {
                        // (The steps of a `try within 10m` are the `try`'s.)
                        let kind = r.limit.as_ref().map_or("race", |_| kind);
                        r.ways.iter().find_map(|w| within(w, name, kind))
                    }
                    // With an `else`, one way or the other was played.
                    Step::Hold(h) if h.els.is_some() => {
                        if h.who.as_deref() == Some(name) {
                            return Some("hold");
                        }
                        let both = h.els.iter().fold(within(&h.steps, name, "hold"), |f, e| {
                            f.or_else(|| within(e, name, "hold"))
                        });
                        both
                    }
                    Step::Hold(h) => within(&h.steps, name, kind),
                    Step::Stages(g) => {
                        let own = |s: &Stage| s.params.iter().any(|p| p.name == name);
                        let made = |s: &'s Stage| within(&s.steps, name, "stage");
                        g.list.iter().find_map(|s| match own(s) {
                            true => Some("stage"),
                            false => made(s),
                        })
                    }
                    Step::Seq(l) => within(l, name, kind),
                    Step::Parallel(l, _) => within(l, name, "branch"),
                    Step::Branches(b) if b.lone => within(&b.list[0].steps, name, kind),
                    Step::Branches(b) => {
                        let mut all = b.list.iter();
                        all.find_map(|b| match &b.after {
                            After::Items { name: Some(n), .. } if n == name => Some("once"),
                            _ => within(&b.steps, name, "branch"),
                        })
                    }
                    _ => None,
                }
            })
        }
        let mut all = self.f.workflows.iter().filter(|w| w.line <= line);
        let w = all.by_ref().max_by_key(|w| w.line)?;
        Some(match within(&w.body.steps, name, "")? {
            "branch" => format!(
                ": another branch of this `parallel` makes `{name}`, and goes on beside this one. A branch that reads it begins after that one: `parallel first {{ ... }} and then_this after first {{ ... }}`"
            ),
            "stage" => format!(
                ": `{name}` is made in a stage, and stays there. Another stage is given it as the run goes there, `go to review({name}: {name})` for `review({name}: ...) {{ ... }}`; after the `stages` stands what the last one yields, `done = stages ...`"
            ),
            "once" => format!(
                ": `{name}` is what the first items gave, for the `once` block alone. What it hands on is given a name there: `let first = {name}`"
            ),
            "hold" => format!(
                ": `{name}` is given inside a `hold` that has an `else`, and stays there. What it hands on is named before it: `let {name} = hold ... {{ ... yield {name} }} else {{ yield ... }}`"
            ),
            "if" => format!(
                ": `{name}` is given inside an `if`, and stays there. What an `if` hands on is named before it: `let {name} = if ... {{ ... yield {name} }} else {{ yield ... }}`"
            ),
            "race" => format!(
                ": `{name}` is given inside a way of a `race`, and stays there. What the first to end hands on is named before it: `{name} = race {{ ... yield {name} }} or {{ ... yield ... }}`"
            ),
            "try" => format!(
                ": `{name}` is given inside a `try`, and stays there. What a `try` hands on is named before it: `{name} = try {{ ... yield {name} }} on fail {{ ... }}`"
            ),
            _ => format!(
                ": `{name}` is given inside a loop, and stays there. What a loop hands on is named before it: `let all = for ... {{ ... yield {name} }}`"
            ),
        })
    }

    /// The steps of a loop `as it comes`: the answer it goes through is not
    /// there yet.
    fn piece_by_piece(
        &mut self,
        f: &'a For,
        scopes: &mut Scopes,
        body: impl FnOnce(&mut Self, &mut Scopes),
    ) {
        let mut of = &f.iter;
        while let Expr::Field(o, _) = of {
            of = o;
        }
        let Expr::Var(of) = of else {
            return body(self, scopes);
        };
        if !f.coming || *of == f.var {
            return body(self, scopes);
        }
        let had: Vec<bool> = scopes.iter_mut().map(|s| s.remove(of)).collect();
        let before = self.errs.len();
        body(self, scopes);
        for (s, had) in scopes.iter_mut().zip(had) {
            if had {
                s.insert(of.clone());
            }
        }
        let unmade = format!("`{of}` is read before anything produces it");
        for e in &mut self.errs[before..] {
            if let Some((at, _)) = e.split_once(&unmade) {
                *e = format!("{at}`{of}` is still being written here: a loop `as it comes` reads the piece it is given, `{}`, and the steps after it read the whole", f.var);
            }
        }
    }

    /// A failure policy must end with a human hearing about it.
    /// The agents a task would go round for ever: each one's own `on fail`
    /// hands it to the next, and the last hands it back to the first.
    fn escalation_ring(&self, from: &str) -> Option<Vec<String>> {
        fn walk(f: &File, at: &str, goal: &str, path: &mut Vec<String>) -> bool {
            for act in f.agent_policy(at).unwrap_or(&[]) {
                if let Action::Escalate(next) = act {
                    if next.name == goal {
                        path.push(goal.to_string());
                        return true;
                    }
                    if !path.contains(&next.name) {
                        path.push(next.name.clone());
                        if walk(f, &next.name, goal, path) {
                            return true;
                        }
                        path.pop();
                    }
                }
            }
            false
        }
        let mut path = vec![from.to_string()];
        walk(self.f, from, from, &mut path).then_some(path)
    }

    /// `when desk.free < 3 as owner`: as whom the run is begun, and that what
    /// it reads is something that is kept, and so may change.
    fn when_listen(&mut self, w: &Workflow, l: &crate::ast::WhenListen) {
        let said = format!("`{} {}`", l.word(), l.src);
        let may = w.body.access.as_ref();
        if !self.f.roles.contains(&l.role) {
            let hint = near(&l.role, self.f.roles.iter().map(|r| r.as_str()));
            self.err(
                l.line,
                format!("{said}: role `{}` is not declared{hint}", l.role),
            );
        } else if may.is_some_and(|a| !a.run.is_empty() && !a.run.contains(&l.role)) {
            self.err(
                l.line,
                format!(
                    "{said}: `{}` may not run `{}` (see its `access`)",
                    l.role, w.name
                ),
            );
        }
        if l.memory(self.f).is_some() {
            return;
        }
        let run = |q: &&crate::ast::QueueRead| self.f.workflow(&q.queue).is_some();
        if let Some(q) = l.looks.iter().find(run) {
            let w = &q.queue;
            self.err(l.line, format!("{said}: how a run of `{w}` stands begins no other run. One that is there waits for it (`wait until !{w}.status(id).alive timeout 1d`), and what `{w}` says as it ends begins one: `emit` a signal, and `on signal`"));
            return;
        }
        let mut reads = vec![];
        crate::expr::reads(&l.on, &mut vec![], &mut reads);
        let mut kept = l.looks.iter().map(|q| &q.queue).chain(&reads);
        if let Some(m) = kept.find_map(|n| self.f.memory(n)) {
            let (n, ty) = (&m.name, crate::expr::type_name(&m.ty));
            self.err(l.line, format!("{said}: `{n}` tells of each record as it is written, whichever it is: `on change {n} as {}`, and the workflow takes it (`one: {ty}`) and looks at it", l.role));
            return;
        }
        for q in l.looks.iter().filter_map(|q| q.key.as_ref()) {
            crate::expr::reads(q, &mut vec![], &mut reads);
        }
        let own = |n: &&String| w.body.notes.iter().any(|d| d.name == **n);
        if let Some(n) = reads.iter().find(own) {
            self.err(l.line, format!("{said}: `{n}` is a note of `{}` itself, which its own runs write. What others change is a shared note (`notes desk {{ {n}: ... }}`), one of the team's figures, or a queue", w.name));
            return;
        }
        let input = |n: &&String| w.params.iter().any(|p| p.name == **n);
        if let Some(n) = reads.iter().find(input) {
            self.err(l.line, format!("{said}: `{n}` is an input of a run, and there is no run yet: it reads what the program keeps, a shared note (`desk.free`), one of the team's figures, or a queue (`fixes.figures().ready`)"));
            return;
        }
        if let Some(n) = reads.iter().find(|n| self.f.per_run(n)) {
            self.err(l.line, format!("{said}: each run has `{n}` of its own (`notes {n} per run`), and there is no run yet. What one run says to others is a signal (`emit`), or a note they share (`notes desk {{ … }}`)"));
            return;
        }
        let changes = |n: &String| {
            self.f.metric(n).is_some() || self.f.shared_notes.iter().any(|s| s.name == *n)
        };
        if l.looks.is_empty() && !reads.iter().any(changes) {
            self.err(l.line, format!("{said}: nothing it reads changes between runs. What does: a shared note (`desk.free`), one of the team's figures (`margin`), a queue (`fixes.figures().ready > 0`), and for `on change` a memory (`on change customers`). A time is a `schedule`, and what somebody tells is a signal (`on signal`)"));
        }
    }

    /// The `on fail` of a level: its plain actions, then each section for a
    /// kind of failure. `made`: what the step it belongs to makes, and what
    /// that step is; none for a policy that many tasks play.
    fn policy(&mut self, all: &[Action], line: usize, made: Option<(&Type, &str)>) {
        let acts = crate::failure::plain(all);
        let sections = crate::failure::sections(all);
        if crate::failure::skips(all) {
            match made {
                Some((Type::Optional(_), _)) => {}
                Some((ty, what)) => {
                    let ty = crate::expr::type_name(ty);
                    self.err(line, format!("{what} is gone on without where it says `skip`, and its value is `none` then: make its type `{ty}?`"));
                }
                None => self.err(line, "`skip` belongs in the `on fail` of one task or one `call`, whose value may be `none` (`-> x: Text?`): not in a policy many tasks play".into()),
            }
        }
        self.plain_policy(acts, line, !sections.is_empty());
        for s in sections {
            self.task_kind_policy(&s);
        }
    }

    /// `on fail transient { retry 3 backoff 2s }`: what plays for one kind.
    /// Written in the order played: the retries and the waits before them,
    /// then who is told, then one `ask` or `abort`. Nobody has to be told: a
    /// failure it does not mend ends the task, and the run tells whoever began it.
    /// `of`: the section, or none for the plain part of a `call`'s policy.
    fn kind_policy(&mut self, of: Option<&crate::failure::Section>, acts: &[Action], line: usize) {
        let what = of.map_or("`on fail`".to_string(), |s| format!("`{}`", s.head()));
        if let Some(w) = of.and_then(|s| s.when) {
            if crate::expr::has_check(&w.cond) {
                self.err(line, format!("{what}: the condition calls a tool: it is asked of what the failure says (`failure`, `failure_status`, `failure_reason`, `failed_tool`, `source`)"));
            }
        }
        if acts.is_empty() {
            self.err(
                line,
                format!("{what} says nothing: write `retry`, `notify`, `ask`, `skip` or `abort`"),
            );
        }
        let mut stage = 0;
        let (mut retries, mut backoffs, mut waits) = (0, 0, 0);
        let mut in_place = false;
        let mut limited = false;
        for a in acts {
            let (this, name) = match a {
                Action::Retry(_) => {
                    retries += 1;
                    (0, "retry")
                }
                Action::InPlace => {
                    in_place = true;
                    continue;
                }
                Action::For(_) => {
                    limited = true;
                    continue;
                }
                Action::Backoff(..) => {
                    backoffs += 1;
                    (0, "backoff")
                }
                Action::Wait(_) => {
                    waits += 1;
                    (0, "wait")
                }
                Action::Notify(r, _) => {
                    self.role(r, line);
                    (1, "notify")
                }
                Action::Ask(r, _, choices) => {
                    self.role(r, line);
                    if choices.is_empty() {
                        self.err(line, "an `ask` needs at least one choice".into());
                    }
                    (2, "ask")
                }
                Action::Abort => (2, "abort"),
                Action::Skip => (2, "skip"),
                Action::Escalate(_) => {
                    self.err(line, format!("{what}: `escalate to` belongs in the plain `on fail`, which plays for every failure that has no section of its own"));
                    continue;
                }
                Action::Log(_) | Action::Call(_) => {
                    self.err(
                        line,
                        format!("{what}: `log` and `call` do not belong in `on fail`"),
                    );
                    continue;
                }
                Action::Emit(e) => {
                    self.no_emit(&format!("{what}: "), e);
                    continue;
                }
                Action::Kind(..) => continue,
            };
            if this < stage || (this == 2 && stage == 2) {
                self.err(
                    line,
                    format!("{what} is played in this order: `retry`, `backoff` and `wait`, then `notify`, then one `ask`, `skip` or `abort`: `{name}` is out of place"),
                );
            }
            stage = this.max(stage);
        }
        // It is the result that is mended where it was handed in.
        let of_a_result = |s: &crate::failure::Section| {
            s.kinds.is_empty() || s.kinds.contains(&crate::failure::FailKind::Output)
        };
        if in_place && !of.is_some_and(of_a_result) {
            self.err(line, format!("{what}: `in place` is for a result that was refused, which its agent mends in the same conversation (`on fail output {{ retry 2 in place }}`): after any other failure there is nothing to mend"));
        }
        for (n, w) in [(retries, "retry"), (backoffs, "backoff"), (waits, "wait")] {
            if n > 1 {
                self.err(line, format!("{what} takes one `{w}`"));
            }
        }
        if backoffs == 0 && waits == 0 && limited {
            self.err(line, format!("{what}: `retry for` says how long it waits between two tries, or what fails at once is tried again at once, all that time: `retry for 10m backoff 2s up to 1m`"));
        } else if backoffs == 0 && waits == 0 && acts.iter().any(crate::failure::for_ever) {
            self.err(line, format!("{what}: `retry unlimited` says how long it waits between two tries, or what fails at once is tried again at once, for ever: `retry unlimited backoff 2s up to 5m`"));
        }
        if (backoffs > 0 || waits > 0) && retries == 0 {
            self.err(
                line,
                format!("{what}: `wait` and `backoff` hold the work before a `retry`, and there is none"),
            );
        }
    }

    /// What a task does when it fails for a reason of this kind.
    fn task_kind_policy(&mut self, s: &crate::failure::Section) {
        self.kind_policy(Some(s), s.acts, s.line);
        let held = |a: &Action| matches!(a, Action::Wait(_) | Action::Backoff(..));
        let output = s.kinds.contains(&crate::failure::FailKind::Output);
        if output && s.acts.iter().any(held) {
            let head = s.head();
            self.err(
                s.line,
                format!(
                    "`{head}`: the model's own result is not held back: no `wait`, no `backoff`"
                ),
            );
        }
    }

    /// What is done when a piece of work of several steps fails (`run x() ->
    /// r { on fail { ... } }`, `try { ... } on fail { ... }`).
    fn piece_policy(&mut self, f: &crate::ast::For, all: &[Action]) {
        let what = match f.held_run() {
            Some(r) => format!("`run {}`", r.target),
            None => "this `try`".to_string(),
        };
        for a in all {
            let word = match a {
                Action::Escalate(_) => "`escalate to` hands one task to another agent, and is of that task's `on fail`",
                Action::Ask(..) => "`ask` is of a task's `on fail`: write `skip`, and ask in an `if` after it",
                Action::InPlace => "`in place` is of a task's `on fail`: all of this is played again from its first step",
                _ => continue,
            };
            self.err(f.line, format!("the `on fail` of {what}: {word}"));
            return;
        }
        let plain = crate::failure::plain(all);
        if !plain.is_empty() || all.is_empty() {
            self.kind_policy(None, plain, f.line);
        }
        for s in crate::failure::sections(all) {
            self.kind_policy(Some(&s), s.acts, s.line);
        }
    }

    /// What a `call` does when its tool fails: tried again, who is told, and
    /// whether the workflow goes on without it. The sections for a kind are
    /// those of a task; the plain part holds back its retries too, since no
    /// agent reads the failure and does better at once.
    fn call_policy(&mut self, c: &CallStep, all: &[Action]) {
        // One that several calls share (`calls { ... }`) is held to its rules
        // once, where it is written.
        if let Some(at) = c.shared {
            if !self.calls_held.insert(at) {
                return;
            }
        }
        let line = c.shared.unwrap_or(c.line);
        let what = match c.shared {
            Some(_) => "`calls`".to_string(),
            None => format!("`call {}`", c.tool),
        };
        for a in all {
            let word = match a {
                Action::Escalate(_) => "`escalate to` hands a task to another agent",
                Action::Ask(..) => "`ask` is for a task",
                _ => continue,
            };
            self.err(line, format!("the `on fail` of {what}: {word}, and no agent makes a `call`: write `skip`, and an `if {} == none` after it that asks", c.out_name));
            return;
        }
        let plain = crate::failure::plain(all);
        if !plain.is_empty() || all.is_empty() {
            self.kind_policy(None, plain, line);
        }
        for s in crate::failure::sections(all) {
            self.kind_policy(Some(&s), s.acts, s.line);
        }
        if crate::failure::skips(all) && !c.unread() && !matches!(c.out_type, Type::Optional(_)) {
            let ty = crate::expr::type_name(&c.out_type);
            self.err(c.line, format!("{what} is gone on without where it says `skip`, and its value is `none` then: make its type `{ty}?`"));
        }
    }

    fn piece(
        &mut self,
        f: &'a crate::ast::For,
        a: &'a crate::ast::Again,
        scopes: &mut Scopes,
        inh: &Inherited<'a>,
    ) {
        self.piece_policy(f, &a.acts);
        self.words(
            &a.acts,
            scopes,
            f.line,
            "an `on fail` reads what the steps before it made, and not what is made inside: that is gone when it fails",
            &crate::failure::NAMES,
        );
        scopes.push(HashSet::from([f.var.clone()]));
        self.leave.push(Some("a `try`: its steps are one piece of work, which is done or fails: leave the loop after it, by what it gave"));
        self.steps(&f.steps, scopes, inh, true);
        self.leave.pop();
        scopes.pop();
        if f.bind.is_some() && !crate::ast::yields(&f.steps, false) {
            self.err(
                f.line,
                "this `try` is assigned to a name but never yields: `yield` what it gives, or `yield true`, to know by its name whether it was done".into(),
            );
        }
        if let Some(b) = &f.bind {
            self.bind(scopes, b, f.line);
        }
        if let Some(w) = &a.work {
            self.bind(scopes, w, f.line);
        }
    }

    /// What a `go to`, or the `from` of `stages`, gives the stage it names.
    fn goes_with(&mut self, to: &Stage, args: &[(String, Expr)], line: usize, said: &str) {
        let known = to.params.iter().map(|p| p.name.as_str());
        let mut seen = HashSet::new();
        for (name, _) in args {
            if !to.params.iter().any(|p| &p.name == name) {
                let takes: Vec<&str> = known.clone().collect();
                let hint = match takes.is_empty() {
                    true => ", which is given nothing".to_string(),
                    false => match near(name, known.clone()) {
                        h if h.is_empty() => format!(": it takes `{}`", takes.join("`, `")),
                        h => h,
                    },
                };
                self.err(
                    line,
                    format!(
                        "`{said}` gives `{name}`, which is no input of stage `{}`{hint}",
                        to.name
                    ),
                );
            } else if !seen.insert(name.as_str()) {
                self.err(line, format!("`{said}` gives `{name}` twice"));
            }
        }
        for p in &to.params {
            let given = args.iter().any(|(n, _)| n == &p.name);
            if !given && p.default.is_none() {
                self.err(
                    line,
                    format!("`{said}` does not give `{}`, which stage `{}` takes: `{said}({}: ...)`, or give it a value of its own where the stage is written, `{}({}: {} = ...)`", p.name, to.name, p.name, to.name, p.name, crate::expr::type_name(&p.ty)),
                );
            }
        }
    }

    /// `essay = stages at most 12 { draft(notes: Text = "") { ... } ... }`.
    fn stages(&mut self, g: &'a Stages, scopes: &mut Scopes, inh: &Inherited<'a>) {
        for (_, e) in &g.args {
            self.names(e, scopes, &mut vec![], g.line);
        }
        if let Some((most, src)) = &g.most {
            self.names(most, scopes, &mut vec![], g.line);
            if matches!(most, Expr::Lit(v) if v.as_i64().is_some_and(|n| n < 1)) {
                self.err(
                    g.line,
                    format!("`stages at most {src}`: at least 1 is played"),
                );
            }
        }
        if (scopes.iter()).any(|sc| sc.contains("round") && !sc.contains(ROUND_COUNTER)) {
            self.err(g.line, "`round` is already a name here: inside `stages` it is how many were begun, this one included, so rename the other".into());
        }
        let names = || g.list.iter().map(|s| s.name.as_str());
        for (i, s) in g.list.iter().enumerate() {
            if g.at(&s.name) != Some(i) {
                self.err(
                    s.line,
                    format!(
                        "these `stages` have two named `{}`: a `go to` names one",
                        s.name
                    ),
                );
            }
            let mut own = HashSet::new();
            for p in &s.params {
                self.ty(&p.ty, s.line);
                self.not_a_global(&p.name, s.line);
                if crate::expr::holds_agent(&p.ty, self.f) {
                    self.err(s.line, format!("`{}`, an input of stage `{}`, holds an agent: which agent works at a stage is written in it (`by:`), with a `match` or a stage of its own for each", p.name, s.name));
                }
                if let Some(d) = &p.default {
                    self.names(d, scopes, &mut vec![], s.line);
                }
                if !own.insert(p.name.as_str()) {
                    self.err(
                        s.line,
                        format!("stage `{}` has two inputs named `{}`", s.name, p.name),
                    );
                }
            }
        }
        let first = &g.list[g.first()];
        match &g.from {
            Some(n) if g.at(n).is_none() => {
                let hint = near(n, names());
                self.err(
                    g.line,
                    format!("`stages from {n}`: none of them has that name{hint}"),
                );
            }
            Some(n) => self.goes_with(first, &g.args, g.line, &format!("stages from {n}")),
            None => {
                if let Some(p) = first.params.iter().find(|p| p.default.is_none()) {
                    self.err(g.line, format!("these `stages` begin with `{}`, which takes `{}`: say what it is given as they begin, `stages from {}({}: ...) {{ ... }}`", first.name, p.name, first.name, p.name));
                }
            }
        }
        for s in &g.list {
            let gone_to = |x: &Stage| crate::ast::goes(&x.steps).iter().any(|go| go.to == s.name);
            if !std::ptr::eq(s, first) && !g.list.iter().any(gone_to) {
                self.err(s.line, format!("no stage goes to `{}`: write `go to {}` where it is to be played, or take it out", s.name, s.name));
            }
            let mut own: HashSet<String> = s.params.iter().map(|p| p.name.clone()).collect();
            own.extend(["round".to_string(), ROUND_COUNTER.to_string()]);
            scopes.push(own);
            scopes.push(HashSet::new());
            self.loops.push((HashSet::new(), false));
            self.leave.push(Some("a stage: it is over when it comes to its end, or with a `go to`; the loop around the `stages` is left after them, by what they gave"));
            self.stands_in.push((g, self.leave.len()));
            self.steps(&s.steps, scopes, inh, true);
            self.stands_in.pop();
            self.leave.pop();
            self.loops.pop();
            scopes.pop();
            scopes.pop();
        }
        // Each goes on at another, and none is ever the last.
        fn goes_on(steps: &[Step]) -> bool {
            match steps.last() {
                Some(Step::Go(_)) => true,
                Some(Step::If(i)) => goes_on(&i.then) && goes_on(&i.els),
                Some(Step::Hold(h)) => {
                    goes_on(&h.steps) && h.els.as_ref().is_none_or(|e| goes_on(e))
                }
                Some(Step::Seq(list)) => goes_on(list),
                _ => false,
            }
        }
        fn leaves(steps: &[Step]) -> bool {
            steps.iter().any(|s| match s {
                Step::Return(..) | Step::Fail(..) => true,
                Step::Run(r) if r.again => true,
                Step::Workflow(_) => false,
                _ => s.blocks().into_iter().any(leaves),
            })
        }
        if g.list
            .iter()
            .all(|s| goes_on(&s.steps) && !leaves(&s.steps))
        {
            self.err(g.line, "each of these `stages` goes on at another, and none is the last: the run would go round until it fails. One of them comes to its end with no `go to`, or leaves with a `return`, or with `begin again` for a run that never ends".into());
        }
        // A value handed out by a stage that goes on at another all the same.
        fn lost(steps: &[Step], then: bool) -> Option<usize> {
            steps.iter().enumerate().find_map(|(k, s)| {
                let on = then || goes_on(&steps[k + 1..]);
                match s {
                    Step::Yield(_, line) => on.then_some(*line),
                    Step::If(i) => lost(&i.then, on).or_else(|| lost(&i.els, on)),
                    Step::Hold(h) => lost(&h.steps, on),
                    Step::Seq(list) => lost(list, on),
                    _ => None,
                }
            })
        }
        for s in &g.list {
            if let Some(line) = lost(&s.steps, false) {
                self.err(line, format!("what this `yield` hands out is lost: a `yield` leaves nothing, and stage `{}` goes on with a `go to` after it. Write the `go to` where nothing is yielded: `if ... {{ yield ... }} else {{ go to ... }}`", s.name));
            }
        }
        match &g.bind {
            Some(b) => {
                if !g.list.iter().any(|s| yields(&s.steps, false)) {
                    self.err(g.line, format!("`{b} = stages ...` never yields: `{b}` is what the last stage hands out, `yield text`"));
                } else {
                    for s in g.list.iter().filter(|s| !yields(&s.steps, true)) {
                        self.err(s.line, format!("stage `{}` can come to its end without a `yield`, and `{b}` is what the last stage yields: end it with a `yield` or a `go to`, whichever way it goes", s.name));
                    }
                }
                self.bind(scopes, b, g.line);
            }
            None if g.list.iter().any(|s| yields(&s.steps, false)) => self.err(
                g.line,
                "a stage yields a value: give the whole a name (`essay = stages ...`)".into(),
            ),
            None => {}
        }
    }

    /// `go to review(text: text)`.
    fn go(&mut self, go: &'a Go, scopes: &Scopes) {
        for (_, e) in &go.args {
            self.names(e, scopes, &mut vec![], go.line);
        }
        let said = format!("go to {}", go.to);
        let Some((of, deep)) = self.stands_in.last().copied() else {
            self.err(go.line, format!("`{said}` stands outside any `stages`: a run goes on at a step that has a name, among others that have one, `{}`", crate::parser::STAGES));
            return;
        };
        if self.leave.len() != deep {
            self.err(go.line, format!("`{said}` inside a block that is played for itself (a loop, a `race`, a `parallel`, a `try`): `yield` what it found, and go on after the block, by what it gave"));
        }
        match of.at(&go.to) {
            Some(k) => self.goes_with(&of.list[k], &go.args, go.line, &said),
            None => {
                let around = self
                    .stands_in
                    .iter()
                    .rev()
                    .skip(1)
                    .any(|(g, _)| g.at(&go.to).is_some());
                let hint = match around {
                    true => ": it is one of the `stages` around these, which are left by coming to an end".to_string(),
                    false => near(&go.to, of.list.iter().map(|s| s.name.as_str())),
                };
                self.err(
                    go.line,
                    format!("`{said}`: none of these `stages` has that name{hint}"),
                );
            }
        }
    }

    /// `heard = listen timeout 7d { on order -> o { ... } ... }`.
    fn listen(&mut self, l: &'a crate::ast::Hearing, scopes: &mut Scopes, inh: &Inherited<'a>) {
        for (t, _) in l.timeout.iter().chain(&l.quiet) {
            if let Some(e) = t.value() {
                self.names(e, scopes, &mut vec![], l.line);
            }
        }
        if (scopes.iter()).any(|sc| sc.contains("round") && !sc.contains(ROUND_COUNTER)) {
            self.err(l.line, "`round` is already a name here: inside a `listen` it is which signal this is, from 1, so rename the other".into());
        }
        // What was heard so far is read under the name of the whole.
        let mut here = HashSet::from(["round".to_string(), ROUND_COUNTER.to_string()]);
        here.extend(l.bind.clone());
        scopes.push(here);
        self.loops.push((HashSet::new(), false));
        self.leave.push(None);
        for ear in &l.ears {
            scopes.push(HashSet::new());
            let before = self.errs.len();
            self.steps(&ear.steps, scopes, inh, true);
            // Its wait is called what the program calls it.
            if let Some(w) = ear.wait() {
                let own = format!("line {}: `wait for signal ", w.line);
                for e in self.errs[before..].iter_mut() {
                    let rest = e.strip_prefix(&own);
                    let rest = rest.filter(|r| w.each().any(|(s, _)| r.starts_with(s)));
                    if let Some(rest) = rest {
                        *e = format!("line {}: `{} {rest}", w.line, ear.word());
                    }
                }
            }
            scopes.pop();
        }
        self.leave.pop();
        self.loops.pop();
        self.none_is_left(l);
        if let Some((until, _)) = &l.until {
            let before = self.errs.len();
            self.names(until, scopes, &mut vec![], l.line);
            let came = l.ears.iter().filter_map(|e| e.wait());
            let mut said: Vec<(String, String)> = came
                .map(|w| {
                    let n = &w.out_name;
                    (n.clone(), format!("`{n}` is one kind of signal, and `until` is asked after each, whatever it was: `yield` what it should read (`{} = listen ... until {}.len == 3`), or leave with a `break` where `{n}` is dealt with", l.bind.as_deref().unwrap_or("heard"), l.bind.as_deref().unwrap_or("heard")))
                })
                .collect();
            if let Expr::Var(n) = until {
                if self.f.signal(n).is_some() {
                    said.push((n.clone(), format!("`{n}` is a signal: `until signal {n}` ends the `listen` with it, and a condition has no word before it (`until heard.len == 3`)")));
                }
            }
            for (name, how) in said {
                let read = format!("`{name}` is read before anything produces it");
                for e in &mut self.errs[before..] {
                    if let Some(i) = e.find(&read) {
                        e.truncate(i);
                        e.push_str(&how);
                    }
                }
            }
        }
        scopes.pop();
        let gives = l.ears.iter().any(|e| yields(&e.steps, false));
        match &l.bind {
            Some(b) => {
                if !gives {
                    self.err(l.line, format!("`{b} = listen ...` never yields: `{b}` lists what is yielded for each signal"));
                }
                self.bind(scopes, b, l.line);
            }
            None if gives => self.err(
                l.line,
                "this `listen` yields values: give it a name (`heard = listen ...`)".into(),
            ),
            None => {}
        }
    }

    /// A line of a `listen` with no `where` takes each of its signal as it
    /// comes: none is left for a line below it, nor for one that asks for
    /// this one and others together.
    fn none_is_left(&mut self, l: &crate::ast::Hearing) {
        let waits = || l.ears.iter().filter_map(|e| Some((e, e.wait()?)));
        for (k, (ear, w)) in waits().enumerate() {
            if w.cond.is_some() || !w.and.is_empty() {
                continue;
            }
            let mut others = waits().enumerate().filter(|(j, (_, o))| {
                *j != k
                    && (*j > k || !o.and.is_empty())
                    && o.each().any(|(signal, _)| signal == w.signal)
            });
            if let Some((_, (other, o))) = others.next() {
                let signal = &w.signal;
                let list = l.bind.as_deref().unwrap_or("heard");
                self.err(o.line, format!(
                    "`{} {signal}` takes each `{signal}` as it comes, so none is left for `{} {}`: say with a `where` which of them each takes, or ask after each what was heard by then (`{list} = listen ... until {list}.any(...)`)",
                    ear.word(), other.word(), o.signals()));
            }
        }
    }

    fn plain_policy(&mut self, acts: &[Action], line: usize, kinds_too: bool) {
        let mut heard = false;
        // The order written is the order played: retries, then who is told,
        // then the question or the stop. 0 = retry, 1 = notify, 2 = the end.
        let mut stage = 0;
        for a in acts {
            let (this, name) = match a {
                a if crate::failure::for_ever(a) => {
                    self.err(line, "`retry unlimited` is for a kind of failure that passes, and says how long it waits: `on fail transient { retry unlimited backoff 2s up to 5m }`".into());
                    (0, "retry")
                }
                Action::Retry(_) => (0, "retry"),
                Action::InPlace => continue,
                Action::For(_) => {
                    self.err(line, "a plain `on fail` is for an answer that was refused, which time does not mend: `retry for 10m` belongs in an `on fail` for a kind of failure, `on fail transient { retry for 10m backoff 5s }`".into());
                    continue;
                }
                Action::Escalate(_) => (1, "escalate"),
                Action::Notify(..) => (2, "notify"),
                Action::Ask(..) => (3, "ask"),
                Action::Abort => (3, "abort"),
                Action::Skip => (3, "skip"),
                Action::Log(_) => {
                    self.err(line, "`log` does not belong in `on fail`: the failure is on the journal already, and who is told of it is `notify owner \"...\"`".into());
                    continue;
                }
                Action::Call(_) => {
                    self.err(
                        line,
                        "`call` does not belong in `on fail`: use `on error` or `on finalize`"
                            .into(),
                    );
                    continue;
                }
                Action::Wait(_) | Action::Backoff(..) => {
                    self.err(
                        line,
                        "a plain `on fail` is for an answer that was refused, which waiting does not mend: `wait` and `backoff` belong in an `on fail` for a kind of failure, `on fail transient { retry 3 backoff 2s }` for a service that is down or busy".into(),
                    );
                    continue;
                }
                Action::Emit(e) => {
                    self.no_emit("", e);
                    continue;
                }
                Action::Kind(..) => continue,
            };
            if this < stage || (this == 3 && stage == 3) || (this == 0 && stage == 0 && heard) {
                self.err(
                    line,
                    format!("`on fail` is played in this order: `retry`, then `escalate to`, then `notify`, then one `ask`, `skip` or `abort`: `{name}` is out of place"),
                );
            }
            stage = this.max(stage);
            if matches!(a, Action::Retry(_)) {
                // A second `retry` is as out of place as a late one.
                if acts
                    .iter()
                    .filter(|x| matches!(x, Action::Retry(_)))
                    .count()
                    > 1
                {
                    self.err(line, "`on fail` takes one `retry`".into());
                }
            }
            match a {
                Action::Notify(r, _) => {
                    heard = true;
                    self.role(r, line);
                }
                Action::Ask(r, _, choices) => {
                    heard = true;
                    self.role(r, line);
                    if choices.is_empty() {
                        self.err(line, "an `ask` needs at least one choice".into());
                    }
                }
                _ => {}
            }
        }
        // Gone on without, its value is `none`: the program says what then.
        let heard = heard || crate::failure::skips(acts);
        if !heard && !(kinds_too && acts.is_empty()) {
            self.err(
                line,
                "`on fail` must `notify` or `ask` someone: no failure is silent".into(),
            );
        }
    }

    fn no_emit(&mut self, what: &str, e: &crate::ast::Emit) {
        self.err(
            e.line,
            format!("{what}`emit` does not belong in `on fail`: the workflow says it once it has failed, `on error {{ emit {}(...) }}`, or a step does, after one that is gone on without (`on fail as why {{ skip }}`)", e.signal),
        );
    }

    /// The signal an `emit` says is one of the program's.
    fn a_signal(&mut self, e: &crate::ast::Emit) {
        if self.f.signal(&e.signal).is_none() {
            let hint = near(&e.signal, self.f.signals.iter().map(|s| s.name.as_str()));
            self.err(
                e.line,
                format!("`emit {}`: no signal of that name{hint}", e.signal),
            );
        }
        let sends = |d: &&crate::ast::EventsDecl| d.sends(&e.signal).is_some();
        if e.sent.is_some() && !self.f.events.iter().any(|d| sends(&d)) {
            let to = match self.f.events.first() {
                Some(d) => format!(
                    "`events {}` does not send it: `send {} as \"com.example.it\"` in it",
                    d.name, e.signal
                ),
                None => "the program has no `events` block, which says where its signals go".into(),
            };
            self.err(
                e.line,
                format!(
                    "`emit {}(...) sent within ...` waits until the signal has gone out, and {to}",
                    e.signal
                ),
            );
        }
    }

    fn observers(&mut self, acts: &[Action], what: &str) {
        for a in acts {
            match a {
                Action::Log(_) => {}
                Action::Emit(e) => self.a_signal(e),
                Action::Notify(r, _) => self.role(r, 0),
                Action::Call(h) => {
                    if !self.f.handlers.contains(h) {
                        self.errs.push(format!(
                            "`call {h}`: handler is not declared (`handlers name {{ use: [{h}] }}`)"
                        ));
                    }
                }
                _ => self.errs.push(format!(
                    "a `{what}` hook may only `log`, `notify` and `call`"
                )),
            }
        }
    }

    fn workflow(&mut self, w: &'a Workflow, scopes: &mut Scopes, inh: Inherited<'a>) {
        // A workflow is a world of its own: a loop around it is not one its
        // `break` leaves.
        let leave = std::mem::take(&mut self.leave);
        let stands_in = std::mem::take(&mut self.stands_in);
        let given_up = self.given_up.take();
        let undoing = std::mem::take(&mut self.undoing);
        self.workflow_body(w, scopes, inh);
        self.leave = leave;
        self.stands_in = stands_in;
        self.given_up = given_up;
        self.undoing = undoing;
    }

    fn workflow_body(&mut self, w: &'a Workflow, scopes: &mut Scopes, mut inh: Inherited<'a>) {
        self.early_asks(&w.name, &w.body);
        let b = &w.body;
        self.ty(&w.out_type, w.line);
        if b.access.is_some() || inh.access.is_none() {
            inh.of = &w.name;
        }
        if let Some(acc) = &b.access {
            // `pass: [holder]`: whoever has the question in hand, no role.
            let own = acc.own.iter().flat_map(|(k, roles)| {
                let passes = k.split(' ').next() == Some("pass");
                let holder = move |r: &&String| passes && *r == crate::people::HOLDER;
                roles.iter().filter(move |r| !holder(r))
            });
            for r in (acc.run.iter().chain(&acc.watch))
                .chain(&acc.decide)
                .chain(own)
            {
                self.role(r, acc.line);
            }
            // `answer finalise: [director]`: of a question it asks itself.
            let asks = asks_in(&b.steps);
            let here = |q: &str| asks.iter().any(|a| a == q);
            for (what, q) in acc.questions().filter(|(_, q)| !here(q)) {
                let hint = near(q, asks.iter().map(String::as_str));
                self.err(
                    acc.line,
                    format!("`{what} {q}` in the `access` of `{}`: it asks nothing under the name `{q}`{hint}", w.name),
                );
            }
            // A nested workflow can narrow who may act, never widen it.
            if let Some(parent) = inh.access {
                let none = vec![];
                let own = |a: &'a Access, k: &str| a.own(k).map(<[String]>::to_vec);
                let owned = Access::OWN.map(|k| (k, own(acc, k), own(parent, k)));
                let named = [
                    ("run", &acc.run, &parent.run),
                    ("watch", &acc.watch, &parent.watch),
                    ("decide", &acc.decide, &parent.decide),
                ];
                let own = owned.iter().map(|(k, a, b)| {
                    (*k, a.as_ref().unwrap_or(&none), b.as_ref().unwrap_or(&none))
                });
                for (key, mine, theirs) in named.into_iter().chain(own) {
                    if let Some(extra) = mine
                        .iter()
                        .find(|r| !theirs.is_empty() && !theirs.contains(r))
                    {
                        self.err(
                            acc.line,
                            format!(
                                "`{}` grants `{key}` to `{extra}`, which its parent does not",
                                w.name
                            ),
                        );
                    }
                }
            }
            if !acc.decide.is_empty() {
                inh.can_decide = true;
            }
            inh.access = Some(acc);
        }
        if let Some(t) = b.budget.as_ref().and_then(|x| x.time.as_deref()) {
            if crate::expr::duration_ms(t).is_none() {
                self.err(
                    w.line,
                    format!("`time: {t}`: a duration is a number and s, m, h or d"),
                );
            }
        }
        if let Some(a) = b.autonomy {
            if a < inh.autonomy {
                self.err(
                    w.line,
                    format!(
                        "`{}` cannot be `{}`: its parent is `{}`",
                        w.name,
                        a.name(),
                        inh.autonomy.name()
                    ),
                );
            }
            inh.autonomy = a;
        }
        if inh.autonomy != Autonomy::Auto && !inh.can_decide {
            self.err(
                w.line,
                format!(
                    "`{}` asks or notifies but no `access {{ decide: [...] }}` says whom",
                    w.name
                ),
            );
        }
        if let Some(s) = &b.system {
            self.parts(s, scopes, w.line);
        }
        // The agents that work here, each given what it takes from what
        // the workflow can read as it begins.
        let mut named = HashSet::new();
        for r in &b.agents {
            self.agent_use(r, scopes, &inh);
            if !named.insert(&r.name) {
                self.err(
                    r.line,
                    format!("`{}` names agent `{}` twice", w.name, r.name),
                );
            }
        }
        if let Some(first) = b.agents.first() {
            inh.has_agent = true;
            inh.agent = Some(&first.name);
            inh.bound.extend(b.agents.iter().map(|r| r.name.as_str()));
        }
        let around = std::mem::replace(
            &mut self.around,
            (inh.bound.iter().map(|n| n.to_string()).collect(), inh.open),
        );
        // What a hook of this workflow tells people may name anything the
        // workflow reads or produces: it is played at every step below, so
        // what is not there yet shows as `{?}`. A name nothing ever bears
        // is a slip, and is refused.
        let mut within = HashSet::new();
        Self::bound_names(&b.steps, &mut within);
        let mut known: Scopes = scopes.clone();
        known.push(within);
        let reads = format!(
            "a hook of `{}` reads its inputs and what its steps produce",
            w.name
        );
        for h in &b.hooks {
            match h {
                Hook::OnFail(acts, line) => {
                    self.policy(acts, *line, None);
                    self.escalations(acts, &inh, *line);
                    // Given once, as the workflow begins: from what it
                    // reads then.
                    self.escalation_values(acts, scopes);
                    self.words(acts, &known, *line, &reads, &crate::failure::NAMES);
                    inh.has_fail = true;
                }
                Hook::Before(_, acts)
                | Hook::After(_, acts)
                | Hook::OnEvent(_, acts)
                | Hook::OnError(acts)
                | Hook::OnCancel(acts)
                | Hook::OnFinalize(acts) => {
                    match h {
                        Hook::Before(..) => self.observers(acts, "before"),
                        Hook::After(..) => self.observers(acts, "after"),
                        Hook::OnEvent(kind, _) => {
                            self.hookable(kind, w.line);
                            self.observers(acts, "on event")
                        }
                        Hook::OnError(_) => self.observers(acts, "on error"),
                        Hook::OnCancel(_) => self.observers(acts, "on cancel"),
                        _ => self.observers(acts, "on finalize"),
                    }
                    self.words(acts, &known, w.line, &reads, crate::failure::told_to(h));
                }
                Hook::Gate(pattern, cond, _) => {
                    // Read at every tool call below: only what exists here.
                    let before = self.errs.len();
                    self.names(cond, scopes, &mut vec![], w.line);
                    self.a_gate_reads(before, pattern, "the inputs of its workflow, the context and `business_hours(...)`: it stands before the first step");
                    let hit = crate::whole::speaks_of(self.f, pattern);
                    if !hit {
                        self.err(w.line, format!("gate `{pattern}` matches no declared tool (write `set.tool` or `set.*`)"));
                    }
                }
            }
        }
        // One name, one step: the live view, the tests and people all go by name.
        let mut names = HashSet::new();
        fn collect<'s>(steps: &'s [Step], out: &mut Vec<(&'s str, usize)>) {
            for s in steps {
                match s {
                    Step::Task(t) => out.push((&t.name, t.line)),
                    Step::Workflow(w) => out.push((&w.name, w.line)),
                    Step::Ask(a) => out.push((&a.out_name, a.line)),
                    Step::For(_)
                    | Step::If(_)
                    | Step::Repeat(_)
                    | Step::Follow(_)
                    | Step::Watch(_)
                    | Step::Parallel(..)
                    | Step::Branches(_)
                    | Step::Race(_)
                    | Step::Listen(_)
                    | Step::Stages(_)
                    | Step::Hold(_)
                    | Step::Undo(_)
                    | Step::Seq(_) => {
                        for b in s.blocks() {
                            collect(b, out);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut found = vec![];
        collect(&b.steps, &mut found);
        for (name, line) in found {
            if !names.insert(name) {
                self.err(
                    line,
                    format!("workflow `{}` has two steps named `{name}`: a task, a question and a workflow written in it are found by their names, by who answers and by a test, so each has one of its own, also in the branches of an `if` and the ways of a `race`", w.name),
                );
            }
        }
        self.held_out(&b.steps);
        self.steps(&b.steps, scopes, &inh, false);
        let ends = crate::ast::ends(&b.steps);
        match &w.out_name {
            None if !ends && !crate::ast::returns(&b.steps) => self.err(
                w.line,
                format!("workflow `{}` never returns its output", w.name),
            ),
            None if !ends => self.err(
                b.steps.last().map_or(w.line, |s| s.line()),
                format!("workflow `{}` can come to its end without a `return`: a `return` in an `if` is played only where the `if` holds. End it with a `return` (or a `fail`)", w.name),
            ),
            Some(n) if !ends && !scopes.last().unwrap().contains(n) => self.err(
                w.line,
                format!("workflow `{}` never produces `{n}`", w.name),
            ),
            _ => {}
        }
        self.around = around;
    }

    /// Two steps of a `parallel` that both write a note, each of what it was
    /// when they began: the second to do so is refused, in every run.
    fn one_note(&mut self, steps: &[Step]) {
        fn written(s: &Step, out: &mut Vec<(String, usize)>) {
            match s {
                Step::Keep(k) => {
                    if let crate::ast::KeepOp::Note {
                        set,
                        name,
                        add: false,
                        anyway: false,
                        ..
                    } = &k.op
                    {
                        let set = set.as_ref().map(|s| format!("{s}."));
                        out.push((format!("{}{name}", set.unwrap_or_default()), k.line));
                    }
                }
                Step::Seq(all) => all.iter().for_each(|s| written(s, out)),
                _ => {}
            }
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (i, step) in steps.iter().enumerate() {
            let mut its = vec![];
            written(step, &mut its);
            for (note, line) in its {
                if *seen.entry(note.clone()).or_insert(i) != i {
                    self.err(
                        line,
                        format!(
                            "two steps of this `parallel` write the note `{note}`: neither has read what the other wrote, and the second is refused in every run. Write it in one of them, or after the block; `note {note} += ...` adds to what is there, and `note {note} = ... anyway` writes over it"
                        ),
                    );
                }
            }
        }
    }

    /// A `yield` in an `if`, a `race` or a `hold` with no name goes to the
    /// block around it: one that stands in the workflow itself has nobody to
    /// hand a value to.
    fn held_out(&mut self, steps: &[Step]) {
        for s in steps.iter().filter(|s| s.hands_on()) {
            let word = match s {
                Step::If(_) => "if",
                Step::Race(r) if r.limit.is_none() => "race",
                Step::Race(_) | Step::For(_) => "try",
                _ => "hold",
            };
            let mut said = false;
            for b in s.blocks() {
                for y in b {
                    if let (Step::Yield(_, line), false) = (y, said) {
                        // An `if` is spoken of once, where it is written.
                        said = word != "hold";
                        self.err(
                            if said { s.line() } else { *line },
                            format!("this `{word}` yields a value: give it a name (`name = {word} ...`)"),
                        );
                    }
                }
                self.held_out(b);
            }
        }
    }

    /// `undo { ... }`: its steps are played once the workflow is over, with
    /// the values there were where it stands.
    /// `account: per person`: what is asked with no person at hand is not
    /// asked of such a set.
    fn each_their_own(&mut self, e: &Endpoint, line: usize) {
        let name = &e.name;
        let given = e.per_run();
        if e.all && given {
            self.err(line, format!("`{name}`: `use: all` and a key that comes with the run (`per run`): its server lists its tools to who asks, and nobody does before a run: name the tools in `use: [...]`"));
        } else if e.all {
            self.err(line, format!("`{name}`: `use: all` and `account: per person`: its server lists its tools to who is signed in, and nobody is before a run: name the tools in `use: [...]`"));
        }
        let of = |t: &Option<String>| {
            let t = t.as_ref()?;
            let full = self.f.full_tool(t).unwrap_or_else(|| t.clone());
            (full.split_once('.')?.0 == name).then_some(full)
        };
        let knows = self
            .f
            .knowledge
            .iter()
            .map(|k| ("knowledge", &k.tool, k.line));
        let served = (self.f.screens.iter()).map(|s| ("a screen or a search", &s.tool, s.line));
        let tenant = self.f.tenant.iter().map(|t| ("`tenant`", &t.tool, t.line));
        let asked: Vec<_> = (knows.chain(served).chain(tenant))
            .filter_map(|(what, tool, line)| Some((what, of(tool)?, line)))
            .collect();
        for (what, full, line) in asked {
            if given {
                self.err(line, format!("{what} asks `{full}`, with a key that a run is given (`per run`), and this is asked for no run in particular: give it a tool set of its own, with a key of the program's"));
                continue;
            }
            self.err(line, format!("{what} asks `{full}`, which acts on a person's own account (`account: per person`), and this is asked for nobody in particular: give it a tool set of its own, with an account of the program's"));
        }
    }

    /// `issuer: discover`: a server says who signs people in to it, as one of
    /// MCP does and any other that has the document for it (RFC 9728). There
    /// is one server, at one address.
    fn says_who(&mut self, e: &Endpoint, line: usize) {
        let name = &e.name;
        let here = e.command.is_some() || e.cli || e.builtin || e.hub;
        if here || e.proto.is_some() || e.a2a.is_some() || e.db {
            self.err(line, format!("`{name}`: `issuer: discover`: only the server of a `tools` block, which speaks MCP, or of an `api` over HTTP says who signs people in to it: name the place here, `issuer: \"https://...\"`"));
        } else if e.url.as_deref().is_some_and(|u| u.contains('{')) || !e.hosts.is_empty() {
            self.err(line, format!("`{name}`: `issuer: discover`: its address comes with each call, and a person signs in for one server: name the place here, `issuer: \"https://...\"`"));
        }
    }

    /// `connect shop with token`: a set that is asked with a key of the run.
    fn connects_with(&mut self, set: &str, with: &Expr, line: usize) {
        if crate::secrets::set(self.f, set).is_some() {
            return;
        }
        let what = match with {
            Expr::Var(n) => n.as_str(),
            _ => "...",
        };
        let said = format!("`connect {set} with {what}`");
        let per_person = crate::accounts::set(self.f, set).is_some();
        let m = match self.f.tools.iter().find(|e| e.name == set) {
            _ if per_person => format!("{said}: the calls of `{set}` act on a person's own account, who signs in themselves: `connect {set} for user \"What it is for.\" timeout 2d`"),
            Some(e) if e.command.is_some() || e.cli || e.builtin => format!("{said}: `{set}` is of this machine, and no service is asked: it is given its keys with `env: [...]`"),
            Some(e) => {
                let how = match (&e.oauth, &e.login) {
                    (Some(_), _) => "`subject: per run` in its `oauth`",
                    (_, Some(_)) => "`password: per run` with its name and password",
                    _ => "`key: per run`",
                };
                format!("{said}: `{set}` is asked with what the program has, not with a key that the run is given: say {how}")
            }
            None => {
                let sets = self.f.tools.iter().map(|e| e.name.as_str());
                let hint = near(set, sets);
                format!("{said}: the program has no `api` or `tools` of that name{hint}")
            }
        };
        self.err(line, m);
    }

    /// `connect calendar for user`: a set whose calls act on people's own
    /// accounts, each signed in by itself.
    fn connects(&mut self, c: &crate::ast::Connect, line: usize) {
        if crate::accounts::set(self.f, &c.set).is_some() {
            return;
        }
        let set = &c.set;
        let m = match self.f.tools.iter().find(|e| &e.name == set) {
            _ if crate::secrets::set(self.f, set).is_some() => format!("`connect {set} for ...`: `{set}` is asked with a key that the run is given (`per run`): `connect {set} with token`, where `token` is a `Secret`"),
            Some(e) if e.oauth.is_some() => format!("`connect {set} for ...`: the calls of `{set}` act on one account, the program's own: say `account: per person` in its `oauth` for each person to sign in on theirs"),
            Some(_) => format!("`connect {set} for ...`: nobody signs in to `{set}`: people do where a set says `oauth {{ issuer: \"https://...\" client: MY_CLIENT_ID account: per person }}`"),
            None if self.f.sign_ins.iter().any(|s| &s.name == set) => {
                let its = |e: &&crate::ast::Endpoint| {
                    e.signed_by.as_ref().is_some_and(|b| &b.name == set)
                };
                let its = self.f.tools.iter().filter(its);
                let its: Vec<String> = its.map(|e| format!("`{}`", e.name)).collect();
                match its.is_empty() {
                    true => format!("`connect {set} for ...`: no `api` or `tools` signs in with `{set}`"),
                    false => format!("`connect {set} for ...`: the token of an MCP server is good at that server alone, and with none that acts on a person's account nobody signs in: say which tools, of {} (each with `account: per person` in the `oauth` they share)", its.join(", ")),
                }
            }
            None => {
                let sets = self.f.tools.iter().map(|e| e.name.as_str());
                let hint = near(set, sets);
                format!("`connect {set} for ...`: the program has no `api` or `tools` of that name{hint}")
            }
        };
        self.err(line, m);
    }

    /// A tool that acts on a person's own account is called after a `connect`
    /// that says whose, in the same block or one around it.
    fn on_account(&mut self, tool: &str, shown: &str, scopes: &Scopes, line: usize) {
        let full = match crate::ast::set_of_every(tool) {
            Some(set) => Some(format!("{set}.")),
            None => self.f.full_tool(tool),
        };
        let Some((set, _)) = full.as_deref().and_then(|f| f.split_once('.')) else {
            return;
        };
        let Some(account) = crate::accounts::of(self.f, set) else {
            return;
        };
        let key = crate::accounts::key(account);
        if scopes.iter().any(|s| s.contains(&key)) {
            return;
        }
        if crate::accounts::set(self.f, set).is_none() {
            self.err(line, format!("{shown}: `{set}` is asked with a key that the run is given (`per run`), and nothing before it in this block, or in one around it, gives it: `connect {set} with token`, where `token` is a `Secret` the workflow is given"));
            return;
        }
        self.err(line, format!("{shown}: `{set}` acts on a person's own account, and nothing before it in this block, or in one around it, says whose: `connect {set} for user \"What it is for.\" timeout 2d`"));
    }

    fn undo(&mut self, u: &'a Undo, scopes: &mut Scopes, inh: &Inherited<'a>) {
        if let Some(what) = self.given_up {
            self.err(
                u.line,
                format!("`undo` inside {what}: it is played again at each look, and has no end at which it fails. Put the steps in a workflow of their own, with the `undo`, and `run` it here"),
            );
        }
        if self.undoing {
            self.err(
                u.line,
                "an `undo` inside an `undo`: what puts a thing right is not put right in its turn"
                    .into(),
            );
        }
        if u.steps.is_empty() && u.back.is_empty() {
            self.err(
                u.line,
                "`undo` says what puts right what was done: `undo { call cancel(id: booking.id) }`"
                    .into(),
            );
        }
        fn waits<'s>(steps: &'s [Step], out: &mut Vec<(&'s Step, &'static str)>) {
            for s in steps {
                match s {
                    Step::Ask(_) => out.push((s, "`ask` waits for a person")),
                    Step::Task(t) if t.people().is_some() => {
                        out.push((s, "a talk that a person takes part in waits for them"))
                    }
                    Step::WaitSignal(_) => out.push((s, "`wait for signal` waits for somebody")),
                    Step::WaitHeld(_) => {
                        out.push((s, "`wait until ... timeout` waits for something to happen"))
                    }
                    Step::Follow(_) => out.push((s, "`follow` waits for something to happen")),
                    Step::Watch(_) => out.push((s, "`watch` waits for something to happen")),
                    // A workflow nested here waits as one that is run does.
                    Step::Workflow(_) => {}
                    s => s.blocks().into_iter().for_each(|b| waits(b, out)),
                }
            }
        }
        let mut found = vec![];
        waits(&u.steps, &mut found);
        for (s, why) in found {
            self.err(
                s.line(),
                format!("{why}, and an `undo` is played as the run ends, even one told to stop at once: tell them with `say` or a `call`, and go on"),
            );
        }
        let was = std::mem::replace(&mut self.undoing, true);
        self.leave.push(Some(
            "an `undo`: its steps are played after the loop, once the workflow has failed",
        ));
        scopes.push(HashSet::new());
        self.steps(&u.steps, scopes, inh, false);
        scopes.pop();
        self.leave.pop();
        self.undoing = was;
    }

    /// `parallel news { ... } and report after news if long { ... }`.
    /// `stop news, size`: each is another branch of a `parallel` around it.
    fn stops(&mut self, x: &StopStep) {
        for (name, to) in &x.names {
            let why = match to {
                StopAt::Branch { .. } | StopAt::Deep { .. } => continue,
                StopAt::Own => "this step is in that branch itself, which ends with its last step: another branch may stop it".to_string(),
                StopAt::Unknown => self.not_reached(name, x.line),
            };
            self.err(x.line, format!("`stop {name}`: {why}"));
        }
    }

    /// Why no `stop` on this line reaches what it names.
    fn not_reached(&self, name: &str, line: usize) -> String {
        let all = self.f.workflows.iter().filter(|w| w.line <= line);
        let wf = all.max_by_key(|w| w.line);
        let mut of: Vec<&str> = vec![];
        fn names<'s>(steps: &'s [Step], of: &mut Vec<&'s str>) {
            for s in steps {
                if let Step::Branches(b) = s {
                    of.extend(b.list.iter().filter_map(|b| b.name.as_deref()));
                }
                of.extend(s.stops_as());
                s.blocks().into_iter().for_each(|b| names(b, of));
            }
        }
        if let Some(w) = wf {
            names(&w.body.steps, &mut of);
        }
        // What a task gives has a name too, and is not what the task is called.
        let task = wf.and_then(|w| {
            let mut tasks = vec![];
            fn within<'s>(steps: &'s [Step], out: &mut Vec<&'s Task>) {
                for s in steps {
                    if let Step::Task(t) = s {
                        out.push(t);
                    }
                    s.blocks().into_iter().for_each(|b| within(b, out));
                }
            }
            within(&w.body.steps, &mut tasks);
            tasks.into_iter().find(|t| t.out_name == name)
        });
        if of.contains(&name) {
            return "it does not go on beside this step: what comes before it in the same line of work has ended, and what comes after it is left out with an `if`. A `stop` ends what goes on in another branch of a `parallel` around it, in another way of a `race`, or in the other items of a `for ... parallel`".into();
        }
        if let Some(t) = task {
            return format!("that is what the task `{}` gives, and a task is stopped by its own name: `stop {}`", t.name, t.name);
        }
        let hint = near(name, of.into_iter());
        format!("nothing that goes on beside this step has that name: no branch of a `parallel` around it, and no step in another branch, in another way of a `race` or in the other items of a loop{hint}. A branch is given its name where it begins, `parallel news {{ ... }} and watch {{ ... stop news }}`; a task has its own, and another step that of what it gives: `call store(id: id) -> kept` is ended by `stop kept`")
    }

    fn branches(&mut self, b: &'a Branches, scopes: &mut Scopes, inh: &Inherited<'a>) {
        if let ([one], false) = (b.list.as_slice(), b.lone) {
            if !one.stopped {
                let name = one.head(&b.list);
                self.err(
                    b.line,
                    format!("this `parallel` has one branch, and nothing goes on beside it: `parallel {name} {{ ... }} and {{ ... }}`. Steps are given a name of their own like this only for a `stop {name}` in another line of work to end them, and there is none"),
                );
            }
        }
        self.leave.push(Some(if b.lone { "a step that a `stop` elsewhere may end: leave the loop after it, by what it gave" } else { "a branch of a `parallel`, whose others are played beside it: `stop news` ends the branch `news`, and the loop around them goes on or is left after the branches, by what they gave" }));
        let here = scopes.last().cloned().unwrap_or_default();
        let mut made: Vec<Vec<String>> = vec![];
        for one in &b.list {
            for s in &one.steps {
                if let Step::Yield(_, at) = s {
                    self.err(*at, "a branch of a `parallel` hands nothing out: what it makes is read after the block, by its name".into());
                }
            }
            self.held_out(&one.steps);
            // What it is after has ended: what that made is there to read.
            let mut alone = scopes.clone();
            let read = one.sees.iter().flat_map(|(j, _)| made[*j].iter().cloned());
            let read: Vec<String> = read.collect();
            alone.last_mut().unwrap().extend(read.iter().cloned());
            if let After::Items {
                name: Some(name), ..
            } = &one.after
            {
                self.bind(&mut alone, name, one.line);
            }
            match &one.after {
                After::Items { n, when: true, .. } => self.names(n, &alone, &mut vec![], one.line),
                After::Some { n, .. } | After::Items { n, .. } => {
                    self.names(n, scopes, &mut vec![], one.line)
                }
                _ => {}
            }
            if let Some((c, _)) = &one.cond {
                self.names(c, &alone, &mut vec![], one.line);
            }
            let given = alone.last().unwrap().clone();
            self.steps(&one.steps, &mut alone, inh, true);
            let mut own: Vec<String> = alone.last().unwrap().difference(&given).cloned().collect();
            own.sort();
            made.push(own);
        }
        self.leave.pop();
        let mut all: Vec<String> = made.into_iter().flatten().collect();
        all.sort();
        for name in all {
            if here.contains(&name) {
                continue;
            }
            if crate::accounts::is_key(&name) {
                continue;
            }
            if !scopes.last_mut().unwrap().insert(name.clone()) {
                self.err(
                    b.line,
                    format!("two branches of this `parallel` produce `{name}`"),
                );
            }
        }
    }

    /// `for c in claims and each signal claim where c.case == id`.
    fn more_items(&mut self, f: &'a For, m: &'a More, scopes: &Scopes) {
        if self.f.signal(&m.signal).is_none() {
            let hint = near(&m.signal, self.f.signals.iter().map(|s| s.name.as_str()));
            self.err(
                m.line,
                format!(
                    "`and each signal {}`: no signal of that name{hint}",
                    m.signal
                ),
            );
        }
        if f.parallel.is_none() {
            self.err(f.line, format!("items that come while others are under way are played beside them: `for {} in ... and each signal {} parallel 5 {{ ... }}`", f.var, m.signal));
        }
        if f.first.is_some() || !f.trip.is_empty() {
            self.err(f.line, "a loop that takes more items as they come ends when none is under way: `first` and `trip`, which stop it before, are not for it. Leave the workflow with a `return`, or count with `once`".into());
        }
        if let Some(c) = &m.cond {
            let mut inner = scopes.clone();
            inner.push(HashSet::from([f.var.clone()]));
            let before = self.errs.len();
            self.names(c, &inner, &mut vec![], m.line);
            let these = before..self.errs.len();
            self.the_signal_is(these, &f.var, "as an item of the loop is");
        }
        if let Some(MoreUntil::Holds(c, _)) = &m.until {
            self.names(c, scopes, &mut vec![], m.line);
        }
    }

    /// What may stand in a `together`: steps that keep something, or say it.
    /// `inner`: under a `for` or an `if` of the block itself.
    fn whole(
        &mut self,
        steps: &[Step],
        inner: (bool, bool),
        wrote: &mut Vec<(Option<String>, String)>,
    ) {
        for s in steps {
            let (looped, named) = inner;
            let why = match s {
                Step::Let(..) | Step::Made(_) | Step::Emit(_) | Step::Noted(_) => continue,
                Step::Break(_) | Step::Continue(_) if looped => continue,
                Step::Yield(..) if named => continue,
                Step::If(i) => {
                    let inner = (looped, named || i.bind.is_some());
                    self.whole(&i.then, inner, wrote);
                    self.whole(&i.els, inner, wrote);
                    continue;
                }
                Step::Seq(l) => {
                    self.whole(l, inner, wrote);
                    continue;
                }
                Step::For(f) => {
                    let plain = f.parallel.is_none() && !f.apart() && !f.coming && f.more.is_none() && f.first.is_none();
                    if !plain {
                        self.err(f.line, format!("`{}` in a `together`: one item after the other, with no `parallel`, `isolated` or `first`: all of it is kept at once", f.called()));
                    }
                    self.whole(&f.steps, (true, f.bind.is_some()), wrote);
                    continue;
                }
                Step::Hold(h) if h.whole => "one `together` is enough: what stands in it is all kept at once".to_string(),
                Step::Keep(k) => match &k.op {
                    KeepOp::Put { .. } | KeepOp::Close { .. } | KeepOp::Mark { .. } | KeepOp::Refuse { .. } | KeepOp::Hand { .. } => continue,
                    KeepOp::Note { set: Some(set), .. } if self.f.per_run(set) => format!("`{}`: the notes of the case are seen by this run alone: write it after the block", k.label()),
                    KeepOp::Note { set, name, .. } => {
                        wrote.push((set.clone(), name.clone()));
                        continue;
                    }
                    KeepOp::Take { queue, .. } => format!("`{queue}.ready`: take the items first, `for x in {queue}.ready {{ ... together {{ close {queue} x done  ... }} }}`: they are this run's until it closes them"),
                    KeepOp::Look { queue, .. } => format!("`{queue}.status(...)`: read it before the block"),
                    KeepOp::Count { queue, .. } => format!("`{queue}.figures()`: read it before the block"),
                    KeepOp::Recall { .. } => format!("`{}`: read it before the block", k.label()),
                    _ => format!("`{}` is not kept with what the block keeps: write it before or after", k.label()),
                },
                other => format!("`{}`: write it before the block, or after", other.label()),
            };
            self.err(s.line(), format!("{why}. In a `together` stand the steps that are kept or said as one: `add`, `defer`, `close`, `mark`, `hand`, `refuse`, `note` and `emit`, and `let`, `if` and `for` around them"));
        }
    }

    /// A step of the block that reads what the block writes: it would read
    /// what was there before.
    fn whole_reads(&mut self, steps: &[Step], wrote: &[(Option<String>, String)]) {
        for s in steps {
            let mut own = s.clone();
            for e in own.exprs_mut() {
                for (set, name) in wrote {
                    let read = match set {
                        Some(set) => crate::when::reads_note(e, set, name),
                        None => crate::when::reads_name(e, name),
                    };
                    if read {
                        let of = set.iter().map(|s| format!("{s}.")).collect::<String>();
                        self.err(s.line(), format!("`{}` reads `{of}{name}`, which this `together` writes: nothing is written before all of it is. Work out what it is to be with a `let` first", s.label()));
                    }
                }
            }
            for b in s.blocks() {
                self.whole_reads(b, wrote);
            }
        }
    }

    fn hold(&mut self, h: &'a Hold, scopes: &mut Scopes, inh: &Inherited<'a>) {
        if h.whole {
            let mut wrote = vec![];
            self.whole(&h.steps, (false, false), &mut wrote);
            self.whole_reads(&h.steps, &wrote);
        }
        let within = h.within.as_ref().and_then(|w| w.how.value());
        for a in h.on.iter().flat_map(|o| &o.args).chain(within) {
            self.names(a, scopes, &mut vec![], h.line);
        }
        for (i, b) in std::iter::once(&h.steps).chain(&h.els).enumerate() {
            // Without an `else` its steps are always played, or the workflow
            // fails: what they make stays. With one, either side may be.
            let who = h.who.as_ref().filter(|_| i == 0);
            if h.els.is_none() {
                who.into_iter().for_each(|w| self.bind(scopes, w, h.line));
                self.steps(b, scopes, inh, true);
            } else {
                scopes.push(HashSet::new());
                who.into_iter().for_each(|w| self.bind(scopes, w, h.line));
                self.steps(b, scopes, inh, true);
                scopes.pop();
            }
        }
        if let Some(b) = &h.bind {
            if !std::iter::once(&h.steps)
                .chain(&h.els)
                .all(|s| yields(s, true))
            {
                let both = if h.els.is_some() {
                    ", and one in its `else`"
                } else {
                    ""
                };
                self.err(
                    h.line,
                    format!("`{b} = hold ...` needs a `yield` among its steps{both}"),
                );
            }
            self.bind(scopes, b, h.line);
        }
    }

    /// Whether a workflow may be left where the step looked at stands, with a
    /// `return` or a `begin again`.
    fn left_here(&mut self, word: &str, line: usize) {
        // A `return` ends the workflow wherever it stands: a loop goes no
        // further, and what is played beside it is told to stop.
        let own = word == "return";
        // A stage is played alone: a run begins again from one as it does
        // from the steps around the `stages`.
        let mut around = self.leave.len();
        for (_, at) in self.stands_in.iter().rev() {
            if *at == around {
                around -= 1;
            }
        }
        match self.leave[..around].last() {
            None => {}
            _ if self.undoing => self.err(line, format!("`{word}` inside an `undo`: its steps are played once the workflow has failed or was stopped, and it has nothing to {word} any more")),
            _ if own && self.looking > 0 => self.err(line, "`return` inside a `follow` or a `watch`: it ends on its `until`, and what it last saw is read after it".into()),
            _ if own => {}
            Some(None) => self.err(line, format!("`{word}` inside a loop: `yield` the value and `break`, then begin again after the loop, with what it gave")),
            Some(Some(_)) => self.err(line, format!("`{word}` inside a block that others are played beside: `yield` the value, and begin again after the block")),
        }
    }

    fn steps(
        &mut self,
        steps: &'a [Step],
        scopes: &mut Scopes,
        inh: &Inherited<'a>,
        in_block: bool,
    ) {
        // Every step written is a step played: nothing may sit after the end.
        let last = steps.iter().position(|s| {
            matches!(s, Step::Return(..) | Step::Go(_)) || matches!(s, Step::Run(r) if r.again)
        });
        if let Some(i) = last.filter(|i| i + 1 < steps.len()) {
            let what = match &steps[i] {
                Step::Run(_) => "`begin again` ends the run",
                Step::Go(_) => "`go to` ends the stage",
                _ => "`return` ends the workflow",
            };
            self.err(
                steps[i].line(),
                format!("{what}: the steps after it would never be played"),
            );
        }
        if let Some(i) = steps.iter().position(|s| {
            matches!(
                s,
                Step::If(_)
                    | Step::Hold(_)
                    | Step::Seq(_)
                    | Step::Race(_)
                    | Step::Stages(_)
                    | Step::Branches(_)
            ) && crate::ast::ends(std::slice::from_ref(s))
        }) {
            // (What the later arms of a `match` hand on is no step of the
            // program: there is none to hand on where they all end.)
            let written =
                |s: &&Step| !matches!(s, Step::Yield(Expr::Var(n), _) if n.contains("\u{b7}else"));
            if let Some(next) = steps.get(i + 1).filter(written) {
                let what = match &steps[i] {
                    Step::Hold(h) if h.whole => "the `together` ahead of it",
                    Step::Hold(_) => "the `hold` ahead of it",
                    Step::Seq(_) => "each arm of the `match` ahead of it",
                    Step::Race(_) => "each way of the `race` ahead of it",
                    Step::Stages(_) => "each of the `stages` ahead of it",
                    Step::Branches(_) => "a branch of the `parallel` ahead of it",
                    _ => "each side of the `if` ahead of it",
                };
                let goes = !crate::ast::goes(std::slice::from_ref(&steps[i])).is_empty();
                let how = if matches!(&steps[i], Step::Stages(_)) {
                    "goes on at another, returns, or fails"
                } else if goes {
                    "returns, fails or goes on elsewhere"
                } else {
                    "returns, or fails"
                };
                self.err(
                    next.line(),
                    format!("{what} {how}: this step, and what follows it, would never be played"),
                );
            }
        }
        if let Some(i) = steps
            .iter()
            .position(|s| matches!(s, Step::Break(_) | Step::Continue(_)))
        {
            // (Outside a loop it is refused for that alone.)
            let in_loop = matches!(self.leave.last(), Some(None));
            if let (Step::Break(line) | Step::Continue(line), true) =
                (&steps[i], in_loop && i + 1 < steps.len())
            {
                let word = if matches!(steps[i], Step::Break(_)) {
                    "break"
                } else {
                    "continue"
                };
                self.err(
                    *line,
                    format!("`{word}` ends the item here: the steps after it in this block would never be played"),
                );
            }
        }
        for (i, s) in steps.iter().enumerate() {
            if let Step::For(f) = s {
                self.as_it_comes(f, i.checked_sub(1).map(|i| &steps[i]));
            }
            match s {
                Step::Task(t) => self.task(t, scopes, inh),
                Step::Workflow(w) => {
                    // What it is given is read where it stands, and is its
                    // own from there on.
                    let mut own = HashSet::new();
                    for p in &w.params {
                        self.ty(&p.ty, w.line);
                        self.not_a_global(&p.name, w.line);
                        if self.handed.contains(&p.name) {
                            self.err(
                                w.line,
                                format!("`{}` is the agent this workflow is handed: give this input of `{}` another name", p.name, w.name),
                            );
                        }
                        if p.ty == Type::Agent && self.f.agent(&p.name).is_some() {
                            self.err(
                                w.line,
                                format!(
                                    "`{}`, an input of `{}`, is also the name of an agent: give the input another name",
                                    p.name, w.name
                                ),
                            );
                        }
                        if let Some(d) = &p.default {
                            self.names(d, scopes, &mut vec![], w.line);
                        }
                        if !own.insert(p.name.clone()) {
                            self.err(
                                w.line,
                                format!("workflow `{}` has two inputs named `{}`", w.name, p.name),
                            );
                        }
                    }
                    scopes.push(own);
                    // Read where it stands, so it may read all that is
                    // there, and not its inputs alone.
                    for r in &w.body.requires {
                        self.names(&r.on, scopes, &mut vec![], r.line);
                        self.names(&r.says, scopes, &mut vec![], r.line);
                    }
                    let cost = w.body.budget.as_ref().and_then(|b| b.worked_out());
                    if let Some((e, c)) = cost {
                        self.names(e, scopes, &mut vec![], c.line);
                    }
                    self.workflow(w, scopes, inh.clone());
                    scopes.pop();
                    if let Some(n) = &w.out_name {
                        self.bind(scopes, n, w.line);
                    }
                }
                Step::Run(r) => {
                    let ends = (!r.background)
                        .then(|| self.f.workflow(&r.target))
                        .flatten()
                        .and_then(|t| crate::ast::begins_again(&t.body.steps));
                    if r.again {
                        self.left_here("begin again", r.line);
                    } else if let Some(at) = ends {
                        self.err(
                            r.line,
                            format!("`run {}`: it ends with `begin again` (line {at}), which ends a whole run, and what is run here is a step of this one: `spawn {}(...) -> id` begins it as a run of its own", r.target, r.target),
                        );
                    }
                    match self.f.workflow(&r.target) {
                        None => {
                            let hint =
                                near(&r.target, self.f.workflows.iter().map(|w| w.name.as_str()));
                            self.err(
                                r.line,
                                format!("`run {}`: no such workflow{hint}", r.target),
                            )
                        }
                        Some(target) => {
                            // A task of its own works with the agent and the
                            // failure policy of the workflow that runs it.
                            if let (true, Some(Step::Task(t))) =
                                (target.from_task, target.body.steps.first())
                            {
                                // A run of its own (`spawn`) has no caller to
                                // take them from.
                                if r.background {
                                    if let Some(why) = target.not_startable() {
                                        self.err(r.line, format!("`spawn {}`: {why}", r.target));
                                    }
                                }
                                if t.by.is_none() && !inh.has_agent {
                                    self.err(
                                        r.line,
                                        format!(
                                            "`run {}`: the task has no agent: add `by: name` to it, or `agent: name` here",
                                            r.target
                                        ),
                                    );
                                }
                                // Its agent is the one it names, or this
                                // workflow's: what that agent does on a
                                // failure is the task's, unless it says.
                                let performer =
                                    t.by.as_ref().map(|b| b.name.as_str()).or(inh.agent);
                                let theirs = performer.and_then(|n| self.f.agent_policy(n));
                                if let (None, Some(acts)) = (&t.on_fail, theirs) {
                                    self.escalations(acts, inh, r.line);
                                }
                                if let Some(acts) = &t.on_fail {
                                    self.escalations(acts, inh, r.line);
                                }
                                // Named with nothing, an agent that takes
                                // inputs is the one this workflow names.
                                if let Some(b) = t.by.as_ref().filter(|b| b.args.is_empty()) {
                                    self.agent_ready(
                                        &b.name,
                                        inh,
                                        r.line,
                                        &format!(
                                            "`run {}`, whose task is `by: {}`",
                                            r.target, b.name
                                        ),
                                    );
                                }
                                // With no `on fail` on the task, its agent or
                                // this workflow, the engine's own holds, as for
                                // a task written in the workflow (§11); an
                                // agent held as a value is looked at once the
                                // whole program is read.
                            }
                            let required =
                                target.params.iter().filter(|p| p.default.is_none()).count();
                            if r.args.len() < required || r.args.len() > target.params.len() {
                                self.err(
                                    r.line,
                                    format!(
                                        "`run {}` takes {} argument(s), got {}",
                                        r.target,
                                        target.params.len(),
                                        r.args.len()
                                    ),
                                );
                            }
                        }
                    }
                    // Whoever may start this workflow reaches the one it runs:
                    // the callee's own limit on who may run it still holds.
                    if let Some(limit) = self
                        .f
                        .workflow(&r.target)
                        .and_then(|t| t.body.access.as_ref())
                        .filter(|a| !a.run.is_empty())
                    {
                        let mine = inh.access.map(|a| a.run.as_slice()).unwrap_or(&[]);
                        let outside = mine.iter().find(|role| !limit.run.contains(role));
                        if mine.is_empty() || outside.is_some() {
                            self.err(
                                r.line,
                                format!(
                                    "`run {}`: only {} may run it, but `{}`, which runs it for them, can be started by {}. Its own `access {{ run: [{}] }}` says who may",
                                    r.target,
                                    limit.run.join(", "),
                                    inh.of,
                                    outside.map(String::as_str).unwrap_or("anyone"),
                                    limit.run.join(", ")
                                ),
                            );
                        }
                    }
                    for e in crate::ast::named_in(&r.whom).filter_map(|(_, p)| p.who.as_ref()) {
                        self.names(e, scopes, &mut vec![], r.line);
                    }
                    for (i, a) in r.args.iter().enumerate() {
                        // What goes to an `Agent` input names an agent.
                        match r.agents.get(i).and_then(|x| x.as_ref()) {
                            Some(agent) => self.agent_use(agent, scopes, inh),
                            None => self.names(a, scopes, &mut vec![], r.line),
                        }
                    }
                    self.bind(scopes, &r.out_name, r.line);
                }
                Step::Ask(a) => {
                    for (role, _) in a.asked() {
                        self.role(role, a.line);
                    }
                    if let Some((b, _)) = &a.backup {
                        self.role(b, a.line);
                        if a.asked().any(|(r, _)| r == b) {
                            self.err(a.line, format!("`ask {} ... else {b}`: the backup is another role than the one asked first", a.roles()));
                        }
                    }
                    for m in &a.moves {
                        self.role(&m.role, a.line);
                    }
                    for e in a.press.exprs() {
                        self.names(e, scopes, &mut vec![], a.line);
                    }
                    self.ty(&a.out_type, a.line);
                    for e in a
                        .named()
                        .filter_map(|(_, p)| p.who.as_ref())
                        .chain(a.seen())
                    {
                        self.names(e, scopes, &mut vec![], a.line);
                    }
                    if !a.ensures.is_empty() {
                        // The answer has its name there, and nowhere before.
                        let mut inner = scopes.clone();
                        inner.push(HashSet::from([a.out_name.clone()]));
                        for (en, line) in &a.ensures {
                            if a.out_type == Type::Approval {
                                self.err(*line, "an `Approval` is a yes or a no: an `ensure` has nothing to hold it to".into());
                            }
                            if !matches!(en, Ensure::Expr(..)) {
                                self.err(*line, "what an answer must be is worked out, `ensure n <= 90 else \"at most 90\"`: no model judges what a person says there".into());
                                continue;
                            }
                            self.ensure(en, &inner, *line);
                        }
                    }
                    if let Some((after, acts)) = &a.timeout {
                        if crate::expr::duration_ms(after).is_none() {
                            self.err(
                                a.line,
                                format!(
                                    "`timeout {after}`: a duration is a number and s, m, h or d"
                                ),
                            );
                        }
                        // Time running out may tell people, or end the run.
                        let told: Vec<Action> = acts
                            .iter()
                            .filter(|x| !matches!(x, Action::Abort | Action::Skip))
                            .cloned()
                            .collect();
                        if let Some(at) = acts.iter().position(|x| matches!(x, Action::Skip)) {
                            let ty = crate::expr::type_name(&a.out_type);
                            if a.out_type == Type::Approval {
                                self.err(a.line, format!("`{}` is an approval, and a run does not go on as if it were given: `timeout {after} then abort`, or ask for `Bool?`, where no answer is `none`", a.out_name));
                            } else if !matches!(a.out_type, Type::Optional(_)) {
                                self.err(a.line, format!("`timeout {after} then skip` goes on without an answer, and `{}` is `none` then: make its type `{ty}?`", a.out_name));
                            }
                            if at + 1 < acts.len() {
                                self.err(a.line, "`skip` stands last: whom to tell is said before it, `timeout 2d then notify owner \"...\" skip`".into());
                            }
                        }
                        for x in &told {
                            if !matches!(x, Action::Log(_) | Action::Notify(..) | Action::Call(_)) {
                                self.err(a.line, "when nobody answers in time a question tells people, ends the run or goes on without: `timeout 2h then notify owner \"...\"`, `then abort`, `then skip`".into());
                            }
                        }
                        let says = |x: &&Action| {
                            matches!(x, Action::Log(_) | Action::Notify(..) | Action::Call(_))
                        };
                        let told: Vec<Action> = told.iter().filter(says).cloned().collect();
                        self.observers(&told, "timeout");
                        self.words(
                            &told,
                            scopes,
                            a.line,
                            "what a `timeout` tells people reads what the step can read",
                            &[],
                        );
                        if acts.is_empty() {
                            self.err(a.line, "`timeout` needs what to do then: `then notify ...`, `then abort` or `then skip`".into());
                        }
                    }
                    if !self.f.tests.is_empty() {
                        let here = (scopes.clone(), self.loops.clone());
                        self.stands.entry(&a.out_name).or_default().push(here);
                    }
                    self.bind(scopes, &a.out_name, a.line);
                }
                Step::Noted(_) => {}
                Step::Seq(list) => {
                    // `name = match ...`: the name is at the `match`, and not
                    // at the first arm of the chain it is read as.
                    let was = self.named_at.take();
                    if let Some(Step::Let(_, _, line, _)) = list.first() {
                        self.named_at = Some(*line);
                    }
                    self.steps(list, scopes, inh, true);
                    self.named_at = was;
                }
                Step::Hold(h) => self.hold(h, scopes, inh),
                Step::Undo(u) => self.undo(u, scopes, inh),
                Step::Made(u) => {
                    for e in &u.args {
                        self.names(e, scopes, &mut vec![], u.line);
                    }
                    self.bind(scopes, &u.name, u.line)
                }
                Step::Let(name, e, line, ty) => {
                    if let Some(t) = ty {
                        self.ty(t, *line);
                    }
                    self.names(e, scopes, &mut vec![], *line);
                    if let Some(set) = crate::accounts::set_of_key(name) {
                        self.connects_with(set, e, *line);
                        let its = crate::accounts::of(self.f, set).unwrap_or(set);
                        let here = scopes.last_mut().unwrap();
                        here.insert(crate::accounts::key(its));
                        continue;
                    }
                    self.bind(scopes, name, *line);
                }
                Step::Say(say) => {
                    if let Some(role) = &say.to {
                        self.role(role, say.line);
                    }
                    self.parts(&say.text, scopes, say.line)
                }
                Step::Wait(w) => {
                    if let Some(e) = w.how.value() {
                        self.names(e, scopes, &mut vec![], w.line);
                    }
                }
                Step::WaitHeld(w) => {
                    if let Some(e) = w.long.value() {
                        self.names(e, scopes, &mut vec![], w.line);
                    }
                    for key in w.looks.iter().filter_map(|l| l.key.as_ref()) {
                        self.names(key, scopes, &mut vec![], w.line);
                    }
                    if let Some(c) = &w.connect {
                        self.connects(c, w.line);
                        if let Some(why) = &c.why {
                            self.parts(why, scopes, w.line);
                        }
                        // From here on in this block, and connecting again,
                        // for somebody else, is what a loop does.
                        let here = scopes.last_mut().unwrap();
                        let its = crate::accounts::of(self.f, &c.set).unwrap_or(&c.set);
                        here.insert(crate::accounts::key(its));
                        if let Some(b) = &w.out_name {
                            self.bind(scopes, b, w.line);
                        }
                        continue;
                    }
                    for l in w
                        .looks
                        .iter()
                        .filter(|l| self.f.workflow(&l.queue).is_some())
                    {
                        let what = format!("status {}", l.queue);
                        self.reaches((w.line, &what), Reach::See, &l.queue, inh);
                    }
                    let mut inner = w.looks.iter().map(|l| l.bind.clone()).collect();
                    self.names(&w.cond, scopes, &mut inner, w.line);
                    let mut reads = vec![];
                    crate::expr::reads(&w.cond, &mut vec![], &mut reads);
                    let kept = reads.iter().any(|n| crate::until::changes(self.f, n));
                    if !kept && w.looks.is_empty() {
                        // `wait until today >= f.day`: a day is waited for.
                        let clock = reads
                            .iter()
                            .any(|n| matches!(n.split('.').next(), Some("today" | "clock")));
                        self.err(
                            w.line,
                            if clock { format!(
                                "`wait until {}`: a day or a moment is waited for by naming it, with no `timeout`: `wait until f.day`, `wait until f.day.add_days(-2)`",
                                w.cond_src
                            ) } else { format!(
                                "`wait until {}`: nothing it reads changes while the run waits. What does: the team's figures (`margin`), a note (`desk.free`), a queue (`fixes.status(id).state`), a record of a memory (`plans(id)?.state == \"ready\"`), another run (`archive.status(id).alive`). What a branch beside it makes is told with a note (`note desk.sum += x`). `follow get_loan(id: id) -> loan: Loan every 10m for 2d until loan.margin < 85` looks again at what a service says, and `wait for signal ...` hears what is told",
                                w.cond_src
                            ) },
                        );
                    }
                    if let Some(b) = &w.out_name {
                        self.bind(scopes, b, w.line);
                    }
                }
                Step::WaitSignal(w) => {
                    for (signal, _) in w.each().filter(|(s, _)| self.f.signal(s).is_none()) {
                        let hint = near(signal, self.f.signals.iter().map(|s| s.name.as_str()));
                        self.err(
                            w.line,
                            format!("`wait for signal {signal}`: no signal of that name{hint}"),
                        );
                    }
                    let mut seen = HashSet::new();
                    for (signal, _) in w.each().filter(|(s, _)| !seen.insert(*s)) {
                        self.err(w.line, format!(
                            "`wait for signal {}`: `{signal}` is there twice, and it waits for one of each. For several of one signal: `all = listen timeout 3d {{ on {signal} -> x {{ yield x }}  until all.len == 2 }}`",
                            w.signals()));
                    }
                    if let Some(e) = w.long.value() {
                        self.names(e, scopes, &mut vec![], w.line);
                    }
                    if let Some(c) = &w.cond {
                        // The condition reads the signal under the name the
                        // step gives its result, and what the run has.
                        let mut inner = scopes.clone();
                        inner.push(w.each().flat_map(|(_, n)| with_it(n)).collect());
                        let before = self.errs.len();
                        self.names(c, &inner, &mut vec![], w.line);
                        // Called by the signal's own name, not by the one it
                        // is given.
                        let own = |e: &String| {
                            let of = w
                                .each()
                                .find(|(s, _)| e.contains(&format!("`{s}` is read")));
                            of.map_or(&*w.out_name, |(_, n)| n).to_string()
                        };
                        for i in before..self.errs.len() {
                            let name = own(&self.errs[i]);
                            // One that has no name of the program's own.
                            if name.starts_with('\u{b7}') {
                                let of = w.each().map(|(s, _)| s).next().unwrap_or_default();
                                self.errs[i].push_str(&format!(". The value a signal brings has the name given to it after `->`: `signal {of} where s == id -> s`"));
                                continue;
                            }
                            self.the_signal_is(i..i + 1, &name, "the name after `->`");
                        }
                        if before == self.errs.len() {
                            self.reads_each(w, c);
                        }
                    }
                    for (_, name) in w.each() {
                        self.bind(scopes, name, w.line);
                        if let Some(here) = scopes.last_mut() {
                            here.insert(crate::attributes::key(name));
                        }
                    }
                }
                Step::Follow(f) => {
                    self.leave.push(Some("a `follow`: it ends on its `until`; `break` and `continue` belong to a `for` or a `repeat`"));
                    let given_up = self.given_up.replace("a `follow`");
                    self.looking += 1;
                    self.steps(&f.look, scopes, inh, true);
                    self.names(&f.until, scopes, &mut vec![], f.line);
                    if let Some(w) = &f.wake {
                        if self.f.signal(&w.signal).is_none() {
                            let hint =
                                near(&w.signal, self.f.signals.iter().map(|s| s.name.as_str()));
                            self.err(
                                f.line,
                                format!("`wake on {}`: no signal of that name{hint}", w.signal),
                            );
                        }
                        if let Some(c) = &w.cond {
                            let mut inner = scopes.clone();
                            inner.push(with_it(&w.bind));
                            let before = self.errs.len();
                            self.names(c, &inner, &mut vec![], f.line);
                            let these = before..self.errs.len();
                            self.the_signal_is(these, &w.bind, "the name after `as`");
                        }
                    }
                    scopes.push(HashSet::new());
                    self.steps(&f.steps, scopes, inh, true);
                    scopes.pop();
                    self.looking -= 1;
                    self.given_up = given_up;
                    self.leave.pop();
                }
                Step::Watch(w) => {
                    self.leave.push(Some(
                        "a `watch`: `break` and `continue` belong to a `for` or a `repeat`",
                    ));
                    let given_up = self.given_up.replace("a `watch`");
                    self.looking += 1;
                    self.steps(&w.look, scopes, inh, true);
                    self.looking -= 1;
                    self.given_up = given_up;
                    self.leave.pop();
                    if self.f.signal(&w.signal).is_none() {
                        let hint = near(&w.signal, self.f.signals.iter().map(|s| s.name.as_str()));
                        self.err(
                            w.line,
                            format!("`emit {}`: no signal of that name{hint}", w.signal),
                        );
                    }
                    let mut inner = scopes.clone();
                    inner.push(HashSet::from([w.item.clone()]));
                    self.names(&w.key, &inner, &mut vec![], w.line);
                    self.names(&w.value, &inner, &mut vec![], w.line);
                    self.bind(scopes, "sent", w.line);
                }
                Step::Fail(x) => match &x.why {
                    crate::ast::Why::Words(words, _, named) => {
                        self.parts(words, scopes, x.line);
                        for said in named.all() {
                            self.parts(said, scopes, x.line);
                        }
                    }
                    crate::ast::Why::Failure(e) => self.names(e, scopes, &mut vec![], x.line),
                },
                Step::Call(c) => {
                    if crate::made::NAMES.contains(&c.tool.as_str())
                        && self
                            .f
                            .full_tool(&c.tool)
                            .is_some_and(|f| crate::made::is(&f))
                    {
                        self.err(
                            c.line,
                            format!("`call {}`: an agent makes tasks and workflows, in a task offered `{}`; a program writes its own", c.tool, c.tool),
                        );
                    }
                    if let Some(w) = self.f.offered_workflow(&c.tool) {
                        self.err(
                            c.line,
                            format!("`call {}`: `{}` is a workflow, offered to agents as a tool; the program starts it with `run {}(...)`", c.tool, w.name, w.name),
                        );
                    }
                    // A `call` step needs its answer: a call the policy lets
                    // go unanswered (`timeout ... skip`) is for agents.
                    if let Some(full) = self.f.full_tool(&c.tool) {
                        if crate::policy_scope::needs(self.f, None, &full)
                            .iter()
                            .any(|n| n.skip.is_some())
                            || crate::policy_scope::rule_skips(self.f, &full)
                        {
                            self.err(
                                c.line,
                                format!(
                                    "`call {}`: the policy lets an unanswered approval of `{full}` skip the call (`timeout ... skip`), and a `call` step needs what the tool answers: write `timeout ...` without `skip` (unanswered is a no), or let an agent make the call",
                                    c.tool
                                ),
                            );
                        }
                    }
                    // Nor one the policy may queue: its answer would come
                    // to another run, later, or never.
                    if let Some(full) = self.f.full_tool(&c.tool) {
                        let queued = crate::policy_scope::needs(self.f, None, &full)
                            .iter()
                            .any(|n| n.queued)
                            || self.f.autonomy_rules.iter().any(|r| {
                                r.agent.is_none()
                                    && r.covers(self.f, &full)
                                    && crate::policy_scope::deciding_arms(&r.arms, &full)
                                        .any(|a| a.queued)
                            });
                        if queued {
                            self.err(
                                c.line,
                                format!(
                                    "`call {}`: the policy queues the approval of `{full}` (`queued`): the call is made later, by a run of its own, if a person says yes, and a `call` step needs what the tool answers now: drop `queued` from that line, or let an agent make the call",
                                    c.tool
                                ),
                            );
                        }
                    }
                    if !self.tools.contains(c.tool.as_str()) {
                        // `bank::charge`, or `bank.charge`: the name of the
                        // set is the policy's word for the tool.
                        let own = c.tool.rsplit("::").next().unwrap_or(&c.tool);
                        let said = if own != c.tool && self.tools.contains(own) {
                            format!(
                                "`call {}`: a step calls a tool by its own name, `call {own}(...)`",
                                c.tool
                            )
                        } else {
                            let hint = match crate::builtin::names().contains(&own) {
                                true => format!(": the engine brings it, `use tools {{ {own} }}`"),
                                false => near(&c.tool, self.tools.iter().copied()),
                            };
                            format!("`call {}`: tool is not imported{hint}", c.tool)
                        };
                        self.err(c.line, said);
                    }
                    self.on_account(&c.tool, &format!("`call {}`", c.tool), scopes, c.line);
                    for e in c
                        .within
                        .iter()
                        .chain(&c.quiet)
                        .filter_map(|w| w.how.value())
                    {
                        self.names(e, scopes, &mut vec![], c.line);
                    }
                    scopes.push(HashSet::from([crate::types::ATTEMPT.to_string()]));
                    for (_, x) in &c.args {
                        self.names(x, scopes, &mut vec![], c.line);
                    }
                    scopes.pop();
                    // An api's tool says what it takes: all of it, and
                    // nothing else. (An MCP server's tools say so themselves,
                    // when they are called.)
                    if let Some(t) = self.f.contract(&c.tool) {
                        for (name, _) in &t.inputs {
                            if !c.args.iter().any(|(n, _)| n == name) && !t.optional.contains(name)
                            {
                                let ty = t.inputs.iter().find(|(n, _)| n == name);
                                let none = match ty {
                                    Some((_, Type::Optional(_))) => {
                                        format!(" (`{name}: none` where there is none)")
                                    }
                                    _ => String::new(),
                                };
                                self.err(c.line, format!("`call {}` needs `{name}`{none}", c.tool));
                            }
                        }
                        for (name, _) in &c.args {
                            if !t.inputs.iter().any(|(n, _)| n == name) {
                                let known: Vec<&str> =
                                    t.inputs.iter().map(|(n, _)| n.as_str()).collect();
                                self.err(
                                    c.line,
                                    format!(
                                        "`call {}` takes no `{name}` (it takes: {})",
                                        c.tool,
                                        known.join(", ")
                                    ),
                                );
                            }
                        }
                    }
                    self.ty(&c.out_type, c.line);
                    if let Some(acts) = &c.on_fail {
                        self.call_policy(c, acts);
                        self.words(
                            acts,
                            scopes,
                            c.line,
                            &format!(
                                "the `on fail` of `call {}` reads what the step can read",
                                c.tool
                            ),
                            &crate::failure::NAMES,
                        );
                    }
                    self.bind(scopes, &c.out_name, c.line);
                }
                Step::Emit(e) => {
                    self.a_signal(e);
                    for x in e.exprs() {
                        self.names(x, scopes, &mut vec![], e.line);
                    }
                }
                Step::Keep(k) => {
                    use crate::ast::{KeepOp, Until};
                    self.late_names(k, scopes);
                    match &k.op {
                        KeepOp::Note { value, .. } => {
                            self.names(value, scopes, &mut vec![], k.line)
                        }
                        KeepOp::Put {
                            item,
                            until,
                            reason,
                            ..
                        } => {
                            self.names(item, scopes, &mut vec![], k.line);
                            match until {
                                Some(Until::At(e)) => self.names(e, scopes, &mut vec![], k.line),
                                Some(Until::Rule(_, args)) => {
                                    for a in args {
                                        self.names(a, scopes, &mut vec![], k.line);
                                    }
                                }
                                _ => {}
                            }
                            if let Some(r) = reason {
                                self.names(r, scopes, &mut vec![], k.line);
                            }
                            for e in k.op_work_exprs() {
                                self.names(e, scopes, &mut vec![], k.line);
                            }
                        }
                        KeepOp::Close { item, reason, .. } => {
                            self.names(item, scopes, &mut vec![], k.line);
                            if let Some(r) = reason {
                                self.names(r, scopes, &mut vec![], k.line);
                            }
                            for e in k.op_work_exprs() {
                                self.names(e, scopes, &mut vec![], k.line);
                            }
                        }
                        KeepOp::Mark { item, .. } | KeepOp::Refuse { item, .. } => {
                            self.names(item, scopes, &mut vec![], k.line);
                            if let KeepOp::Refuse { reason, .. } = &k.op {
                                self.names(reason, scopes, &mut vec![], k.line);
                            }
                            for e in k.op_work_exprs() {
                                self.names(e, scopes, &mut vec![], k.line);
                            }
                        }
                        KeepOp::Hand { item, reason, .. } => {
                            self.names(item, scopes, &mut vec![], k.line);
                            if let Some(r) = reason {
                                self.names(r, scopes, &mut vec![], k.line);
                            }
                            for e in k.op_work_exprs() {
                                self.names(e, scopes, &mut vec![], k.line);
                            }
                        }
                        KeepOp::Count { bind, .. } => self.bind(scopes, bind, k.line),
                        KeepOp::Show { value } => self.names(value, scopes, &mut vec![], k.line),
                        KeepOp::Stand {
                            workflow,
                            which,
                            bind,
                        } => {
                            self.names(which, scopes, &mut vec![], k.line);
                            self.reaches((k.line, &k.label()), Reach::See, workflow, inh);
                            self.bind(scopes, bind, k.line);
                        }
                        KeepOp::Stop {
                            workflow,
                            which,
                            bind,
                            ..
                        }
                        | KeepOp::Tell {
                            workflow,
                            which,
                            bind,
                            ..
                        } => {
                            self.names(which, scopes, &mut vec![], k.line);
                            match &k.op {
                                KeepOp::Tell { text, .. } => {
                                    self.names(text, scopes, &mut vec![], k.line)
                                }
                                KeepOp::Stop {
                                    reason: Some(r), ..
                                } => self.names(r, scopes, &mut vec![], k.line),
                                _ => {}
                            }
                            let how = match &k.op {
                                KeepOp::Tell { .. } => Reach::Tell,
                                _ => Reach::Stop,
                            };
                            self.reaches((k.line, &k.label()), how, workflow, inh);
                            if let Some(b) = bind {
                                self.bind(scopes, b, k.line);
                            }
                        }
                        KeepOp::StopEvery {
                            workflow,
                            reason,
                            bind,
                        } => {
                            if let Some(r) = reason {
                                self.names(r, scopes, &mut vec![], k.line);
                            }
                            self.reaches((k.line, &k.label()), Reach::Stop, workflow, inh);
                            if let Some(b) = bind {
                                self.bind(scopes, b, k.line);
                            }
                        }
                        KeepOp::Move(m) => {
                            self.moves_work(m, k, scopes);
                            if let Some(b) = &m.bind {
                                self.bind(scopes, b, k.line);
                            }
                        }
                        KeepOp::Take {
                            queue,
                            bind,
                            fit,
                            limit,
                        } => {
                            if let Some(Width::Of(e, _)) = limit {
                                self.names(e, scopes, &mut vec![], k.line);
                            }
                            if let Some(f) = fit {
                                let what = format!("`{queue}.ready where {}`", f.src);
                                self.of_an_item(queue, &f.name, &f.cond, scopes, &what, k.line);
                            }
                            self.bind(scopes, bind, k.line)
                        }
                        KeepOp::Recall { read, bind } => {
                            self.recalled(read, scopes);
                            self.bind(scopes, bind, k.line);
                        }
                        KeepOp::Remember { write } => {
                            self.names(&write.key, scopes, &mut vec![], k.line);
                            // As it stands before the step writes to it.
                            scopes.push(HashSet::from([write.name.clone()]));
                            for (field, e, src) in &write.fields {
                                if crate::expr::has_check(e) {
                                    self.err(
                                        k.line,
                                        format!("`remember {}`: `{field}: {src}` calls a tool: make the call before it (`let {field} = ...`), since what is written may be worked out more than once", write.name),
                                    );
                                }
                                self.names(e, scopes, &mut vec![], k.line);
                            }
                            scopes.pop();
                        }
                        KeepOp::Forget { key, .. } => self.names(key, scopes, &mut vec![], k.line),
                        KeepOp::Look { key, bind, .. } => {
                            self.names(key, scopes, &mut vec![], k.line);
                            self.bind(scopes, bind, k.line);
                        }
                        KeepOp::Propose {
                            rule,
                            level,
                            when,
                            because,
                            ..
                        } => {
                            self.names(because, scopes, &mut vec![], k.line);
                            match crate::autonomy::rule(self.f, rule) {
                                Err(m) => self.err(k.line, format!("`propose rule {rule}`: {m}")),
                                Ok(r) => {
                                    // Someone must be able to say yes to it.
                                    let roles: Vec<&str> = r
                                        .bounds
                                        .iter()
                                        .filter(|b| !b.one_run)
                                        .map(|b| b.role.as_str())
                                        .collect();
                                    let fits = roles.iter().any(|role| {
                                        crate::autonomy::may_set(
                                            self.f,
                                            r,
                                            level,
                                            when.as_deref(),
                                            role,
                                        )
                                        .is_ok()
                                    });
                                    if roles.is_empty() {
                                        self.err(k.line, format!("`propose rule {rule}`: no `may change` line names who would decide it"));
                                    } else if !fits {
                                        let why = crate::autonomy::may_set(
                                            self.f,
                                            r,
                                            level,
                                            when.as_deref(),
                                            roles[0],
                                        )
                                        .err()
                                        .unwrap_or_default();
                                        self.err(k.line, format!("`propose rule {rule} {}`: nobody could say yes to it: {why}", level.word()));
                                    }
                                }
                            }
                        }
                    }
                }
                Step::Post(po) => {
                    match self.f.metric(&po.metric) {
                        None => {
                            let all: Vec<&str> = self
                                .f
                                .team
                                .iter()
                                .flat_map(|t| t.metrics.iter().map(|m| m.name.as_str()))
                                .collect();
                            let hint = near(&po.metric, all.into_iter());
                            self.err(
                                po.line,
                                format!("`post {}`: the team has no such metric{hint}", po.metric),
                            );
                        }
                        Some(m) if po.add && m.ty != Type::Int => self.err(
                            po.line,
                            format!("`post {} += ...`: only a number can be added to", po.metric),
                        ),
                        Some(_) => {}
                    }
                    self.names(&po.value, scopes, &mut vec![], po.line);
                }
                Step::Parallel(steps, line) => {
                    // Nothing is handed out from between two that go on side
                    // by side: whose would come first?
                    for branch in steps {
                        match branch {
                            Step::Seq(own) => {
                                for y in own {
                                    if let Step::Yield(_, at) = y {
                                        self.err(*at, "a branch of a `parallel` hands nothing out: what it makes is read after the block, by its name".into());
                                    }
                                }
                                self.held_out(own);
                            }
                            other => self.held_out(std::slice::from_ref(other)),
                        }
                    }
                    let side = |s: &&Step| !matches!(s, Step::Noted(_));
                    if steps.iter().filter(side).count() < 2 {
                        self.err(*line, "a `parallel` block needs at least two steps".into());
                    }
                    self.one_note(steps);
                    // Each step sees what was there before the block, never
                    // what its neighbours are producing at the same moment.
                    let mut produced: Vec<String> = vec![];
                    self.leave.push(Some("a `parallel` block (or between a `start` and its `await`): its steps are played side by side, in no order to stop in"));
                    for step in steps {
                        let mut alone = scopes.clone();
                        self.steps(std::slice::from_ref(step), &mut alone, inh, true);
                        for name in alone.last().unwrap() {
                            if !scopes.last().unwrap().contains(name)
                                && !crate::accounts::is_key(name)
                            {
                                produced.push(name.clone());
                            }
                        }
                    }
                    self.leave.pop();
                    produced.sort();
                    for name in produced {
                        if !scopes.last_mut().unwrap().insert(name.clone()) {
                            self.err(
                                *line,
                                format!("two steps of this `parallel` block produce `{name}`"),
                            );
                        }
                    }
                }
                Step::Branches(b) => self.branches(b, scopes, inh),
                Step::If(i) => {
                    let named_at = self.named_at.take();
                    self.names(&i.cond, scopes, &mut vec![], i.line);
                    for branch in [&i.then, &i.els] {
                        // What a branch produces exists only if it was taken:
                        // it stays inside, and comes out through `yield`.
                        scopes.push(HashSet::new());
                        self.steps(branch, scopes, inh, true);
                        scopes.pop();
                    }
                    // With no name, it hands on what it yields (`held_out`).
                    if let Some(b) = &i.bind {
                        if !yields(&i.then, true) || !yields(&i.els, true) {
                            self.err(i.line, format!("`{b} = if ...` needs a `yield` in both branches, and an `else`"));
                        }
                        self.bind(scopes, b, named_at.unwrap_or(i.line));
                    }
                }
                Step::Race(r) => {
                    self.leave.push(Some(
                        "a `race`: its ways are played side by side, in no order to stop in",
                    ));
                    for way in &r.ways {
                        // What a way makes is gone when another wins: it
                        // comes out through `yield`.
                        scopes.push(HashSet::new());
                        self.steps(way, scopes, inh, true);
                        scopes.pop();
                    }
                    self.leave.pop();
                    if let Some(b) = &r.bind {
                        if let Some(k) = r.ways.iter().position(|w| !yields(w, true)) {
                            self.err(
                                r.lines[k],
                                format!("`{b} = race ...` needs a `yield` in each of its ways: any of them may come in first"),
                            );
                        }
                        self.bind(scopes, b, r.line);
                    }
                    if let Some(b) = &r.isolated {
                        self.bind(scopes, b, r.line);
                    }
                }
                Step::Listen(l) => self.listen(l, scopes, inh),
                Step::Stages(g) => self.stages(g, scopes, inh),
                Step::Go(g) => self.go(g, scopes),
                Step::Repeat(r) => {
                    match &r.max {
                        Width::Fixed(n) if !r.unbounded && *n < 1 => {
                            self.err(r.line, "`repeat up to` needs at least 1 round".into());
                        }
                        Width::Fixed(_) => {}
                        Width::Of(e, _) => self.names(e, scopes, &mut vec![], r.line),
                    }
                    // `round` is the loop's own counter: a value of that name
                    // from outside would be hidden without a word.
                    // A `repeat` inside another counts its own rounds: its
                    // `round` hides the outer one (`let pass = round` keeps it).
                    if scopes
                        .iter()
                        .any(|sc| sc.contains("round") && !sc.contains(ROUND_COUNTER))
                    {
                        self.err(r.line, "`round` is already a name here: inside a `repeat` it is the round's number, so rename the other".into());
                    }
                    scopes.push(HashSet::from([
                        "round".to_string(),
                        ROUND_COUNTER.to_string(),
                    ]));
                    let mut b = vec![];
                    crate::link::loop_names(&r.steps, &mut b);
                    self.loops
                        .push((b.into_iter().map(|(n, _)| n).collect(), false));
                    self.leave.push(None);
                    self.steps(&r.steps, scopes, inh, true);
                    self.leave.pop();
                    self.loops.pop();
                    // The condition is read at the end of a round, with what it produced.
                    let before = self.errs.len();
                    self.names(&r.until, scopes, &mut vec![], r.line);
                    if let Some(b) = &r.bind {
                        self.a_round_is(before, b);
                    }
                    scopes.pop();
                    let yields = yields(&r.steps, false);
                    match &r.bind {
                        Some(b) => {
                            if !yields {
                                self.err(r.line, format!("`{b} = repeat ...` never yields"));
                            } else if !yields_each_round(&r.steps) {
                                self.err(r.line, format!("`{b} = repeat ...` yields in one branch of an `if` and not in the other: a round could end with nothing to hand out. Yield in both, or once after the `if`"));
                            }
                            self.bind(scopes, b, r.line);
                        }
                        None if yields => self.err(
                            r.line,
                            "this `repeat` yields a value: give it a name (`name = repeat ...`)"
                                .into(),
                        ),
                        None => {}
                    }
                }
                Step::For(f) => {
                    self.names(&f.iter, scopes, &mut vec![], f.line);
                    if let Some(k) = &f.first {
                        self.names(k, scopes, &mut vec![], f.line);
                        if matches!(k, Expr::Lit(serde_json::Value::Number(n)) if n.as_i64().is_some_and(|n| n < 1))
                        {
                            self.err(f.line, "`first` needs a count of at least 1".into());
                        }
                        if f.bind.is_none() || !yields(&f.steps, false) {
                            self.err(f.line, "`first` counts the items that yield something: give the loop a name and a `yield` (`good = for x in xs first 3 { ... yield y }`)".into());
                        }
                        if !f.trip.is_empty() {
                            self.err(
                                f.line,
                                "`first` and `trip` both say when the loop stops: keep one".into(),
                            );
                        }
                    }
                    for t in &f.trip {
                        if let Width::Of(e, _) = &t.n {
                            self.names(e, scopes, &mut vec![], f.line);
                        }
                    }
                    match &f.parallel {
                        Some(Width::Fixed(n)) if *n < 1 => {
                            self.err(f.line, "`parallel` needs a count of at least 1".into());
                        }
                        Some(Width::Fixed(n)) if *n > crate::ast::SIDE_BY_SIDE => {
                            self.err(f.line, format!("`parallel {n}`: a loop plays up to 1000 of its items at once; the others wait for their turn, however many they are"));
                        }
                        Some(Width::Of(e, _)) => self.names(e, scopes, &mut vec![], f.line),
                        _ => {}
                    }
                    if let Some(a) = &f.again {
                        self.piece(f, a, scopes, inh);
                        continue;
                    }
                    self.not_a_global(&f.var, f.line);
                    if let Some(m) = &f.more {
                        self.more_items(f, m, scopes);
                    }
                    let queued = crate::attributes::of_a_queue(&f.iter);
                    // `received(j)` would be of the one around it.
                    let its = crate::attributes::key(&f.var);
                    if !queued
                        && crate::attributes::reads_one(self.f)
                        && scopes.iter().any(|s| s.contains(&its))
                    {
                        let n = &f.var;
                        self.err(f.line, format!("`{n}` is a signal, or an item of a queue, where this loop stands, and `received({n})` is what came with it: give the loop's items another name"));
                    }
                    scopes.push(match queued {
                        true => with_it(&f.var),
                        false => HashSet::from([f.var.clone()]),
                    });
                    let mut b = vec![];
                    crate::link::loop_names(&f.steps, &mut b);
                    self.loops.push((
                        b.into_iter().map(|(n, _)| n).collect(),
                        f.parallel.is_some(),
                    ));
                    self.leave.push(
                        f.parallel
                            .is_some()
                            .then_some("a `for ... parallel`: its items are played side by side, in no order to stop in"),
                    );
                    if f.parallel.is_some() && !f.trip.is_empty() && crate::ast::leaves(&f.steps) {
                        self.err(f.line, "a `return` in the items of this loop and its `trip` both say when it stops: keep one".into());
                    }
                    if f.deep && !f.trip.is_empty() {
                        self.err(f.line, "a loop with `trip` counts the items that fail, and a `stop` in one item ends steps of the others: keep one".into());
                    }
                    self.piece_by_piece(f, scopes, |own, scopes| {
                        own.steps(&f.steps, scopes, inh, true)
                    });
                    self.leave.pop();
                    self.loops.pop();
                    scopes.pop();
                    if f.bind.is_some() && !yields(&f.steps, false) {
                        self.err(
                            f.line,
                            "this `for` is assigned to a name but never yields".into(),
                        );
                    }
                    if let Some(b) = &f.bind {
                        self.bind(scopes, b, f.line);
                    }
                    if let Some(b) = &f.isolated {
                        self.bind(scopes, b, f.line);
                    }
                }
                Step::Ensure(en, line, _, _) => {
                    if matches!(en, Ensure::Judge(..)) {
                        self.err(*line, "`ensure judge` belongs inside a task: a workflow has no agent to judge with".into());
                    }
                    self.ensure(en, scopes, *line)
                }
                Step::Return(e, line) => {
                    self.names(e, scopes, &mut vec![], *line);
                    self.left_here("return", *line);
                    // An `if`, a `match` or a `hold` is left on the way out.
                    // A loop keeps what each of its items gave, and a block
                    // side by side has others at work: neither is walked
                    // out of.
                }
                Step::Stop(x) => self.stops(x),
                Step::Break(line) | Step::Continue(line) => {
                    let word = if matches!(s, Step::Break(_)) {
                        "break"
                    } else {
                        "continue"
                    };
                    match self.leave.last() {
                        None => self.err(
                            *line,
                            format!("`{word}` stands outside any loop: it leaves the innermost `for` or `repeat` around it, in its own workflow"),
                        ),
                        Some(Some(why)) => self.err(
                            *line,
                            format!("`{word}` inside {why}"),
                        ),
                        Some(None) => {}
                    }
                }
                Step::Yield(e, line) => {
                    self.names(e, scopes, &mut vec![], *line);
                    if !in_block {
                        self.err(*line, "`yield` outside a `for`, `if` or `repeat`".into());
                    }
                }
            }
        }
    }

    fn ensure(&mut self, en: &Ensure, scopes: &Scopes, line: usize) {
        match en {
            Ensure::Should(e, src, words) => {
                // Asked of a result already good enough to keep: it costs
                // nothing but the asking.
                if crate::expr::has_check(e) {
                    self.err(
                        line,
                        format!("`should {src}` calls a tool: a `should` is worked out from the result alone; what a tool must confirm is an `ensure`"),
                    );
                }
                self.names(e, scopes, &mut vec![], line);
                if let Some(parts) = words {
                    self.parts(parts, scopes, line);
                }
            }
            Ensure::Expr(e, src, words) => {
                self.in_ensure = true;
                self.names(e, scopes, &mut vec![], line);
                self.in_ensure = false;
                let Some(parts) = words else { return };
                // `else "the tests pass: {answered}"`: what the `check` said.
                let its = crate::types::ANSWERED;
                let mut read = vec![];
                crate::expr::parts_read(parts, &mut vec![], &mut read);
                if !read.iter().any(|n| n == its) || scopes.iter().any(|s| s.contains(its)) {
                    return self.parts(parts, scopes, line);
                }
                let made = crate::expr::checks_in(e).len();
                if made != 1 {
                    let why = match made {
                        0 => "and it asks none",
                        _ => "and it asks several: write an `ensure` for each",
                    };
                    self.err(
                        line,
                        format!(
                            "`ensure {src}` says `{its}`, which is what the tool of its `check` answered, {why}"
                        ),
                    );
                }
                let mut here = scopes.clone();
                here.push(HashSet::from([its.to_string()]));
                self.parts(parts, &here, line);
            }
            Ensure::Judge(parts, _, by, words) => {
                self.parts(parts, scopes, line);
                if let Some(w) = words {
                    self.parts(w, scopes, line);
                }
                if let Some(by) = by {
                    self.judges(by, scopes);
                }
            }
        }
    }

    /// `judge by expert`, `judge by [a, b, c] quorum 2`: each judge is an
    /// agent of the program (or a value that holds one) that can judge, no
    /// agent is named twice, and the quorum can be reached.
    fn judges(&mut self, by: &JudgeBy, scopes: &Scopes) {
        if let Some(name) = &by.rubric {
            if self.f.rubric(name).is_none() {
                self.err(
                    by.line,
                    format!(
                        "`rubric {name}`: the program declares no rubric of that name{}",
                        near(name, self.f.rubrics.iter().map(|r| r.name.as_str()))
                    ),
                );
            }
        }
        let mut seen: Vec<String> = vec![];
        for r in &by.agents {
            if r.handed {
                self.held(r, scopes, "judge");
                continue;
            }
            if !self.agent_given(r, scopes) {
                continue;
            }
            let a = self.f.agent(&r.name).expect("declared");
            if a.does.is_some() {
                self.err(
                    r.line,
                    format!(
                        "agent `{}` is a {} model: it cannot judge a result in words",
                        a.name, "media"
                    ),
                );
            }
            if a.required() > 0 && r.args.is_empty() {
                self.err(
                    r.line,
                    format!(
                        "judge `{}` takes inputs and nothing here gives them: write `{}`",
                        a.name,
                        a.signature()
                    ),
                );
            }
            if seen.contains(&r.name) {
                self.err(
                    r.line,
                    format!(
                        "`{}` is named twice among the judges: a judge has one vote",
                        r.name
                    ),
                );
            }
            seen.push(r.name.clone());
        }
        if by.listed && by.agents.len() < 2 {
            self.err(
                by.line,
                "a list of judges has two at least: for one, write `judge by expert \"...\"`"
                    .into(),
            );
        }
        if by.cascade {
            if by.quorum.is_some() {
                self.err(
                    by.line,
                    "`cascade` and `quorum` together: a cascade asks the next judge only when the one before said no or was unsure, and the last asked decides; a quorum counts yes votes. Keep one".into(),
                );
            }
            if !by.listed {
                self.err(
                    by.line,
                    "`cascade` is for a list of judges, the cheap one first: `judge by [haiku, sonnet] cascade \"...\"`".into(),
                );
            }
        }
        if let Some((e, src)) = &by.with {
            self.names(e, scopes, &mut vec![], by.line);
            if crate::expr::has_check(e) {
                self.err(
                    by.line,
                    format!("`with {src}` calls a tool: what a judge is shown is written out"),
                );
            }
        }
        match by.quorum {
            Some(_) if !by.listed => self.err(
                by.line,
                "`quorum` is for a list of judges: `judge by [expert, critic] quorum 2 \"...\"`"
                    .into(),
            ),
            Some(q) if q as usize > by.agents.len() => self.err(
                by.line,
                format!(
                    "`quorum {q}` of {} judge(s): the quorum cannot be more than the judges",
                    by.agents.len()
                ),
            ),
            _ => {}
        }
    }

    /// `best of 3 by expert "..."`: the picker is an agent that can judge, the
    /// candidates are made by an agent that calls no tool the task requires
    /// (each candidate would call it), and what it is asked reads what the
    /// task can read, and the result.
    fn best_of(&mut self, t: &'a Task, b: &BestOf, scopes: &Scopes) {
        self.parts(&b.prompt, scopes, b.line);
        let by = JudgeBy {
            agents: vec![b.by.clone()],
            quorum: None,
            listed: false,
            rubric: None,
            line: b.line,
            cascade: false,
            with: None,
            sample: None,
        };
        self.judges(&by, scopes);
        for (what, names) in [("requires", &t.requires), ("answer", &t.answer_from)] {
            if !names.is_empty() {
                self.err(
                    b.line,
                    format!(
                        "task `{}` has `best of {}` and `{what}: [{}]`: each candidate would call them. Do that work in a task of its own",
                        t.name,
                        b.count,
                        names.join(", ")
                    ),
                );
            }
        }
        if !t.ensures.iter().any(|e| matches!(e, Ensure::Expr(..))) && !t.unchecked_ok {
            self.err(
                b.line,
                format!(
                    "task `{}` has `best of {}` and no check the runtime computes itself: a picker is a judge, and a task cannot rest on judges alone",
                    t.name, b.count
                ),
            );
        }
    }

    fn task(&mut self, t: &'a Task, scopes: &mut Scopes, inh: &Inherited<'a>) {
        self.ty(&t.out_type, t.line);
        self.steps(&t.needs, scopes, inh, true);
        for u in &t.unless {
            self.names(&u.on, scopes, &mut vec![], u.line);
        }
        if let (Some(u), false) = (t.unless.first(), matches!(t.out_type, Type::Optional(_))) {
            let ty = crate::expr::type_name(&t.out_type);
            self.err(u.line, format!("task `{}` is left out where `{}` does not hold, and its value is `none` then: make its type `{ty}?`", t.name, u.src));
        }
        // A model that writes down a recording needs no words of its own:
        // what it is given to do is the recording.
        let hears =
            t.by.as_ref()
                .map(|b| b.name.as_str())
                .or(inh.agent)
                .and_then(|n| self.f.agent(n))
                .is_some_and(|a| a.does == Some(crate::catalogue::Kind::SpeechToText));
        if t.goal.is_empty() && !hears {
            self.err(t.line, format!("task `{}` has no `goal`", t.name));
        }
        // A reading made of choices alone (one of a type's few texts, true
        // or false), taken as it comes where the task says so: its type is
        // all a check could hold it to, and a check that has the model agree
        // with what the program already knows only costs attempts.
        // A `should` refuses nothing: beside it, a task says what "ready"
        // means as any other does.
        let mut hard = t.ensures.iter().filter(|e| !e.soft()).peekable();
        let none = hard.peek().is_none();
        let judges_alone = !none && hard.all(|e| matches!(e, Ensure::Judge(..)));
        if none && !self.has_rules(&t.out_type) && !(t.unchecked_ok && self.closed(&t.out_type, 0))
        {
            let closed = self.closed(&t.out_type, 0);
            let long = match t.out_type.solid() {
                Type::Text => format!("{}.words <= 200", t.out_name),
                Type::List(_) => format!("{}.len <= 20", t.out_name),
                _ => format!("{}...", t.out_name),
            };
            let said = format!(". `unchecked: ok` takes a result as it comes where its type lists what it may be (a few texts, true or false), and this one may say anything: say what it must hold, or at least how long it may be (`ensure {long}`)");
            self.err(
                t.line,
                format!(
                    "task `{}` has no `ensure`: nothing says what \"ready\" means{}{}",
                    t.name,
                    if t.ensures.is_empty() {
                        ""
                    } else {
                        " (a `should` refuses nothing)"
                    },
                    if closed {
                        " (its result is choices alone: `unchecked: ok` takes it as it comes)"
                    } else if t.unchecked_ok {
                        said.as_str()
                    } else if t.allow_empty {
                        " (`empty: ok` says that there may be nothing, not what is held of what there is)"
                    } else {
                        ""
                    }
                ),
            );
        } else if judges_alone {
            self.err(
                t.line,
                format!(
                    "task `{}` rests on `judge` alone: add a check the runtime computes itself",
                    t.name
                ),
            );
        }
        for tool in &t.tools {
            let of = format!("task `{}` offers `{tool}`", t.name);
            self.on_account(tool, &of, scopes, t.line);
            // `notion.*`, of a set that is all its server lists.
            if let Some(set) = set_of_every(tool) {
                if self.f.full_tool(tool).is_none() {
                    let sets = self.f.tools.iter().map(|e| e.name.as_str());
                    let hint = near(set, sets);
                    self.err(
                        t.line,
                        format!("`{tool}` is every tool of the set `{set}`, and the program declares no such set (`tools {set} {{ url: \"https://…\" use: all }}`){hint}"),
                    );
                }
                continue;
            }
            if !self.tools.contains(tool.as_str()) {
                // A workflow is offered by its path: a name that looks like
                // one is told the workflows it could be.
                let hint = if tool.contains("::") {
                    near(tool, self.f.workflows.iter().map(|w| w.name.as_str()))
                } else {
                    near(tool, self.tools.iter().copied())
                };
                self.err(
                    t.line,
                    if tool.contains("::") {
                        format!("`{tool}` is no workflow of the program, nor a tool{hint}")
                    } else {
                        match crate::whole::sets(self.f).first() {
                            Some(set) if hint.is_empty() => format!("tool `{tool}` is not declared. The set `{set}` is all its server lists (`use: all`): offer it whole, `{set}.*`, or say that it has this one, in its `reads: [{tool}]` or with a contract, `tool {tool}(...) -> ...`"),
                            // One of the engine's own.
                            _ if crate::builtin::names().contains(&tool.as_str()) => format!("tool `{tool}` is the engine's own, and is not let in: `use tools {{ {tool} }}`"),
                            _ => format!("tool `{tool}` is not declared (`tools name {{ use: [{tool}] }}`){hint}"),
                        }
                    },
                );
            }
            // A workflow offered as a tool runs as whoever started this run:
            // its own limit on who may run it still holds.
            if let Some(child) = self.f.offered_workflow(tool) {
                if let Some(limit) = child.body.access.as_ref().filter(|a| !a.run.is_empty()) {
                    let mine = inh.access.map(|a| a.run.as_slice()).unwrap_or(&[]);
                    let outside = mine.iter().find(|role| !limit.run.contains(role));
                    if mine.is_empty() || outside.is_some() {
                        self.err(
                            t.line,
                            format!(
                                "task `{}` is offered `{}` as a tool: only {} may run it, but `{}`, whose agent runs it for them, can be started by {}. Its own `access {{ run: [{}] }}` says who may",
                                t.name,
                                child.name,
                                limit.run.join(", "),
                                inh.of,
                                outside.map(String::as_str).unwrap_or("anyone"),
                                limit.run.join(", ")
                            ),
                        );
                    }
                }
            }
        }
        self.fixed_inputs(t, scopes);
        // What says where a key goes is given by the program.
        for tool in &t.tools {
            let Some(c) = self.f.contract(tool) else {
                continue;
            };
            let given = |n: &String| {
                let mut of = t.fixed.iter().filter(|x| x.tool == *tool);
                of.any(|x| x.args.iter().any(|(k, _)| k == n))
            };
            for n in (c.own.iter()).filter(|n| !c.optional.contains(n) && !given(n)) {
                let ty = c.inputs.iter().find(|(k, _)| k == n).map(|(_, ty)| ty);
                if ty.is_some_and(|ty| crate::secrets::within(ty, self.f)) {
                    self.err(
                        t.line,
                        format!("task `{}` offers `{tool}`, whose `{n}` is a `Secret`: the program gives it, `tools: [{tool}({n}: ...)]`, and no agent", t.name),
                    );
                    continue;
                }
                self.err(
                    t.line,
                    format!("task `{}` offers `{tool}`, whose `{n}` says {}: the program gives it, `tools: [{tool}({n}: ...)]`, and no agent, {}", t.name, crate::hosts::says(self.f, tool, n), match crate::hosts::given_whole(self.f, tool) {
                        true => "unless `hosts` names each host in full",
                        false => "unless its type is one of a few words (`type Region = \"eu\" | \"us\"`)",
                    }),
                );
            }
        }
        // What its agent may make, and who may do it.
        let makes = t.tools.iter().any(|n| {
            crate::made::NAMES.contains(&n.as_str())
                && self.f.full_tool(n).is_some_and(|f| crate::made::is(&f))
        });
        if !makes && (!t.delegates.is_empty() || t.makes.is_some()) {
            self.err(
                t.line,
                format!(
                    "task `{}` says `{}`, and its agent makes nothing: offer it `new_task` or `new_workflow` (`use tools {{ new_task }}`, then `tools: [new_task]`)",
                    t.name,
                    if t.delegates.is_empty() { "makes:" } else { "delegates:" }
                ),
            );
        }
        for r in t.hands.iter().flat_map(|h| &h.to) {
            self.agent_use(r, scopes, inh);
        }
        if let Some(h) = &t.hands {
            // Who hands it over is one that has it: an agent there is.
            for r in h.links.iter().filter_map(|l| l.from.as_ref()) {
                if r.handed {
                    self.held(r, scopes, "agent");
                }
            }
            for (role, _) in h.asked() {
                self.role(role, h.line);
            }
            for e in h.named().filter_map(|(_, p)| p.who.as_ref()) {
                self.names(e, scopes, &mut vec![], h.line);
            }
        }
        for m in crate::desks::wrong(self.f, t, inh.agent) {
            self.err(t.line, format!("task `{}`: {m}", t.name));
        }
        for d in &t.delegates {
            if self.f.agent(d).is_none() {
                let hint = near(d, self.f.agents.iter().map(|a| a.name.as_str()));
                self.err(
                    t.line,
                    format!(
                        "task `{}` delegates to `{d}`, which is no agent of the program{hint}",
                        t.name
                    ),
                );
            } else if self.f.agent(d).is_some_and(|a| a.provider == "remote") {
                self.err(
                    t.line,
                    format!("task `{}` delegates to `{d}`, a remote agent: a task made here is done here", t.name),
                );
            }
        }
        // What a failed task does: what it says itself, else what its agent
        // says, else what the workflows around it say, from the inside out.
        let performer = t.by.as_ref().map(|b| b.name.as_str()).or(inh.agent);
        // A remote agent is a workflow on another engine: it works with
        // its own tools, and is asked for a result, not for calls.
        if let Some(remote) = performer
            .and_then(|n| self.f.agent(n))
            .filter(|a| a.provider == "remote")
        {
            let mut offered = t.tools_of(&remote.name);
            offered.retain(|n| Some(n) != t.questions.as_ref());
            // One that Oracle's cloud runs may have functions that its
            // caller plays: the tools of the task that have their names.
            let (none, hosted) = (vec![], remote.hosted());
            let its = |names| if hosted { &none } else { names };
            for (what, names) in [
                ("tools", its(&offered)),
                ("requires", its(&t.requires)),
                ("answer", &t.answer_from),
            ] {
                if !names.is_empty() {
                    self.err(
                        t.line,
                        format!(
                            "task `{}` is given to `{}`, a remote agent, which works with its own tools: `{what}: [{}]` cannot be handed over",
                            t.name,
                            remote.name,
                            names.join(", ")
                        ),
                    );
                }
            }
        }
        if let Some(Err(m)) = crate::questions::asked(self.f, t) {
            self.err(t.line, format!("task `{}`: {m}", t.name));
        }
        if let (Some(q), Some(here)) = (
            &t.questions,
            performer
                .and_then(|n| self.f.agent(n))
                .filter(|a| a.provider != "remote"),
        ) {
            self.err(
                t.line,
                format!(
                    "task `{}`: `questions: {q}` answers what a `remote` agent asks, and `{}` is an agent of this program, which asks by calling a tool: `tools: [{q}]`",
                    t.name, here.name
                ),
            );
        }
        if let (Some((_, src)), Some(here)) = (
            &t.conversation,
            performer
                .and_then(|n| self.f.agent(n))
                .filter(|a| a.provider != "remote"),
        ) {
            self.err(
                t.line,
                format!(
                    "task `{}`: `conversation: {src}` names a conversation that a `remote` agent keeps, and `{}` is an agent of this program: what was said before is kept in a `session`, or given with `history:`",
                    t.name, here.name
                ),
            );
        }
        // A model that cannot call tools is given none: the task is refused
        // here, and not found out on the first turn of a run.
        if let Some(blind) = performer
            .and_then(|n| self.f.agent(n))
            .filter(|a| a.no_tools)
        {
            for (what, names) in [
                ("tools", &t.tools_of(&blind.name)),
                ("requires", &t.requires),
                ("answer", &t.answer_from),
            ] {
                if !names.is_empty() {
                    self.err(
                        t.line,
                        format!(
                            "task `{}` is given to `{}`, which says `tools: none`: `{what}: [{}]` needs a model that calls tools (`by:` another agent for this task)",
                            t.name,
                            blind.name,
                            names.join(", ")
                        ),
                    );
                }
            }
        }
        let theirs = performer.and_then(|n| self.f.agent_policy(n));
        match (&t.on_fail, theirs) {
            (Some(acts), _) => {
                let what = format!("task `{}`", t.name);
                self.policy(acts, t.line, Some((&t.out_type, &what)));
                self.escalations(acts, inh, t.line);
                self.escalation_values(acts, scopes);
                self.words(
                    acts,
                    scopes,
                    t.line,
                    &format!(
                        "the `on fail` of task `{}` reads what the task can read",
                        t.name
                    ),
                    &crate::failure::NAMES,
                );
            }
            (None, Some(acts)) => self.escalations(acts, inh, t.line),
            // An agent held as a value: every agent it may be has an
            // `on fail`, which is looked at once the whole program is read.
            (None, None)
                if !inh.has_fail
                    && match &t.by {
                        Some(b) => b.handed,
                        None => inh.agent.is_some_and(|n| self.f.agent(n).is_none()),
                    } => {}
            // Nothing says what happens when it fails: the engine's own
            // policy holds (`retry 2`, then the run fails and whoever
            // started it is told).
            (None, None) => {}
        }
        if let Some(a) = t.autonomy {
            if a < inh.autonomy {
                self.err(
                    t.line,
                    format!(
                        "task `{}` cannot be `{}`: its workflow is `{}`",
                        t.name,
                        a.name(),
                        inh.autonomy.name()
                    ),
                );
            }
            if a != Autonomy::Auto && !inh.can_decide {
                self.err(
                    t.line,
                    format!(
                        "task `{}` asks or notifies but no `access {{ decide: [...] }}` says whom",
                        t.name
                    ),
                );
            }
        }
        match &t.by {
            Some(a) => self.agent_use(a, scopes, inh),
            None if !inh.has_agent => self.err(
                t.line,
                format!(
                    "task `{}` has no agent: add `by: name`, or `agent: name` on a workflow above",
                    t.name
                ),
            ),
            None => {}
        }
        for name in &t.reads {
            if !scopes.iter().any(|sc| sc.contains(name)) {
                let known: Vec<&str> = scopes.iter().flatten().map(String::as_str).collect();
                let hint = near(name, known.into_iter());
                self.err(
                    t.line,
                    format!("`reads: {name}`: nothing of that name exists here{hint}"),
                );
            }
        }
        // What the task reads of memory, sessions and knowledge: the keys
        // and queries are read where the task stands; the names are the
        // task's own, for its goal, its checks and what it remembers.
        self.sometimes(t, scopes);
        for r in &t.kept.reads {
            self.recalled(r, scopes);
            if let Some(w) = &r.when {
                self.names(w, scopes, &mut vec![], r.line);
            }
        }
        for k in &t.kept.knows {
            if let Some((e, _)) = &k.about {
                self.names(e, scopes, &mut vec![], k.line);
            }
        }
        let mut kept_names: HashSet<String> = HashSet::new();
        kept_names.extend(
            t.kept
                .reads
                .iter()
                .filter(|r| self.f.memory(&r.name).is_some() || self.f.session(&r.name).is_some())
                .map(|r| r.name.clone()),
        );
        kept_names.extend(
            t.kept
                .knows
                .iter()
                .filter(|k| k.of.is_none() && self.f.knowledge_of(&k.source).is_some())
                .map(|k| k.source.clone()),
        );
        let kept_pushed = !kept_names.is_empty();
        if kept_pushed {
            scopes.push(kept_names);
        }
        if !self.f.tests.is_empty() {
            let here = (scopes.clone(), self.loops.clone());
            self.stands.entry(&t.name).or_default().push(here);
        }
        // What the engine tells a task beside its goal, the goal may say
        // itself, by name: `{checks}`, the task's checks in words, and
        // inside a `repeat` `{rounds}`, what the loop aims for and what the
        // rounds before handed in. A value of the program's that has one
        // of these names is that value, as anywhere.
        let mut said = HashSet::new();
        for (name, there) in [
            ("checks", !t.ensures.is_empty()),
            ("rounds", scopes.iter().any(|sc| sc.contains("round"))),
        ] {
            if there && !scopes.iter().any(|sc| sc.contains(name)) {
                said.insert(name.to_string());
            }
        }
        // And how often it was tried: 1 the first time.
        said.insert(crate::types::ATTEMPT.to_string());
        scopes.push(said);
        self.parts(&t.goal, scopes, t.line);
        scopes.pop();
        if let Some((said, src)) = &t.history {
            if crate::expr::has_check(said) {
                self.err(
                    t.line,
                    format!("`history: {src}` calls a tool: call it before the task, and give what it said"),
                );
            }
            self.names(said, scopes, &mut vec![], t.line);
        }
        if let Some((which, src)) = &t.conversation {
            if crate::expr::has_check(which) {
                self.err(
                    t.line,
                    format!("`conversation: {src}` calls a tool: call it before the task, and give what it said"),
                );
            }
            self.names(which, scopes, &mut vec![], t.line);
        }
        if let Some(s) = &t.system {
            self.parts(s, scopes, t.line);
        }
        // A result named like one of the task's tools could not be told from
        // a call to it by a model that writes `{"name": {...}}`.
        if t.tools.contains(&t.out_name) {
            self.err(
                t.line,
                format!(
                    "task `{}` hands in `{}`, which is also the name of one of its tools: give the result another name",
                    t.name, t.out_name
                ),
            );
        }
        for name in &t.answer_from {
            if !t.tools.contains(name) {
                self.err(
                    t.line,
                    format!(
                        "task `{}` takes its answer from `{name}`, which is not one of its `tools`",
                        t.name
                    ),
                );
            }
        }
        // An answer taken from a tool is held to the task's checks before it
        // is taken, and only checks that cost nothing can be asked that
        // often: with a `check` or a `judge`, the agent hands in itself.
        if !t.answer_from.is_empty()
            && t.ensures.iter().any(|e| match e {
                Ensure::Judge(..) => true,
                Ensure::Expr(e, _, _) => crate::expr::has_check(e),
                Ensure::Should(..) => false,
            })
        {
            self.err(
                t.line,
                format!(
                    "task `{}` takes its answer from a tool, so its checks are asked of every answer: a `check` or a `judge` among them would be paid for each time; hand in with `submit` instead",
                    t.name
                ),
            );
        }
        if !t.answer_from.is_empty() && t.ensures.iter().all(Ensure::soft) {
            self.err(
                t.line,
                format!(
                    "task `{}` takes its answer from a tool: say with `ensure` which answer is the result, or any answer would be",
                    t.name
                ),
            );
        }
        for name in &t.requires {
            if !t.tools.contains(name) {
                self.err(
                    t.line,
                    format!(
                        "task `{}` requires `{name}`, which is not one of its `tools`",
                        t.name
                    ),
                );
            }
        }
        if let Some((example, src)) = &t.example {
            if crate::expr::has_check(example) {
                self.err(
                    t.line,
                    format!("`example: {src}` calls a tool: an example is written out"),
                );
            }
            self.names(example, scopes, &mut vec![], t.line);
        }
        if let Some(b) = &t.best {
            self.best_of(t, b, scopes);
        }
        scopes.push(HashSet::from([
            crate::types::WORKED_OUT.to_string(),
            t.out_name.clone(),
        ]));
        for e in t
            .within
            .iter()
            .chain(&t.quiet)
            .filter_map(|w| w.how.value())
        {
            self.names(e, scopes, &mut vec![], t.line);
        }
        for (fix, src) in &t.fixes {
            // The engine's own gesture on the result: it reaches no tool.
            if crate::expr::has_check(fix) {
                self.err(
                    t.line,
                    format!("`fix: {src}` calls a tool: a fix is worked out from the result alone"),
                );
            }
            self.names(fix, scopes, &mut vec![], t.line);
        }
        for en in &t.ensures {
            self.ensure(en, scopes, t.line);
        }
        // What it remembers is written from its result and what it read.
        for r in &t.kept.remembers {
            self.names(&r.key, scopes, &mut vec![], r.line);
            for (_, e, _) in &r.fields {
                self.names(e, scopes, &mut vec![], r.line);
            }
        }
        scopes.pop();
        if kept_pushed {
            scopes.pop();
        }
        self.bind(scopes, &t.out_name, t.line);
    }

    /// Which items of a queue are meant, asked of each: from what it says and
    /// what the run has at hand.
    fn of_an_item(
        &mut self,
        queue: &str,
        name: &str,
        cond: &Expr,
        scopes: &mut Scopes,
        what: &str,
        line: usize,
    ) {
        if crate::expr::has_check(cond) {
            self.err(line, format!("{what} calls a tool: which items are meant is read from the items alone, and each keeps its place until it is taken. Ask the tool in the loop, and give back what is not for now with `defer`"));
            return;
        }
        scopes.push(HashSet::from([name.to_string()]));
        let said = self.errs.len();
        self.names(cond, scopes, &mut vec![], line);
        scopes.pop();
        let q = self.f.queue(queue);
        let of = q.map(|q| crate::expr::type_name(&q.ty));
        self.fields_unnamed(said, of, |n| {
            format!(
                "{what}: `{n}` is a field of the item, and is read by its name here: `{name}.{n}`"
            )
        });
    }

    /// A field written without the name of what holds it, in a condition on
    /// that: what has been said of it since is said better.
    fn fields_unnamed(&mut self, said: usize, of: Option<String>, say: impl Fn(&str) -> String) {
        let fields = of.and_then(|t| self.f.type_decl(&t)).map(|d| &d.fields);
        for (n, _) in fields.into_iter().flatten() {
            let unmade = format!("`{n}` is read before anything produces it");
            for e in &mut self.errs[said..] {
                if let Some(at) = e.find(&unmade) {
                    e.truncate(at);
                    e.push_str(&say(n));
                }
            }
        }
    }

    /// The key of what is read, and which of the subjects are meant.
    fn recalled(&mut self, r: &KeptRef, scopes: &mut Scopes) {
        self.names(&r.key, scopes, &mut vec![], r.line);
        let Some((e, src)) = &r.filter else { return };
        if crate::expr::has_check(e) {
            self.err(
                r.line,
                format!("`{} where {src}` calls a tool: which subjects are meant is read from what is remembered alone", r.name),
            );
        }
        scopes.push(HashSet::from([r.name.clone()]));
        let said = self.errs.len();
        self.names(e, scopes, &mut vec![], r.line);
        scopes.pop();
        // A field written without the name of its memory.
        let of = self
            .f
            .memory(&r.name)
            .map(|m| crate::expr::type_name(&m.ty));
        let name = &r.name;
        self.fields_unnamed(said, of, |n| {
            format!("`{name} where {src}`: `{n}` is a field of what is remembered, and is read by the memory's name: `{name}.{n}`")
        });
    }

    /// What the task offers under a condition: a tool it does not also ask
    /// for every time, and forms its result has, not all of them.
    fn sometimes(&mut self, t: &Task, scopes: &mut Scopes) {
        for (s, what) in (t.tools_when.iter().map(|s| (s, "tools")))
            .chain(t.without.iter().map(|s| (s, "without")))
        {
            let Some((e, src)) = &s.when else { continue };
            if crate::expr::has_check(e) {
                self.err(
                    s.line,
                    format!("`{what}: [{} when {src}]` calls a tool: call it before the task, and say what came of it", s.name),
                );
            }
            // Which try this is, for its tools: an agent that failed may be
            // offered more.
            let tries = what == "tools";
            if tries {
                scopes.push(HashSet::from([crate::types::ATTEMPT.to_string()]));
            }
            self.names(e, scopes, &mut vec![], s.line);
            if tries {
                scopes.pop();
            }
        }
        for s in &t.tools_when {
            for (word, names) in [("requires", &t.requires), ("answer", &t.answer_from)] {
                if names.contains(&s.name) {
                    self.err(
                        s.line,
                        format!(
                            "task `{}` offers `{}` only sometimes, and `{word}: [{}]` rests on it every time: take the condition or that line away",
                            t.name, s.name, s.name
                        ),
                    );
                }
            }
        }
        if t.without.is_empty() {
            return;
        }
        let of = crate::expr::type_name(&t.out_type);
        let Some(forms) = crate::narrow::forms(&t.out_type, self.f) else {
            self.err(
                t.without[0].line,
                format!("`without` leaves out shapes of an `enum` or choices of a type like `type Desk = \"sales\" | \"refunds\"`, and `{}` is {of}: what it may not be is an `ensure`", t.out_name),
            );
            return;
        };
        for (i, s) in t.without.iter().enumerate() {
            if !forms.contains(&s.name) {
                let hint = near(&s.name, forms.iter().map(String::as_str));
                self.err(
                    s.line,
                    format!(
                        "`without: [{}]`: {of} has no such form{hint}: it is one of {}",
                        s.name,
                        forms.join(", ")
                    ),
                );
            } else if t.without[..i].iter().any(|o| o.name == s.name) {
                self.err(
                    s.line,
                    format!(
                        "`without` names `{}` twice: join the conditions with `||`",
                        s.name
                    ),
                );
            }
        }
        let always = |n: &String| t.without.iter().any(|s| s.name == *n && s.when.is_none());
        if forms.iter().all(always) {
            self.err(
                t.without[0].line,
                format!("`without` leaves nothing of {of}: the agent could hand in no result"),
            );
        }
    }

    /// What the program gives a tool of the task itself: inputs the tool
    /// has, each said once.
    fn fixed_inputs(&mut self, t: &Task, scopes: &Scopes) {
        // What the task reads of what is kept is there to be given on.
        let mut scopes = scopes.clone();
        let kept = t.kept.reads.iter().filter(|r| !r.leaving);
        scopes.push(kept.map(|r| r.name.clone()).collect());
        let scopes = &scopes;
        for (i, x) in t.fixed.iter().enumerate() {
            for (_, e) in &x.args {
                self.names(e, scopes, &mut vec![], x.line);
            }
            if t.tools.iter().filter(|n| **n == x.tool).count() > 1
                && t.fixed[..i].iter().all(|y| y.tool != x.tool)
            {
                self.err(
                    x.line,
                    format!(
                        "task `{}` is offered `{}` twice: a tool has one name for its agent, and one set of inputs given to it",
                        t.name, x.tool
                    ),
                );
            }
            let full = self.f.full_tool(&x.tool);
            if full.as_deref().is_some_and(crate::made::is) {
                self.err(
                    x.line,
                    format!(
                        "`{}` takes what the agent writes: the program gives it nothing",
                        x.tool
                    ),
                );
                continue;
            }
            for (k, (name, _)) in x.args.iter().enumerate() {
                if x.args[..k].iter().any(|(n, _)| n == name) {
                    self.err(x.line, format!("`{}` is given `{name}` twice", x.tool));
                }
            }
            // An MCP server's tools say what they take when they are called.
            let Some(c) = self.f.contract(&x.tool) else {
                continue;
            };
            let known: Vec<String> = c.inputs.iter().map(|(n, _)| n.clone()).collect();
            if known.is_empty() && !c.has_input {
                continue;
            }
            let code = full
                .as_deref()
                .and_then(|n| n.strip_prefix("leash."))
                .is_some_and(|n| crate::code::NAMES.contains(&n));
            let walled = self.f.sandbox.as_ref().is_some_and(|s| s.root.is_some());
            if code && !walled && x.args.iter().any(|(n, _)| n == "folder") {
                self.err(
                    x.line,
                    format!(
                        "`{}` is given a `folder`, and the program says no folder its code may work on: `sandbox {{ root: \"work\" }}`, which holds them all",
                        x.tool
                    ),
                );
            }
            for (name, _) in &x.args {
                if !known.contains(name) {
                    // Which agent a workflow works with is its own to say:
                    // the model that calls it is not told of one.
                    let agent = (self.f.offered_workflow(&x.tool))
                        .and_then(|w| w.params.iter().find(|p| p.name == *name))
                        .is_some_and(|p| p.ty == Type::Agent);
                    let hint = match agent {
                        true => String::from(" that `tools:` can give: it takes an agent, and as a tool the workflow works with the one it says itself (`= writer`). Offer a workflow that passes the agent on (`run draw(what, who)`)"),
                        false => near(name, known.iter().map(String::as_str)),
                    };
                    self.err(x.line, format!("`{}` has no input `{name}`{hint}", x.tool));
                }
            }
        }
    }

    fn parts(&mut self, parts: &[Part], scopes: &Scopes, line: usize) {
        for p in parts {
            if let Part::Expr(e) = p {
                self.names(e, scopes, &mut vec![], line);
            }
        }
    }

    /// Whether the type itself says what a value of it must hold to: a record
    /// with a `require`, or a list of them.
    fn has_rules(&self, t: &Type) -> bool {
        match t.solid() {
            Type::List(x) => self.has_rules(x),
            Type::Named(n) => self.f.type_decl(n).is_some_and(|d| d.asks()),
            _ => false,
        }
    }

    /// Whether a value of this type is choices alone: true or false, one
    /// of a type's few texts, or a record or list of these. Nothing free in
    /// it for a check to read.
    fn closed(&self, t: &Type, depth: u8) -> bool {
        if depth > 6 {
            return false;
        }
        match self.f.under(t) {
            Type::Bool => true,
            Type::Optional(x) | Type::List(x) => self.closed(x, depth + 1),
            // Its keys are texts anyone may have written.
            Type::Map(_) => false,
            Type::Named(n) => match self.f.type_decl(n) {
                Some(d) if !d.choices.is_empty() => true,
                Some(d) if d.params.is_empty() && !d.fields.is_empty() => {
                    d.fields.iter().all(|(_, f)| self.closed(f, depth + 1))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// A text written out where one of a type's few texts is wanted, and
    /// not one of them: what to say of it.
    fn not_a_choice(&self, e: &Expr, want: &Type) -> Option<String> {
        // `result != ["zzz"]` where the result is a list of choices.
        if let (Type::List(inner), Expr::List(items)) = (want, e) {
            return items.iter().find_map(|i| self.not_a_choice(i, inner));
        }
        let Type::Named(n) = want else { return None };
        let d = self.f.type_decl(n)?;
        if d.choices.is_empty() {
            return None;
        }
        let s = match e {
            Expr::Lit(serde_json::Value::String(s)) => s.clone(),
            Expr::Str(parts) => parts
                .iter()
                .map(|p| match p {
                    Part::Lit(t) => Some(t.as_str()),
                    Part::Expr(_) => None,
                })
                .collect::<Option<Vec<_>>>()?
                .concat(),
            _ => return None,
        };
        (!d.choices.contains(&s)).then(|| {
            format!(
                "{s:?} is not {}: it is one of {}",
                crate::expr::with_a(n),
                crate::expr::one_of(&d.choices)
            )
        })
    }

    /// The names of a block: each `let` reads those before it.
    /// `Outcome::Lost`: a shape said with its enum before it, which that
    /// enum does not have. What to say of it, when that is the case.
    fn no_shape(&self, name: &str) -> Option<String> {
        let (of, shape) = name.rsplit_once("::")?;
        let t = self.f.type_decl(of)?;
        let short = of.rsplit("::").next().unwrap_or(of);
        if t.variants.is_empty() {
            return Some(format!(
                "`{short}` is not an enum: it has no shape `{shape}`"
            ));
        }
        let has: Vec<&str> = t.variants.iter().map(|v| v.tag()).collect();
        Some(format!(
            "enum `{short}` has no shape `{shape}` (it has: {})",
            has.join(", ")
        ))
    }

    /// A workflow or a tool called as a function is: what each of them does
    /// is a step of its own, on the journal, and here is how it is written.
    fn own_step(&self, name: &str) -> Option<String> {
        let steps = [
            ("env", "let bucket = env(\"CLAIMS_BUCKET\")"),
            ("in_turn", "let who = in_turn(team)"),
            ("least_busy", "let who = least_busy(team)"),
            ("worked", "let all = worked(team)"),
            ("present", "let here = present(team)"),
            ("now", "let at = now()"),
            ("random", "let n = random(1, 6)"),
            ("uuid", "let id = uuid()"),
            ("seal", "let sealed = seal(text, key: BOX_KEY)"),
            ("unseal", "let text = unseal(sealed, key: BOX_KEY)"),
            ("sign", "let mark = sign(text, key: BOX_KEY)"),
            ("signed", "let ours = signed(text, mark, key: BOX_KEY)"),
            ("run_version", "let version = run_version()"),
            ("run_id", "let id = run_id()"),
            ("this_run", "let me = this_run()"),
        ];
        if let Some((_, step)) = steps.iter().find(|(n, _)| *n == name) {
            let or = match name {
                "now" => " (`now(\"ms\")` is to the millisecond)",
                _ => "",
            };
            return Some(format!(
                "`{name}(...)` is a step of its own, and what it gives is kept with the run: `{step}`{or}; what is made of it is on the next line"
            ));
        }
        let short = |n: &str| n.rsplit("::").next().unwrap_or(n).to_string();
        let given = |inputs: Vec<&str>| {
            let each: Vec<String> = inputs.iter().map(|i| format!("{i}: ...")).collect();
            each.join(", ")
        };
        if let Some(w) = self.f.workflow(name) {
            let inputs = given(w.params.iter().map(|p| p.name.as_str()).collect());
            let n = short(name);
            return Some(format!(
                "`{n}` is a workflow, and is started by a step of its own: `run {n}({inputs}) -> result`, then `result`"
            ));
        }
        // What is remembered is read by a step, or by a task.
        if self.f.memory(name).is_some() || self.f.session(name).is_some() {
            let n = short(name);
            return Some(format!(
                "`{n}` is what the program remembers, and is read by a step of its own: `recall {n}(...) -> found`, then `found`; a task reads it with `reads: [{n}(...)]`"
            ));
        }
        let t = self.f.contract(name).filter(|t| t.name != "calc")?;
        let inputs = given(t.inputs.iter().map(|(n, _)| n.as_str()).collect());
        Some(format!(
            "`{0}` is a tool, and is called by a step of its own: `call {0}({inputs}) -> result: {1}`, then `result`",
            t.name,
            t.output.as_ref().map(crate::expr::type_name).unwrap_or_else(|| "Text".into())
        ))
    }

    fn block_names(&mut self, b: &Block, scopes: &Scopes, locals: &mut Vec<String>, line: usize) {
        let before = locals.len();
        for (name, e) in &b.lets {
            self.names(e, scopes, locals, line);
            if locals[before..].contains(name) {
                self.err(
                    line,
                    format!("`{name}` is named twice between these braces: a name says one thing"),
                );
            }
            locals.push(name.clone());
        }
        self.names(&b.value, scopes, locals, line);
        locals.truncate(before);
    }

    /// What a call gives is what the declaration takes: no value too many,
    /// each name one of its inputs and given once, none left out that has
    /// no default. `fields`: what is given are the parts of a shape, of
    /// which one that may be none may be left out.
    fn call_given(
        &mut self,
        what: &str,
        params: &[Param],
        args: &[Expr],
        names: &[Option<String>],
        fields: bool,
        line: usize,
    ) {
        let takes = || -> String {
            if params.is_empty() {
                "nothing".into()
            } else {
                params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, crate::expr::type_name(&p.ty)))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        };
        let mut given: Vec<&str> = vec![];
        for (i, _) in args.iter().enumerate() {
            match names.get(i).cloned().flatten() {
                Some(n) => match params.iter().find(|p| p.name == n) {
                    Some(p) if given.contains(&p.name.as_str()) => {
                        self.err(line, format!("{what} is given `{n}` twice"))
                    }
                    Some(p) => given.push(&p.name),
                    None => self.err(
                        line,
                        format!("{what} takes no `{n}` (it takes {})", takes()),
                    ),
                },
                None => match params.get(i) {
                    Some(p) => given.push(&p.name),
                    None => {
                        // `T.from_json(text)`, where an `fn` of the program
                        // has that name too.
                        let own = ["from_json", "from_csv", "from_xml"].iter();
                        let shadow = (own.filter(|n| what == format!("`{n}`"))).map(|n| {
                            format!(": the language reads a text with `T.{n}(text)`, and an `fn` of the program that has its name stands in its way: give yours another")
                        });
                        self.err(
                            line,
                            format!(
                                "{what} takes {} value(s) ({}), got {}{}",
                                params.len(),
                                takes(),
                                args.len(),
                                shadow.collect::<String>()
                            ),
                        );
                        return;
                    }
                },
            }
        }
        for p in params {
            let optional = fields && matches!(p.ty, Type::Optional(_));
            if !given.contains(&p.name.as_str()) && p.default.is_none() && !optional {
                self.err(
                    line,
                    format!("{what} is not given `{}` (it takes {})", p.name, takes()),
                );
            }
        }
    }

    /// `Sent(to: "ana", at: 3)`, or `Skipped`: a shape, given what it carries.
    fn shape_given(&mut self, name: &str, args: &[Expr], names: &[Option<String>], line: usize) {
        let Some((_, shape)) = self.f.variant(name) else {
            return;
        };
        let what = format!("`{}`", shape.tag());
        self.call_given(&what, &shape.params(), args, names, true, line);
    }

    /// What an arm takes names shapes that exist, and their parts.
    fn pattern(&mut self, p: &Pattern, line: usize) {
        let Pattern::Variant(name, parts) = p else {
            return;
        };
        let Some((decl, shape)) = self.f.variant(name) else {
            let hint = near(
                name,
                self.f
                    .types
                    .iter()
                    .flat_map(|t| t.variants.iter().map(|v| v.name.as_str())),
            );
            self.err(
                line,
                format!("`{name}` is not a shape of any enum{hint}. (A name an arm gives to what it takes begins with a small letter.)"),
            );
            return;
        };
        let carries: Vec<&str> = shape.fields.iter().map(|(f, _)| f.as_str()).collect();
        let in_order = parts.iter().filter(|(n, _)| n.is_none()).count();
        if in_order > 0
            && in_order + parts.iter().filter(|(n, _)| n.is_some()).count() > carries.len()
            || (in_order > 0 && in_order != carries.len() && parts.iter().all(|(n, _)| n.is_none()))
        {
            self.err(
                line,
                format!(
                    "`{}` of {} carries {}: take each in order (`_` for one that does not matter), or by name",
                    shape.tag(),
                    decl.name,
                    if carries.is_empty() {
                        "nothing".to_string()
                    } else {
                        carries.join(", ")
                    }
                ),
            );
        }
        let mut seen: Vec<&str> = vec![];
        for (i, (by_name, sub)) in parts.iter().enumerate() {
            let field = match by_name {
                Some(n) => {
                    if !carries.contains(&n.as_str()) {
                        self.err(
                            line,
                            format!(
                                "`{}` carries no `{n}` (it carries: {})",
                                shape.tag(),
                                carries.join(", ")
                            ),
                        );
                    }
                    Some(n.as_str())
                }
                None => carries.get(i).copied(),
            };
            if let Some(f) = field {
                if seen.contains(&f) {
                    self.err(
                        line,
                        format!("this arm takes `{f}` of `{}` twice", shape.tag()),
                    );
                }
                seen.push(f);
            }
            self.pattern(sub, line);
        }
    }

    /// An `fn` works a value out from what it is given: its inputs and
    /// their defaults, its `let`s, and nothing from around it. An `enum`
    /// names its shapes, each once in the program.
    fn fns_and_enums(&mut self) {
        let own = |f: &File, name: &str, but: &str| -> Option<&'static str> {
            if but != "rule" && f.rule(name).is_some() {
                Some("a rule")
            } else if but != "agent" && f.agent(name).is_some() {
                Some("an agent")
            } else if but != "fn" && f.func(name).is_some() {
                Some("an `fn`")
            } else if but != "type" && f.type_decl(name).is_some() {
                Some("a type")
            } else if f.workflow(name).is_some() {
                Some("a workflow")
            } else {
                None
            }
        };
        let mut seen = HashSet::new();
        for d in &self.f.fns {
            if !seen.insert(&d.name) {
                self.err(d.line, format!("fn `{}` is declared twice", d.name));
            }
            if crate::math::reserved(&d.name) {
                self.err(
                    d.line,
                    format!(
                        "`{}` is a function of the language: choose another name",
                        d.name
                    ),
                );
            }
            if let Some(what) = own(self.f, &d.name, "fn") {
                self.err(
                    d.line,
                    format!("fn `{}`: {what} has that name already", d.name),
                );
            }
            if self.f.variant(&d.name).is_some() {
                self.err(
                    d.line,
                    format!("fn `{}`: a shape of an enum has that name already", d.name),
                );
            }
            let mut inputs: HashSet<String> = HashSet::new();
            for p in &d.params {
                self.ty(&p.ty, d.line);
                if let Some(x) = &p.default {
                    self.names(x, &vec![inputs.clone()], &mut vec![], d.line);
                }
                if !inputs.insert(p.name.clone()) {
                    self.err(
                        d.line,
                        format!("fn `{}` has two inputs named `{}`", d.name, p.name),
                    );
                }
            }
            self.ty(&d.out, d.line);
            if d.method.is_none()
                && d.name
                    .rsplit("::")
                    .next()
                    .and_then(|n| n.chars().next())
                    .is_some_and(|c| c.is_uppercase())
            {
                self.err(
                    d.line,
                    format!(
                        "fn `{}`: an `fn` begins with a small letter; a capital begins a type or the shape of an enum",
                        d.name
                    ),
                );
            }
            for (name, _) in &d.body.lets {
                if inputs.contains(name) {
                    self.err(
                        d.line,
                        format!(
                            "`{name}` is an input of fn `{}`: give what the `let` names another name",
                            d.name
                        ),
                    );
                }
            }
            self.block_names(&d.body, &vec![inputs], &mut vec![], d.line);
        }
        let mut shapes: HashMap<&str, &str> = HashMap::new();
        for t in self
            .f
            .types
            .iter()
            .filter(|t| !t.variants.is_empty() && t.origin.is_none())
        {
            for v in &t.variants {
                let tag = v.tag();
                if !tag.chars().next().is_some_and(|c| c.is_uppercase()) {
                    self.err(
                        v.line,
                        format!("`{tag}` of enum `{}`: a shape begins with a capital letter, so that an arm can tell it from a name it gives", t.name),
                    );
                }
                match shapes.insert(v.name.as_str(), t.name.as_str()) {
                    Some(other) if other == t.name => self.err(
                        v.line,
                        format!("enum `{}` has two shapes named `{tag}`", t.name),
                    ),
                    Some(other) => self.err(
                        v.line,
                        format!("`{tag}` is a shape of `{other}` and of `{}`: a shape is named once in a program, since it is written with no enum before it", t.name),
                    ),
                    None => {}
                }
                if let Some(what) = own(self.f, &v.name, "") {
                    self.err(
                        v.line,
                        format!("`{tag}` of enum `{}`: {what} has that name already", t.name),
                    );
                }
                let mut fields = HashSet::new();
                for (f, ty) in &v.fields {
                    if f == "is" {
                        self.err(
                            v.line,
                            format!("`{tag}` cannot carry an `is`: that is where a value says which shape it is"),
                        );
                    }
                    if !fields.insert(f) {
                        self.err(v.line, format!("`{tag}` carries `{f}` twice"));
                    }
                    self.ty(ty, v.line);
                }
            }
        }
    }

    /// The agent an expression names, when that is all it is.
    fn an_agent(&self, e: &Expr, locals: &[String]) -> Option<String> {
        let name = match e {
            Expr::Var(n) if !locals.contains(n) => n,
            // An agent named alone is read as one made with nothing.
            Expr::Rule(n, given) if given.is_empty() => n,
            Expr::Agent(r) => &r.name,
            _ => return None,
        };
        self.f.agent(name).map(|a| a.name.clone())
    }

    /// Every name an expression reads was produced above it.
    fn names(&mut self, e: &Expr, scopes: &Scopes, locals: &mut Vec<String>, line: usize) {
        match e {
            Expr::Lit(_) => {}
            // `none`, where nothing was given that name.
            Expr::Var(n)
                if n == "none" && !locals.contains(n) && !scopes.iter().any(|s| s.contains(n)) => {}
            // Why it is undone, in an `undo`.
            Expr::Var(n)
                if self.undoing
                    && [crate::failure::REASON, crate::failure::STOPPED].contains(&n.as_str()) => {}
            Expr::Var(n)
                if !locals.contains(n)
                    && !scopes.iter().any(|s| s.contains(n))
                    && self.f.variant(n).is_some() =>
            {
                self.shape_given(n, &[], &[], line);
            }
            Expr::If(cond, then, els) => {
                self.names(cond, scopes, locals, line);
                self.block_names(then, scopes, locals, line);
                self.block_names(els, scopes, locals, line);
            }
            Expr::Match(of, arms, _) => {
                self.names(of, scopes, locals, line);
                for arm in arms {
                    let at = if arm.line > 0 { arm.line } else { line };
                    for p in &arm.pats {
                        self.pattern(p, at);
                    }
                    let before = locals.len();
                    locals.extend(arm.binds());
                    if let Some(g) = &arm.guard {
                        self.names(g, scopes, locals, at);
                    }
                    self.block_names(&arm.body, scopes, locals, at);
                    locals.truncate(before);
                }
            }
            Expr::Agent(AgentRef {
                name, args, names, ..
            }) if self.f.func(name).is_some() || self.f.variant(name).is_some() => {
                args.iter()
                    .for_each(|x| self.names(x, scopes, locals, line));
                match self.f.func(name) {
                    Some(d) => {
                        self.call_given(&format!("`{name}`"), &d.params, args, names, false, line)
                    }
                    None => self.shape_given(name, args, names, line),
                }
            }
            Expr::Rule(name, args)
                if self.f.func(name).is_some() || self.f.variant(name).is_some() =>
            {
                args.iter()
                    .for_each(|x| self.names(x, scopes, locals, line));
                match self.f.func(name) {
                    Some(d) => {
                        self.call_given(&format!("`{name}`"), &d.params, args, &[], false, line)
                    }
                    None => self.shape_given(name, args, &[], line),
                }
            }
            Expr::Var(n) => {
                if !locals.contains(n) && !scopes.iter().any(|s| s.contains(n)) {
                    let known: Vec<&str> = scopes
                        .iter()
                        .flatten()
                        .map(String::as_str)
                        .chain(locals.iter().map(String::as_str))
                        .collect();
                    // How a run of it does is read in a step of its own.
                    if self.f.workflow(n).is_some() {
                        self.err(line, format!("`{n}` is a workflow, not a value: `run {n}(...) -> x` plays it, and how a run of it does is read in a step of its own, `let s = {n}.status(id)`, then `s.alive`"));
                        return;
                    }
                    let mut hint = habits::value(n).unwrap_or_else(|| near(n, known.into_iter()));
                    // An agent, as a value, is written with its brackets.
                    if self.f.agent(n).is_some() {
                        hint = format!(": `{n}` is an agent; as a value it is written `{n}(...)`, with what it is given, or `{n}()`");
                    }
                    let read_in = self.f.texts.iter().find(|t| t.name == *n);
                    if let Some(ty) = read_in.and_then(|t| t.ty.as_ref()) {
                        let ty = crate::expr::type_name(ty);
                        hint = format!(": the steps of a workflow read what was imported, and an `fn` or a test is given it: `fn rate({n}: {ty}, ...)`, called with `rate({n}, ...)`");
                    } else if read_in.is_some() {
                        hint = format!(": the steps of a workflow read an imported text by its name; an `fn` and a test read one that is imported as a function, `import \"...\" as {n}()`, written `{n}()`");
                    }
                    if let Some(of) = crate::attributes::of_key(n) {
                        if self.f.asked.contains(n) {
                            self.err(line, crate::attributes::refused(of));
                            return;
                        }
                    }
                    // Work of a queue, kept over the runs, is no value.
                    if self.f.queue(n).is_some() {
                        self.err(line, format!("`{n}` is a queue, not a value: `for x in {n}.ready` goes through what is ready, `let f = {n}.figures()` reads how it stands (`f.open`, `f.ready`), and `let s = {n}.status(id)` how one item does (`s.state`)"));
                        return;
                    }
                    // The task is no value: what it hands in has a name.
                    if let Some(t) = crate::memory::tasks(self.f)
                        .into_iter()
                        .find(|t| t.name == *n)
                    {
                        hint = format!(
                            ": `{n}` is the task, and what it hands in is `{}`",
                            t.out_name
                        );
                    }
                    // A field whose name is written in quotes is read from
                    // the whole of the value.
                    if let Some(k) = hint
                        .strip_prefix(" (did you mean `")
                        .and_then(|h| h.strip_suffix("`?)"))
                        .filter(|k| crate::names::as_written(k) != *k)
                    {
                        hint = format!(" (did you mean `it.{}`?)", crate::names::as_written(k));
                    }
                    // One of that very name, elsewhere in the workflow, is
                    // meant before one that is spelled nearly so.
                    if hint.is_empty() || hint.contains("did you mean") {
                        hint = self.stays_inside(n, line).unwrap_or(hint);
                    }
                    match self.no_shape(n) {
                        Some(why) => self.err(line, why),
                        None => self.err(
                            line,
                            format!("`{n}` is read before anything produces it{hint}"),
                        ),
                    }
                }
            }
            Expr::Str(parts) => {
                for p in parts {
                    if let Part::Expr(x) = p {
                        self.names(x, scopes, locals, line);
                    }
                }
            }
            Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => self.names(o, scopes, locals, line),
            Expr::Binary(l, _, r) => {
                self.names(l, scopes, locals, line);
                self.names(r, scopes, locals, line);
            }
            Expr::List(items) | Expr::Tuple(items) => items
                .iter()
                .for_each(|x| self.names(x, scopes, locals, line)),
            Expr::Agent(r) => self.agent_made(&r.name, &r.args, &r.names, scopes, locals, line),
            Expr::Rule(name, args)
                if self.f.rule(name).is_none() && self.f.agent(name).is_some() =>
            {
                self.agent_made(name, args, &[], scopes, locals, line)
            }
            Expr::Rule(name, args) if name == crate::expr::PREVIOUS => {
                if let Some(why) = self.previous_refused(args) {
                    self.err(line, why);
                }
            }
            // The types pass says whether it is there to be read.
            Expr::Rule(name, _) if name == crate::expr::WORK => {}
            Expr::Rule(name, args) if crate::expr::is_built_in(name) => {
                let f = crate::math::function(name).expect("just asked");
                if let Some(why) = crate::staff::no_ranks(self.f, name) {
                    self.err(line, why);
                }
                if args.len() != f.params.len() {
                    let takes: Vec<&str> = f.params.iter().map(|p| p.0).collect();
                    self.err(
                        line,
                        format!(
                            "`{name}` takes {} ({}), got {}",
                            takes.len(),
                            takes.join(", "),
                            args.len()
                        ),
                    );
                }
                args.iter()
                    .for_each(|x| self.names(x, scopes, locals, line));
            }
            Expr::Rule(name, args) => {
                match self.f.rule(name) {
                    None => {
                        let hint = near(
                            name,
                            self.f
                                .rules
                                .iter()
                                .map(|r| r.name.as_str())
                                .chain(self.f.fns.iter().map(|d| d.name.as_str()))
                                .chain(
                                    self.f
                                        .types
                                        .iter()
                                        .flat_map(|t| t.variants.iter().map(|v| v.name.as_str())),
                                ),
                        );
                        let hint = habits::called(name)
                            .filter(|_| hint.is_empty())
                            .unwrap_or(hint);
                        match self.no_shape(name).or_else(|| self.own_step(name)) {
                            Some(why) => self.err(line, why),
                            None => self.err(
                                line,
                                format!("`{name}(...)`: no rule, `fn` or shape of an enum has that name{hint}"),
                            ),
                        }
                    }
                    Some(r) if r.params.len() != args.len() => self.err(
                        line,
                        format!(
                            "rule `{name}` takes {} value(s), got {}",
                            r.params.len(),
                            args.len()
                        ),
                    ),
                    Some(_) => {}
                }
                args.iter()
                    .for_each(|x| self.names(x, scopes, locals, line));
            }
            Expr::Check(tool, args) => {
                if !self.in_ensure {
                    self.err(
                        line,
                        format!("`check {tool}(...)` calls a tool: it belongs in an `ensure`"),
                    );
                }
                if !self.tools.contains(tool.as_str()) {
                    let hint = match crate::builtin::names().contains(&tool.as_str()) {
                        true => format!(": the engine brings it, `use tools {{ {tool} }}`"),
                        false => near(tool, self.tools.iter().copied()),
                    };
                    let m = format!("`check {tool}`: tool is not imported{hint}");
                    self.err(line, m);
                }
                self.on_account(tool, &format!("`check {tool}`"), scopes, line);
                // Held to the tool's contract, like a `call`.
                if let Some(t) = self.f.contract(tool) {
                    for (name, _) in &t.inputs {
                        if !args.iter().any(|(n, _)| n == name) && !t.optional.contains(name) {
                            self.err(line, format!("`check {tool}` needs `{name}`"));
                        }
                    }
                    for (name, _) in args {
                        if !t.inputs.iter().any(|(n, _)| n == name) {
                            let known: Vec<&str> =
                                t.inputs.iter().map(|(n, _)| n.as_str()).collect();
                            self.err(
                                line,
                                format!(
                                    "`check {tool}` takes no `{name}` (it takes: {})",
                                    known.join(", ")
                                ),
                            );
                        }
                    }
                }
                args.iter()
                    .for_each(|(_, x)| self.names(x, scopes, locals, line));
            }
            Expr::Struct(name, items) => {
                if !name.is_empty() && !self.types.contains(name.as_str()) {
                    self.err(
                        line,
                        match name.as_str() {
                            "Json" => "a `Json` value is written out as the map it is: `Map { \"title\": \"x\", \"n\": 1 }`, where a `Json` is expected".to_string(),
                            _ => format!("type `{name}` is not declared"),
                        },
                    );
                }
                for it in items {
                    match it {
                        StructItem::Spread(x) | StructItem::Field(_, x) => {
                            self.names(x, scopes, locals, line)
                        }
                    }
                }
            }
            // `shop.look_up(...)` in a value: a tool, by the name of its set.
            Expr::Call(o, method, _)
                if matches!(&**o, Expr::Var(n) if !locals.contains(n)
                    && !scopes.iter().any(|s| s.contains(n))
                    && self.f.tools.iter().any(|t| t.name == *n))
                    && self.f.contract(method).is_some() =>
            {
                if let Some(why) = self.own_step(method) {
                    self.err(line, why);
                }
            }
            Expr::Call(o, method, args) => {
                let lambda = matches!(args.as_slice(), [Arg::Lambda(..)]);
                let value = matches!(args.as_slice(), [Arg::Expr(_)]);
                if let ("slice", Some(Arg::Expr(Expr::Lit(n)))) = (method.as_str(), args.first()) {
                    if n.as_i64().is_some_and(|n| n < 1) {
                        self.err(
                            line,
                            format!("`.slice` counts from 1, not {n}: `.slice(1, 7)` is the first seven"),
                        );
                    }
                }
                match method.as_str() {
                    "all" | "any" | "filter" | "map" if lambda => {}
                    "all" | "any" | "filter" => self.err(line, format!("`.{method}` takes a condition: `.{method}(x => ...)`")),
                    "map" => self.err(line, "`.map` takes what each item becomes: `.map(x => ...)`".into()),
                    "find" | "position" | "sum_by" | "max_by" | "min_by" | "sort_by" | "flat_map" | "filter_map" | "group_by" | "take_while" | "skip_while" | "unique_by" | "partition" if lambda => {}
                    "flat_map" | "filter_map" | "group_by" | "take_while" | "skip_while" | "unique_by" | "partition" => self.err(line, format!("`.{method}` takes `x => ...`: `.{method}(x => ...)`")),
                    "zip" if value => {}
                    "zip" => self.err(line, "`.zip` takes the other list: `.zip(other)`".into()),
                    "sum_by" | "max_by" | "min_by" | "sort_by" | "position" => self.err(line, format!("`.{method}` takes what each item gives: `.{method}(x => ...)`")),
                    "count" if lambda => {}
                    "count" => self.err(line, "`.count` takes a condition: `.count(x => ...)`".into()),
                    "or" | "split" | "take" | "skip" | "first_words" | "pieces" | "section" if value => {}
                    "pieces" if matches!(args.as_slice(), [Arg::Expr(_), Arg::Expr(_)]) => {}
                    "pieces" => self.err(line, "`.pieces` takes how many words a piece may hold, and perhaps how many of the piece before it says again: `.pieces(800)`, `.pieces(800, 80)`".into()),
                    "or" | "split" | "take" | "skip" | "first_words" | "section" => self.err(line, format!("`.{method}` takes one value")),
                    "replace" if matches!(args.as_slice(), [Arg::Expr(_), Arg::Expr(_)]) => {}
                    "replace" => self.err(line, "`.replace` takes what to find and what to put: `.replace(\"a\", \"b\")`".into()),
                    "join" if value => {}
                    "join" => self.err(line, "`.join` takes what goes between the items: `.join(\", \")`".into()),
                    "contains" | "starts_with" | "ends_with" | "at" if value => {}
                    "at" => self.err(line, "`.at` takes a number: `.at(1)` is the first".into()),
                    "contains" | "starts_with" | "ends_with" => {
                        self.err(line, format!("`.{method}` takes one value"))
                    }
                    // A method of the program: which one, and whether the
                    // value has it, is for the types to say.
                    _ if !self.f.methods(method).is_empty()
                        || self
                            .f
                            .traits
                            .iter()
                            .any(|t| t.methods.iter().any(|m| &m.name == method)) =>
                    {
                        if lambda || args.iter().any(|a| matches!(a, Arg::Lambda(..))) {
                            self.err(
                                line,
                                format!("`.{method}(...)` is a method of the program: it is given values, not `x => ...`"),
                            );
                        }
                    }
                    // `.matches(r"\\d+")`: a pattern written in the program is
                    // read now, not when the run reaches it.
                    m if crate::members::PATTERNS.contains(&m)
                        && !args.iter().any(|a| matches!(a, Arg::Lambda(..))) =>
                    {
                        if let Some(Arg::Expr(Expr::Str(parts))) = args.first() {
                            // `matches("^[0-9]{4}")`: in an ordinary text the
                            // braces hold a value, and the pattern would be
                            // looked for as `^[0-9]4`.
                            let count = parts.iter().find_map(|p| match p {
                                crate::ast::Part::Expr(Expr::Lit(v)) if v.is_number() => Some(v),
                                _ => None,
                            });
                            if let Some(n) = count {
                                self.err(
                                    line,
                                    format!("`.{m}`: `{{{n}}}` in an ordinary text is the value {n}, not a count of a pattern: write the pattern as a raw text, `r\"...{{{n}}}\"`"),
                                );
                            }
                            if let [crate::ast::Part::Lit(p)] = parts.as_slice() {
                                let p = crate::lexer::braces(p);
                                if let Err(e) = crate::members::pattern(&p) {
                                    self.err(line, format!("`.{m}`: {e}"));
                                }
                            }
                        }
                    }
                    // A duration written out, and one a step waits.
                    crate::span::WRITTEN | crate::span::MS => {}
                    // A list made a map: `pairs.to_map`, `xs.to_map(x => key)`.
                    "to_map" if lambda || args.is_empty() => {}
                    "to_map" => self.err(line, "`.to_map` makes a map of a list of (key, value) pairs, `pairs.to_map`, or of each item under the key it gives, `xs.to_map(x => x.name)`".into()),
                    "map_values" if lambda => {}
                    "map_values" => self.err(line, "`.map_values` takes what each value becomes: `.map_values(v => ...)`".into()),
                    // The methods of a map: whether this value is one, and
                    // what they are given, is for the types to say.
                    m if crate::maps::has_method(m)
                        && !args.iter().any(|a| matches!(a, Arg::Lambda(..))) => {}
                    // Nor is what a `Json` is asked, `page.kind()`.
                    m if args.is_empty() && crate::json::BARE.contains(&m) => {}
                    // Nor is the jq program it is asked with. `{sku}` in an
                    // ordinary text is a value, and not what jq makes of it.
                    m if crate::json::JQ.contains(&m) => {
                        if let Some(Arg::Expr(Expr::Str(parts))) = args.first() {
                            if parts.iter().any(|p| matches!(p, crate::ast::Part::Expr(_))) {
                                self.err(line, crate::json::raw(m));
                            }
                        }
                    }
                    // `s.len()`: written with brackets or without.
                    _ if args.is_empty() && crate::members::FIELDS.contains(&method.as_str()) => {}
                    // `.to_cents()`, `.clamp(0, 10)`: a member of the
                    // language's values; whether this value has it, and
                    // what it is given, is for the types to say.
                    _ if crate::members::known(method)
                        && !args.iter().any(|a| matches!(a, Arg::Lambda(..))) => {}
                    // A method another member writes, found by its name and
                    // left out of what this program takes: whose, and why.
                    // Nothing here says the value's type, so each one of the
                    // name is said (two members may each have one left out,
                    // for two types); with a program method of the name, the
                    // types say it, by the value's type.
                    _ if self.f.left_out.iter().any(|l| l.methods.contains(method)) => {
                        let whose: Vec<String> = self
                            .f
                            .left_out
                            .iter()
                            .filter(|l| l.methods.contains(method))
                            .map(|l| format!("`{}` writes one for `{}`: {}", l.member, l.of, l.why))
                            .collect();
                        self.err(
                            line,
                            format!(
                                "`.{method}(...)` does not exist here, left out of what this program takes: {}",
                                whose.join("; ")
                            ),
                        )
                    }
                    _ if self.f.fns.iter().any(|d| d.method.is_some()) => {
                        let mut has: Vec<&str> = self
                            .f
                            .fns
                            .iter()
                            .filter_map(|d| d.method.as_ref().map(|m| m.name.as_str()))
                            .collect();
                        has.sort();
                        has.dedup();
                        self.err(
                            line,
                            format!(
                                "`.{method}(...)` does not exist{}: the program has {}, and the language all, any, at, contains, count, starts_with, ends_with, filter, map, join, or, replace, skip, split, take, and the `.to_*` and `.is_*` of texts, numbers and lists",
                                match near(method, has.iter().copied()) {
                                    own if !own.is_empty() => own,
                                    _ => crate::members::hint(None, method),
                                },
                                has.join(", ")
                            ),
                        )
                    }
                    _ if self.an_agent(o, locals).is_some() => {
                        let agent = self.an_agent(o, locals).unwrap_or_default();
                        self.err(
                            line,
                            format!("`{agent}` is an agent, and is not asked for `.{method}(...)`: what a model does is a task, `task reply -> answer: Text {{ by: {agent}  goal: \"...\" }}`"),
                        )
                    }
                    // `analyses.status("x")`: what a queue holds is read in a
                    // test as a list of its items.
                    _ if matches!(&**o, Expr::Var(q) if self.f.queues.iter().any(|d| &d.name == q)) => {
                        let Expr::Var(q) = &**o else { return };
                        if method == "status" {
                            self.err(line, format!("`{q}.status(...)` is a step of its own, which looks at the queue as it stands: `let s = {q}.status(id)`, then `s.state`; for several, `let all = for id in ids {{ let s = {q}.status(id)  yield s.state }}`; a test reads `{q}` as a list of its items (`{q}.filter(x => ...).first.state`)"));
                            return;
                        }
                        self.err(
                            line,
                            format!("a queue has no `.{method}(...)`: a test reads `{q}` as a list of its items, each with its own fields and `.state`, `.reason`, `.attempts`: `{q}.filter(x => ...).first.state`, `{q}.len`"),
                        )
                    }
                    // Said of its name.
                    _ if matches!(&**o, Expr::Var(w) if self.f.workflow(w).is_some()) => {}
                    _ if matches!(method.as_str(), "first" | "last") => {
                        let several = if method == "last" { "take_last" } else { "take" };
                        self.err(
                            line,
                            format!("`.{method}` is one item, and takes nothing: so many of them are `.{several}(20)`, and of a text `.{method}_chars(20)`"),
                        )
                    }
                    _ if !crate::members::hint(None, method).is_empty() => self.err(
                        line,
                        format!("`.{method}(...)` does not exist{}", crate::members::hint(None, method)),
                    ),
                    _ => self.err(
                        line,
                        format!("`.{method}(...)` does not exist: a text has len, words, upper, lower, trim, lines, split, replace, contains, starts_with, ends_with; a list has len, first, last, at, sum, sort, reverse, unique, contains, all, any, count, filter, map, join, take, skip, to_map; a map has get, has, keys, values, entries, len, with, without, merge, map_values, filter; any value has or; and there are the `.to_*` and `.is_*` of texts, numbers and lists (to_int, to_cents, to_date, to_money, is_empty, is_digits, abs, clamp, ...). Those that take nothing are written with `()` or without"),
                    ),
                }
                self.names(o, scopes, locals, line);
                for a in args {
                    match a {
                        Arg::Expr(x) => self.names(x, scopes, locals, line),
                        Arg::Lambda(p, body) => {
                            locals.push(p.clone());
                            self.names(body, scopes, locals, line);
                            locals.pop();
                        }
                    }
                }
            }
        }
    }

    /// `pass fine to manager`: whom it goes to is a role, or is worked out.
    fn moves_work(&mut self, m: &crate::ast::Moves, k: &Keep, scopes: &mut Vec<HashSet<String>>) {
        use crate::ast::MoveTo;
        let label = k.label();
        let known = |scopes: &[HashSet<String>], w: &str| scopes.iter().any(|s| s.contains(w));
        let role = m.to.as_ref().and_then(|t| t.role(&self.f.roles));
        match &m.to {
            Some(MoveTo::One(Expr::Var(w))) if role.is_some() => {
                if known(scopes, w) {
                    self.err(
                        k.line,
                        format!("`{label} to {w}`: `{w}` is a role, and a name here too: the person it holds is `\"{{{w}}}\"`"),
                    );
                }
            }
            Some(MoveTo::One(Expr::Var(w)))
                if !known(scopes, w)
                    && self.f.texts.iter().all(|t| t.name != *w)
                    && !self.f.context.contains(w) =>
            {
                let hint = near(w, self.f.roles.iter().map(String::as_str));
                self.err(
                    k.line,
                    format!("`{label} to {w}`: there is no role `{w}`{hint}, and nothing here is called so: a person is named by a text, `to \"{w}\"`"),
                );
                return;
            }
            Some(MoveTo::Role(r, _)) => self.role(r, k.line),
            _ => {}
        }
        if let (Some((r, people)), Some(q)) = (role, m.queue().and_then(|q| self.f.queue(q))) {
            if !people.is_empty() {
                self.err(
                    k.line,
                    format!("`{label} ... to {r}(...)`: an item goes to one person, `to \"ana\"`, or to a role of `{}` for any of them to take, `to {r}`", q.name),
                );
            } else if !q.people.is_empty() && !q.people.iter().any(|x| x == r) {
                self.err(
                    k.line,
                    format!(
                        "`{label} ... to {r}`: `{}` is for {}",
                        q.name,
                        q.people.join(", ")
                    ),
                );
            }
        }
        for e in m.exprs() {
            if matches!((&m.to, role), (Some(MoveTo::One(to)), Some(_)) if std::ptr::eq(to, e)) {
                continue;
            }
            self.names(e, scopes, &mut vec![], k.line);
        }
    }

    /// A step that asks how the run of a workflow stands, stops it or says
    /// something to it: there is such a workflow, whose runs are begun, and
    /// whoever may start this one may do that to it.
    fn reaches(
        &mut self,
        (line, what): (usize, &str),
        how: Reach,
        workflow: &str,
        inh: &Inherited<'a>,
    ) {
        let Some(w) = self.f.workflow(workflow) else {
            let hint = near(workflow, self.f.workflows.iter().map(|w| w.name.as_str()));
            let queue = match how {
                Reach::See => ", nor a queue",
                _ => "",
            };
            return self.err(
                line,
                format!("`{what}`: `{workflow}` is no workflow{queue}{hint}"),
            );
        };
        if let Some(why) = w.not_startable() {
            return self.err(
                line,
                format!("`{what}`: no run of `{workflow}` is begun on its own: {why}"),
            );
        }
        let Some(acc) = &w.body.access else { return };
        let (who, verb): (Vec<&String>, &str) = match how {
            Reach::See if acc.watch.is_empty() => return,
            Reach::See => (
                acc.watch
                    .iter()
                    .chain(&acc.run)
                    .chain(&acc.decide)
                    .collect(),
                "see how it stands",
            ),
            Reach::Tell => (acc.who("tell"), "speak to its agents"),
            Reach::Stop => (acc.who("cancel"), "stop it"),
        };
        if who.is_empty() {
            return;
        }
        let mine = inh.access.map(|a| a.run.as_slice()).unwrap_or(&[]);
        let outside = mine.iter().find(|r| !who.contains(r));
        if mine.is_empty() || outside.is_some() {
            let mut names: Vec<&str> = vec![];
            for r in &who {
                if !names.contains(&r.as_str()) {
                    names.push(r);
                }
            }
            let who = names;
            self.err(
                line,
                format!(
                    "`{what}`: only {} may {verb}, but this workflow can be started by {}",
                    who.join(", "),
                    outside.map(String::as_str).unwrap_or("anyone")
                ),
            );
        }
    }

    /// `one per user` and `shows State`: what a workflow says of its runs.
    fn of_its_runs(&mut self) {
        fn shown(steps: &[Step], out: &mut Vec<usize>) {
            for s in steps {
                match s {
                    Step::Keep(k) if matches!(k.op, crate::ast::KeepOp::Show { .. }) => {
                        out.push(k.line)
                    }
                    Step::Workflow(w) => shown(&w.body.steps, out),
                    _ => {}
                }
                s.blocks().into_iter().for_each(|b| shown(b, out));
            }
        }
        fn nested<'a>(steps: &'a [Step], out: &mut Vec<&'a Workflow>) {
            for s in steps {
                if let Step::Workflow(w) = s {
                    out.push(w);
                    nested(&w.body.steps, out);
                }
                s.blocks().into_iter().for_each(|b| nested(b, out));
            }
        }
        /// The workflows played inside a run: by `run`, or as an agent's tool.
        fn parts<'a>(steps: &'a [Step], out: &mut Vec<(&'a str, usize, String)>) {
            for s in steps {
                match s {
                    Step::Run(r) if !r.background => {
                        out.push((&r.target, r.line, format!("`run {}(...)`", r.target)))
                    }
                    Step::Task(t) => {
                        let tools = t.tools.iter();
                        out.extend(tools.map(|n| (n.as_str(), t.line, format!("`tools: [{n}]`"))))
                    }
                    Step::Workflow(w) => parts(&w.body.steps, out),
                    _ => {}
                }
                s.blocks().into_iter().for_each(|b| parts(b, out));
            }
        }
        for w in &self.f.workflows {
            let mut said = vec![];
            shown(&w.body.steps, &mut said);
            match (&w.body.shows, said.first()) {
                (Some((_, line)), None) => self.err(
                    *line,
                    format!("`{}` says what its runs show, and never shows it: `show ...` where it changes", w.name),
                ),
                (None, Some(line)) => self.err(
                    *line,
                    format!("`show`: say of what type, in the settings of `{}`: `shows State`, or `shows Text`", w.name),
                ),
                (Some((ty, line)), Some(_)) => self.ty(ty, *line),
                _ => {}
            }
            for r in &w.body.requires {
                let known: HashSet<String> = (w.params.iter().map(|p| p.name.clone()))
                    .chain(["today".to_string()])
                    .collect();
                let mut read = vec![];
                crate::expr::reads(&r.on, &mut vec![], &mut read);
                if !read.iter().any(|n| w.params.iter().any(|p| &p.name == n)) {
                    self.err(r.line, format!(
                        "`require {}`: it reads no input of `{}`: it says what the inputs must meet for a run to begin",
                        r.src, w.name));
                }
                let scopes = vec![known];
                self.names(&r.on, &scopes, &mut vec![], r.line);
                self.names(&r.says, &scopes, &mut vec![], r.line);
            }
            if let Some((e, c)) = w.body.budget.as_ref().and_then(|b| b.worked_out()) {
                let known = w.params.iter().map(|p| p.name.clone()).collect();
                self.names(e, &vec![known], &mut vec![], c.line);
            }
            if let Some(one) = &w.body.one_per {
                if let Some(why) = w.not_startable() {
                    self.err(one.line, format!("`one per {}`: {why}", one.src));
                }
                let known: HashSet<String> = w.params.iter().map(|p| p.name.clone()).collect();
                let mut read = vec![];
                crate::expr::reads(&one.on, &mut vec![], &mut read);
                // A text written out is meant so: one run of it at a time.
                let fixed = matches!(one.on, Expr::Str(_));
                if !fixed && !read.iter().any(|n| known.contains(n)) {
                    self.err(one.line, format!(
                        "`one per {}`: it reads no input of `{}`: say what each run is of by an input, or, for one run of `{}` at a time whatever it is given, by a name, `one per \"{}\"`",
                        one.src, w.name, w.name, w.name));
                }
                self.names(&one.on, &vec![known], &mut vec![], one.line);
                if let Some(l) = w.body.listens.iter().find(|l| l.gathers()) {
                    self.err(one.line, match l.and.is_empty() {
                        true => format!(
                            "`one per {}`: `on signal {} gather ...` gives a run many signals at once, and those may be of several: without `gather`, each goes to the run of what it is of",
                            one.src, l.signal),
                        false => format!(
                            "`one per {}`: `on signal {}` begins a run for each set that has come, whether one lives for it or not: have it `spawn` a workflow that is `one per {}`",
                            one.src, l.said(), one.src),
                    });
                }
            }
            let mut played = vec![];
            parts(&w.body.steps, &mut played);
            // What a run shows is one thing: that of a workflow played in it,
            // however deep, is of the type this one says.
            if let Some((mine, _)) = &w.body.shows {
                let find = |n: &str| self.f.workflow(n).or_else(|| self.f.offered_workflow(n));
                let mut wrong = vec![];
                for (name, line, how) in &played {
                    let mut seen: Vec<&str> = vec![];
                    let mut left = vec![*name];
                    while let Some(of) = left.pop().and_then(find) {
                        if seen.contains(&of.name.as_str()) {
                            continue;
                        }
                        seen.push(&of.name);
                        if let Some((theirs, _)) = of.body.shows.as_ref().filter(|(t, _)| t != mine)
                        {
                            wrong.push((
                                *line,
                                how.clone(),
                                of.name.clone(),
                                crate::expr::type_name(theirs),
                            ));
                            break;
                        }
                        let mut inner = vec![];
                        parts(&of.body.steps, &mut inner);
                        left.extend(inner.iter().map(|(n, ..)| *n));
                    }
                }
                let mine = crate::expr::type_name(mine);
                for (line, how, name, theirs) in wrong {
                    self.err(line, format!(
                        "{how} plays `{name}` as a part of this run, which shows {theirs}, and `{0}` shows {mine}: a run shows one thing, of one type. Give both the same type, or begin a run of its own with `spawn`",
                        w.name));
                }
            }
            for (name, line, how) in played {
                let of = self
                    .f
                    .workflow(name)
                    .or_else(|| self.f.offered_workflow(name));
                let Some((of, one)) = of.and_then(|x| x.body.one_per.as_ref().map(|o| (x, o)))
                else {
                    continue;
                };
                self.err(line, format!(
                    "{how} plays `{}` as a part of this run, and `{}` is `one per {}`: only a run of its own is counted, hears what comes for it, and can be asked how it stands. Begin one with `spawn {}(...) -> id`, and hear from it by a signal; or take `one per` out, and hold a `lock` around its steps (`hold`) to keep two apart",
                    of.name, of.name, one.src, of.name));
            }
            let mut inner = vec![];
            nested(&w.body.steps, &mut inner);
            for n in inner {
                if let Some(one) = &n.body.one_per {
                    self.err(one.line, format!(
                        "`one per {}`: `{}` is played inside a run of `{}`, and has no run of its own: write it where runs are begun",
                        one.src, n.name, w.name));
                }
                if let Some(l) = n.body.ready_listens.first() {
                    self.err(
                        l.line,
                        "work that is ready begins a run: `on ready` goes in a workflow of the file, not in one nested in another".into(),
                    );
                }
                if let Some(l) = n.body.when_listens.first() {
                    self.err(
                        l.line,
                        format!("`{} {}` begins a run: it goes in a workflow of the file, not in one nested in another", l.word(), l.src),
                    );
                }
                if let Some((_, line)) = &n.body.depth {
                    self.err(*line, format!(
                        "`depth`: `{}` stands in `{}`, where nothing can run it by its name, itself neither: a workflow that runs itself is one of the file",
                        n.name, w.name));
                }
                if let Some((_, line)) = &n.body.shows {
                    self.err(*line, format!(
                        "`{}` is played inside a run of `{}`, which is what shows: `shows` goes in the settings of `{}`",
                        n.name, w.name, w.name));
                }
            }
        }
    }
}

/// What a step gives the name `n`, and how a test says what that step gives:
/// for a test that writes it as a `given`.
fn said_by(all: &[Workflow], n: &str) -> Option<String> {
    fn of(steps: &[Step], n: &str) -> Option<String> {
        steps.iter().find_map(|s| match s {
            Step::Task(t) if t.out_name == n => Some(format!(
                "what the task `{0}` hands in: `task {0} returns ...`",
                t.name
            )),
            Step::Call(c) if c.out_name == n => Some(format!(
                "what the tool `{0}` answers: `tool {0} returns ...`",
                c.tool
            )),
            Step::Ask(a) if a.out_name == n => Some(format!(
                "what a person answers: `answer {n} with approve as {}`",
                a.role
            )),
            Step::Workflow(w) => of(&w.body.steps, n),
            s => s.blocks().into_iter().find_map(|b| of(b, n)),
        })
    }
    all.iter().find_map(|w| of(&w.body.steps, n))
}
