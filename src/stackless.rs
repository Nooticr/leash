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
//! - **nesting**: how many defaults, rules, agents given values and `check`s
//!   are inside one another, which the engine plays by its own recursion: a
//!   fixed [`NEST`], so that it is the same on every machine.
//!
//! All three are counts of what the program does, never of what the machine
//! has: the same program gives the same value, or fails at the same point,
//! wherever and however often it is played.

use crate::ast::*;
use crate::each::{self, Each};
use crate::expr::{self, Around, Locals};
use crate::host::{Halt, Host};
use crate::shared::{self, Val};
use serde_json::Value;
use std::cell::RefCell;

/// Expressions one evaluation may work out before the engine says it will not
/// end. About a minute of the engine's own time, at the speed it has.
pub const STEPS: u64 = 200_000_000;
/// Calls of `fn`s open at once, tail calls aside. Each is a few hundred
/// bytes of memory.
pub const DEPTH: usize = 250_000;
/// How many evaluations may be inside one another by way of a default, of a
/// rule, or of what an agent or a `check` is given, which are played by the
/// engine's own recursion.
pub const NEST: usize = 200;

/// The nesting from which the rest is played on a thread of its own, with a
/// stack made for it: a run is often on a small one (a server's thread, a
/// test's), and how deep an evaluation may go must not depend on where it is
/// played.
const SPILL: usize = 4;
pub(crate) const SPILL_STACK: usize = 128 << 20;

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

/// A test's evaluation begins with nothing spent, and may not go on for long.
#[cfg(test)]
pub(crate) fn start_over() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        (s.steps, s.most_steps) = (0, 5_000_000);
    });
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
            "defaults, rules, and what agents and `check`s are given go {NEST} deep inside one another (`fn f(n: Int = f())`, a default that asks for itself): put the recursion in the body of an `fn`, where it is not limited that way"
        ));
    }
    if nest.0 == SPILL {
        return on_a_large_stack(move || play(e, env, locals, host))?;
    }
    play(e, env, locals, host)
}

/// One step more, of what is played elsewhere as part of an evaluation.
#[inline(never)]
pub(crate) fn step_of(last_call: &str) -> Result<(), String> {
    step(last_call)
}

/// Plays `f` on a thread with room to go deep, as a part of the evaluation
/// that asks for it: counted with it, and stopped with it.
pub(crate) fn on_a_large_stack<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T, String> {
    let state = STATE.with(|s| s.borrow().clone());
    let (out, steps, code) = std::thread::scope(|sc| {
        std::thread::Builder::new()
            .stack_size(SPILL_STACK)
            .spawn_scoped(sc, move || {
                STATE.with(|s| *s.borrow_mut() = state);
                let out = f();
                let steps = STATE.with(|s| s.borrow().steps);
                (out, steps, crate::failure::given())
            })
            .map_err(|why| format!("no room to go deeper ({why})"))
            .map(|h| {
                h.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
    })?;
    // What the thread spent is what this evaluation has spent.
    STATE.with(|s| s.borrow_mut().steps = steps);
    crate::failure::take_given(code);
    Ok(out)
}

/// What is left to do. A task is two words, and says what it is of by where
/// that stands in the program: they are what the loop below spends its time
/// putting down and taking up.
enum Task<'a> {
    /// Work out an expression, and leave its value on the stack of values.
    Eval(&'a Expr),
    /// The parts of an expression are worked out: make its value of them.
    Then(&'a Expr),
    /// A block: its names, each from those before, then its last line.
    Block(&'a Block),
    /// Name the value just worked out, for what follows.
    Bind(&'a String),
    /// Forget the names given since the locals were this long.
    Forget(usize),
    /// The right side of an `&&` or an `||`, which is its value.
    Right,
    Guard(Box<Guarded<'a>>),
    /// A call of the `fn`, or of the shape of an `enum`, that was found last.
    Call(&'a Expr),
    /// The end of a call: its locals are given up, its value held to the
    /// type the `fn` says.
    Exit,
    /// A value written where a method is asked something: it is there, and
    /// is not a step.
    Written(&'a Value),
    /// A method, once the values it is given are worked out.
    Answer(&'a Expr),
    /// A method that asks something of each item, once one has answered.
    Each(Box<Each<'a>>),
}

/// What a call is of.
enum Called<'a> {
    Fn(&'a FnDecl),
    Shape(&'a Variant),
}

/// A call that is open: its names, and the `fn` it is of. A call in tail
/// position takes the place of the one it is in and changes the second:
/// what is checked at the end is what the first said and what the last gave,
/// which the compiler has already tied together.
struct Frame<'a> {
    locals: Locals,
    first: &'a FnDecl,
    last: &'a FnDecl,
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
    // The calls that are open: the innermost last. Below them, `locals` is
    // the caller's.
    let mut frames: Vec<Frame<'a>> = vec![];
    // What the calls whose values are being worked out are of.
    let mut called: Vec<Called<'a>> = vec![];
    let mut last_call: &str = "";

    while let Some(task) = tasks.pop() {
        // Whose names and values are at hand: a call's own, or the caller's.
        let (here, at): (&Around, &mut Locals) = match frames.last_mut() {
            Some(f) => (&inner, &mut f.locals),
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
                        tasks.push(Task::Then(e));
                        for p in parts.iter().rev() {
                            if let Part::Expr(x) = p {
                                tasks.push(Task::Eval(x));
                            }
                        }
                    }
                    Expr::List(items) | Expr::Tuple(items) => {
                        tasks.push(Task::Then(e));
                        tasks.extend(items.iter().rev().map(Task::Eval));
                    }
                    Expr::Struct(_, items) => {
                        tasks.push(Task::Then(e));
                        tasks.extend(items.iter().rev().map(|it| match it {
                            StructItem::Spread(x) | StructItem::Field(_, x) => Task::Eval(x),
                        }));
                    }
                    // The right side of these is worked out only where the
                    // left does not settle it.
                    Expr::Binary(l, "&&" | "||" | "??", _) => {
                        tasks.push(Task::Then(e));
                        tasks.push(Task::Eval(l));
                    }
                    Expr::Binary(l, _, r) => {
                        tasks.push(Task::Then(e));
                        tasks.push(Task::Eval(r));
                        tasks.push(Task::Eval(l));
                    }
                    Expr::Not(x)
                    | Expr::Neg(x)
                    | Expr::Field(x, _)
                    | Expr::If(x, ..)
                    | Expr::Match(x, ..) => {
                        tasks.push(Task::Then(e));
                        tasks.push(Task::Eval(x));
                    }
                    Expr::Call(x, ..) => {
                        tasks.push(Task::Then(e));
                        tasks.push(aside(x));
                    }
                    Expr::Agent(AgentRef { name, args, .. }) | Expr::Rule(name, args) => {
                        let of = file.func(name).map(Called::Fn).or_else(|| {
                            let (_, shape) = file.variant(name)?;
                            Some(Called::Shape(shape))
                        });
                        let built_in = || {
                            matches!(e, Expr::Rule(..))
                                && name != expr::PREVIOUS
                                && expr::is_built_in(name)
                        };
                        if let Some(of) = of {
                            called.push(of);
                            tasks.push(Task::Call(e));
                        } else if built_in() {
                            tasks.push(Task::Then(e));
                        } else {
                            // An agent, a rule: played by the engine's own
                            // recursion; what they hold comes back here.
                            vals.push(expr::eval_native(e, here, at, host)?);
                            continue;
                        }
                        tasks.extend(args.iter().rev().map(Task::Eval));
                    }
                    // So is a `check`.
                    Expr::Check(..) => vals.push(expr::eval_native(e, here, at, host)?),
                }
            }
            Task::Then(e) => match e {
                Expr::Binary(_, "??", r) => {
                    if vals.last().is_some_and(Val::is_null) {
                        vals.pop();
                        tasks.push(Task::Eval(r));
                    }
                }
                Expr::Binary(_, op @ ("&&" | "||"), r) => {
                    let a = expr::boolean(vals.pop().expect("a value"), "the left side")?;
                    if (*op == "&&" && !a) || (*op == "||" && a) {
                        vals.push(Val::Bool(a));
                    } else {
                        tasks.push(Task::Right);
                        tasks.push(Task::Eval(r));
                    }
                }
                Expr::Binary(l, op, r) => {
                    let b = vals.pop().expect("a value");
                    let a = vals.pop().expect("a value");
                    vals.push(expr::binary(op, a, b, l, r, here, at)?);
                }
                Expr::If(_, then, els) => {
                    let c =
                        expr::boolean(vals.pop().expect("a value"), "the condition of the `if`")?;
                    tasks.push(Task::Block(if c { then } else { els }));
                }
                Expr::Match(_, arms, ruled) => {
                    let skip = ruled.unwrap_or(0).min(arms.len());
                    let v = vals.pop().expect("a value");
                    arm(&arms[skip..], v, 0, 0, file, at, &mut tasks)?;
                }
                Expr::Field(_, name) => {
                    let v = vals.pop().expect("a value");
                    vals.push(expr::field_in(&v, name, file)?);
                }
                Expr::Not(_) => {
                    let v = vals.pop().expect("a value");
                    vals.push(Val::Bool(!expr::boolean(v, "the value after `!`")?));
                }
                Expr::Neg(_) => {
                    let v = vals.pop().expect("a value");
                    vals.push(expr::negated(v)?);
                }
                Expr::Str(parts) => {
                    let said = written(parts, &mut vals)?;
                    vals.push(said);
                }
                Expr::List(items) | Expr::Tuple(items) => {
                    let items = last(&mut vals, items.len());
                    vals.push(Val::from(items));
                }
                Expr::Struct(name, items) => {
                    let worked = last(&mut vals, items.len());
                    vals.push(expr::record_made(name, items, worked, file)?);
                }
                Expr::Rule(name, args) => {
                    let given = last(&mut vals, args.len());
                    vals.push(expr::built_in(name, given, file)?);
                }
                Expr::Call(..) => ask(task, &mut tasks, &mut vals, at, file)?,
                Expr::Lit(_) | Expr::Var(_) | Expr::Agent(_) | Expr::Check(..) => {
                    unreachable!("worked out at once")
                }
            },
            Task::Written(v) => vals.push(Val::from(v)),
            Task::Answer(_) | Task::Each(_) => ask(task, &mut tasks, &mut vals, at, file)?,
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
            Task::Right => {
                let b = expr::boolean(vals.pop().expect("a value"), "the right side")?;
                vals.push(Val::Bool(b));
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
            Task::Call(e) => {
                let (n, names): (usize, &[Option<String>]) = match e {
                    Expr::Agent(r) => (r.args.len(), &r.names),
                    Expr::Rule(_, args) => (args.len(), &[]),
                    _ => unreachable!("a call"),
                };
                let worked = last(&mut vals, n);
                let decl = match called.pop().expect("what it is a call of") {
                    Called::Fn(decl) => decl,
                    Called::Shape(shape) => {
                        let params = shape.params();
                        let what = || format!("`{}`", shape.tag());
                        let given =
                            expr::bind_values(&what, &params, worked, names, true, here, host)?;
                        vals.push(expr::shape_finish(shape, &params, given, file)?);
                        continue;
                    }
                };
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
                if k > 0 && matches!(tasks[k - 1], Task::Exit) {
                    tasks.truncate(k);
                    let f = frames.last_mut().expect("the call this one replaces");
                    f.locals = given;
                    f.last = decl;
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
                    tasks.push(Task::Exit);
                    frames.push(Frame {
                        locals: given,
                        first: decl,
                        last: decl,
                    });
                }
                tasks.push(Task::Block(&decl.body));
            }
            Task::Exit => {
                let Frame { first, last, .. } = frames.pop().expect("the call that ends");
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

/// The last so many values worked out, in order.
fn last(vals: &mut Vec<Val>, n: usize) -> Vec<Val> {
    vals.split_off(vals.len() - n)
}

/// A step of a method: what it is given, what it asks of an item, or its
/// answer. Apart from the loop above, whose speed is that of every
/// expression: the more it holds, the worse the compiler does by it.
#[inline(never)]
fn ask<'a>(
    task: Task<'a>,
    tasks: &mut Vec<Task<'a>>,
    vals: &mut Vec<Val>,
    locals: &mut Locals,
    file: &File,
) -> Result<(), String> {
    match task {
        Task::Then(e @ Expr::Call(_, name, args)) => match args.as_slice() {
            [Arg::Lambda(item, of)] => {
                let each = Each::of(name, of, vals.pop().expect("a value"))?;
                match each.given() {
                    None => vals.push(each.finish()?),
                    Some(v) => {
                        locals.push((item.to_string(), v));
                        tasks.push(Task::Each(Box::new(each)));
                        tasks.push(aside(of));
                    }
                }
            }
            // The value, or this one when it is not there: worked out only
            // then.
            [Arg::Expr(x)] if name == "or" => {
                if expr::missing(vals.last().expect("a value")) {
                    vals.pop();
                    tasks.push(aside(x));
                }
            }
            args => {
                tasks.push(Task::Answer(e));
                for a in args.iter().rev() {
                    match a {
                        Arg::Expr(x) => tasks.push(aside(x)),
                        Arg::Lambda(..) => return Err(each::takes_none(name)),
                    }
                }
            }
        },
        Task::Answer(Expr::Call(_, name, args)) => {
            let given = last(vals, args.len());
            let asked = vals.pop().expect("a value");
            vals.push(expr::method(asked, name, given, file)?);
        }
        Task::Each(mut each) => {
            let gave = vals.pop().expect("what the item gave");
            let next = match each.take(gave, file)? {
                true => each.given(),
                false => None,
            };
            match next {
                // The next item, under the name of the one before.
                Some(v) => {
                    locals.last_mut().expect("the item").1 = v;
                    let of = each.of;
                    tasks.push(Task::Each(each));
                    tasks.push(aside(of));
                }
                None => {
                    locals.pop();
                    vals.push(each.finish()?);
                }
            }
        }
        _ => unreachable!("a step of a method"),
    }
    Ok(())
}

/// What a method is asked of, is given, or asks of each item.
fn aside(e: &Expr) -> Task<'_> {
    match e {
        Expr::Lit(v) => Task::Written(v),
        _ => Task::Eval(e),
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

/// A text with the values its braces hold, which end what is worked out.
#[inline(never)]
fn written(parts: &[Part], vals: &mut Vec<Val>) -> Result<Val, String> {
    let k = parts.iter().filter(|p| matches!(p, Part::Expr(_))).count();
    let mut worked = vals.drain(vals.len() - k..);
    let mut s = String::new();
    for p in parts {
        match p {
            Part::Lit(t) => s.push_str(t),
            Part::Expr(_) => {
                let said = worked.next().expect("a part");
                let said = said.text()?;
                crate::shared::room_for(s.len() + said.len())?;
                s.push_str(&said);
            }
        }
    }
    Ok(Val::from(s))
}

/// One more expression worked out: counted, and held to what the program
/// allows. A run told to stop is looked for now and then. It is part of the
/// loop above: a call of it takes a sixth of the time of a small `fn`.
#[inline(always)]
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
