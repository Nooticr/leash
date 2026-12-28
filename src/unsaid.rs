//! What a program leaves to the engine. A short program is short because
//! it does not say who does a task, what its result is held to, or what
//! happens when it fails: the engine has a rule for each. A reader of the
//! file alone cannot read those rules in it, so `leash explain` begins by
//! saying them, for this program, in the order it is written.

use crate::ast::{Action, Ensure, File, Hook, Step, Task, Workflow, UNLIMITED};
use crate::expr;
use crate::runtime::yields_read;

/// The rules, as lines to print.
pub fn unsaid(file: &File) -> Vec<String> {
    let mut out = vec![
        "every task".to_string(),
        "    the model is sent the task's goal, the values the goal names, the checks in words"
            .to_string(),
        "    and the shape of what to hand in (below, word for word, as the tests play it)"
            .to_string(),
        "    an answer is refused when it is not of the task's type (another shape, a value its"
            .to_string(),
        "    type does not list, a text with nothing in it) or when an `ensure` does not hold"
            .to_string(),
        "    a refused answer is said back to the model with the reason, and that attempt is over"
            .to_string(),
    ];
    for w in &file.workflows {
        workflow(file, w, &[], None, 0, &mut out);
    }
    out
}

/// The `on fail` of the workflows around a step, the nearest first, each
/// with the workflow's name and whether it is the step's own workflow.
type Level<'a> = (&'a str, &'a [Action], bool);

fn workflow<'a>(
    file: &'a File,
    w: &'a Workflow,
    around: &[Level<'a>],
    outer_agent: Option<&str>,
    depth: usize,
    out: &mut Vec<String>,
) {
    let pad = "  ".repeat(depth);
    let mut levels: Vec<Level<'a>> = w
        .body
        .hooks
        .iter()
        .rev()
        .filter_map(|h| match h {
            Hook::OnFail(acts, _) => Some((w.name.as_str(), acts.as_slice(), true)),
            _ => None,
        })
        .collect();
    levels.extend(around.iter().map(|(n, a, _)| (*n, *a, false)));
    // A workflow that names no agent goes on with the one around it.
    let agent = w
        .body
        .agents
        .first()
        .map(|a| a.name.clone())
        .or_else(|| outer_agent.map(String::from));
    out.push(String::new());
    out.push(match (&agent, w.body.agent_unsaid) {
        (Some(a), true) => format!(
            "{pad}workflow {}: no `agent:` written, its tasks are done by `{a}`, the program's only agent",
            w.name
        ),
        _ => format!("{pad}workflow {}", w.name),
    });
    let mut notes: Vec<(Vec<String>, Vec<String>)> = vec![];
    steps(
        file,
        &w.body.steps,
        agent.as_deref(),
        &levels,
        depth + 1,
        &mut notes,
        out,
    );
    flush(depth + 1, &mut notes, out);
}

/// Tasks that follow each other with the same things left unsaid are said
/// together.
fn flush(depth: usize, notes: &mut Vec<(Vec<String>, Vec<String>)>, out: &mut Vec<String>) {
    let pad = "  ".repeat(depth);
    for (names, lines) in notes.drain(..) {
        out.push(format!("{pad}{}", names.join(", ")));
        for l in lines {
            out.push(format!("{pad}    {l}"));
        }
    }
}

fn steps<'a>(
    file: &'a File,
    list: &'a [Step],
    agent: Option<&str>,
    policy: &[Level<'a>],
    depth: usize,
    notes: &mut Vec<(Vec<String>, Vec<String>)>,
    out: &mut Vec<String>,
) {
    let pad = "  ".repeat(depth);
    for s in list {
        match s {
            Step::Task(t) => {
                let lines = task(file, t, agent, policy);
                match notes.last_mut() {
                    Some((names, same)) if *same == lines => names.push(t.name.clone()),
                    _ => notes.push((vec![t.name.clone()], lines)),
                }
            }
            Step::Workflow(w) => {
                flush(depth, notes, out);
                workflow(file, w, policy, agent, depth, out);
            }
            Step::For(f) if f.again.is_some() => {
                flush(depth, notes, out);
                out.push(format!("{pad}{}", f.called()));
                out.extend(piece(f).into_iter().map(|l| format!("{pad}    {l}")));
                if f.held_run().is_none() {
                    let mut inner = vec![];
                    steps(file, &f.steps, agent, policy, depth + 1, &mut inner, out);
                    flush(depth + 1, &mut inner, out);
                }
            }
            Step::For(f) => {
                flush(depth, notes, out);
                out.push(format!(
                    "{pad}for {} in …{}{}{}{}",
                    f.var,
                    if f.coming { " as it comes" } else { "" },
                    f.parallel
                        .as_ref()
                        .map(|n| format!(" parallel {n}"))
                        .unwrap_or_default(),
                    f.first
                        .as_ref()
                        .map(|_| format!(" first {}", f.first_src))
                        .unwrap_or_default(),
                    f.isolated
                        .as_ref()
                        .map(|n| {
                            let trip = match f.trip.is_empty() {
                                true => String::new(),
                                false => format!(" {}", crate::ast::trip_said(&f.trip)),
                            };
                            format!(" isolated as {n}{trip}")
                        })
                        .unwrap_or_default()
                ));
                match (&f.parallel, &f.isolated) {
                    (Some(n), Some(name)) => {
                        out.push(format!("{pad}    up to {n} items at a time; what they yield is kept in the order of the list,"));
                        out.push(format!("{pad}    whichever ends first; an item that fails is set aside, the others go on, and `{name}` lists (position, reason)"));
                    }
                    (None, Some(name)) => out.push(format!(
                        "{pad}    one item after the other; an item that fails is set aside, the others go on, and `{name}` lists (position, reason)"
                    )),
                    (Some(n), None) => {
                        out.push(format!("{pad}    up to {n} items at a time; what they yield is kept in the order of the list,"));
                        out.push(format!("{pad}    whichever ends first; once an item fails, no new one begins and the loop fails"));
                    }
                    (None, None) if f.coming => {
                        out.push(format!("{pad}    one piece after the other, each as soon as it is written, before any check of the answer;"));
                        out.push(format!("{pad}    when the answer is refused, from the first piece that differs on the new ones are played; once one fails, the loop and the task fail"));
                    }
                    (None, None) => out.push(format!(
                        "{pad}    one item after the other, in the order of the list; once an item fails, the loop fails"
                    )),
                }
                if f.first.is_some() {
                    out.push(format!("{pad}    it ends once so many items have yielded something; those still under way are stopped"));
                }
                if f.isolated.is_some() {
                    if f.trip.is_empty() {
                        out.push(format!("{pad}    however many fail, each is set aside: no failure stops the loop"));
                    }
                    for t in &f.trip {
                        use crate::ast::TripAt;
                        let n = &t.n;
                        let when = match t.at {
                            TripAt::InARow => format!("{n} failing in a row"),
                            TripAt::InAll => format!("{n} failing in all"),
                            TripAt::Share if t.over => {
                                format!("{n}% of those that ended failing, once five have")
                            }
                            TripAt::Share => format!("once five have ended, {n}% of them failing"),
                            TripAt::ShareOfAll => format!("{n}% of all its items failing"),
                        };
                        let when = match t.over {
                            true => format!("more than {when}"),
                            false => when,
                        };
                        out.push(format!("{pad}    but {when}, counted in the order of the list, stop it: no item after is begun and the run fails"));
                    }
                }
                let mut inner = vec![];
                steps(file, &f.steps, agent, policy, depth + 1, &mut inner, out);
                flush(depth + 1, &mut inner, out);
            }
            Step::Repeat(r) => {
                flush(depth, notes, out);
                if r.unbounded {
                    out.push(format!("{pad}repeat until {}", r.src));
                    out.push(format!("{pad}    the condition is read at the end of each round; with no `up to`, the policy's"));
                    out.push(format!("{pad}    `limit rounds` (or its default) is the last round, and the workflow fails after it"));
                } else {
                    out.push(format!("{pad}repeat up to {} until {}", r.max, r.src));
                    out.push(format!("{pad}    the condition is read at the end of each round; when it does not hold after"));
                    out.push(format!("{pad}    round {}, the workflow fails", r.max));
                }
                let mut aims = vec![];
                expr::reads(&r.until, &mut vec![], &mut aims);
                let mut yielded = vec![];
                yields_read(&r.steps, &mut yielded);
                let measures: Vec<&String> = if yielded.is_empty() {
                    vec![]
                } else {
                    aims.iter().filter(|n| !yielded.contains(n)).collect()
                };
                let mut made = vec![];
                tasks_of(&r.steps, &mut made);
                // A task whose goal names `{rounds}` says it itself.
                let afresh = not_told(r);
                let told: Vec<String> = made
                    .iter()
                    .filter(|t| !measures.contains(&&t.out_name) && !names(t, "rounds"))
                    .filter(|t| !afresh.contains(&t.out_name))
                    .map(|t| format!("`{}`", t.name))
                    .collect();
                let turns: Vec<String> = made
                    .iter()
                    .filter(|t| !measures.contains(&&t.out_name) && afresh.contains(&t.out_name))
                    .filter(|t| !t.exact)
                    .map(|t| format!("`{}`", t.name))
                    .collect();
                if !turns.is_empty() && !r.untold {
                    out.push(format!(
                        "{pad}    {} {} what somebody said in the same round: told nothing of the loop",
                        turns.join(", "),
                        if turns.len() == 1 { "reads" } else { "read" }
                    ));
                    out.push(format!("{pad}    (a goal that names `{{rounds}}` is told)"));
                }
                let silent: Vec<String> = made
                    .iter()
                    .filter(|t| measures.contains(&&t.out_name))
                    .map(|t| format!("`{}`", t.name))
                    .collect();
                if !told.is_empty() {
                    out.push(format!(
                        "{pad}    {} {} told the condition, the round it is, and what every earlier round",
                        told.join(", "),
                        if told.len() == 1 { "is" } else { "are" }
                    ));
                    out.push(if measures.is_empty() {
                        format!("{pad}    yielded with what the condition measured on it")
                    } else {
                        format!(
                            "{pad}    yielded with what was said of it ({}, whole)",
                            measures
                                .iter()
                                .map(|m| format!("`{m}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    });
                }
                if !silent.is_empty() {
                    out.push(format!(
                        "{pad}    {} {} the round's work (the condition reads it, the round does not",
                        silent.join(", "),
                        if silent.len() == 1 { "measures" } else { "measure" }
                    ));
                    out.push(format!(
                        "{pad}    yield it): told nothing of the loop, so that it says what is so"
                    ));
                }
                let mut inner = vec![];
                steps(file, &r.steps, agent, policy, depth + 1, &mut inner, out);
                flush(depth + 1, &mut inner, out);
            }
            Step::Listen(l) => {
                flush(depth, notes, out);
                out.push(format!("{pad}{}", l.called()));
                out.push(format!(
                    "{pad}    one after the other, in the order they came; over with: {}",
                    l.ends_on()
                ));
                for ear in &l.ears {
                    let mut inner = vec![];
                    steps(file, ear.does(), agent, policy, depth + 1, &mut inner, out);
                    flush(depth + 1, &mut inner, out);
                }
            }
            Step::Stages(g) => {
                flush(depth, notes, out);
                out.push(format!("{pad}{}", g.called()));
                out.push(format!(
                    "{pad}    one at a time, beginning with `{}`, each as a `go to` names it{}; the one that comes to its end is the last",
                    g.list[g.first()].name,
                    match &g.most {
                        Some((_, n)) => format!(", {n} in all at most"),
                        None => String::new(),
                    }
                ));
                for s in &g.list {
                    let mut inner = vec![];
                    steps(file, &s.steps, agent, policy, depth + 1, &mut inner, out);
                    flush(depth + 1, &mut inner, out);
                }
            }
            Step::Race(r) => {
                flush(depth, notes, out);
                out.push(format!("{pad}race"));
                out.push(format!(
                    "{pad}    its {} ways run side by side; the first to end counts, the others are stopped",
                    r.ways.len()
                ));
                out.push(match &r.isolated {
                    Some(n) => format!("{pad}    a way that fails is set aside, and `{n}` lists (position, reason); the race fails once every way has"),
                    None => format!("{pad}    once a way fails, the race fails"),
                });
                for b in &r.ways {
                    let mut inner = vec![];
                    steps(file, b, agent, policy, depth + 1, &mut inner, out);
                    flush(depth + 1, &mut inner, out);
                }
            }
            Step::Branches(b) if b.lone => {
                flush(depth, notes, out);
                let its = &b.list[0].steps;
                steps(file, its, agent, policy, depth, notes, out);
                out.push(format!(
                    "{pad}    a `stop {}` elsewhere may end it, and what it would have made is `none`",
                    b.list[0].name.as_deref().unwrap_or("")
                ));
            }
            Step::Branches(b) => {
                flush(depth, notes, out);
                out.push(format!("{pad}parallel"));
                out.push(format!(
                    "{pad}    its branches run side by side, each as soon as those it comes after have ended"
                ));
                let stopped = b.list.iter().any(|b| b.stopped);
                if b.list.iter().any(|b| b.maybe) {
                    out.push(format!(
                        "{pad}    what a branch that is left out{} would have made is `none`",
                        if stopped { ", or stopped," } else { "" }
                    ));
                }
                if b.list.iter().any(|b| crate::ast::leaves(&b.steps)) {
                    out.push(format!(
                        "{pad}    one that returns ends the workflow: the others are stopped"
                    ));
                }
                for one in &b.list {
                    let mut inner = vec![];
                    steps(file, &one.steps, agent, policy, depth + 1, &mut inner, out);
                    flush(depth + 1, &mut inner, out);
                }
            }
            Step::Parallel(list, _) => {
                flush(depth, notes, out);
                out.push(format!("{pad}parallel"));
                out.push(match list.iter().all(|s| matches!(s, Step::Seq(_))) {
                    true => format!(
                        "{pad}    its branches run side by side, the steps of each in order; none reads what another makes"
                    ),
                    false => format!(
                        "{pad}    its steps run side by side; none reads what another makes"
                    ),
                });
                for b in s.blocks() {
                    let mut inner = vec![];
                    steps(file, b, agent, policy, depth + 1, &mut inner, out);
                    flush(depth + 1, &mut inner, out);
                }
            }
            other => {
                for b in other.blocks() {
                    steps(file, b, agent, policy, depth, notes, out);
                }
            }
        }
    }
}

/// Whether the task's goal names this value: `{checks}`, `{rounds}`.
pub fn names(t: &Task, name: &str) -> bool {
    let mut read = vec![];
    expr::parts_read(&t.goal, &mut vec![], &mut read);
    read.iter().any(|n| n == name)
}

/// The tasks of a round that are told nothing of the loop: all of them, where
/// it says `untold`, or those that read what somebody just said. One whose
/// goal names `{rounds}` is always told.
pub fn not_told(r: &crate::ast::Repeat) -> Vec<String> {
    let mut all = vec![];
    tasks_of(&r.steps, &mut all);
    // A `prompt:` is sent as it is written, in a loop too.
    let quiet = all
        .into_iter()
        .filter(|t| (r.untold || t.exact) && !names(t, "rounds"));
    let mut quiet: Vec<String> = quiet.map(|t| t.out_name.clone()).collect();
    match r.untold {
        true => runs_of(&r.steps, &mut quiet),
        false => quiet.extend(heard_afresh(&r.steps)),
    }
    quiet
}

/// The names given to what the workflows run in a round hand back: a task of
/// one of these is told what the round's own tasks are.
fn runs_of(list: &[Step], out: &mut Vec<String>) {
    for s in list {
        if let Step::Run(r) = s {
            out.push(r.out_name.clone());
        }
        for b in s.blocks() {
            runs_of(b, out);
        }
    }
}

/// The tasks of a round that read what somebody said in that very round: an
/// answer to an `ask`, a signal, or what was made of one. A round like that is
/// a turn of a conversation, and not another try at the last one. Told to hand
/// in what makes the condition hold, the task that reads a person's words
/// would make some up. A task whose goal names `{rounds}` wants to be told.
fn heard_afresh(steps: &[Step]) -> Vec<String> {
    fn reads_any(e: &crate::ast::Expr, given: &[String]) -> bool {
        let mut read = vec![];
        expr::reads(e, &mut vec![], &mut read);
        read.iter().any(|n| given.contains(n))
    }
    /// Whether the block hears somebody; what it hears is added to `given`.
    fn walk(steps: &[Step], given: &mut Vec<String>, tasks: &mut Vec<String>) -> bool {
        let mut hears = false;
        for s in steps {
            let mut here = false;
            match s {
                Step::Ask(a) => {
                    given.push(a.out_name.clone());
                    here = true;
                }
                Step::WaitSignal(w) => {
                    given.extend(w.each().map(|(_, n)| n.to_string()));
                    here = true;
                }
                Step::Let(name, e, ..) if reads_any(e, given) => given.push(name.clone()),
                Step::Task(t) => {
                    let mut read: Vec<String> = t.reads.clone();
                    expr::parts_read(&t.goal, &mut vec![], &mut read);
                    // So is one that says what was said before it.
                    let talks = t.history.is_some() || t.conversation.is_some();
                    if talks || read.iter().any(|n| given.contains(n)) {
                        given.push(t.out_name.clone());
                        if !names(t, "rounds") {
                            tasks.push(t.out_name.clone());
                        }
                    }
                }
                // So are the tasks of a workflow that is given what was said.
                Step::Run(r) if !r.background && r.args.iter().any(|e| reads_any(e, given)) => {
                    given.push(r.out_name.clone());
                    tasks.push(r.out_name.clone());
                }
                other => {
                    for b in other.blocks() {
                        here |= walk(b, given, tasks);
                    }
                    let bind = match other {
                        Step::For(x) => &x.bind,
                        Step::If(x) => &x.bind,
                        Step::Repeat(x) => &x.bind,
                        Step::Race(x) => &x.bind,
                        Step::Listen(x) => &x.bind,
                        Step::Stages(x) => &x.bind,
                        Step::Hold(x) => &x.bind,
                        _ => &None,
                    };
                    if let (true, Some(name)) = (here, bind) {
                        given.push(name.clone());
                    }
                }
            }
            hears |= here;
        }
        hears
    }
    let (mut given, mut tasks) = (vec![], vec![]);
    walk(steps, &mut given, &mut tasks);
    tasks
}

/// The tasks of a `repeat` that the engine tells of its rounds (what the
/// loop aims for, what the rounds before handed in) though no line of
/// them says so: not the ones that measure the round's work, which are
/// told nothing of it, and not the ones whose goal names `{rounds}`.
pub fn told_unsaid<'r>(file: &File, r: &'r crate::ast::Repeat) -> Vec<&'r Task> {
    let mut aims = vec![];
    expr::reads(&r.until, &mut vec![], &mut aims);
    let mut yielded = vec![];
    yields_read(&r.steps, &mut yielded);
    let mut made = vec![];
    tasks_of(&r.steps, &mut made);
    let mut afresh = not_told(r);
    afresh.extend(crate::aim::of(file, r).judges);
    made.into_iter()
        .filter(|t| !afresh.contains(&t.out_name))
        .filter(|t| {
            yielded.is_empty() || !aims.contains(&t.out_name) || yielded.contains(&t.out_name)
        })
        .filter(|t| !names(t, "rounds"))
        .collect()
}

/// The workflows whose `on fail` no failure can reach: it speaks for tasks,
/// and none stands in the workflow nor in those it runs. What fails there is
/// a call or a question, and nobody named would be told.
pub fn deaf(file: &File) -> Vec<(usize, String)> {
    fn has(file: &File, w: &Workflow, met: &mut Vec<String>) -> bool {
        if met.contains(&w.name) {
            return false;
        }
        met.push(w.name.clone());
        steps(file, &w.body.steps, met)
    }
    fn steps(file: &File, list: &[Step], met: &mut Vec<String>) -> bool {
        list.iter().any(|s| match s {
            Step::Task(_) => true,
            Step::Workflow(w) => has(file, w, met),
            Step::Run(r) => file.workflow(&r.target).is_none_or(|w| has(file, w, met)),
            other => other.blocks().iter().any(|b| steps(file, b, met)),
        })
    }
    fn call(list: &[Step]) -> Option<&str> {
        list.iter().find_map(|s| match s {
            Step::Call(c) if c.on_fail.is_none() => Some(c.tool.as_str()),
            other => other.blocks().iter().find_map(|b| call(b)),
        })
    }
    fn asks(list: &[Step]) -> bool {
        list.iter().any(|s| match s {
            Step::Ask(_) => true,
            Step::Task(t) if t.people().is_some() => true,
            s => s.blocks().iter().any(|b| asks(b)),
        })
    }
    // A policy with a name that nothing uses says nothing of any failure.
    let idle = |n: &&crate::ast::NamedFailures| !file.used_failures.contains(&n.name);
    let idle = file.failures.iter().filter(idle).map(|n| {
        let m = format!(
            "`failures {0}` is used by nothing: `on fail as {0}`, in a workflow, a task, an agent or after a `call`, says that it holds there",
            n.name
        );
        (n.line, m)
    });
    let alone = crate::signs::idle(file).map(|s| {
        let (word, name) = (s.how.word(), &s.name);
        let m = format!(
            "`{word} {name}` is used by nothing: `{word}: {name}`, in an `api` or in `tools`, signs in with it"
        );
        (s.line, m)
    });
    file.workflows
        .iter()
        .filter(|w| {
            let speaks = |h: &Hook| matches!(h, Hook::OnFail(..));
            w.body.hooks.iter().any(speaks) && !has(file, w, &mut vec![])
        })
        .map(|w| {
            let mut why = String::new();
            if let Some(tool) = call(&w.body.steps) {
                why = format!("a `call` that fails has its own, `call {tool}(...) -> x: Text {{ on fail {{ retry 2 }} }}` (or every call of the workflow, `calls {{ on fail {{ retry 2 }} }}`), and ");
            } else if asks(&w.body.steps) {
                why = "a question that is rejected, or that nobody can answer, is no failure of an agent, and ".into();
            }
            (
                w.line,
                format!(
                    "the `on fail` of `{}` speaks for its tasks, and it has none: {why}`on error {{ notify owner \"...\" }}` tells somebody that the workflow failed",
                    w.name
                ),
            )
        })
        .chain(idle)
        .chain(alone)
        .collect()
}

/// The tasks of these steps, those of the blocks they hold included.
fn tasks_of<'a>(list: &'a [Step], out: &mut Vec<&'a Task>) {
    for s in list {
        match s {
            Step::Task(t) => out.push(t),
            Step::Workflow(_) => {}
            other => {
                for b in other.blocks() {
                    tasks_of(b, out);
                }
            }
        }
    }
}

/// `` `a`, `b` or `c` ``.
fn list_of(names: &[String]) -> String {
    let all: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    match all.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} or {last}", before.join(", ")),
        _ => all.join(""),
    }
}

fn task(file: &File, t: &Task, agent: Option<&str>, around: &[Level]) -> Vec<String> {
    let mut lines = vec![];
    let by = t.by.as_ref().map(|r| r.name.as_str()).or(agent);
    // The check a short task is given when it writes none.
    let implied = matches!(
        t.ensures.as_slice(),
        [Ensure::Expr(_, src, Some(_))] if *src == format!("{}.exists", t.out_name)
    );
    if t.exact {
        lines.push(
            "`prompt:`: these words go to the model as they are written, with nothing added"
                .to_string(),
        );
        if !implied && !t.ensures.is_empty() && !names(t, "checks") {
            lines.push(
                "    it is told of its checks when an answer is refused (`{checks}` in the prompt says them before)"
                    .to_string(),
            );
        }
    }
    if implied {
        lines.push(format!(
            "no `ensure` written: any {} is accepted, provided something is handed in",
            match &t.out_type {
                crate::ast::Type::Text => "text".to_string(),
                other => format!("`{}`", expr::type_name(other)),
            }
        ));
    }
    if crate::unchecked::bare(t, file) {
        lines.push(
            "a run says at its end that no check read it (`unchecked: ok` to mean it)".to_string(),
        );
    } else if t.unchecked_ok {
        lines.push(
            "`unchecked: ok`: a text no check reads is taken as it comes, and the run does not say so"
                .to_string(),
        );
    }
    // What the agent holds every text it writes to, said rule by rule with
    // the set or the agent each comes from.
    if let Some(a) = by.and_then(|n| file.agent(n)) {
        if *file.under(&t.out_type) == crate::ast::Type::Text && crate::house::binds(&a.house) {
            lines.push(format!("held to the house rules of agent `{}`:", a.name));
            for l in crate::house::describe(&a.house) {
                lines.push(format!("    {l}"));
            }
        }
    }
    // What an agent brings, and who else may have the task.
    for (tool, who) in &t.theirs {
        lines.push(format!("`{tool}` is offered to {} alone", list_of(who)));
    }
    if let Some(h) = &t.hands {
        let (does, most) = (list_of(&crate::desks::all(h)), h.most);
        let leader = h.leader.as_ref();
        lines.push(match h.led {
            true if leader.is_some() => {
                let who = leader.map(|(role, people)| crate::desks::spelled(role, people));
                format!("a talk: {}, a person, gives the floor to {does}, {most} times at most, and whoever does the task then hands in the result", who.unwrap_or_default())
            }
            true => format!("a talk: whoever does the task gives the floor to {does}, {most} times at most, and hands in the result"),
            false => format!("whoever has the task may hand it to {does}, who goes on in the same conversation, {most} times at most"),
        });
        if let Some(long) = &h.timeout {
            let end = match leader {
                Some(_) => ", or ends where it is the one who leads",
                None => "",
            };
            lines.push(format!("a person who has not answered after {long} is not waited for: the talk goes on without them{end}"));
        }
    }
    if t.on_fail.is_none() {
        lines.push(when_it_fails(file, by, around));
    }
    lines
}

/// What plays when a task that writes no `on fail` fails, read as the
/// engine reads it: the plain policy is the first level that has one (its
/// agent's, then the workflows around it, the nearest first); a failure of
/// a kind plays the nearest section for that kind, unless a nearer level
/// has a plain `on fail`, which then takes it.
fn when_it_fails(file: &File, by: Option<&str>, around: &[Level]) -> String {
    // Each level, nearest first, with how it is named.
    let mut levels: Vec<(String, &[Action])> = vec![];
    if let Some((a, acts)) = by.and_then(|a| file.agent_policy(a).map(|p| (a, p))) {
        levels.push((format!("agent `{a}`'s `on fail`"), acts));
    }
    for (w, acts, own) in around {
        let name = if *own {
            "its workflow's `on fail`".to_string()
        } else {
            format!("the `on fail` of workflow `{w}` around it")
        };
        levels.push((name, acts));
    }
    let has_plain = |acts: &[Action]| {
        !crate::failure::plain(acts).is_empty()
            || !acts.iter().any(|a| matches!(a, Action::Kind(..)))
    };
    let plain = levels.iter().position(|(_, acts)| has_plain(acts));
    let mut text = match plain {
        Some(i) => format!("when it fails, {}: {}", levels[i].0, said_plain(crate::failure::plain(levels[i].1))),
        None if levels.is_empty() => "no `on fail` written: 3 attempts in all, then the run fails with the last reason and whoever began it is told".to_string(),
        None => format!("when it fails, {}: no plain `on fail`: 3 attempts in all, then the run fails", levels[0].0),
    };
    // The sections that play, each said once, in the order of the levels
    // and as written; where it comes from when that is not the level the
    // plain policy is read from.
    let shown = plain.unwrap_or(0);
    for (i, (name, acts)) in levels.iter().enumerate() {
        if plain.is_some_and(|p| i > p) {
            break;
        }
        for s in crate::failure::sections(acts) {
            // Only the kinds no nearer level takes whatever they say.
            let taken = |k| {
                levels[..i].iter().any(|(_, l)| {
                    let all = crate::failure::sections(l);
                    let mut whole = all.iter().filter(|s| s.when.is_none());
                    whole.any(|s| s.takes(k))
                })
            };
            let names: Vec<&str> = s
                .kinds
                .iter()
                .filter(|k| !taken(**k))
                .map(|k| k.name())
                .collect();
            if names.is_empty() && !s.kinds.is_empty() {
                continue;
            }
            let an = match names.first() {
                None => "any",
                Some(n) if n.starts_with(['a', 'e', 'i', 'o', 'u']) => "an",
                Some(_) => "a",
            };
            let mut which = names.join(" or ");
            if !which.is_empty() {
                which.push(' ');
            }
            let when = s.when.map(|w| format!(" when `{}`", w.src));
            text.push_str(&format!(
                "; {an} {which}failure{}: {}",
                when.unwrap_or_default(),
                said_kind(s.acts)
            ));
            if i != shown {
                text.push_str(&format!(" ({name})"));
            }
        }
    }
    text
}

/// What plays when a piece of work of several steps fails.
fn piece(f: &crate::ast::For) -> Vec<String> {
    let Some(a) = &f.again else {
        return vec![];
    };
    let mut out =
        vec!["when it fails, what it did is undone as its `undo`s say, and then:".to_string()];
    let plain = crate::failure::plain(&a.acts);
    let mut said: Vec<String> = vec![];
    if !plain.is_empty() {
        said.push(said_plain(plain));
    }
    for s in crate::failure::sections(&a.acts) {
        said.push(format!("`{}`: {}", s.head(), said_kind(s.acts)));
    }
    out.push(said.join("; "));
    if let (true, Some(name)) = (a.skips(), f.bind.as_ref().filter(|_| a.work.is_some())) {
        out.push(format!(
            "gone on without, `{name}` is none, and `work({name}).failure` says why"
        ));
    }
    out
}

fn said_kind(sect: &[Action]) -> String {
    let r = crate::failure::retries(sect);
    let mut parts = vec![];
    if r.count > 0 {
        let long = sect.iter().find_map(|a| match a {
            Action::For(d) => Some(d),
            _ => None,
        });
        let mut t = match r.count {
            n if n >= UNLIMITED && long.is_some() => {
                format!("tried again for {}", long.map_or("", |d| d.said.as_str()))
            }
            n if n >= UNLIMITED => "tried again until it works".to_string(),
            1 => "1 retry".to_string(),
            n => format!("{n} retries"),
        };
        if let Some(b) = sect.iter().find_map(|a| match a {
            Action::Backoff(b) => {
                let said = b.written();
                let said = said.trim_start_matches("backoff ");
                Some(said.replace(" jitter", ", with jitter"))
            }
            _ => None,
        }) {
            t.push_str(&format!(" with a backoff of {b}"));
        }
        if let Some(w) = sect.iter().find_map(|a| match a {
            Action::Wait(d) => Some(
                d.as_ref()
                    .map_or("what the service said".into(), |d| d.said.clone()),
            ),
            _ => None,
        }) {
            t.push_str(&format!(", {w} before each"));
        }
        if let Some(d) = long.filter(|_| r.count < UNLIMITED) {
            t.push_str(&format!(", for {d} at the most"));
        }
        if crate::failure::in_place(sect) {
            t.push_str(", in the same conversation");
        }
        parts.push(t);
    }
    for a in sect {
        match a {
            Action::Notify(role, _) => parts.push(format!("`{role}` is told")),
            Action::Ask(role, _, _) => parts.push(format!("`{role}` is asked what to do")),
            Action::Abort => parts.push("the run fails".to_string()),
            Action::Skip => parts.push("the run goes on without it".to_string()),
            _ => {}
        }
    }
    if crate::failure::hands_on(sect) {
        parts.push("what stands at the end of the plain `on fail`".to_string());
    }
    parts.join(", then ")
}

fn said_plain(acts: &[Action]) -> String {
    let attempts: u32 = 1 + acts
        .iter()
        .map(|a| if let Action::Retry(n) = a { *n } else { 0 })
        .sum::<u32>();
    let mut parts = vec![format!(
        "{attempts} attempt{} in all",
        if attempts == 1 { "" } else { "s" }
    )];
    for a in acts {
        match a {
            Action::Retry(_) | Action::Log(_) => {}
            Action::InPlace => {
                parts[0].push_str(", a refused result mended in the same conversation")
            }
            Action::Notify(role, _) => parts.push(format!("`{role}` is told")),
            Action::Escalate(r) => parts.push(format!("the task goes to agent `{}`", r.name)),
            Action::Ask(role, _, _) => parts.push(format!("`{role}` is asked what to do")),
            Action::Abort => parts.push("the run fails".to_string()),
            Action::Skip => parts.push("the run goes on without it".to_string()),
            Action::Call(name) => parts.push(format!("the host's `{name}` is called")),
            Action::Emit(e) => parts.push(format!("the signal `{}` is said", e.signal)),
            Action::Kind(..) | Action::Wait(_) | Action::Backoff(..) | Action::For(_) => {}
        }
    }
    parts.join(", then ")
}
