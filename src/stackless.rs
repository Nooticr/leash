//! The evaluator of expressions, on a stack of its own.
//!
//! An `fn` that calls itself is a loop in a language that has no other: a
//! list walked to its end, a number counted down, a machine stepped until it
//! halts. Played by the engine's own recursion, every call would be a few
//! frames of the thread's stack, and a deep one would end the process. Here a
//! call is an entry on a list in memory, and a call in tail position (the
//! last thing an `fn` does is call one) takes the place of the call it is
//! in, so that a loop written that way takes no room at all.
//!
//! What a run may do is still bounded, by counts the engine keeps and the
//! program may raise or lift, and which say which of them was reached:
//!
//! - **steps**: the expressions worked out in one evaluation (default
//!   [`STEPS`]); `limit steps N` or `limit steps unlimited` in the policy;
//! - **depth**: the calls open at once, not counting those in tail position
//!   (default [`DEPTH`]); `limit depth N`;
//! - **nesting**: how deep a call goes through a method's own arguments
//!   (`xs.map(|x| f(x))`), which the engine plays by its own recursion: a
//!   fixed [`NEST`], so that it is the same on every machine.
//!
//! All three are counts of what the program does, never of what the machine
//! has: the same program gives the same value, or fails at the same point,
//! wherever and however often it is played.

use crate::ast::*;
use crate::expr::{self, Around, Locals};
use crate::host::{Halt, Host};
use crate::shared::{self, Val};
use std::cell::RefCell;

/// Expressions one evaluation may work out before the engine says it will not
/// end. About a minute of the engine's own time, at the speed it has.
pub const STEPS: u64 = 200_000_000;
/// Calls of `fn`s open at once, tail calls aside. Each is a few hundred
/// bytes of memory.
pub const DEPTH: usize = 250_000;
/// How many evaluations may be inside one another by way of a method's
/// arguments (`.map(|x| …)`, `.at(…)`), which are played by the engine's own
/// recursion.
pub const NEST: usize = 200;

/// The nesting from which the rest is played on a thread of its own, with a
/// stack made for it: a run is often on a small one (a server's thread, a
/// test's), and how deep an evaluation may go must not depend on where it is
/// played.
const SPILL: usize = 4;
const SPILL_STACK: usize = 128 << 20;

/// How often, in steps, a run told to stop is looked for.
const LOOK: u64 = 1 << 16;

/// What `Runtime` reads to know a computation stopped because the run was
/// told to stop, and not because it failed.
pub const HALTED: &str = "the run was told to stop";

#[derive(Clone)]
struct State {
    nest: usize,
    steps: u64,
    most_steps: u64,
    depth: usize,
    most_depth: usize,
    halt: Option<Halt>,
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State {
        nest: 0,
        steps: 0,
        most_steps: STEPS,
        depth: 0,
        most_depth: DEPTH,
        halt: None,
    }) };
}

/// Plays `f` with `halt` asked every so many steps by whatever evaluation it
/// begins: a pure computation that goes on for long is stopped like the rest
/// of the run.
pub fn halting<T>(halt: &Halt, f: impl FnOnce() -> T) -> T {
    let before = STATE.with(|s| s.borrow_mut().halt.replace(halt.clone()));
    let out = f();
    STATE.with(|s| s.borrow_mut().halt = before);
    out
}

/// Whether an error is the one `halting` gives when the run is stopped.
pub fn was_halted(error: &str) -> bool {
    error == HALTED
}

/// Closes an evaluation however it ends: the nesting and the depth it
/// opened are given back.
struct Entry {
    depth: usize,
}

impl Drop for Entry {
    fn drop(&mut self) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.nest -= 1;
            s.depth = self.depth;
        });
    }
}

fn limit(f: &File, which: RunLimit, default: u64) -> u64 {
    match f.run_limit(which) {
        Some(Some(n)) => n.max(1) as u64,
        Some(None) => u64::MAX,
        None => default,
    }
}

/// The value of `e`, on a stack of its own.
pub(crate) fn run(
    e: &Expr,
    env: &Around,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    if let Expr::Lit(v) = e {
        return Ok(Val::from(v));
    }
    let nest = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.nest == 0 {
            // One whole evaluation, from the first call: what it may spend is
            // counted from here.
            s.steps = 0;
            s.depth = 0;
            s.most_steps = limit(env.env.file, RunLimit::Steps, STEPS);
            s.most_depth = limit(env.env.file, RunLimit::Depth, DEPTH as u64) as usize;
        }
        s.nest += 1;
        (s.nest, s.depth)
    });
    let _entry = Entry { depth: nest.1 };
    if nest.0 > NEST {
        return Err(format!(
            "values inside the arguments of methods go {NEST} deep (`.map(|x| …)` over a call that does the same): put the recursion in an `fn` that calls itself outside any method's arguments, where it is not limited that way"
        ));
    }
    if nest.0 == SPILL {
        let state = STATE.with(|s| s.borrow().clone());
        let (out, state) = std::thread::scope(|sc| {
            let spawned = std::thread::Builder::new()
                .stack_size(SPILL_STACK)
                .spawn_scoped(sc, move || {
                    STATE.with(|s| *s.borrow_mut() = state);
                    let out = play(e, env, locals, host);
                    (out, STATE.with(|s| s.borrow().clone()))
                });
            match spawned {
                Ok(h) => h
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                Err(why) => (
                    Err(format!("no room to go deeper ({why})")),
                    STATE.with(|s| s.borrow().clone()),
                ),
            }
        });
        // What the thread spent is what this evaluation has spent.
        STATE.with(|s| s.borrow_mut().steps = state.steps);
        return out;
    }
    play(e, env, locals, host)
}

enum Task<'a> {
    /// Work out an expression, and leave its value on the stack of values.
    Eval(&'a Expr),
    /// A block: its names, each from those before, then its last line.
    Block(&'a Block),
    /// Name the value just worked out, for what follows.
    Bind(&'a str),
    /// Forget the names given since the locals were this long.
    Forget(usize),
    Text(&'a [Part], usize),
    Not,
    Neg,
    Field(&'a str),
    Collect(usize),
    Record(&'a str, &'a [StructItem]),
    Binary(&'a Expr, &'static str, &'a Expr),
    Logic(&'static str, &'a Expr),
    Right,
    Fallback(&'a Expr),
    Choose(&'a Block, &'a Block),
    Arms(&'a [Arm]),
    Guard(Box<Guarded<'a>>),
    BuiltIn(&'a str, usize),
    Shape(&'a Variant, &'a [Option<String>], usize),
    Call(&'a FnDecl, &'a [Option<String>], usize),
    /// The end of a call: its locals are given up, its value held to the
    /// type the `fn` says. A tail call keeps this entry and changes the
    /// second `fn`: what is checked is what the first said and what the last
    /// gave, which the compiler has already tied together.
    Exit(&'a FnDecl, &'a FnDecl),
}

/// An arm of a `match` whose guard is being worked out.
struct Guarded<'a> {
    arms: &'a [Arm],
    value: Val,
    arm: usize,
    pat: usize,
    before: usize,
}

fn play<'a>(
    start: &'a Expr,
    env: &Around<'a>,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    let base = locals.len();
    let out = stack(start, env, locals, host);
    if out.is_err() {
        locals.truncate(base);
    }
    out
}

fn stack<'a>(
    start: &'a Expr,
    env: &Around<'a>,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    let inner = env.env.alone();
    let inner = Around {
        env: &inner,
        kept: env.kept,
    };
    let file = env.env.file;
    let mut tasks: Vec<Task<'a>> = vec![Task::Eval(start)];
    let mut vals: Vec<Val> = vec![];
    // The names of each call that is open: the innermost last. Below them,
    // `locals` is the caller's.
    let mut frames: Vec<Locals> = vec![];
    let mut last_call: &str = "";

    while let Some(task) = tasks.pop() {
        // Whose names and values are at hand: a call's own, or the caller's.
        let (here, at): (&Around, &mut Locals) = match frames.last_mut() {
            Some(f) => (&inner, f),
            None => (env, &mut *locals),
        };
        match task {
            Task::Eval(e) => {
                step(last_call)?;
                match e {
                    Expr::Lit(v) => vals.push(Val::from(v)),
                    Expr::Var(n) => match here.get(n, at) {
                        Some(v) => vals.push(v),
                        // `none`, where the program gave that name to nothing.
                        None if n == "none" => vals.push(Val::Null),
                        None => match file.variant(n) {
                            Some((_, shape)) => {
                                let v = expr::shape_made(shape, &[], &[], here, at, host)?;
                                vals.push(v)
                            }
                            None => return Err(format!("`{n}` is not defined here")),
                        },
                    },
                    Expr::Str(parts) => {
                        let k = parts.iter().filter(|p| matches!(p, Part::Expr(_))).count();
                        tasks.push(Task::Text(parts, k));
                        for p in parts.iter().rev() {
                            if let Part::Expr(x) = p {
                                tasks.push(Task::Eval(x));
                            }
                        }
                    }
                    Expr::Field(o, name) => {
                        tasks.push(Task::Field(name));
                        tasks.push(Task::Eval(o));
                    }
                    Expr::Not(x) => {
                        tasks.push(Task::Not);
                        tasks.push(Task::Eval(x));
                    }
                    Expr::Neg(x) => {
                        tasks.push(Task::Neg);
                        tasks.push(Task::Eval(x));
                    }
                    Expr::List(items) | Expr::Tuple(items) => {
                        tasks.push(Task::Collect(items.len()));
                        for i in items.iter().rev() {
                            tasks.push(Task::Eval(i));
                        }
                    }
                    Expr::Struct(name, items) => {
                        tasks.push(Task::Record(name, items));
                        for it in items.iter().rev() {
                            match it {
                                StructItem::Spread(x) | StructItem::Field(_, x) => {
                                    tasks.push(Task::Eval(x))
                                }
                            }
                        }
                    }
                    Expr::Binary(l, op, r) => match *op {
                        "&&" | "||" => {
                            tasks.push(Task::Logic(op, r));
                            tasks.push(Task::Eval(l));
                        }
                        // What stands for a value when there is none is worked
                        // out only then.
                        "??" => {
                            tasks.push(Task::Fallback(r));
                            tasks.push(Task::Eval(l));
                        }
                        _ => {
                            tasks.push(Task::Binary(l, op, r));
                            tasks.push(Task::Eval(r));
                            tasks.push(Task::Eval(l));
                        }
                    },
                    Expr::If(c, then, els) => {
                        tasks.push(Task::Choose(then, els));
                        tasks.push(Task::Eval(c));
                    }
                    Expr::Match(of, arms, ruled) => {
                        let skip = ruled.unwrap_or(0).min(arms.len());
                        tasks.push(Task::Arms(&arms[skip..]));
                        tasks.push(Task::Eval(of));
                    }
                    Expr::Agent(r) if file.func(&r.name).is_some() => {
                        let decl = file.func(&r.name).expect("just found");
                        call(
                            &mut tasks,
                            Task::Call(decl, &r.names, r.args.len()),
                            &r.args,
                        );
                    }
                    Expr::Agent(r) if file.variant(&r.name).is_some() => {
                        let (_, shape) = file.variant(&r.name).expect("just found");
                        call(
                            &mut tasks,
                            Task::Shape(shape, &r.names, r.args.len()),
                            &r.args,
                        );
                    }
                    Expr::Rule(name, args) if file.func(name).is_some() => {
                        let decl = file.func(name).expect("just found");
                        call(&mut tasks, Task::Call(decl, &[], args.len()), args);
                    }
                    Expr::Rule(name, args) if file.variant(name).is_some() => {
                        let (_, shape) = file.variant(name).expect("just found");
                        call(&mut tasks, Task::Shape(shape, &[], args.len()), args);
                    }
                    Expr::Rule(name, args) if name != expr::PREVIOUS && expr::is_built_in(name) => {
                        call(&mut tasks, Task::BuiltIn(name, args.len()), args);
                    }
                    // A method, a `check`, an agent, a rule: played by the
                    // engine's own recursion; what they hold comes back here.
                    other => {
                        let v = expr::eval_native(other, here, at, host)?;
                        vals.push(v)
                    }
                }
            }
            Task::Block(b) => {
                tasks.push(Task::Forget(at.len()));
                tasks.push(Task::Eval(&b.value));
                for (name, e) in b.lets.iter().rev() {
                    tasks.push(Task::Bind(name));
                    tasks.push(Task::Eval(e));
                }
            }
            Task::Bind(name) => {
                let v = vals.pop().expect("a value to name");
                at.push((name.to_string(), v));
            }
            Task::Forget(len) => at.truncate(len),
            Task::Text(parts, k) => {
                let from = vals.len() - k;
                let mut worked = vals.drain(from..);
                let mut s = String::new();
                for p in parts {
                    match p {
                        Part::Lit(t) => s.push_str(t),
                        Part::Expr(_) => s.push_str(&worked.next().expect("a part").text()?),
                    }
                }
                drop(worked);
                vals.push(Val::from(s));
            }
            Task::Not => {
                let v = vals.pop().expect("a value");
                vals.push(Val::Bool(!expr::boolean(v, "the value after `!`")?));
            }
            Task::Neg => {
                let v = vals.pop().expect("a value");
                vals.push(expr::negated(v)?);
            }
            Task::Field(name) => {
                let v = vals.pop().expect("a value");
                vals.push(expr::field(&v, name)?);
            }
            Task::Collect(n) => {
                let from = vals.len() - n;
                let items: Vec<Val> = vals.drain(from..).collect();
                vals.push(Val::from(items));
            }
            Task::Record(name, items) => {
                let from = vals.len() - items.len();
                let worked: Vec<Val> = vals.drain(from..).collect();
                vals.push(expr::record_made(name, items, worked, file)?);
            }
            Task::Binary(l, op, r) => {
                let b = vals.pop().expect("a value");
                let a = vals.pop().expect("a value");
                vals.push(expr::binary(op, a, b, l, r, here, at)?);
            }
            Task::Logic(op, r) => {
                let a = expr::boolean(vals.pop().expect("a value"), "the left side")?;
                if (op == "&&" && !a) || (op == "||" && a) {
                    vals.push(Val::Bool(a));
                } else {
                    tasks.push(Task::Right);
                    tasks.push(Task::Eval(r));
                }
            }
            Task::Right => {
                let b = expr::boolean(vals.pop().expect("a value"), "the right side")?;
                vals.push(Val::Bool(b));
            }
            Task::Fallback(r) => {
                if vals.last().is_some_and(Val::is_null) {
                    vals.pop();
                    tasks.push(Task::Eval(r));
                }
            }
            Task::Choose(then, els) => {
                let c = expr::boolean(vals.pop().expect("a value"), "the condition of the `if`")?;
                tasks.push(Task::Block(if c { then } else { els }));
            }
            Task::Arms(arms) => {
                let v = vals.pop().expect("a value");
                arm(arms, v, 0, 0, file, at, &mut tasks)?;
            }
            Task::Guard(g) => {
                let Guarded {
                    arms,
                    value,
                    arm: a,
                    pat,
                    before,
                } = *g;
                let goes = expr::boolean(vals.pop().expect("a value"), "the `if` of the arm");
                match goes {
                    Ok(true) => {
                        tasks.push(Task::Forget(before));
                        tasks.push(Task::Block(&arms[a].body));
                    }
                    Ok(false) => {
                        at.truncate(before);
                        arm(arms, value, a, pat + 1, file, at, &mut tasks)?;
                    }
                    Err(e) => {
                        at.truncate(before);
                        return Err(e);
                    }
                }
            }
            Task::BuiltIn(name, n) => {
                let from = vals.len() - n;
                let given: Vec<Val> = vals.drain(from..).collect();
                vals.push(expr::built_in(name, given, file)?);
            }
            Task::Shape(shape, names, n) => {
                let from = vals.len() - n;
                let worked: Vec<Val> = vals.drain(from..).collect();
                let params = shape.params();
                let what = || format!("`{}`", shape.tag());
                let given = expr::bind_values(&what, &params, worked, names, true, here, host)?;
                vals.push(expr::shape_finish(shape, &params, given, file)?);
            }
            Task::Call(decl, names, n) => {
                let from = vals.len() - n;
                let worked: Vec<Val> = vals.drain(from..).collect();
                let what = || format!("`{}`", decl.name);
                let given =
                    expr::bind_values(&what, &decl.params, worked, names, false, here, host)?;
                for (p, (_, v)) in decl.params.iter().zip(&given) {
                    shared::conform(v, &p.ty, file)
                        .map_err(|m| format!("{}, `{}`: {m}", what(), p.name))?;
                }
                last_call = &decl.name;
                // Nothing left to do in the call that makes this one: this is
                // its value too, and it can take its place.
                let mut k = tasks.len();
                while k > 0 && matches!(tasks[k - 1], Task::Forget(_)) {
                    k -= 1;
                }
                if k > 0 && matches!(tasks[k - 1], Task::Exit(..)) {
                    tasks.truncate(k);
                    if let Some(Task::Exit(_, last)) = tasks.last_mut() {
                        *last = decl;
                    }
                    *frames.last_mut().expect("the call this one replaces") = given;
                } else {
                    let open = STATE.with(|s| {
                        let mut s = s.borrow_mut();
                        s.depth += 1;
                        (s.depth, s.most_depth)
                    });
                    if open.0 > open.1 {
                        return Err(format!(
                            "`{}` went {} calls deep without giving a value, the policy's `limit depth` (the default is {DEPTH}; `limit depth unlimited` lifts it): a call that comes last in an `fn` costs no depth, one that something is done with afterwards stays open until it gives its value",
                            decl.name, open.1
                        ));
                    }
                    tasks.push(Task::Exit(decl, decl));
                    frames.push(given);
                }
                tasks.push(Task::Block(&decl.body));
            }
            Task::Exit(first, last) => {
                frames.pop();
                STATE.with(|s| s.borrow_mut().depth -= 1);
                let v = vals.last().expect("what the call gave");
                for d in [last, first] {
                    shared::conform(v, &d.out, file).map_err(|m| {
                        format!("`{}` gives {}: {m}", d.name, expr::type_name(&d.out))
                    })?;
                    if std::ptr::eq(first, last) {
                        break;
                    }
                }
            }
        }
    }
    Ok(vals.pop().expect("the value of the expression"))
}

/// The arguments of a call, worked out left to right, then what is done with
/// them.
fn call<'a>(tasks: &mut Vec<Task<'a>>, then: Task<'a>, args: &'a [Expr]) {
    tasks.push(then);
    for a in args.iter().rev() {
        tasks.push(Task::Eval(a));
    }
}

/// The arm of a `match` that takes the value, from this pattern of this arm
/// on: its body is what comes next, or its guard first.
fn arm<'a>(
    arms: &'a [Arm],
    value: Val,
    mut a: usize,
    mut p: usize,
    file: &File,
    locals: &mut Locals,
    tasks: &mut Vec<Task<'a>>,
) -> Result<(), String> {
    while a < arms.len() {
        while p < arms[a].pats.len() {
            let before = locals.len();
            let mut names = vec![];
            if !expr::takes(&arms[a].pats[p], &value, file, &mut names) {
                p += 1;
                continue;
            }
            locals.extend(names);
            match &arms[a].guard {
                None => {
                    tasks.push(Task::Forget(before));
                    tasks.push(Task::Block(&arms[a].body));
                }
                Some(g) => {
                    tasks.push(Task::Guard(Box::new(Guarded {
                        arms,
                        value,
                        arm: a,
                        pat: p,
                        before,
                    })));
                    tasks.push(Task::Eval(g));
                }
            }
            return Ok(());
        }
        a += 1;
        p = 0;
    }
    Err(format!(
        "no arm of the `match` takes {}",
        value.out().map_or_else(|why| why, |v| expr::short(&v, 60))
    ))
}

/// One more expression worked out: counted, and held to what the program
/// allows. A run told to stop is looked for now and then.
fn step(last_call: &str) -> Result<(), String> {
    let (n, most, look) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.steps += 1;
        (s.steps, s.most_steps, s.steps % LOOK == 0)
    });
    if n > most {
        let from = if last_call.is_empty() {
            String::new()
        } else {
            format!(" (last in `{last_call}`)")
        };
        return Err(format!(
            "an evaluation went past {most} steps{from}, the policy's `limit steps` (the default is {STEPS}; `limit steps unlimited` lifts it): it may never end"
        ));
    }
    if look {
        let stopped = STATE.with(|s| s.borrow().halt.as_ref().and_then(Halt::asked));
        if stopped.is_some() {
            return Err(HALTED.to_string());
        }
    }
    Ok(())
}
