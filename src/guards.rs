//! `lock account(id: Text) guards balances`: what a lock is for. A step that
//! reads or writes it stands inside a `hold` of that lock, in the workflow
//! where it is written, or the program is refused: to read what others may
//! read beside it, `hold ... shared` is enough. Nothing of it is left to the
//! run: what the program says is checked before it is played.
//!
//! A workflow may be begun by anyone, so it takes the locks it needs itself:
//! that whoever runs it holds them is not enough, and it goes straight on
//! where they do (`runtime/hold.rs`). What only looks (a `when`,
//! an `on change`, a `wait until`, a search over a memory) needs no lock, and
//! neither does what a person writes with `leash notes` or `leash memory`.

use crate::ast::*;

/// What `lock ... guards` is wrong about, and the steps outside a `hold`.
pub fn check(f: &File) -> Vec<(usize, String)> {
    let mut out = vec![];
    declared(f, &mut out);
    if f.locks.iter().any(|l| !l.guards.is_empty()) {
        for w in &f.workflows {
            walk(f, &w.body.steps, &mut vec![], 0, &mut out);
        }
    }
    out
}

/// What a name guarded by a lock is.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Notes,
    Figure,
    Queue,
    /// A memory, or a session: each subject under its key.
    Memory,
}

fn what(f: &File, name: &str) -> Option<What> {
    let memory = f.memory(name).is_some() || f.session(name).is_some();
    match () {
        _ if f.shared_notes.iter().any(|s| s.name == name) => Some(What::Notes),
        _ if f.metric(name).is_some() => Some(What::Figure),
        _ if f.queue(name).is_some() => Some(What::Queue),
        _ if memory => Some(What::Memory),
        _ => None,
    }
}

fn declared(f: &File, out: &mut Vec<(usize, String)>) {
    for (i, l) in f.locks.iter().enumerate() {
        let name = &l.name;
        for g in &l.guards {
            let said = format!("`lock {name} guards {g}`");
            if f.per_run(g) {
                out.push((l.line, format!("{said}: no other run comes at `{g}`, each has its own (`notes {g} per run`), so there is nothing to guard. Branches of one run that both write it use `+=`, or write it one after the other")));
                continue;
            }
            let Some(kind) = what(f, g) else {
                let known = f.shared_notes.iter().map(|s| s.name.as_str());
                let known = known.chain(f.memories.iter().map(|m| m.name.as_str()));
                let known = known.chain(f.sessions.iter().map(|m| m.name.as_str()));
                let known = known.chain(f.queues.iter().map(|q| q.name.as_str()));
                let near = crate::check::near(g, known);
                let why = match near.is_empty() {
                    true => ": a lock guards shared notes (`notes desk { ... }`), a memory, a session, a queue or a figure, by its name".to_string(),
                    false => near,
                };
                out.push((l.line, format!("{said}: nothing kept is named `{g}`{why}")));
                continue;
            };
            if let Some(other) = f.locks[..i].iter().find(|o| o.guards.contains(g)) {
                out.push((
                    l.line,
                    format!(
                        "{said}: the lock `{}` guards it already, and one is enough",
                        other.name
                    ),
                ));
            }
            if let Some(n) = l.most.filter(|n| *n > 1) {
                out.push((l.line, format!("{said}: {n} runs may hold `{name}` at once, and would write it over one another. A lock that guards is held by one")));
            }
            match (kind, l.params.len()) {
                (_, 0) | (What::Memory, 1) => {}
                (What::Memory, _) => out.push((l.line, format!("{said}: a subject of `{g}` has one key, and `{name}` is held by several values: which of them is it?"))),
                _ => out.push((l.line, format!("{said}: `{name}` is one lock for each `{}`, and `{g}` is one thing for them all. What guards it has no key: `lock {name}_all guards {g}`", l.params[0].0))),
            }
        }
    }
}

/// One lock held where a step stands.
#[derive(Clone)]
struct Held {
    lock: String,
    /// Its key, as the program writes it. None: it is another than it reads,
    /// a loop or a workflow has given the name to something else.
    key: Option<String>,
    names: Vec<String>,
    shown: String,
    shared: bool,
}

/// One thing a step does with what is kept.
struct Use<'s> {
    name: &'s str,
    /// The subject of a memory, with how it is written.
    key: Option<(&'s Expr, &'s str)>,
    writes: bool,
    /// How the step says it.
    said: String,
}

fn walk(
    f: &File,
    steps: &[Step],
    held: &mut Vec<Held>,
    base: usize,
    out: &mut Vec<(usize, String)>,
) {
    for s in steps {
        for u in uses(f, s) {
            if let Some(m) = outside(f, &u, held) {
                out.push((s.line(), m));
            }
        }
        match s {
            Step::Hold(h) => {
                let before = held.len();
                held.extend(h.on.iter().map(|o| of_hold(h, o)));
                walk(f, &h.steps, held, base, out);
                held.truncate(before);
                if let Some(els) = &h.els {
                    walk(f, els, held, base, out);
                }
            }
            // Written here, played here: what is held around it is held.
            Step::Workflow(w) => {
                let mut inner = under(held, w.params.iter().map(|p| p.name.as_str()));
                let base = inner.len();
                walk(f, &w.body.steps, &mut inner, base, out);
            }
            // Played once the workflow is over: what it held is let go of.
            Step::Undo(u) => {
                let mut left = held[..base].to_vec();
                let from = out.len();
                walk(f, &u.steps, &mut left, base, out);
                for (_, m) in &mut out[from..] {
                    let of = |h: &&Held| m.contains(&format!("by the lock `{}`", h.lock));
                    if let Some(h) = held[base..].iter().find(of) {
                        let more = format!(". The `hold {}` around the `undo` may be over when it is played: take the lock in it, `undo {{ hold {} {{ ... }} }}`, or write `undo` alone, which puts back what the step above it wrote, under that lock", h.shown, h.shown);
                        m.push_str(&more);
                    }
                }
            }
            Step::For(l) => {
                let mut inner = under(held, [l.var.as_str()].into_iter());
                for b in s.blocks() {
                    walk(f, b, &mut inner, base, out);
                }
            }
            _ => {
                for b in s.blocks() {
                    walk(f, b, held, base, out);
                }
            }
        }
    }
}

fn of_hold(h: &Hold, o: &HoldOn) -> Held {
    let mut names = vec![];
    // One of a list: which one it was is what the `hold` names.
    let key = match (o.args.as_slice(), o.one, &h.who) {
        ([_], Some(_), Some(who)) => {
            names.push(who.clone());
            Some(written(&Expr::Var(who.clone())))
        }
        ([_], Some(_), None) => None,
        ([a], None, _) => {
            crate::expr::reads(a, &mut vec![], &mut names);
            Some(written(a))
        }
        _ => None,
    };
    Held {
        lock: o.lock.clone(),
        key,
        names,
        shown: h.names(),
        shared: o.shared,
    }
}

fn written(e: &Expr) -> String {
    format!("{e:?}")
}

/// What is held, where these names have come to mean something else.
fn under<'n>(held: &[Held], names: impl Iterator<Item = &'n str>) -> Vec<Held> {
    let names: Vec<&str> = names.collect();
    let one = |h: &Held| {
        let mut h = h.clone();
        if h.names.iter().any(|n| names.contains(&n.as_str())) {
            h.key = None;
        }
        h
    };
    held.iter().map(one).collect()
}

/// Why this may not be done here, if it may not.
fn outside(f: &File, u: &Use, held: &[Held]) -> Option<String> {
    // Each run has its own: no lock guards it, which was said where one does.
    if f.per_run(u.name) {
        return None;
    }
    let lock = f
        .locks
        .iter()
        .find(|l| l.guards.iter().any(|g| g == u.name))?;
    let name = &lock.name;
    let key = match (&u.key, lock.params.is_empty()) {
        (Some((e, src)), false) => Some((written(e), *src)),
        _ => None,
    };
    let of = match &key {
        Some((_, src)) => format!("{name}({src})"),
        None => name.clone(),
    };
    let fits =
        |h: &&Held| h.lock == *name && key.as_ref().is_none_or(|(e, _)| h.key.as_ref() == Some(e));
    let mut mine = held.iter().filter(fits).peekable();
    if mine.peek().is_some() {
        if u.writes && mine.all(|h| h.shared) {
            return Some(format!(
                "{}: `{name}` is held `shared` here, by others at the same time too. To change `{}`, hold it alone: `hold {of} {{ ... }}`",
                u.said, u.name
            ));
        }
        return None;
    }
    let guarded = match u.said.is_empty() {
        true => format!("`{}` is guarded by the lock `{name}`", u.name),
        false => format!("{}: `{}` is guarded by the lock `{name}`", u.said, u.name),
    };
    if let Some(h) = held.iter().find(|h| h.lock == *name) {
        return Some(format!(
            "{guarded}, and `hold {}` around it is of another key: the two are compared as they are written. Hold the one this step names, `hold {of} {{ ... }}`",
            h.shown
        ));
    }
    Some(match u.writes {
        true => format!("{guarded}: change it inside `hold {of} {{ ... }}`, in this workflow (played by a run that holds it already, it goes straight on)"),
        false => format!("{guarded}: read it inside `hold {of} shared {{ ... }}`, or where it is held to be changed. What the steps after it need is handed out: `seen = hold {of} shared {{ yield ... }}`"),
    })
}

/// What a step itself does with what is kept, the steps it holds aside.
fn uses<'s>(f: &'s File, s: &'s Step) -> Vec<Use<'s>> {
    let mut out: Vec<Use> = vec![];
    match s {
        Step::Post(p) => out.push(Use {
            name: &p.metric,
            key: None,
            writes: true,
            said: format!("`post {}`", p.metric),
        }),
        Step::Keep(k) => match &k.op {
            KeepOp::Note {
                set: Some(set),
                name,
                ..
            } => out.push(Use {
                name: set,
                key: None,
                writes: true,
                said: format!("`note {set}.{name}`"),
            }),
            KeepOp::Recall { read, .. } => out.extend(reading(read, "recall")),
            KeepOp::Remember { write } => out.push(Use {
                name: &write.name,
                key: Some((&write.key, &write.src)),
                writes: true,
                said: format!("`remember {}({})`", write.name, write.src),
            }),
            KeepOp::Forget { name, key, src } => out.push(Use {
                name,
                key: Some((key, src)),
                writes: true,
                said: format!("`forget {name}({src})`"),
            }),
            op => {
                let (queues, writes): (Vec<&String>, bool) = match op {
                    KeepOp::Move(m) => (m.queue().into_iter().collect(), true),
                    KeepOp::Put { queue, .. }
                    | KeepOp::Close { queue, .. }
                    | KeepOp::Mark { queue, .. }
                    | KeepOp::Refuse { queue, .. }
                    | KeepOp::Take { queue, .. } => (vec![queue], true),
                    KeepOp::Hand { from, queue, .. } => {
                        (from.iter().chain([queue]).collect(), true)
                    }
                    KeepOp::Look { queue, .. } | KeepOp::Count { queue, .. } => {
                        (vec![queue], false)
                    }
                    _ => (vec![], false),
                };
                out.extend(queues.into_iter().map(|q| Use {
                    name: q,
                    key: None,
                    writes,
                    said: format!("`{}`", k.label()),
                }));
            }
        },
        Step::Task(t) => {
            out.extend(t.kept.reads.iter().filter_map(|r| reading(r, "reads:")));
            out.extend(t.kept.remembers.iter().map(|w| Use {
                name: &w.name,
                key: Some((&w.key, &w.src)),
                writes: true,
                said: format!("`remembers: {}({})`", w.name, w.src),
            }));
        }
        // It only looks, and holds nothing while it waits.
        Step::WaitHeld(_) => return out,
        _ => {}
    }
    // The notes and the figures its expressions read.
    let mut names = vec![];
    for e in s.clone().exprs_mut() {
        crate::expr::reads(e, &mut vec![], &mut names);
    }
    for l in &f.locks {
        for g in l.guards.iter().filter(|g| names.contains(g)) {
            let written = out.iter().any(|u| u.name == g);
            if !written && matches!(what(f, g), Some(What::Notes | What::Figure)) {
                out.push(Use {
                    name: g,
                    key: None,
                    writes: false,
                    said: String::new(),
                });
            }
        }
    }
    out
}

fn reading<'s>(r: &'s KeptRef, word: &str) -> Option<Use<'s>> {
    // A search reads whom it finds, and no one key says whom.
    if r.similar.is_some() || r.any || r.filter.is_some() {
        return None;
    }
    Some(Use {
        name: &r.name,
        key: Some((&r.key, &r.src)),
        writes: false,
        said: format!("`{word} {}({})`", r.name, r.src),
    })
}
