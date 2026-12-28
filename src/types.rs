//! The types of expressions, worked out before anything runs. A field that
//! does not exist, a number compared with a text, a result of the wrong
//! shape: each would otherwise be found by a run, at the cost of an agent's
//! attempt, or not found at all. Where a type cannot be known (a context
//! value, the answer of a tool), nothing is claimed and the run decides.

/// In a task's checks: what its tools answered in this attempt and the ones before.
pub const WORKED_OUT: &str = "worked_out";

/// In the words of an `ensure check ... else "..."`: what the tool answered.
pub const ANSWERED: &str = "answered";

use crate::ast::*;
use crate::expr::type_name;
use std::collections::{HashMap, HashSet};

/// A type, or "not known before the run".
type Ty = Option<Type>;
type Scopes = Vec<HashMap<String, Ty>>;

/// A record written with no type: the one it is, where that is known, and those
/// it is written for, each with its line.
type Loosely = (Option<String>, Vec<(String, usize)>);

struct Typer<'a> {
    f: &'a File,
    errs: Vec<String>,
    /// The workflow whose steps are being read.
    wf: String,
    /// The type of what each workflow is `one per` of, once known.
    of_runs: HashMap<String, Type>,
    /// For each open workflow, the agent that performs its tasks that name
    /// none, when the program says which by name.
    performers: Vec<Option<String>>,
    /// What the `yield`s of each open block hand out.
    yields: Vec<Vec<Ty>>,
    /// The `stages` whose steps are looked at, the innermost last.
    stands_in: Vec<&'a Stages>,
    /// Beside each open `yields`: whether anything yielded there holds two
    /// kinds of choice, so the name the block binds carries the mark.
    yield_mix: Vec<Option<String>>,
    /// What a loop gave that ends only on a value: typed as one, though a
    /// program that still asks whether it is none is not refused for it.
    surely: HashSet<String>,
    /// What each record written with no type is, by the place of it, with
    /// the types it is written for; and which of them are given the defaults
    /// of theirs, on which line: what is handed on under a name is not.
    made_of: HashMap<usize, Loosely>,
    filled: HashSet<(String, String, usize)>,
    /// What is read was written out of a schema (`type Order from "..."`),
    /// which may ask twice whether a value is there.
    by_schema: bool,
    /// What a request is made of: a secret may go in it.
    sends: bool,
    /// The expression typed last, when it is a text written out (or a list
    /// of them): the one thing that can stand where one of a few texts is
    /// wanted without being of that type.
    lit: Option<Vec<String>>,
    /// Of an `if` or a `match` (by address) whose ways are of one kind of
    /// choice or texts written out: the kind, and those texts. And of the
    /// expression typed last, as `lit`.
    few_ways: HashMap<usize, (Type, Vec<String>)>,
    few: Option<(Type, Vec<String>)>,
    /// What the arms of the `match` typed last give, each its own.
    arms_give: Vec<Ty>,
    /// `type Status = "open" | "closed" | Text`: the words that each such type
    /// expects.
    opens: HashMap<String, Vec<String>>,
    /// The expressions (by address) whose value is of such a type, and which:
    /// they are worked with as texts. A name that a `let` gave one is marked
    /// in its scope (`known_key`).
    expects: HashMap<usize, String>,
    /// Lists and `+`s (by address) that hold two kinds of choice: texts
    /// wherever texts will do, refused where one kind is wanted. A name
    /// bound to one is marked in its own scope (`mixed_key`), so that it
    /// goes with the name: shadowed, rebound or out of scope, it is gone.
    mixed: HashMap<usize, String>,
    /// What was said against a list of several kinds, by its place, and the
    /// lists that may be so: those written where a `Json` is expected.
    kinds: HashMap<usize, String>,
    free: std::collections::HashSet<usize>,
    /// What each field of a record written with no type was given (by the
    /// address of its value): its type, and the texts it can be.
    put: HashMap<usize, Put>,
    /// Whether a text there is held to a few of them as the run gets there:
    /// `let g: Guest = { kind: word }`.
    as_it_runs: bool,
    /// What `one_type` just saw of two kinds of choice, for the `if` or the
    /// `match` it was asked by.
    one_mix: Option<String>,
    /// The still values a question was asked of, each with the names it
    /// reads: what is carried along when one of those names is asked about.
    asked: std::collections::BTreeMap<String, Vec<String>>,
    /// The types the `fn` being read takes, and what each must be able to do.
    bounds: Vec<TypeParam>,
    /// Which `fn` each numbered call is a call of, and the `fn`s written
    /// out for the types they are used with.
    settled: crate::generic::Settled,
    /// The last number a call was given.
    next: usize,
    /// `fn`s written out for a type, not read yet: each as it was written,
    /// with the types it is given.
    queue: Vec<(FnDecl, Vec<(String, Type)>)>,
    /// The types the `fn` being written out is given (`T` is `Price`). Its
    /// body is read with its `T` still a `T`, so that `x.tag()` of an `x:
    /// T` is the trait's `tag` for `Price`, never another `tag` that
    /// `Price` has where the `fn` was written.
    given: Vec<(String, Type)>,
    written_out: std::collections::HashSet<String>,
    /// A value a question settled is read once more as written, to say
    /// which `fn` its method calls are calls of.
    again: bool,
    /// The words of a test are read: what may be none is asked there as if it
    /// were not, since a test that meets none fails, and says so.
    tests: bool,
    /// Where the call of a method being settled is (its address): a method
    /// of a map that takes nothing is written again there.
    site: usize,
    /// The member that wrote the code being read, when another member did
    /// (`File::scoping`): the methods it calls are those its own program
    /// would give it.
    origin: Option<String>,
    /// The `fn` being read, as it was written (not as written out for a
    /// type).
    current: Option<String>,
    /// Each `previous(name)` read while nothing says what `name` is: where
    /// its loop's scope is, and the name (`rounds`).
    unknown: Vec<(usize, String)>,
    /// What was learned of those names, for each loop (its place).
    learned: HashMap<usize, HashMap<String, Type>>,
    /// What stands where each task and question that a test tells apart
    /// (`task t when ...`) is asked for, by name and by place.
    stands: HashMap<String, HashMap<usize, Scopes>>,
}

/// The name under which a step is told how often it was tried.
pub const ATTEMPT: &str = "attempt";

/// What a loop's round or item reads of the one before (`previous(name)`):
/// each name its steps give a value to, as a value that may be none.
fn carried(steps: &[Step]) -> HashMap<String, Option<Type>> {
    let mut names = vec![];
    crate::link::loop_names(steps, &mut names);
    names
        .into_iter()
        .map(|(n, t)| {
            (
                crate::expr::previous_key(&n),
                t.map(|t| match t {
                    Type::Optional(_) => t,
                    t => Type::Optional(Box::new(t)),
                }),
            )
        })
        .collect()
}

/// The key, beside a name in its scope, that says the name holds two kinds
/// of choice. No name can be written with a NUL in it.
fn mixed_key(name: &str) -> String {
    format!("\u{0}mixed:{name}")
}

/// The key, beside a name in its scope, that says which texts the name can
/// stand for, where whatever it was given was written out: `{"texts": [...]}`,
/// or `{"parts": [...]}` for a tuple.
fn texts_key(name: &str) -> String {
    format!("\u{0}texts:{name}")
}

/// The key, beside a name that a `let` gave, that says of which type its value
/// is, where that is a text that some words are expected of.
fn known_key(name: &str) -> String {
    format!("\u{0}known:{name}")
}

/// The text an expression spells, when it spells one with nothing worked
/// into it.
fn spelled(e: &Expr) -> Option<String> {
    match e {
        Expr::Lit(serde_json::Value::String(s)) => Some(s.clone()),
        Expr::Str(parts) => parts
            .iter()
            .map(|p| match p {
                Part::Lit(t) => Some(t.as_str()),
                Part::Expr(_) => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|all| all.concat()),
        _ => None,
    }
}

/// `none`, as it is written. (A program may give that name to a value of its
/// own: whoever asks says whether it did.)
fn none_written(x: &Expr) -> bool {
    matches!(x, Expr::Lit(serde_json::Value::Null)) || matches!(x, Expr::Var(n) if n == "none")
}

/// The values an `if` or a `match` can give, each with the names that hide
/// those of the scopes there.
fn ways<'e>(e: &'e Expr, hidden: &[String]) -> Vec<(&'e Expr, Vec<String>)> {
    let way = |b: &'e Block, mut names: Vec<String>| {
        names.extend(b.lets.iter().map(|(n, _)| n.clone()));
        names.extend(hidden.iter().cloned());
        (&b.value, names)
    };
    match e {
        Expr::If(_, a, b) => vec![way(a, vec![]), way(b, vec![])],
        Expr::Match(_, arms, _) => arms
            .iter()
            .map(|arm| {
                let mut names = vec![];
                arm.pats.iter().for_each(|p| p.binds(&mut names));
                way(&arm.body, names)
            })
            .collect(),
        _ => vec![],
    }
}

fn written(e: &Expr) -> Option<Vec<String>> {
    // A branch that gives `none` gives no text: the value is one of the
    // others', or none.
    fn branch(e: &Expr) -> Option<Vec<String>> {
        if none_written(e) || matches!(e, Expr::List(items) if items.is_empty()) {
            return Some(vec![]);
        }
        written(e)
    }
    // A list, written out in one place or in several added together.
    fn listed(e: &Expr) -> bool {
        match e {
            Expr::List(_) => true,
            Expr::If(_, a, b) => listed(&a.value) && listed(&b.value),
            Expr::Binary(a, "+", b) => listed(a) && listed(b),
            _ => false,
        }
    }
    match e {
        Expr::Binary(a, "+", b) if listed(e) => Some([branch(a)?, branch(b)?].concat()),
        Expr::List(items) if !items.is_empty() => items.iter().map(spelled).collect(),
        // Every branch a text written out: the value is one of them.
        Expr::If(_, a, b) => {
            let mut all = branch(&a.value)?;
            all.extend(branch(&b.value)?);
            Some(all)
        }
        Expr::Match(_, arms, None) => {
            let mut all = vec![];
            for arm in arms {
                all.extend(branch(&arm.body.value)?);
            }
            Some(all)
        }
        other => spelled(other).map(|s| vec![s]),
    }
    .filter(|all| !all.is_empty())
}

thread_local! {
    /// The types of the program that are one of a few texts. `compatible`
    /// and `plain` are asked from everywhere and are not handed the program.
    static CHOICES: std::cell::RefCell<HashMap<String, Vec<String>>> = Default::default();
}

/// A field the compiler read: the line of the step it is read in, its
/// name, and the type it was read of when that is a type by name.
#[derive(Debug, Clone)]
pub struct Read {
    pub line: usize,
    pub name: String,
    pub of: Option<String>,
    pub what: Told,
    /// The type of a name, as the compiler holds it.
    pub ty: Option<Type>,
}

/// What a `Read` tells of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Told {
    /// A field read: `of` is the type it is read of.
    Field,
    /// A method called: `of` is whose it is, `trait Summary` or `type Lead`.
    Method,
    /// A name a workflow binds: `line` is the workflow's, `of` its type.
    Name,
}

thread_local! {
    /// The records written with braces and no type (`{ name: "x" }`), by
    /// the name the checker gives their type (`{name: Text}`): the fields
    /// each has. Such a type stands wherever any type is wanted, as before;
    /// what is read of it is held to the fields it has.
    static LOOSE: std::cell::RefCell<HashMap<String, Vec<(String, Type)>>> = Default::default();
}

/// Whether a type is that of a record written with no type.
type Put = (Ty, Option<Vec<String>>, Option<(Type, Vec<String>)>);

fn loose(t: &Type) -> bool {
    matches!(t, Type::Named(n) if n.starts_with('{'))
}

/// Whether a value of a type is a secret or has one in it, that of a record
/// written with no type too.
fn holds_secret(t: &Type, f: &File) -> bool {
    match t {
        Type::Named(n) if loose(t) => {
            let its = LOOSE.with(|l| l.borrow().get(n).cloned());
            its.is_some_and(|all| all.iter().any(|(_, t)| holds_secret(t, f)))
        }
        Type::List(t) | Type::Map(t) | Type::Optional(t) => holds_secret(t, f),
        Type::Tuple(all) => all.iter().any(|t| holds_secret(t, f)),
        _ => crate::secrets::within(t, f),
    }
}

thread_local! {
    /// For an editor: each field read, kept while someone asks for them.
    static READS: std::cell::RefCell<Option<Vec<Read>>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f`, and gives with its answer every field the compiler read on
/// the way.
pub(crate) fn reading<T>(f: impl FnOnce() -> T) -> (T, Vec<Read>) {
    READS.with(|r| *r.borrow_mut() = Some(vec![]));
    let out = f();
    (
        out,
        READS.with(|r| r.borrow_mut().take()).unwrap_or_default(),
    )
}

/// Runs `f` with nothing recorded for an editor, and what was being
/// recorded (and the workflow it was recorded of) left as it was.
pub(crate) fn unrecorded<T>(f: impl FnOnce() -> T) -> T {
    // Put back on the way out, a panic included (see `crate::untraced`).
    struct Back(Option<Vec<Read>>, usize);
    impl Drop for Back {
        fn drop(&mut self) {
            let kept = self.0.take();
            ITEM.with(|i| i.set(self.1));
            READS.with(|r| *r.borrow_mut() = kept);
        }
    }
    let _back = Back(
        READS.with(|r| r.borrow_mut().take()),
        ITEM.with(|i| i.get()),
    );
    f()
}

pub(crate) fn recording() -> bool {
    READS.with(|r| r.borrow().is_some())
}

fn note_read(of: &Ty, name: &str, line: usize) {
    READS.with(|r| {
        if let Some(kept) = r.borrow_mut().as_mut() {
            kept.push(Read {
                line,
                name: name.to_string(),
                of: match of {
                    Some(Type::Named(n)) if !n.is_empty() => Some(n.clone()),
                    _ => None,
                },
                what: Told::Field,
                ty: None,
            });
        }
    });
}

/// A method called on a line: whose it is.
fn note_call(name: &str, whose: String, line: usize) {
    READS.with(|r| {
        if let Some(kept) = r.borrow_mut().as_mut() {
            kept.push(Read {
                line,
                name: name.to_string(),
                of: Some(whose),
                what: Told::Method,
                ty: None,
            });
        }
    });
}

thread_local! {
    /// The workflow being read, by its line: whose names `bind` gives.
    static ITEM: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// The types made from a type that takes types: those the program
    /// writes, and those worked out along the way (`Ok(3)` is a
    /// `Result<Int, _>`).
    static MADE: std::cell::RefCell<Applied> = Default::default();
    /// The types that are another held to more, and what each is.
    static NARROWED: std::cell::RefCell<HashMap<String, Type>> = Default::default();
}

/// Which declared type a type was made from, and given what.
fn origin(name: &str) -> Option<(String, Vec<Type>)> {
    MADE.with(|m| m.borrow().get(name).cloned())
}

/// `Page` given `Lead`: the type `Page<Lead>`.
fn applied(base: &str, args: Vec<Type>) -> Type {
    MADE.with(|m| apply(base, args, &mut m.borrow_mut()))
}

/// A type with each `T` put for what it stands for.
fn put(t: &Type, given: &[(String, Type)]) -> Type {
    MADE.with(|m| t.with(given, &mut m.borrow_mut()))
}

/// Whether a `T` is still somewhere in a type.
fn open(t: &Type) -> bool {
    MADE.with(|m| t.open(&m.borrow()))
}

/// The type methods are looked up under: the declared type a value's type
/// was made from, or the type's own name.
fn key_of(t: &Type) -> Option<String> {
    match t {
        Type::Named(n) if n.is_empty() => None,
        Type::Named(n) => Some(origin(n).map(|(base, _)| base).unwrap_or_else(|| n.clone())),
        Type::Text
        | Type::Int
        | Type::Number
        | Type::Bool
        | Type::Url
        | Type::Money
        | Type::Duration
        | Type::Json
        | Type::Audio
        | Type::Image
        | Type::Video
        | Type::Document
        | Type::Model3D
        | Type::File => Some(type_name(t)),
        _ => None,
    }
}

/// What the types a declaration takes (`open`) must be for a value of type
/// `got` to go where `want` is written. Two values that say otherwise of
/// one of them are a `clash`.
fn unify(
    want: &Type,
    got: &Type,
    open: &[String],
    found: &mut Vec<(String, Type)>,
    clash: &mut Vec<(String, Type, Type)>,
) {
    if got.is_hole() || got.is_nothing() {
        return;
    }
    match (want, got) {
        (Type::Param(p), _) if open.contains(p) => {
            match found.iter().find(|(n, _)| n == p).map(|(_, t)| t.clone()) {
                Some(had) => {
                    if !compatible(got, &had) && !compatible(&had, got) {
                        clash.push((p.clone(), had, got.clone()));
                    }
                }
                None => found.push((p.clone(), got.clone())),
            }
        }
        (Type::Optional(w), Type::Optional(g)) => unify(w, g, open, found, clash),
        (Type::Optional(w), g) => unify(w, g, open, found, clash),
        (Type::List(w), Type::List(g)) | (Type::Map(w), Type::Map(g)) => {
            unify(w, g, open, found, clash)
        }
        (Type::Tuple(ws), Type::Tuple(gs)) if ws.len() == gs.len() => {
            for (w, g) in ws.iter().zip(gs) {
                unify(w, g, open, found, clash);
            }
        }
        (Type::Named(w), Type::Named(g)) if w != g => {
            if let (Some((bw, aw)), Some((bg, ag))) = (origin(w), origin(g)) {
                if bw == bg && aw.len() == ag.len() {
                    for (w, g) in aw.iter().zip(&ag) {
                        unify(w, g, open, found, clash);
                    }
                }
            }
        }
        _ => {}
    }
}

fn choices_of(t: &Type) -> Option<Vec<String>> {
    match t {
        Type::Named(n) => CHOICES.with(|c| c.borrow().get(n).cloned()),
        _ => None,
    }
}

pub fn check(f: &File) -> Vec<String> {
    settle(f, 0).0
}

/// The types of a whole program, and what they settle of its calls: which
/// `fn` each method call is a call of, and the `fn`s written out for the
/// types they are used with. `next` is the last number a call was given.
pub fn settle(f: &File, next: usize) -> (Vec<String>, crate::generic::Settled) {
    MADE.with(|m| *m.borrow_mut() = f.applied.clone());
    NARROWED.with(|n| {
        *n.borrow_mut() = (f.types.iter())
            .filter(|t| t.held.is.is_some())
            .map(|t| (t.name.clone(), f.bare(&Type::Named(t.name.clone()))))
            .collect()
    });
    CHOICES.with(|c| {
        *c.borrow_mut() = f
            .types
            .iter()
            .filter(|t| !t.choices.is_empty())
            .map(|t| (t.name.clone(), t.choices.clone()))
            .collect()
    });
    let mut t = Typer {
        f,
        errs: vec![],
        wf: String::new(),
        of_runs: HashMap::new(),
        performers: vec![],
        yields: vec![],
        stands_in: vec![],
        yield_mix: vec![],
        surely: HashSet::new(),
        made_of: HashMap::new(),
        filled: HashSet::new(),
        by_schema: false,
        sends: false,
        lit: None,
        few_ways: HashMap::new(),
        opens: (f.types.iter())
            .filter(|t| !t.held.known.is_empty())
            .map(|t| (t.name.clone(), t.held.known.clone()))
            .collect(),
        expects: HashMap::new(),
        few: None,
        arms_give: vec![],
        mixed: HashMap::new(),
        kinds: HashMap::new(),
        free: Default::default(),
        put: HashMap::new(),
        as_it_runs: false,
        one_mix: None,
        asked: Default::default(),
        bounds: vec![],
        settled: Default::default(),
        next,
        queue: vec![],
        given: vec![],
        written_out: Default::default(),
        again: false,
        tests: false,
        site: 0,
        origin: None,
        current: None,
        unknown: vec![],
        learned: Default::default(),
        stands: (f.tests.iter().flat_map(|t| t.plays()))
            .flat_map(|t| &t.steps)
            .filter_map(|s| match s {
                TestStep::Task(n, _, Some(_)) | TestStep::Answer(n, _, _, Some(_), _) => {
                    Some((n.clone(), HashMap::new()))
                }
                _ => None,
            })
            .collect(),
    };
    let mut gates: Vec<(&Hook, usize)> = f
        .policy_gates
        .iter()
        .zip(&f.policy_gate_lines)
        .map(|(h, l)| (h, *l))
        .collect();
    for ap in &f.agent_policies {
        gates.extend(ap.gates.iter().map(|(h, l)| (h, *l)));
    }
    for (h, line) in gates {
        let line = &line;
        if let Hook::Gate(_, cond, src) = h {
            let mut globals: HashMap<String, Ty> = context_of(f);
            globals.extend(
                crate::policy_scope::hours_in(cond)
                    .into_iter()
                    .map(|n| (n, Some(Type::Bool))),
            );
            globals.extend(f.texts.iter().map(|x| (x.name.clone(), Some(x.ty()))));
            globals.extend(f.team.iter().flat_map(|t| {
                t.metrics
                    .iter()
                    .map(|m| (m.name.clone(), Some(m.ty.clone())))
            }));
            globals.extend(f.team.iter().flat_map(|t| {
                t.metrics
                    .iter()
                    .map(|m| (m.name.clone(), Some(m.ty.clone())))
            }));
            let got = t.expr(cond, &vec![globals], &mut vec![], *line);
            t.boolean(&got, *line, &format!("`require {src}`"));
        }
    }
    // The conditions of the policy's rules read a call's arguments: those
    // of the one tool the rule names, typed by its contract.
    for r in &f.autonomy_rules {
        let typed_for = |tools: &Vec<String>| -> Option<HashMap<String, Ty>> {
            let one = match tools.as_slice() {
                [t] if !t.ends_with('*') => Some(t.as_str()),
                [] => r.single(),
                _ => None,
            }?;
            f.contract(one).map(|c| {
                c.inputs
                    .iter()
                    .map(|(n, ty)| (n.clone(), Some(ty.clone())))
                    .collect()
            })
        };
        let conds = r
            .arms
            .iter()
            .filter_map(|a| {
                a.when
                    .as_ref()
                    .map(|w| (&w.0, &w.1, a.line, typed_for(&a.tools)))
            })
            .chain(r.bounds.iter().filter_map(|b| {
                b.when
                    .as_ref()
                    .map(|w| (&w.0, &w.1, b.line, typed_for(&b.tools)))
            }));
        for (e, src, line, typed) in conds {
            let scope = match &typed {
                Some(m) => m.clone(),
                None => {
                    let mut read = vec![];
                    crate::expr::reads(e, &mut vec![], &mut read);
                    read.into_iter().map(|n| (n, None)).collect()
                }
            };
            let got = t.expr(e, &vec![scope], &mut vec![], line);
            t.boolean(&got, line, &format!("`when {src}`"));
        }
    }
    if let Some(team) = &f.team {
        let scopes: Scopes = vec![team
            .metrics
            .iter()
            .map(|m| (m.name.clone(), Some(m.ty.clone())))
            .collect()];
        for (e, src, line) in &team.targets {
            let got = t.expr(e, &scopes, &mut vec![], *line);
            t.boolean(&got, *line, &format!("`target {src}`"));
        }
    }
    let kept = f.types.iter().filter(|d| d.from.is_some());
    let from_schemas: HashSet<&str> = (kept.flat_map(|d| &d.guards))
        .map(|g| g.rule.as_str())
        .collect();
    let made: HashMap<&str, _> = (f.made()).map(|(t, m)| (m.rule.as_str(), (t, m))).collect();
    for r in &f.rules {
        let scopes: Scopes = vec![r
            .params
            .iter()
            .map(|p| (p.name.clone(), Some(p.ty.clone())))
            .collect()];
        t.origin = f.scoping.origin.get(&r.name).cloned();
        if let Some((tool, m)) = made.get(r.name.as_str()) {
            let mut scopes = scopes;
            let texts = f.texts.iter().map(|x| (x.name.clone(), Some(x.ty())));
            scopes.push(texts.collect());
            // A service is given a secret, as an input of the tool is.
            t.sends = true;
            let got = t.expr(&r.body, &scopes, &mut vec![], r.line);
            t.sends = false;
            t.origin = None;
            t.is_sent(tool, m, &got);
            continue;
        }
        t.by_schema = from_schemas.contains(r.name.as_str());
        let got = t.expr(&r.body, &scopes, &mut vec![], r.line);
        t.by_schema = false;
        t.origin = None;
        let what = match of_require(&r.name) {
            Some(of) => format!("a `require` of `{of}`"),
            None => format!("the rule `{}`", r.name),
        };
        t.boolean(&got, r.line, &what);
    }
    // An `fn` gives a value of the type it says, from inputs of the types
    // it says.
    for d in &f.fns {
        t.func(d);
    }
    // An agent reads what it is given and the imported texts, nothing else.
    for a in &f.agents {
        let mut scope: HashMap<String, Ty> = f
            .texts
            .iter()
            .map(|x| (x.name.clone(), Some(x.ty())))
            .collect();
        let mut scopes: Scopes = vec![scope.clone()];
        for p in &a.params {
            if let Some(d) = &p.default {
                t.member(d, &Some(p.ty.clone()), a.line);
                let got = t.expr(d, &scopes, &mut vec![], a.line);
                t.fits(
                    &got,
                    &p.ty,
                    a.line,
                    &format!(
                        "the default of `{}`, an input of agent `{}`,",
                        p.name, a.name
                    ),
                );
            }
            scope.insert(p.name.clone(), Some(p.ty.clone()));
        }
        scopes = vec![scope];
        if let Some(parts) = &a.system_parts {
            t.parts(parts, &scopes, a.line);
        }
        for p in a.house.persona.iter().filter(|p| p.field != "language") {
            t.parts(&p.parts, &scopes, p.line);
        }
        for (setting, input) in &a.given {
            let want = match setting.as_str() {
                "max_tokens" | "max_turns" => Type::Int,
                _ => Type::Text,
            };
            let got = Typer::lookup(&scopes, &[], input);
            t.fits(
                &got,
                &want,
                a.line,
                &format!("`{input}`, which gives agent `{}` its `{setting}`,", a.name),
            );
        }
        if let Some((acts, line)) = &a.on_fail {
            t.actions(acts, &scopes, *line);
        }
    }
    // Where a signal goes on a message broker is a text.
    for s in f.events.iter().flat_map(|d| &d.sends) {
        let Some(to) = &s.to else { continue };
        let mut scope: HashMap<String, Ty> = f
            .texts
            .iter()
            .map(|x| (x.name.clone(), Some(x.ty())))
            .collect();
        let ty = f.signal(&s.signal).map(|x| x.ty.clone());
        if let Some(b) = &s.bind {
            scope.extend(came(b, ty));
        }
        let got = t.expr(to, &vec![scope], &mut vec![], s.line);
        t.fits(
            &got,
            &Type::Text,
            s.line,
            &format!("where `{}` is sent", s.signal),
        );
    }
    // And so is each of its headers, or what is as good as one.
    for s in f.events.iter().flat_map(|d| &d.sends) {
        let ty = f.signal(&s.signal).map(|x| x.ty.clone());
        let mut scope: HashMap<String, Ty> = HashMap::new();
        if let Some(b) = &s.bind {
            scope.extend(came(b, ty));
        }
        for (n, v) in &s.headers {
            let got = t.expr(v, &vec![scope.clone()], &mut vec![], s.line);
            // (One that is none is left out.)
            let own = got.as_ref().map(Type::solid);
            if matches!(
                own,
                Some(Type::Int | Type::Number | Type::Bool | Type::Money)
            ) {
                continue;
            }
            let what = format!("the header \"{n}\" of `{}`", s.signal);
            t.fits(&got, &Type::Optional(Box::new(Type::Text)), s.line, &what);
        }
    }
    // What a webhook hears is true or false, and what it says is its signal.
    for h in &f.webhooks {
        for l in &h.lines {
            let mut scope: HashMap<String, Ty> = f
                .texts
                .iter()
                .map(|x| (x.name.clone(), Some(x.ty())))
                .collect();
            scope.extend(came(&l.bind, Some(l.ty.clone())));
            let scopes: Scopes = vec![scope];
            if let Some(said) = &l.said {
                t.said_with(&l.signal, said, &scopes, l.line);
            }
            if let Some((cond, src)) = &l.cond {
                let got = t.expr(cond, &scopes, &mut vec![], l.line);
                t.boolean(&got, l.line, &format!("`where {src}`"));
            }
            let want = f.signal(&l.signal).map(|s| s.ty.clone());
            t.member(&l.value, &want, l.line);
            let got = t.expr(&l.value, &scopes, &mut vec![], l.line);
            if let Some(want) = &want {
                t.fits(
                    &got,
                    want,
                    l.line,
                    &match h.heard {
                        Some(_) => format!("what is heard and said as `{}`", l.signal),
                        None => format!("what the webhook emits as `{}`", l.signal),
                    },
                );
            }
        }
    }
    // What each shared note is before it is written.
    for set in &f.shared_notes {
        let scope: HashMap<String, Ty> = f
            .texts
            .iter()
            .map(|x| (x.name.clone(), Some(x.ty())))
            .collect();
        let scopes: Scopes = vec![scope];
        for n in &set.notes {
            t.member(&n.default, &Some(n.ty.clone()), n.line);
            let got = t.expr(&n.default, &scopes, &mut vec![], n.line);
            t.fits(
                &got,
                &n.ty,
                n.line,
                &format!(
                    "what note `{}.{}` is before it is written",
                    set.name, n.name
                ),
            );
        }
    }
    // What each workflow is `one per` of, known before the steps that speak
    // of its runs are read.
    for w in &f.workflows {
        for r in &w.body.requires {
            let scopes: Scopes = vec![(w.params.iter())
                .map(|p| (p.name.clone(), Some(p.ty.clone())))
                .chain([("today".to_string(), Some(Type::Text))])
                .collect()];
            let got = t.expr(&r.on, &scopes, &mut vec![], r.line);
            t.boolean(&got, r.line, &format!("`require {}`", r.src));
            let says = t.expr(&r.says, &scopes, &mut vec![], r.line);
            t.fits(&says, &Type::Text, r.line, "what a `require` says");
        }
        if let Some((e, c)) = w.body.budget.as_ref().and_then(|b| b.worked_out()) {
            let inputs = w.params.iter();
            let inputs = inputs.map(|p| (p.name.clone(), Some(p.ty.clone())));
            let scopes: Scopes = vec![inputs.collect()];
            let got = t.expr(e, &scopes, &mut vec![], c.line);
            t.fits(&got, &Type::Money, c.line, "the `cost` of a budget");
        }
        let Some(one) = &w.body.one_per else { continue };
        let inputs = w
            .params
            .iter()
            .map(|p| (p.name.clone(), Some(p.ty.clone())))
            .collect();
        let scopes: Scopes = vec![inputs];
        if let Some(ty) = t.expr(&one.on, &scopes, &mut vec![], one.line) {
            if !names_one(f, &ty, 0) {
                t.err(
                    one.line,
                    format!(
                        "`one per {}`: it is {}, and what a run is of is a text, a whole number, a choice, or a record or tuple of these",
                        one.src,
                        article(&ty)
                    ),
                );
            }
            t.of_runs.insert(w.name.clone(), ty);
        }
    }
    for w in &f.workflows {
        ITEM.with(|i| i.set(if recording() { w.line } else { 0 }));
        let mut globals: HashMap<String, Ty> = context_of(f);
        globals.extend(f.texts.iter().map(|x| (x.name.clone(), Some(x.ty()))));
        globals.insert("today".into(), Some(Type::Text));
        globals.insert("started".into(), Some(Type::Text));
        if let Some(t) = &f.tenant {
            globals.insert("tenant".into(), Some(Type::Named(t.name.clone())));
        }
        globals.extend(f.team.iter().flat_map(|t| {
            t.metrics
                .iter()
                .map(|m| (m.name.clone(), Some(m.ty.clone())))
        }));
        for n in &w.body.notes {
            globals.insert(n.name.clone(), Some(n.ty.clone()));
        }
        for set in &f.shared_notes {
            globals.insert(set.name.clone(), Some(Type::Named(set.type_name())));
        }
        if !w.body.listens.is_empty() {
            globals.insert(
                "received".into(),
                Some(Type::List(Box::new(Type::Named(
                    crate::ast::RECEIVED.into(),
                )))),
            );
        }
        let mut scopes: Scopes = vec![globals, HashMap::new()];
        for n in &w.body.notes {
            t.member(&n.default, &Some(n.ty.clone()), n.line);
            let got = t.expr(&n.default, &scopes, &mut vec![], n.line);
            t.fits(
                &got,
                &n.ty,
                n.line,
                &format!("what note `{}` is before it is written", n.name),
            );
        }
        // A schedule's `when` is true or false.
        for s in &w.body.schedules {
            if let Some(c) = &s.cond {
                let got = t.expr(c, &scopes, &mut vec![], s.line);
                t.boolean(&got, s.line, &format!("`when {}`", s.cond_src));
            }
        }
        // What a schedule gives the run it begins is of the inputs' types.
        for s in &w.body.schedules {
            for (name, value) in &s.inputs {
                let Some(p) = w.params.iter().find(|p| &p.name == name) else {
                    continue;
                };
                t.member(value, &Some(p.ty.clone()), s.line);
                let got = t.expr(value, &scopes, &mut vec![], s.line);
                t.fits(
                    &got,
                    &p.ty,
                    s.line,
                    &format!("`{name}`, given by the schedule of `{}`,", w.name),
                );
            }
        }
        for l in &w.body.when_listens {
            t.when_listen(w, l, &scopes);
        }
        for l in &w.body.listens {
            t.on_signal(w, l, &scopes);
        }
        for l in &w.body.ready_listens {
            t.on_ready(l, &scopes);
        }
        for p in &w.params {
            if let Some(d) = &p.default {
                t.member(d, &Some(p.ty.clone()), w.line);
                let got = t.expr(d, &scopes, &mut vec![], w.line);
                t.fits(&got, &p.ty, w.line, &format!("the default of `{}`", p.name));
            }
            bind(&mut scopes, &p.name, Some(p.ty.clone()), None);
        }
        // Begun by a person, or by another workflow, nothing came with it.
        for p in crate::attributes::given(w) {
            let ty = Some(crate::attributes::ty(false));
            bind(&mut scopes, &crate::attributes::key(p), ty, None);
        }
        t.workflow(w, &mut scopes);
    }
    ITEM.with(|i| i.set(0));
    // What a test says is held to the types too: what a run gives has one,
    // and so has what is asked of it. What it says a model or a tool answers
    // is not held to the answer's type: a test may show what becomes of a
    // wrong one.
    t.tests = true;
    for test in f.tests.iter().flat_map(|t| t.plays()) {
        let out = f.workflow(&test.workflow).map(|w| w.out_type.clone());
        // What the run left behind it: the notes of its workflow, and the
        // shared ones. (Not known here, a map's `.len` would be read as the
        // value under a key of that name.)
        let mut left: HashMap<String, Ty> = HashMap::new();
        let own = f.workflow(&test.workflow).map(|w| &w.body.notes);
        for n in own.into_iter().flatten() {
            left.insert(n.name.clone(), Some(n.ty.clone()));
        }
        for set in &f.shared_notes {
            left.insert(set.name.clone(), Some(Type::Named(set.type_name())));
        }
        // Each queue, as the list of its items.
        for q in &f.queues {
            let item = q.item_type();
            if f.type_decl(&item).is_some() {
                let item = Box::new(Type::Named(item));
                left.insert(q.name.clone(), Some(Type::List(item)));
            }
        }
        // Each memory, as the list of what it holds.
        for m in &f.memories {
            left.insert(m.name.clone(), Some(Type::List(Box::new(m.ty.clone()))));
        }
        left.insert("result".to_string(), out);
        let scopes: Scopes = vec![left];
        let read = |e: &Expr, line: usize, t: &mut Typer| {
            t.expr(e, &scopes, &mut vec![], line);
        };
        for (n, e) in &test.args {
            let wf = f.workflow(&test.workflow);
            if let Some(p) = wf.and_then(|w| w.params.iter().find(|p| &p.name == n)) {
                t.mix_for(e, &p.ty);
            }
            read(e, test.line, &mut t);
        }
        if let Some(e) = test.hook.as_ref().and_then(HookCall::said) {
            read(e, test.line, &mut t);
        }
        for s in test.said.iter().chain(&test.also) {
            if let Some(sig) = f.signal(&s.signal) {
                t.mix_for(&s.value, &sig.ty);
            }
            for e in s.exprs() {
                read(e, test.line, &mut t);
            }
        }
        for s in &test.steps {
            // What tells one call, task or question from the others reads
            // what stands there. Where several go by the name, it may be
            // any of them.
            let told = match s {
                TestStep::Tool(n, _, Some(e)) => tool_of(f, n).map(|c| {
                    let takes = c.inputs.iter();
                    let takes = takes.map(|(n, ty)| (n.clone(), Some(ty.clone())));
                    (n, "tool", e, vec![takes.collect()])
                }),
                TestStep::Task(n, _, Some(e)) | TestStep::Answer(n, _, _, Some(e), _) => {
                    let mut places = t.stands.get(n).into_iter().flat_map(|p| p.values());
                    let what = match s {
                        TestStep::Task(..) => "task",
                        _ => "answer",
                    };
                    match (places.next(), places.next()) {
                        (Some(only), None) => Some((n, what, e, only.clone())),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some((n, what, e, scopes)) = told {
                let got = t.expr(e, &scopes, &mut vec![], test.line);
                t.boolean(&got, test.line, &format!("the `when` of `{what} {n}`"));
            }
            match s {
                TestStep::Fork(fork) => {
                    for (_, e) in &fork.set {
                        read(e, fork.line, &mut t);
                    }
                }
                TestStep::Webhook(call) => {
                    if let Some(e) = call.said() {
                        read(e, call.line, &mut t);
                    }
                }
                TestStep::ItemHand(h) => {
                    if let (Some(e), Some(ty)) = (
                        &h.evidence,
                        f.queue(&h.queue).and_then(|q| q.evidence.as_ref()),
                    ) {
                        t.mix_for(e, ty);
                    }
                    for e in h.exprs() {
                        read(e, h.line, &mut t);
                    }
                }
                TestStep::Signal(s) => {
                    if let Some(sig) = f.signal(&s.signal) {
                        t.mix_for(&s.value, &sig.ty);
                    }
                    for e in s.exprs() {
                        read(e, test.line, &mut t);
                    }
                }
                TestStep::Answer(n, _, Some(e), ..) => {
                    if let Some(a) = crate::memory::asks(f).iter().find(|a| a.out_name == *n) {
                        t.mix_for(e, &a.out_type);
                    }
                    read(e, test.line, &mut t)
                }
                TestStep::Given(n, e) => {
                    if let Some(ty) = f.context_type(n) {
                        t.mix_for(e, ty);
                    }
                    read(e, test.line, &mut t)
                }
                TestStep::Tool(n, says, _) => {
                    let gives = tool_of(f, n).and_then(|c| c.output.clone());
                    for s in says {
                        if let Some(ty) = &gives {
                            t.mix_for(s.expr(), ty);
                        }
                        read(s.expr(), test.line, &mut t);
                    }
                }
                TestStep::Sends(_, says, line) => {
                    says.iter().flatten().for_each(|e| read(e, *line, &mut t));
                }
                TestStep::GivenQueue(q, e, line) => {
                    if let Some(q) = f.queue(q) {
                        let own = crate::testing::own_fields(f, q);
                        let (items, beside) = crate::testing::apart(e, &own);
                        read(&items, *line, &mut t);
                        for (_, e) in beside.iter().flatten() {
                            read(e, *line, &mut t);
                        }
                    }
                }
                TestStep::GivenDb(d) => {
                    let got = t.expr(&d.text, &scopes, &mut vec![], d.line);
                    t.wants_text(&got, d.line, "what a database holds");
                }
                TestStep::GivenKept(_, k, e) => {
                    read(k, test.line, &mut t);
                    read(e, test.line, &mut t);
                }
                TestStep::GivenRun(g) => {
                    let w = f.workflow(&g.workflow);
                    let shows = w.and_then(|w| w.body.shows.as_ref()).map(|(t, _)| t);
                    let gives = w.map(|w| &w.out_type);
                    let text = Type::Text;
                    let of = subject_type(f, &g.workflow, &t.of_runs);
                    let mut held = |e: &Option<Expr>, ty: Option<&Type>, what: &str| {
                        let Some(e) = e else { return };
                        let got = t.expr(e, &scopes, &mut vec![], g.line);
                        if let Some(ty) = ty {
                            t.member(e, &Some(ty.clone()), g.line);
                            t.fits(&got, ty, g.line, what);
                        }
                    };
                    held(&g.shows, shows, "what the run shows");
                    held(&g.returns, gives, "what the run gave");
                    held(&g.why, Some(&text), "why it ended");
                    held(&Some(g.which.clone()), of.as_ref(), "which run is meant");
                }
                TestStep::Task(n, attempts, _) => {
                    let gives = crate::memory::tasks(f).into_iter().find(|t| &t.name == n);
                    for a in attempts {
                        for e in a.returns.iter().chain(&a.so_far) {
                            if let Some(g) = gives {
                                t.mix_for(e, &g.out_type);
                            }
                        }
                        for (_, e) in a.calls.iter().flat_map(|(_, args)| args) {
                            read(e, test.line, &mut t);
                        }
                        for e in a.values() {
                            read(e, test.line, &mut t);
                        }
                    }
                }
                TestStep::Expect(Expectation::Expr(e, written), line) => {
                    let got = t.expr(e, &scopes, &mut vec![], *line);
                    t.expected(e, &got, *line, written);
                }
                TestStep::Expect(Expectation::Rows { are, .. }, line) => {
                    let got = t.expr(are, &scopes, &mut vec![], *line);
                    t.wants_rows(&got, *line);
                }
                TestStep::Expect(Expectation::Snapshot { of: e, .. }, line) => {
                    read(e, *line, &mut t)
                }
                TestStep::Expect(other, line) => {
                    for c in other.seen() {
                        let takes = tool_of(f, &c.tool).map_or(&[][..], |c| &c.inputs);
                        for (n, e) in &c.args {
                            if let Some((_, ty)) = takes.iter().find(|(i, _)| i == n) {
                                t.mix_for(e, ty);
                            }
                            read(e, *line, &mut t);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // So is what an eval reads of a run. A case is whatever its file holds.
    for ev in &f.evals {
        let out = f.workflow(&ev.workflow).map(|w| w.out_type.clone());
        // One that a workflow gives has the type it says.
        let from = match &ev.cases {
            EvalCases::Run(m) => {
                let w = f.workflow(&m.workflow);
                for (name, e) in &m.args {
                    let its = w.and_then(|w| w.params.iter().find(|p| &p.name == name));
                    if let Some(p) = its {
                        t.mix_for(e, &p.ty);
                    }
                    let got = t.expr(e, &vec![HashMap::new()], &mut vec![], m.line);
                    if let Some(p) = its {
                        let what = format!("eval \"{}\": `{}({name}: ...)`", ev.name, m.workflow);
                        t.fits(&got, &p.ty, m.line, &what);
                    }
                }
                match w.map(|w| &w.out_type) {
                    Some(Type::List(of)) => Some((**of).clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        let scopes: Scopes = vec![[("result".to_string(), out), ("case".to_string(), from)]
            .into_iter()
            .collect()];
        let given = ev.args.iter().map(|(_, e)| e);
        let answers = ev.answers.iter().filter_map(|(_, _, e)| e.as_ref());
        let listed = match &ev.cases {
            EvalCases::List(e) => Some(e),
            EvalCases::File(_) | EvalCases::Run(_) => None,
        };
        for e in given.chain(answers).chain(listed) {
            t.expr(e, &scopes, &mut vec![], ev.line);
        }
        let mut scopes = scopes;
        for m in &ev.measures {
            let w = f.workflow(&m.workflow);
            for (name, e) in &m.args {
                let its = w.and_then(|w| w.params.iter().find(|p| &p.name == name));
                if let Some(p) = its {
                    t.mix_for(e, &p.ty);
                }
                let got = t.expr(e, &scopes, &mut vec![], m.line);
                if let Some(p) = its {
                    let what = format!("eval \"{}\": `{}({name}: ...)`", ev.name, m.workflow);
                    t.fits(&got, &p.ty, m.line, &what);
                }
            }
            scopes[0].insert(m.name.clone(), w.map(|w| w.out_type.clone()));
        }
        for sc in &ev.scores {
            if let Some(e) = &sc.because {
                let got = t.expr(e, &scopes, &mut vec![], sc.line);
                let said = got.as_ref().map(base).map(plain);
                if let Some(ty) = got
                    .as_ref()
                    .filter(|_| said.is_some_and(|s| !matches!(s, Type::Text | Type::Json)))
                {
                    t.err(
                        sc.line,
                        format!("eval \"{}\": score \"{}\": `because` says why in words, and this is {}", ev.name, sc.name, article(ty)),
                    );
                }
            }
            let got = t.expr(&sc.cond, &scopes, &mut vec![], sc.line);
            let Some(got) = got.filter(|g| *plain(g) != Type::Json) else {
                continue;
            };
            let its = format!("eval \"{}\": score \"{}\"", ev.name, sc.name);
            let written = sc.bar.map(|b| (b.share, b.written()));
            let bar = written.as_ref().map(|(share, b)| (*share, b));
            let why = match (plain(&got), bar) {
                (Type::Bool, Some((false, b))) => format!(
                    "is a yes or no, which holds on a share of the runs: write `{b}%` for `{b}`"
                ),
                (Type::Bool, _) => continue,
                _ if numeric(&got) => match bar {
                    Some((true, b)) => format!(
                        "is a number, held to what it comes to on average: write `at least 0.8` for `{b}`, or make it a yes or no (`{} >= 0.8 {b}`)",
                        sc.src
                    ),
                    _ => continue,
                },
                _ => format!("is {}: a score is a yes or no, or a number", article(&got)),
            };
            t.err(sc.line, format!("{its} {why}"));
        }
    }
    t.tests = false;
    // The `fn`s written out for a type are read like any other: what they
    // call is settled in turn.
    while let Some((d, found)) = t.queue.pop() {
        // Read where it will stay: what is said of its expressions by
        // their place (a map's methods) holds once it is put in the file.
        let mut d = Box::new(d);
        t.given = found;
        t.func(&d);
        // What runs is the `fn` with its types in place.
        let found = std::mem::take(&mut t.given);
        d.generics = vec![];
        for p in &mut d.params {
            p.ty = put(&p.ty, &found);
        }
        d.out = put(&d.out, &found);
        t.settled.fns.push(d);
        if t.settled.fns.len() > 500 {
            let (at, name) = t
                .settled
                .fns
                .last()
                .map(|d| (d.line, d.name.split('<').next().unwrap_or("").to_string()))
                .unwrap_or_default();
            t.err(
                at,
                format!("`{name}` is used with a larger type each time it calls itself, without end: an `fn` that asks something of a type is written out once for each type it is used with"),
            );
            break;
        }
    }
    (t.errs, t.settled)
}

/// What a method of a map that takes nothing gives.
fn map_bare(value: &Type, name: &str) -> Type {
    match name {
        "keys" => Type::List(Box::new(Type::Text)),
        "values" => Type::List(Box::new(value.clone())),
        "entries" => Type::List(Box::new(Type::Tuple(vec![Type::Text, value.clone()]))),
        "len" => Type::Int,
        _ => Type::Bool,
    }
}

fn plain(t: &Type) -> &Type {
    // An approval is a yes or a no; one of a few texts is a text.
    if *t == Type::Approval {
        &Type::Bool
    } else if choices_of(t).is_some() {
        &Type::Text
    } else {
        t
    }
}

/// What a type is of, below its lists and its `?`.
fn base(t: &Type) -> &Type {
    match t {
        Type::List(i) | Type::Optional(i) => base(i),
        t => t,
    }
}

/// The one of these types every other may stand for: `Text?` of a `Text`
/// and a `Text?`, whichever is written first.
fn widest(types: &[&Type]) -> Option<Type> {
    let of = |all: &[&Type]| -> Option<Type> {
        let whole = |t: &&&Type| all.iter().all(|x| compatible(x, t));
        all.iter().find(whole).map(|t| (**t).clone())
    };
    of(types).or_else(|| {
        // One that may be none, and another that is wider but may not.
        let solid: Vec<&Type> = types.iter().map(|t| t.solid()).collect();
        let some = types.iter().any(|t| matches!(t, Type::Optional(_)));
        some.then(|| of(&solid).map(|t| Type::Optional(Box::new(t))))?
    })
}

/// A type as it is worked with: `Int` for a `Percent`, wherever in it.
fn bare(t: &Type) -> Type {
    NARROWED.with(|n| {
        let n = n.borrow();
        if n.is_empty() {
            return t.clone();
        }
        fn go(t: &Type, all: &HashMap<String, Type>) -> Type {
            let inner = |t: &Type| Box::new(go(t, all));
            match t {
                Type::Named(n) => all.get(n).unwrap_or(t).clone(),
                Type::List(i) => Type::List(inner(i)),
                Type::Map(i) => Type::Map(inner(i)),
                Type::Optional(i) => Type::Optional(inner(i)),
                Type::Tuple(parts) => Type::Tuple(parts.iter().map(|t| go(t, all)).collect()),
                other => other.clone(),
            }
        }
        go(t, &n)
    })
}

/// `Percent` for `Percent_require_1`, the rule that a `require` of it is.
fn of_require(rule: &str) -> Option<&str> {
    let (of, n) = rule.rsplit_once("_require_")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(of)
}

/// Can a value of this type stand where that one is expected?
fn compatible(a: &Type, b: &Type) -> bool {
    if NARROWED.with(|n| n.borrow().is_empty()) {
        return may_stand(a, b);
    }
    may_stand(&bare(a), &bare(b))
}

fn may_stand(a: &Type, b: &Type) -> bool {
    // What nothing has said yet stands anywhere, and so does a record
    // written with no type.
    if a.is_hole() || b.is_hole() || loose(a) || loose(b) {
        return true;
    }
    match (plain(a), plain(b)) {
        (Type::Tuple(x), Type::Tuple(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| compatible(x, y))
        }
        // `Result<Int, _>` where a `Result<Int, Text>` is expected: the
        // same type, given types that fit.
        (Type::Named(x), Type::Named(y)) if x != y => match (origin(x), origin(y)) {
            (Some((bx, ax)), Some((by, ay))) => {
                bx == by
                    && ax.len() == ay.len()
                    && ax.iter().zip(&ay).all(|(x, y)| compatible(x, y))
            }
            _ => false,
        },
        // An address is a text, and a text may turn out to be an address.
        (Type::Text | Type::Url, Type::Text | Type::Url) => true,
        // A file is known by its path, which is a text: a text may turn
        // out to be one. A recording is never a picture; any of them is a
        // `File`.
        (
            Type::Text,
            Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D | Type::File,
        )
        | (
            Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D | Type::File,
            Type::Text,
        ) => true,
        (Type::File, Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D)
        | (Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D, Type::File) => {
            true
        }
        (Type::List(x), Type::List(y)) | (Type::Map(x), Type::Map(y)) => compatible(x, y),
        // `none` stands for any optional, and a value where it may be none.
        (Type::Optional(x), Type::Optional(y)) => {
            a.is_nothing() || b.is_nothing() || compatible(x, y)
        }
        (x, Type::Optional(y)) => compatible(x, y),
        (Type::Optional(_), Type::Json) => false,
        (x, Type::Json) => crate::json::takes(x),
        // A whole number is a number; the other way it says how it is
        // made whole (`.round`, `.floor`).
        (Type::Int, Type::Number) => true,
        (x, y) => x == y,
    }
}

/// A tool by the name a test gives it, short or full.
fn tool_of<'f>(f: &'f File, name: &str) -> Option<&'f crate::ast::ApiTool> {
    match f.full_tool(name) {
        Some(full) => f.contract(&full),
        None => f.contract(name),
    }
}

/// What a method of a `Json` gives.
fn json_gives(name: &str) -> Type {
    let maybe = |t: Type| Type::Optional(Box::new(t));
    match name {
        "at" | "get" => maybe(Type::Json),
        "text" => maybe(Type::Text),
        "int" => maybe(Type::Int),
        "number" => maybe(Type::Number),
        "bool" => maybe(Type::Bool),
        "items" => Type::List(Box::new(Type::Json)),
        "keys" => Type::List(Box::new(Type::Text)),
        "len" => Type::Int,
        "with" | "without" => Type::Json,
        "jq" => maybe(Type::Json),
        "jq_all" => Type::List(Box::new(Type::Json)),
        _ => Type::Text,
    }
}

/// Whether two values may be the same one, whichever is asked of the other.
fn comparable(a: &Type, b: &Type) -> bool {
    compatible(a, b) || compatible(b, a)
}

fn texts(t: &Ty) -> bool {
    t.as_ref().is_some_and(|t| *plain(t) == Type::Text)
}

/// Whether a type is `Number`, or a list or a map of them: `[1, 2.5]` is of
/// the one that is not whole, whichever comes first.
/// A `Json` is as wide: beside one, whatever may stand for one is one.
fn wide(t: &Type) -> bool {
    match plain(t) {
        Type::Number | Type::Json => true,
        Type::List(i) | Type::Map(i) | Type::Optional(i) => wide(i),
        Type::Tuple(parts) => parts.iter().any(wide),
        _ => false,
    }
}

/// Whether a type is one of a number, whole or not.
fn numeric(t: &Type) -> bool {
    matches!(plain(t), Type::Int | Type::Number)
}

fn article(t: &Type) -> String {
    if t.is_nothing() {
        return "none".into();
    }
    crate::expr::a_type(t)
}

/// A name and the fields read from it, as the program writes them:
/// `d.meeting?.title`. Anything else has no short way to be shown.
fn as_written(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(n) if n == crate::parser::MAYBE => Some(String::new()),
        Expr::Var(n) => Some(n.clone()),
        Expr::Field(of, name) => match as_written(of)? {
            of if of.is_empty() => Some(name.clone()),
            of => Some(format!("{of}.{name}")),
        },
        Expr::Match(of, arms, _) => match arms.as_slice() {
            [_, Arm { pats, body, .. }]
                if matches!(pats.as_slice(), [Pattern::Bind(n)] if n == crate::parser::MAYBE)
                    && body.lets.is_empty() =>
            {
                Some(format!("{}?.{}", as_written(of)?, as_written(&body.value)?))
            }
            _ => None,
        },
        _ => None,
    }
}

impl<'a> Typer<'a> {
    /// What an operator gives when one side is an amount of money.
    fn money_op(&mut self, op: &str, a: &Ty, b: &Ty, line: usize) -> Ty {
        let (Some(x), Some(y)) = (a, b) else {
            return match op {
                ">" | "<" | ">=" | "<=" => Some(Type::Bool),
                _ => Some(Type::Money),
            };
        };
        let why = match (op, x, y) {
            (">" | "<" | ">=" | "<=", Type::Money, Type::Money) => return Some(Type::Bool),
            ("+" | "-", Type::Money, Type::Money)
            | ("*", Type::Money, Type::Int | Type::Number)
            | ("*", Type::Int | Type::Number, Type::Money) => return Some(Type::Money),
            ("+" | "-", Type::Optional(_), _) | ("+" | "-", _, Type::Optional(_)) => {
                "one of them may be none: say what stands for none with `??`"
            }
            ("*", ..) => {
                "an amount is multiplied by a number: `price * 3`, `price * 0.2`"
            }
            ("/" | "%", ..) => {
                "an amount is not divided: `.shares(3)` gives shares that add up to it, `price * 0.25` a part of it, rounded"
            }
            _ => "an amount goes with another amount: write its currency, `18.50 EUR`",
        };
        self.err(
            line,
            format!("`{op}` of {} and {}: {why}", article(x), article(y)),
        );
        Some(if matches!(op, "+" | "-" | "*" | "/" | "%") {
            Type::Money
        } else {
            Type::Bool
        })
    }

    /// What a list of durations gives that goes by how long each is:
    /// `waits.sum`, `waits.contains(90s)`.
    fn of_durations(&mut self, e: &Expr, of: &Ty, name: &str, given: usize) -> Option<Type> {
        let Some(Type::List(inner)) = of else {
            return None;
        };
        let takes = usize::from(matches!(name, "contains" | "intersect" | "minus" | "union"));
        if **inner != Type::Duration || !crate::span::OF_LIST.contains(&name) || given != takes {
            return None;
        }
        self.settled.spans.insert(e as *const Expr as usize);
        Some(match name {
            "sum" => Type::Duration,
            "contains" => Type::Bool,
            "min" | "max" | "average" => Type::Optional(Box::new(Type::Duration)),
            _ => Type::List(inner.clone()),
        })
    }

    /// What an operator gives when one side is a duration.
    fn span_op(&mut self, e: &Expr, op: &str, a: &Ty, b: &Ty, line: usize) -> Ty {
        let orders = matches!(op, ">" | "<" | ">=" | "<=");
        let gives = if orders { Type::Bool } else { Type::Duration };
        let (Some(x), Some(y)) = (a, b) else {
            self.settled.spans.insert(e as *const Expr as usize);
            return Some(gives);
        };
        let one = |t: &Type| *t == Type::Duration;
        let made = match op {
            _ if orders && one(x) && one(y) => Some(Type::Bool),
            "+" | "-" if one(x) && one(y) => Some(Type::Duration),
            "*" if numeric(x) || numeric(y) => Some(Type::Duration),
            "/" if one(x) && numeric(y) => Some(Type::Duration),
            "/" if one(x) && one(y) => Some(Type::Number),
            _ => None,
        };
        if made.is_some() {
            self.settled.spans.insert(e as *const Expr as usize);
            return made;
        }
        let text = |t: &Type| *plain(t) == Type::Text;
        let from = match e {
            Expr::Binary(l, ..) => as_written(l).unwrap_or("day".into()),
            _ => "day".into(),
        };
        let less = if op == "-" { "-" } else { "" };
        let moved = format!("a day or a moment that is moved by a time is `{from}.later_by({less}2d)`, and a text with a time in it `\"{{name}} took {{time}}\"`");
        let why = match op {
            _ if matches!(x, Type::Optional(_)) || matches!(y, Type::Optional(_)) => {
                "one of them may be none: say what stands for none with `??`"
            }
            "+" | "-" if text(x) => {
                &moved
            }
            "+" | "-" if numeric(x) || numeric(y) => {
                "a time goes with another time. How many times one is taken stands in parentheses: `(n + 1) * 1s`"
            }
            "*" => "a time is multiplied by a number: `1h * 3`, `1h * 0.5`",
            "/" | "%" => "a time is divided by a number, or by another time: `1h / 4`, `1h / 15m`",
            _ => "a time goes with another time: `90s`, `1h30m`; how many of a unit it is, `time.in_minutes`",
        };
        self.err(
            line,
            format!("`{op}` of {} and {}: {why}", article(x), article(y)),
        );
        // What it would have been is not known: `day + 30d`.
        orders.then_some(gives)
    }

    /// What a step waits: a value that is a duration.
    fn span_of(&mut self, e: &Expr, scopes: &Scopes, line: usize, what: &str) {
        let got = self.expr(e, scopes, &mut vec![], line);
        let Some(t) = got else { return };
        let said = as_written(e).unwrap_or("n".into());
        let why = match &t {
            Type::Duration => return,
            Type::Optional(inner) if **inner == Type::Duration => {
                format!("may be none: say what stands for none, `{said} ?? 5m`")
            }
            t if numeric(t) => {
                let said = if as_written(e).is_some() { said } else { format!("({said} + 1)") };
                format!("is {}, and lacks a unit: `{said} * 1s` is that many seconds (or `* 1m`, `* 1h`, `* 1d`)", article(t))
            }
            t if *plain(t) == Type::Text => format!(
                "is a text, where a duration is expected: one is written `90s` or `1h30m`, and one that a text writes is `{said}.to_duration`{}",
                match what.starts_with("it waits") {
                    true => format!("; up to a date or a moment it is `wait until {said}`"),
                    false => String::new(),
                }
            ),
            t => format!("is {}, where a duration is expected: `90s`, `1h30m`", article(t)),
        };
        self.err(line, format!("how long {what} {why}"));
    }

    /// A declared type by its name: one the program declares, or one made
    /// from a type that takes types, whether the program writes it or not.
    fn decl(&self, name: &str) -> Option<std::borrow::Cow<'a, TypeDecl>> {
        if let Some(d) = self.f.type_decl(name) {
            return Some(std::borrow::Cow::Borrowed(d));
        }
        let (base, args) = origin(name)?;
        let b = self.f.type_decl(&base)?;
        if b.params.len() != args.len() {
            return None;
        }
        Some(std::borrow::Cow::Owned(MADE.with(|m| {
            crate::generic::made(b, name, &args, &mut m.borrow_mut())
        })))
    }

    /// The shapes of an enum, when the type is one.
    fn shapes(&self, t: &Type) -> Option<std::borrow::Cow<'a, TypeDecl>> {
        match t {
            Type::Named(n) => self.decl(n).filter(|d| !d.variants.is_empty()),
            _ => None,
        }
    }

    /// One `fn`: it gives a value of the type it says, from inputs of the
    /// types it says.
    fn func(&mut self, d: &FnDecl) {
        let written = d.name.split('<').next().unwrap_or(&d.name).to_string();
        let was = (
            std::mem::replace(
                &mut self.origin,
                self.f.scoping.origin.get(&written).cloned(),
            ),
            self.current.replace(written),
        );
        self.func_body(d);
        (self.origin, self.current) = was;
    }

    fn func_body(&mut self, d: &FnDecl) {
        self.bounds = d.generics.clone();
        let mut scope: HashMap<String, Ty> = HashMap::new();
        for p in &d.params {
            if let Some(x) = &p.default {
                self.member(x, &Some(p.ty.clone()), d.line);
                let got = self.expr(x, &vec![scope.clone()], &mut vec![], d.line);
                self.fits(
                    &got,
                    &p.ty,
                    d.line,
                    &format!("the default of `{}`, an input of fn `{}`,", p.name, d.name),
                );
            }
            scope.insert(p.name.clone(), Some(p.ty.clone()));
        }
        let scopes: Scopes = vec![scope];
        let got = self.block(&d.body, &scopes, &mut vec![], d.line);
        self.lit = written(&d.body.value).or(self.lit.take());
        self.member(&d.body.value, &Some(d.out.clone()), d.line);
        self.fits(&got, &d.out, d.line, &format!("what fn `{}` gives", d.name));
        self.bounds.clear();
    }

    /// A call: each value held to the input it is for, once the types the
    /// declaration takes (`open`) are worked out from the values. Gives
    /// what the call gives, and what each of those types was found to be.
    #[allow(clippy::too_many_arguments)]
    fn given(
        &mut self,
        params: &[Param],
        out: &Type,
        open: &[String],
        what: &str,
        args: &[Expr],
        names: &[Option<String>],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> (Ty, Vec<(String, Type)>) {
        let pairs = paired(params, args, names);
        let input = |a: &Expr| {
            pairs
                .iter()
                .find(|(_, x)| std::ptr::eq(*x, a))
                .map(|(p, _)| *p)
        };
        let mut got: Vec<Ty> = vec![];
        for a in args {
            got.push(self.expr(a, scopes, locals, line));
        }
        let (mut found, mut clash) = (vec![], vec![]);
        if !open.is_empty() {
            for (a, g) in args.iter().zip(&got) {
                if let (Some(p), Some(g)) = (input(a), g) {
                    unify(&p.ty, g, open, &mut found, &mut clash);
                }
            }
            for (p, one, other) in clash {
                self.err(
                    line,
                    format!(
                        "{what} takes one type as `{p}`: it is given {} in one place and {} in another",
                        article(&one),
                        article(&other)
                    ),
                );
            }
        }
        let all: Vec<(String, Type)> = open
            .iter()
            .map(|p| {
                let t = found.iter().find(|(n, _)| n == p).map(|(_, t)| t.clone());
                (p.clone(), t.unwrap_or_else(Type::hole))
            })
            .collect();
        for (a, g) in args.iter().zip(&got) {
            if let Some(p) = input(a) {
                let want = if open.is_empty() {
                    p.ty.clone()
                } else {
                    put(&p.ty, &all)
                };
                // A type nothing here settles holds whatever it is given.
                if want.is_hole() {
                    continue;
                }
                self.lit = self.texts_of(a, scopes, locals, &[]);
                self.member(a, &Some(want.clone()), line);
                self.fits(g, &want, line, &format!("`{}`, given to {what},", p.name));
            }
        }
        let gives = if open.is_empty() {
            out.clone()
        } else {
            put(out, &all)
        };
        (Some(gives).filter(|t| !t.is_hole()), all)
    }

    /// A numbered call: a method called on a value, settled by the type
    /// of the value, or an `fn` written out for each type it is used with.
    #[allow(clippy::too_many_arguments)]
    fn site_call(
        &mut self,
        called: &str,
        n: usize,
        args: &[Expr],
        names: &[Option<String>],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let Some(m) = called.strip_prefix('.') else {
            let d = self.f.func(called)?;
            let open: Vec<String> = d.generics.iter().map(|g| g.name.clone()).collect();
            let what = format!("`{called}`");
            let (gives, found) = self.given(
                &d.params, &d.out, &open, &what, args, names, scopes, locals, line,
            );
            self.target(n, d, &found, line);
            return gives;
        };
        let of = args
            .first()
            .and_then(|a| self.expr(a, scopes, locals, line));
        let rest = |me: &mut Self, locals: &mut Vec<(String, Ty)>| {
            for a in args.iter().skip(1) {
                me.expr(a, scopes, locals, line);
            }
        };
        let Some(t) = of.filter(|t| !t.is_hole()) else {
            // Said only where nothing else is wrong: a value whose type an
            // earlier mistake hid is not a second mistake.
            if self.errs.is_empty() {
                self.err(
                    line,
                    format!(
                        "nothing says what type `.{m}(...)` is asked of, so which `{m}` is meant cannot be told: name the value with its type first (`let x: Type = ...`)"
                    ),
                );
            }
            rest(self, locals);
            return None;
        };
        if matches!(t, Type::Optional(_)) {
            self.err(
                line,
                format!(
                    "`.{m}(...)` is asked of {}, which may be none: ask it with `?.{m}(...)`, say what stands for none with `??`, or `match` it",
                    article(&t)
                ),
            );
            rest(self, locals);
            return None;
        }
        // A program's method of the name, asked of a map: the map's own.
        if let (Type::Map(value), true) = (&t, crate::maps::has_method(m)) {
            let given: Vec<Arg> = args.iter().skip(1).cloned().map(Arg::Expr).collect();
            let at = self.site;
            return self
                .map_call(at, value, m, &given, scopes, locals, line)
                .unwrap_or(None);
        }
        if t == Type::Json && crate::json::JQ.contains(&m) {
            let given: Vec<&Expr> = args.iter().skip(1).collect();
            return self.jq_call(self.site, &Some(t), m, &given, scopes, locals, line);
        }
        if t == Type::Json && crate::json::METHODS.iter().any(|(n, _, _)| *n == m) {
            let given: Vec<Arg> = args.iter().skip(1).cloned().map(Arg::Expr).collect();
            let at = self.site;
            return self
                .json_call(at, m, &given, scopes, locals, line)
                .unwrap_or(None);
        }
        let what = format!("`.{m}`");
        // Of a type that is taken: only what the `fn` says it can do.
        if let Type::Param(p) = &t {
            let can: Vec<String> = self
                .bounds
                .iter()
                .find(|g| &g.name == p)
                .map(|g| g.bounds.clone())
                .unwrap_or_default();
            let by: Vec<&String> = can
                .iter()
                .filter(|b| {
                    self.f
                        .trait_decl(b)
                        .is_some_and(|t| t.methods.iter().any(|x| x.name == m))
                })
                .collect();
            if by.len() > 1 {
                self.err(
                    line,
                    format!(
                        "`{}` and `{}` both say a `.{m}(...)`, and one type cannot answer to both: a type has one method of a name",
                        by[0], by[1]
                    ),
                );
            }
            let said = can
                .iter()
                .find_map(|b| self.f.trait_decl(b)?.methods.iter().find(|x| x.name == m));
            let Some(said) = said else {
                let by: Vec<&str> = self
                    .f
                    .traits
                    .iter()
                    .filter(|x| x.methods.iter().any(|y| y.name == m))
                    .map(|x| x.name.as_str())
                    .collect();
                let hint = match by.first() {
                    Some(b) => format!(": say that it must be one (`<{p}: {b}>`)"),
                    None => String::new(),
                };
                self.err(
                    line,
                    format!("`{p}` could be any type, and nothing says it has a `.{m}(...)`{hint}"),
                );
                rest(self, locals);
                return None;
            };
            if let Some(b) = can.iter().find(|b| {
                self.f
                    .trait_decl(b)
                    .is_some_and(|t| t.methods.iter().any(|x| x.name == m))
            }) {
                note_call(m, format!("trait {b}"), line);
                // Written out for a type: the method of the `impl` by which
                // that type answers to the trait, and no other of its name.
                if let Some(k) = self
                    .given
                    .iter()
                    .find(|(g, _)| g == p)
                    .and_then(|(_, t)| key_of(t))
                {
                    let by: Vec<&FnDecl> = self
                        .f
                        .fns
                        .iter()
                        .filter(|d| {
                            d.method.as_ref().is_some_and(|x| {
                                x.of == k && x.name == m && x.by_trait.as_ref() == Some(b)
                            })
                        })
                        .collect();
                    match by.as_slice() {
                        [one] => {
                            self.settled.calls.insert(n, one.name.clone());
                        }
                        // Held where the `fn` is called: not met here.
                        _ => self.err(
                            line,
                            format!(
                                "`{k}` has no `.{m}(...)` of trait `{b}` for this call to reach"
                            ),
                        ),
                    }
                }
            }
            let me = [("Self".to_string(), t.clone())];
            let params: Vec<Param> = said
                .params
                .iter()
                .map(|x| Param {
                    name: x.name.clone(),
                    ty: put(&x.ty, &me),
                    default: x.default.clone(),
                    untrusted: x.untrusted,
                    labels: x.labels.clone(),
                    doc: x.doc.clone(),
                })
                .collect();
            let out = put(&said.out, &me);
            self.counted(&what, &params, args, line);
            return self
                .given(&params, &out, &[], &what, args, names, scopes, locals, line)
                .0;
        }
        let reached = key_of(&t).map(|k| self.method_of(&k, m));
        let found = match &reached {
            Some(Ok(d)) => *d,
            _ => None,
        };
        let Some(d) = found else {
            // One another member writes, which the code being read does not
            // reach: it came with the code of its own member, or was left
            // out of what this program takes.
            if let (Some(k), Some(r)) = (key_of(&t), &reached) {
                let why = match r {
                    Err((member, why)) => Some(format!(
                        ": `{member}` writes one, left out of what this program takes: {why}"
                    )),
                    Ok(_) => self
                        .f
                        .methods(m)
                        .iter()
                        .filter(|x| x.method.as_ref().is_some_and(|y| y.of == k))
                        .find_map(|x| x.name.split_once('@'))
                        .map(|(_, w)| w.split('<').next().unwrap_or(w).to_string())
                        .map(|member| match &self.origin {
                            Some(o) => format!(
                                ": `{member}` writes one, which `{o}`, whose code this is, does not have: a member's code calls the methods its own program has"
                            ),
                            None => format!(
                                ": `{member}` writes one, which comes only for the code of `{member}` that calls it: this program's code calls its own methods and those that come with a type or a trait it takes"
                            ),
                        }),
                };
                if let Some(why) = why {
                    self.err(line, format!("{} has no method `{m}`{why}", article(&t)));
                    rest(self, locals);
                    return None;
                }
            }
            let has: Vec<String> = self
                .f
                .methods(m)
                .iter()
                .filter_map(|x| x.method.as_ref().map(|y| y.of.clone()))
                .collect();
            let hint = if has.is_empty() {
                String::new()
            } else {
                format!(" (it is a method of {})", has.join(", "))
            };
            // One another member writes, found by its name and left out of
            // what this program takes: whose it is and why it stayed.
            let left = key_of(&t)
                .and_then(|k| {
                    self.f
                        .left_out
                        .iter()
                        .find(|l| l.of == k && l.methods.iter().any(|x| x == m))
                })
                .map(|l| {
                    format!(
                        ": `{}` writes one, left out of what this program takes: {}",
                        l.member, l.why
                    )
                })
                .unwrap_or_default();
            self.err(
                line,
                format!("{} has no method `{m}`{hint}{left}", article(&t)),
            );
            rest(self, locals);
            return None;
        };
        if let Some(method) = &d.method {
            let whose = match &method.by_trait {
                Some(t) => format!("trait {t}"),
                None => format!("type {}", method.of),
            };
            note_call(m, whose, line);
        }
        let open: Vec<String> = d.generics.iter().map(|g| g.name.clone()).collect();
        self.counted(&what, &d.params, args, line);
        let (gives, found) = self.given(
            &d.params, &d.out, &open, &what, args, names, scopes, locals, line,
        );
        self.target(n, d, &found, line);
        gives
    }

    /// The method `k.m` is for the code being read: in a program that takes
    /// nothing from another member, the one of the type; otherwise the one
    /// the member that wrote the code has (`File::scoping`), and never
    /// another member's of the same name. `Err`: the member whose `impl` it
    /// would be, and why that was left out.
    fn method_of(&self, k: &str, m: &str) -> Result<Option<&'a FnDecl>, (String, String)> {
        let f: &'a File = self.f;
        let key = method_name(k, m);
        let sc = &f.scoping;
        if sc.is_empty() {
            return Ok(f.func(&key));
        }
        // A method a trait writes out calls the trait's methods of the
        // `impl` it is put in.
        if let Some((by, of, from)) = self.current.as_ref().and_then(|c| sc.defaults.get(c)) {
            if of == k
                && f.trait_decl(by)
                    .is_some_and(|t| t.methods.iter().any(|x| x.name == m))
            {
                if let Some(d) = f.func(&crate::ast::scoped_name(k, m, from.as_deref())) {
                    return Ok(Some(d));
                }
            }
        }
        let who = self.origin.as_deref().unwrap_or("");
        let found = sc
            .own
            .get(who)
            .and_then(|o| o.get(&key))
            .or_else(|| sc.common.get(&key));
        match found {
            Some(crate::ast::Reach::Fn(n)) => return Ok(f.func(n)),
            Some(crate::ast::Reach::Left(member, why)) => {
                return Err((member.clone(), why.clone()))
            }
            None => {}
        }
        // Called through a trait (`fn show<T: Describe>`, written out for a
        // type): the one `impl` that answers to a trait with it.
        let by: Vec<&'a FnDecl> = f
            .fns
            .iter()
            .filter(|d| {
                d.method
                    .as_ref()
                    .is_some_and(|x| x.of == k && x.name == m && x.by_trait.is_some())
            })
            .collect();
        Ok(match by.as_slice() {
            [one] => Some(*one),
            _ => None,
        })
    }

    /// `let (a, b) = ...`: what is taken apart is a tuple of as many
    /// parts as there are names. (The parts are then read of the value,
    /// kept under the name `(a, b)`.)
    fn apart(&mut self, name: &str, t: Ty, line: usize) -> Ty {
        if !name.starts_with('(') {
            return t;
        }
        let names = name.split(',').count();
        match t {
            Some(Type::Tuple(parts)) if parts.len() == names => Some(Type::Tuple(parts)),
            Some(Type::Tuple(parts)) => {
                self.err(
                    line,
                    format!(
                        "`let {name}` takes {names} parts, and {} has {}",
                        article(&Type::Tuple(parts.clone())),
                        parts.len()
                    ),
                );
                None
            }
            Some(t) if t.is_hole() => None,
            Some(Type::Optional(inner)) if matches!(*inner, Type::Tuple(_)) => {
                self.err(
                    line,
                    format!(
                        "`let {name}` takes a tuple apart, and this one may be none: say what stands for none with `??`, or `match` it"
                    ),
                );
                None
            }
            Some(t) => {
                self.err(
                    line,
                    format!(
                        "`let {name}` takes a tuple apart, and this is {}",
                        article(&t)
                    ),
                );
                None
            }
            None => None,
        }
    }

    /// A method is given what it takes after `self`: no value too many,
    /// none left out that has no default.
    fn counted(&mut self, what: &str, params: &[Param], args: &[Expr], line: usize) {
        let takes = || -> String {
            let ins: Vec<String> = params
                .iter()
                .skip(1)
                .map(|p| format!("{}: {}", p.name, type_name(&p.ty)))
                .collect();
            if ins.is_empty() {
                "nothing".into()
            } else {
                ins.join(", ")
            }
        };
        if args.len() > params.len() {
            self.err(
                line,
                format!(
                    "{what} takes {} value(s) ({}), got {}",
                    params.len().saturating_sub(1),
                    takes(),
                    args.len().saturating_sub(1)
                ),
            );
            return;
        }
        for p in params.iter().skip(args.len().max(1)) {
            if p.default.is_none() {
                self.err(
                    line,
                    format!("{what} is not given `{}` (it takes {})", p.name, takes()),
                );
            }
        }
    }

    /// The `fn` a numbered call is a call of. One that asks something of a
    /// type it takes is written out for the types it is given here, each
    /// of which must answer.
    fn target(&mut self, n: usize, d: &FnDecl, found: &[(String, Type)], line: usize) {
        if !crate::generic::asks(d) {
            self.settled.calls.insert(n, d.name.clone());
            return;
        }
        // Inside an `fn` being written out, its own `T` is the type it is
        // given.
        let mapped: Vec<(String, Type)>;
        let found = if self.given.is_empty() {
            found
        } else {
            mapped = found
                .iter()
                .map(|(p, t)| (p.clone(), put(t, &self.given)))
                .collect();
            &mapped
        };
        let shown = d
            .method
            .as_ref()
            .map(|m| m.name.as_str())
            .unwrap_or(&d.name);
        let mut ok = true;
        for g in &d.generics {
            let t = found
                .iter()
                .find(|(p, _)| p == &g.name)
                .map(|(_, t)| t.clone());
            let t = t.unwrap_or_else(Type::hole);
            for b in &g.bounds {
                match &t {
                    Type::Param(p) => {
                        let can = self
                            .bounds
                            .iter()
                            .any(|x| &x.name == p && x.bounds.contains(b));
                        if !can {
                            ok = false;
                            self.err(
                                line,
                                format!(
                                    "`{shown}` needs a {b}, and `{p}` could be any type: say that it must be one (`<{p}: {b}>`)"
                                ),
                            );
                        }
                    }
                    t if t.is_hole() => {
                        ok = false;
                        self.err(
                            line,
                            format!(
                                "nothing here says which type `{}` is, and `{shown}` needs it to be a {b}",
                                g.name
                            ),
                        );
                    }
                    t => {
                        let answers = key_of(t).is_some_and(|k| self.f.answers(&k, b));
                        if !answers {
                            ok = false;
                            self.err(
                                line,
                                format!(
                                    "`{shown}` needs a {b}, and {} is not one: there is no `impl {b} for {}`",
                                    article(t),
                                    key_of(t).unwrap_or_else(|| type_name(t))
                                ),
                            );
                        }
                    }
                }
            }
        }
        // Inside an `fn` that takes the type itself: settled where that
        // one is written out.
        if !ok || found.iter().any(|(_, t)| open(t)) {
            return;
        }
        let types: Vec<String> = found.iter().map(|(_, t)| type_name(t)).collect();
        let name = format!("{}<{}>", d.name, types.join(", "));
        self.settled.calls.insert(n, name.clone());
        if self.written_out.insert(name.clone()) {
            // Its types are put in place once it is read (see `given`).
            let mut inst = d.clone();
            inst.name = name;
            // Its own calls are numbered afresh: each is settled for this type.
            let mut next = self.next;
            crate::generic::fn_exprs(&mut inst, &mut |e| {
                if let Expr::Agent(r) = e {
                    if let Some((called, _)) = site(&r.name) {
                        next += 1;
                        r.name = format!("{called}#{next}");
                    }
                }
            });
            self.next = next;
            self.queue.push((inst, found.to_vec()));
        }
    }

    fn err(&mut self, line: usize, msg: String) {
        let msg = crate::attributes::in_words(msg);
        let e = format!("line {line}: {msg}");
        if !self.errs.contains(&e) {
            self.errs.push(e);
        }
    }

    /// The same, of one expression: that is where it is shown. `field`: the
    /// one of a record that it is given to.
    fn err_of(&mut self, e: &Expr, field: Option<&str>, line: usize, msg: String) {
        let msg = crate::attributes::in_words(msg);
        crate::about::note_given(&format!("line {line}: {msg}"), e, field);
        self.err(line, msg);
    }

    /// An item given to a step of a queue: of its type, or taken from a
    /// queue of the same type.
    fn item_fits(
        &mut self,
        q: &crate::ast::QueueDecl,
        item: &Expr,
        scopes: &Scopes,
        line: usize,
        label: &str,
    ) {
        self.member(item, &Some(q.ty.clone()), line);
        let got = self.expr(item, scopes, &mut vec![], line);
        let same = match &got {
            Some(Type::Named(n)) => n
                .strip_suffix(".item")
                .and_then(|qn| self.f.queue(qn))
                .is_some_and(|o| o.ty == q.ty),
            _ => false,
        };
        if !same {
            self.fits(&got, &q.ty, line, &format!("what `{label}` is given"));
        }
    }

    /// What an item is said to be as work: a `Priority`, a date or a
    /// moment, texts, and evidence of the queue's kind.
    fn work_types(
        &mut self,
        w: &crate::ast::Work,
        q: &crate::ast::QueueDecl,
        scopes: &Scopes,
        line: usize,
    ) {
        self.pressing(w, scopes, line);
        // `assign ops`, a word: an agent, or a role of the people.
        if let (true, Some(Expr::Lit(n))) = (w.assign_word, &w.assign) {
            let n = n.as_str().unwrap_or("");
            let known = self.f.agent(n).is_some() || self.f.roles.iter().any(|r| r == n);
            if !known {
                let what = match scopes.iter().any(|s| s.contains_key(n)) {
                    true => format!("what `{n}` holds is `assign \"{{{n}}}\"`"),
                    false => format!("a person is named by a text, `assign \"{n}\"`"),
                };
                self.err(
                    line,
                    format!("`assign {n}`: no agent and no role of that name; {what}"),
                );
            }
        }
        for (what, e) in [
            ("assign", &w.assign),
            ("stage", &w.stage),
            ("next", &w.next),
            ("comment", &w.comment),
        ] {
            if let Some(e) = e {
                let got = self.expr(e, scopes, &mut vec![], line);
                self.fits(&got, &Type::Text, line, &format!("`{what}`"));
            }
        }
        if let Some(e) = &w.evidence {
            let want = q.evidence.clone().unwrap_or(Type::Text);
            self.member(e, &Some(want.clone()), line);
            let got = self.expr(e, scopes, &mut vec![], line);
            self.fits(
                &got,
                &want,
                line,
                &format!("the evidence of an item of `{}`", q.name),
            );
        }
    }

    /// How pressing it is said to be, of an item or a question.
    fn pressing(&mut self, w: &crate::ast::Work, scopes: &Scopes, line: usize) {
        if let Some(p) = &w.priority {
            let want = Type::Named(crate::ast::PRIORITY.into());
            self.member(p, &Some(want.clone()), line);
            let got = self.expr(p, scopes, &mut vec![], line);
            self.fits(
                &got,
                &want,
                line,
                "`priority`, one of urgent, high, normal, low,",
            );
        }
        for (word, at) in [("due", &w.due), ("expires", &w.expires)] {
            match at {
                Some(Due::At(e)) => {
                    let got = self.expr(e, scopes, &mut vec![], line);
                    let what = format!("`{word}`, a date or a moment written as a text,");
                    match (word, got) {
                        ("expires", Some(Type::Duration)) => {}
                        (_, Some(Type::Duration)) => {
                            let said = as_written(e).unwrap_or("so_long".into());
                            self.err(line, format!("`{word}` takes a date or a moment, and this is a Duration: so long from now is `{word} in {said}`"));
                        }
                        (_, got) => self.fits(&got, &Type::Text, line, &what),
                    }
                }
                Some(Due::Times(e, unit)) => {
                    self.times(e, unit, scopes, line, &format!("`{word}` is from now"));
                }
                _ => {}
            }
        }
    }

    /// The key `fixes.status(...)` is given is what the queue keeps its items
    /// by.
    fn queue_key(&mut self, queue: &str, key: &Expr, scopes: &Scopes, line: usize) {
        let Some(q) = self.f.queue(queue) else {
            return;
        };
        let by = match &q.ty {
            Type::Named(base) => self
                .f
                .type_decl(base)
                .and_then(|t| t.fields.iter().find(|(n, _)| n == &q.by))
                .map(|(_, t)| t.clone()),
            _ => None,
        };
        let got = self.expr(key, scopes, &mut vec![], line);
        if let Some(want) = by {
            let what = format!("the key `{queue}.status` is given (its `{}`)", q.by);
            self.fits(&got, &want, line, &what);
        }
    }

    /// `account(user)`, in a step that speaks of a run: what the workflow is
    /// `one per` of, or the id of the run.
    fn which_run(&mut self, workflow: &str, which: &Expr, scopes: &Scopes, line: usize) {
        let got = self.expr(which, scopes, &mut vec![], line);
        let Some(want) = subject_type(self.f, workflow, &self.of_runs) else {
            return;
        };
        self.member(which, &Some(want.clone()), line);
        let of = self
            .f
            .workflow(workflow)
            .and_then(|w| w.body.one_per.as_ref())
            .map(|o| format!("its `{}`", o.src))
            .unwrap_or_else(|| "the id of a run".into());
        self.fits(
            &got,
            &want,
            line,
            &format!("what says which run of `{workflow}` is meant ({of})"),
        );
    }

    /// What `worked`, `least_busy` and `present` are given: the names of people, or
    /// records that have one.
    fn people_listed(&mut self, got: &Ty, word: &str, line: usize) {
        let Some(t) = got else { return };
        let named = |n: &str| {
            let of = self.f.type_decl(n);
            of.is_some_and(|d| {
                d.fields
                    .iter()
                    .any(|(k, t)| k == "name" && *t == Type::Text)
            })
        };
        let fits = match t {
            Type::List(of) => match &**of {
                Type::Text => true,
                Type::Agent => word == Making::Worked.word(),
                Type::Named(n) => named(n),
                other => other.is_hole(),
            },
            other => other.is_hole(),
        };
        if !fits {
            self.err(
                line,
                format!(
                    "`{word}` takes a list of people: their names, or records that have a `name`; this is {}",
                    article(t)
                ),
            );
        }
    }

    fn fits(&mut self, got: &Ty, want: &Type, line: usize, what: &str) {
        let want = &bare(want);
        if let Some(g) = got {
            match (g, want) {
                // Into what may be none goes none, or a value held to the
                // type it would be.
                (_, Type::Optional(_)) if g.is_nothing() => return,
                (Type::Optional(inner), Type::Optional(w)) => {
                    return self.fits(&Some((**inner).clone()), w, line, what)
                }
                (_, Type::Optional(w)) => return self.fits(got, w, line, what),
                (Type::Optional(_), _) if g.is_nothing() => {
                    return self.err(
                        line,
                        format!(
                            "{what} is none, where {} is expected: only a type written with `?` may be none",
                            article(want)
                        ),
                    )
                }
                (Type::Optional(inner), _) if compatible(inner, want) => {
                    return self.err(
                        line,
                        format!(
                            "{what} may be none (it is {}), where {} is expected: say what stands for none with `??`, or `match` it",
                            article(g),
                            article(want)
                        ),
                    )
                }
                _ => {}
            }
            // Where one of a few texts is wanted (or a list of them), only
            // that very type fits, or a text written out that is one of its
            // choices. Any other text could be anything.
            // Through what may be none too: a `List<Kind?>`.
            let (mut inner_g, mut inner_w) = (g, want);
            loop {
                match (inner_g, inner_w) {
                    (Type::List(a), Type::List(b)) => (inner_g, inner_w) = (a, b),
                    (_, Type::Optional(b)) if !inner_g.is_nothing() => {
                        inner_w = b;
                        if let Type::Optional(a) = inner_g {
                            inner_g = a;
                        }
                    }
                    _ => break,
                }
            }
            if let Some(choices) = choices_of(inner_w) {
                if inner_g == inner_w {
                    return;
                }
                let name = type_name(inner_w);
                // One of them each way, or a text written out.
                let few = self.few.as_ref().filter(|(k, _)| k == inner_w);
                let lit = few.map(|(_, texts)| texts).or(self.lit.as_ref());
                match (lit, choices_of(inner_g)) {
                    (_, Some(_)) => self.err(
                        line,
                        format!(
                            "{what} is {}, where {} is expected: they are two different types",
                            article(inner_g),
                            article(inner_w)
                        ),
                    ),
                    (Some(texts), None) if matches!(plain(inner_g), Type::Text | Type::Url | Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D | Type::File) => {
                        if let Some(bad) = texts.iter().find(|t| !choices.contains(t)) {
                            self.err(
                                line,
                                format!(
                                    "{bad:?} is not {}: it is one of {}",
                                    crate::expr::with_a(&name),
                                    crate::expr::one_of(&choices)
                                ),
                            );
                        }
                    }
                    (None, None) if matches!(plain(inner_g), Type::Text | Type::Url | Type::Audio | Type::Image | Type::Video | Type::Document | Type::Model3D | Type::File) => self.err(
                        line,
                        format!(
                            "{what} {} a text, where {} is expected: a {name} is one of {}, and a text could be anything. `let x: {} = …` holds it to them when the run gets there",
                            match g {
                                Type::List(_) => "holds",
                                _ => "is",
                            },
                            article(inner_w),
                            crate::expr::one_of(&choices),
                            match g {
                                Type::List(_) => format!("List<{name}>"),
                                _ => name.clone(),
                            },
                        ),
                    ),
                    _ => self.err(
                        line,
                        format!(
                            "{what} is {}, where {} is expected",
                            article(g),
                            article(want)
                        ),
                    ),
                }
                return;
            }
            self.unnamed(g, want, line);
            // In a test it is written as any text.
            if self.tests && (g, plain(want)) == (&Type::Text, &Type::Secret) {
                return;
            }
            if *plain(want) == Type::Json && holds_secret(g, self.f) {
                return self.err(line, format!("{what} is {}, where a `Json` is expected: a `Secret` keeps its type, or it would be sent and kept as any text", article(g)));
            }
            if !compatible(g, want) {
                // What stands in a queue carries the queue's own fields.
                let item = match (g, plain(want)) {
                    (Type::Named(i), Type::Named(w))
                        if i.strip_suffix(".item").is_some_and(|q| {
                            self.f
                                .queue(q)
                                .is_some_and(|q| q.ty == Type::Named(w.clone()))
                        }) =>
                    {
                        format!(
                            ": the {w} alone is `{w} {{ ...item }}`, for an `item` of the queue"
                        )
                    }
                    (Type::Text, Type::Duration) => {
                        ": one is written `90s` or `1h30m`, and what a text writes is `text.to_duration`".into()
                    }
                    (Type::Int | Type::Number, Type::Duration) => {
                        ": a number has no unit, `n * 1s` has".into()
                    }
                    (Type::Duration, Type::Int | Type::Number) => {
                        ": how many seconds it is, `time.in_seconds`".into()
                    }
                    (Type::Duration, Type::Text) => ": written as a text it is `\"{time}\"`".into(),
                    (Type::Text, Type::Secret) => ": a text is kept with the run and read by whoever may read it. A secret is one from the start: an input of the run or a field a tool answers with, `token: Secret`".into(),
                    (Type::Secret, _) => ": what a secret is nobody sees, the program neither".into(),
                    _ => String::new(),
                };
                self.err(
                    line,
                    format!(
                        "{what} is {}, where {} is expected{item}",
                        article(g),
                        article(want)
                    ),
                );
            }
        }
    }

    /// A record written with no type (`{ name: "x" }`), or a list of them,
    /// where one that is declared is wanted: no field may be missing, and each
    /// is of its type. What is one of a few texts is seen to where it is
    /// written (`fields_of`), or by the run.
    fn unnamed(&mut self, got: &Type, want: &Type, line: usize) {
        match (got, want) {
            (Type::List(a), Type::List(b)) | (Type::Map(a), Type::Map(b)) => {
                self.unnamed(a, b, line)
            }
            (Type::Optional(a), Type::Optional(b)) => self.unnamed(a, b, line),
            (a, Type::Optional(b)) => self.unnamed(a, b, line),
            // `{ "a": { name: "x" } }`, where a map is wanted.
            (Type::Named(n), Type::Map(w)) if loose(got) && !self.tests => {
                let its = LOOSE.with(|l| l.borrow().get(n).cloned());
                for (f, t) in its.unwrap_or_default() {
                    if choices_of(base(w)).is_none() {
                        self.fits(&Some(t), w, line, &format!("{f:?} of the map"));
                    }
                }
            }
            // A test may write one to see it refused.
            (Type::Named(n), Type::Named(w)) if loose(got) && !loose(want) && !self.tests => {
                let its = LOOSE.with(|l| l.borrow().get(n).cloned());
                let (Some(its), Some(d)) = (its, self.record(w)) else {
                    return;
                };
                let (mut missing, mut usual) = (vec![], vec![]);
                for (f, want) in &d.fields {
                    match its.iter().find(|(g, _)| g == f) {
                        Some((_, t)) if choices_of(base(want)).is_none() => {
                            self.fits(&Some(t.clone()), want, line, &format!("`{f}` of {w}"))
                        }
                        None if !d.may_leave(f, want) => missing.push(f.as_str()),
                        None if !matches!(want, Type::Optional(_)) => usual.push(f.as_str()),
                        _ => {}
                    }
                }
                if !missing.is_empty() {
                    let missing = missing.join(", ");
                    self.err(line, format!("this {w} is missing: {missing}"));
                } else if !usual.is_empty() && !self.filled.contains(&(n.clone(), w.clone(), line))
                {
                    let usual = usual.join(", ");
                    self.err(line, format!("this {w} is missing: {usual}: a record is given the defaults of its type where it is written, `{w} {{ ... }}`"));
                }
            }
            _ => {}
        }
    }

    /// A declared record, whose fields are what a value of it has.
    fn record(&self, name: &str) -> Option<std::borrow::Cow<'a, TypeDecl>> {
        let d = self.decl(name)?;
        (d.variants.is_empty() && d.choices.is_empty() && d.held.is.is_none()).then_some(d)
    }

    /// Whether this is `{}`, where a record is wanted that has to have
    /// something in it.
    fn nothing_for(&self, e: &Expr, want: &Type) -> bool {
        let (Expr::Struct(n, items), Type::Named(w)) = (e, want) else {
            return false;
        };
        let must = |d: &TypeDecl| {
            let mut all = d.fields.iter();
            all.any(|(f, t)| !d.may_leave(f, t))
        };
        n.is_empty() && items.is_empty() && self.record(w).is_some_and(|d| must(&d))
    }

    /// The records written with no type in this expression, where a value of
    /// this type is wanted: each is given the defaults of its own.
    fn usual_in(&mut self, e: &Expr, want: &Type, line: usize) {
        if !self.f.has_defaults() {
            return;
        }
        match (e, want.solid()) {
            (Expr::If(..) | Expr::Match(..), want) => {
                for (value, _) in ways(e, &[]) {
                    self.usual_in(value, want, line);
                }
            }
            (Expr::List(items), Type::List(t)) => {
                items.iter().for_each(|x| self.usual_in(x, t, line));
            }
            (Expr::Tuple(items), Type::Tuple(parts)) => {
                for (x, t) in items.iter().zip(parts) {
                    self.usual_in(x, t, line);
                }
            }
            (Expr::Struct(_, items), Type::Map(t)) => {
                for it in items {
                    if let StructItem::Field(_, x) = it {
                        self.usual_in(x, t, line);
                    }
                }
            }
            (Expr::Struct(name, items), Type::Named(n)) if name.is_empty() => {
                let Some(d) = self.record(n) else { return };
                self.with_usual(e, items, &d, line);
                for it in items {
                    let StructItem::Field(f, x) = it else {
                        continue;
                    };
                    if let Some((_, t)) = d.fields.iter().find(|(g, _)| g == f) {
                        self.usual_in(x, t, line);
                    }
                }
            }
            _ => {}
        }
    }

    /// The defaults that a record written with no type is given by the type
    /// it is written for: what it says of a field stands.
    fn with_usual(&mut self, e: &Expr, items: &[StructItem], d: &TypeDecl, line: usize) {
        let said = |f: &str| {
            let is = |i: &StructItem| matches!(i, StructItem::Field(g, _) if g == f);
            items.iter().any(is)
        };
        let usual = d.held.usual.iter().filter(|(f, _)| !said(f));
        let usual: Vec<_> = usual.cloned().collect();
        if usual.is_empty() {
            return;
        }
        let at = e as *const Expr as usize;
        let to = self.made_of.entry(at).or_default();
        to.1.push((d.name.clone(), line));
        if let Some(key) = to.0.clone() {
            self.filled.insert((key, d.name.clone(), line));
        }
        self.settled.fills.insert(at, usual);
    }

    /// The fields of a record written with no type, where this one is wanted:
    /// each is one that it has, and what is one of a few texts is one of them.
    fn fields_of(&mut self, e: &Expr, items: &[StructItem], want: &str, line: usize) {
        let Some(d) = self.record(want).filter(|_| !self.tests) else {
            return;
        };
        let has = |f: &str| {
            let is = |i: &StructItem| match i {
                StructItem::Field(g, _) => g == f,
                StructItem::Spread(_) => true,
            };
            items.iter().any(is)
        };
        let must = d.fields.iter();
        let must = must.filter(|(f, t)| !d.may_leave(f, t) && !has(f));
        let missing: Vec<&str> = must.map(|(f, _)| f.as_str()).collect();
        if !missing.is_empty() {
            let missing = missing.join(", ");
            self.err_of(e, None, line, format!("this {want} is missing: {missing}"));
        }
        for it in items {
            let StructItem::Field(f, x) = it else {
                continue;
            };
            let Some((_, want_f)) = d.fields.iter().find(|(g, _)| g == f) else {
                // What a schema says nothing of may be there all the same.
                if d.held.whole.is_none() {
                    let known =
                        crate::names::all_as_written(d.fields.iter().map(|(f, _)| f.as_str()));
                    let why = format!("{want} has no field `{f}` (it has: {known})");
                    self.err_of(x, Some(f), line, why);
                }
                continue;
            };
            let said = self.errs.len();
            self.member(x, &Some(want_f.clone()), line);
            let put = self.put.get(&(x as *const Expr as usize)).cloned();
            let few_texts = choices_of(base(want_f)).is_some();
            if let Some((t, lit, few)) = put {
                if self.errs.len() == said && !(few_texts && self.as_it_runs) {
                    (self.lit, self.few) = (lit, few);
                    self.fits(&t, want_f, line, &format!("`{f}` of {want}"));
                }
            }
            for e in self.errs.iter().skip(said) {
                crate::about::note_given(e, x, Some(f));
            }
        }
    }

    /// What is known of the texts a name stands for, where it is bound.
    fn stands_for(
        &self,
        n: &str,
        scopes: &Scopes,
        locals: &[(String, Ty)],
    ) -> Option<serde_json::Value> {
        let key = texts_key(n);
        let said = |t: &Ty| match t {
            Some(Type::Named(said)) => serde_json::from_str(said).ok(),
            _ => None,
        };
        if let Some(at) = locals.iter().rposition(|(l, _)| l == n) {
            let marks = locals[at + 1..].iter();
            let mut marks = marks.take_while(|(k, _)| k.starts_with('\u{0}'));
            return marks.find(|(k, _)| *k == key).and_then(|(_, t)| said(t));
        }
        let scope = scopes.iter().rev().find(|s| s.contains_key(n))?;
        scope.get(&key).and_then(said)
    }

    /// Every text an expression can be, where each is written out: in it, or
    /// where the names it reads were bound. `hidden`: the names bound inside
    /// it, which are not those of the scopes.
    fn texts_of(
        &self,
        e: &Expr,
        scopes: &Scopes,
        locals: &[(String, Ty)],
        hidden: &[String],
    ) -> Option<Vec<String>> {
        let known = |v: Option<serde_json::Value>| -> Option<Vec<String>> {
            serde_json::from_value(v?).ok()
        };
        match e {
            Expr::Var(n) if !hidden.contains(n) => {
                known(self.stands_for(n, scopes, locals)?.get("texts").cloned())
            }
            // A part of a tuple that was taken apart.
            Expr::Field(of, i) => match (&**of, i.parse::<usize>()) {
                (Expr::Var(n), Ok(i)) if !hidden.contains(n) => {
                    known(self.stands_for(n, scopes, locals)?["parts"].get(i).cloned())
                }
                _ => None,
            },
            Expr::If(..) | Expr::Match(_, _, None) => {
                let mut all = vec![];
                for (value, hidden) in ways(e, hidden) {
                    if !none_written(value) {
                        all.extend(self.texts_of(value, scopes, locals, &hidden)?);
                    }
                }
                Some(all).filter(|all| !all.is_empty())
            }
            other => written(other),
        }
    }

    /// The same for each part of a tuple.
    fn texts_of_parts(
        &self,
        e: &Expr,
        scopes: &Scopes,
        locals: &[(String, Ty)],
        hidden: &[String],
    ) -> Option<Vec<Option<Vec<String>>>> {
        match e {
            Expr::Tuple(items) => {
                let texts = |i| self.texts_of(i, scopes, locals, hidden);
                Some(items.iter().map(texts).collect())
            }
            Expr::If(..) | Expr::Match(_, _, None) => {
                let mut all: Option<Vec<Option<Vec<String>>>> = None;
                for (value, hidden) in ways(e, hidden) {
                    let its = self.texts_of_parts(value, scopes, locals, &hidden)?;
                    all = Some(match all {
                        None => its,
                        Some(before) => {
                            let both = before.into_iter().zip(its);
                            both.map(|(a, b)| Some([a?, b?].concat())).collect()
                        }
                    });
                }
                all
            }
            _ => None,
        }
    }

    /// What is kept beside a name bound to this: which texts it can be.
    fn texts_mark(&self, e: &Expr, scopes: &Scopes, locals: &[(String, Ty)]) -> Ty {
        let said = if let Some(texts) = self.texts_of(e, scopes, locals, &[]) {
            serde_json::json!({"texts": texts})
        } else {
            let parts = self.texts_of_parts(e, scopes, locals, &[])?;
            parts.iter().any(Option::is_some).then_some(())?;
            serde_json::json!({"parts": parts})
        };
        Some(Type::Named(said.to_string()))
    }

    /// Whether an expression holds two kinds of choice: a list or `+` seen to,
    /// a name bound to one, or a list or `+` with one of those in it.
    fn mixed_in(&self, e: &Expr, scopes: &Scopes, locals: &[(String, Ty)]) -> Option<String> {
        if let Some(why) = self.mixed.get(&(e as *const Expr as usize)) {
            return Some(why.clone());
        }
        match e {
            // A lambda's own parameter, or a name of a block, hides any
            // name of the scopes: a block's name carries its own mark.
            Expr::Var(n) if locals.iter().any(|(l, _)| l == n) => {
                let at = locals.iter().rposition(|(l, _)| l == n)?;
                match locals.get(at + 1) {
                    Some((k, Some(Type::Named(why)))) if *k == mixed_key(n) => Some(why.clone()),
                    _ => None,
                }
            }
            Expr::Var(n) => {
                // The scope that binds the name says whether it is mixed.
                let scope = scopes.iter().rev().find(|s| s.contains_key(n))?;
                match scope.get(&mixed_key(n)) {
                    Some(Some(Type::Named(why))) => Some(why.clone()),
                    Some(_) => Some(format!("`{n}` holds two kinds of choice")),
                    None => None,
                }
            }
            Expr::Binary(l, "+" | "++", r) => self
                .mixed_in(l, scopes, locals)
                .or_else(|| self.mixed_in(r, scopes, locals)),
            Expr::List(items) => items.iter().find_map(|i| self.mixed_in(i, scopes, locals)),
            Expr::If(_, a, b) => self
                .mixed_in(&a.value, scopes, locals)
                .or_else(|| self.mixed_in(&b.value, scopes, locals)),
            Expr::Match(_, arms, _) => arms
                .iter()
                .find_map(|arm| self.mixed_in(&arm.body.value, scopes, locals)),
            _ => None,
        }
    }

    /// Where one kind of choice is wanted (or a list of it): the texts
    /// written out in a list, or in lists joined with `+`, each held to the
    /// choices; and a list or a name that holds two kinds of choice refused.
    fn written_in(
        &mut self,
        e: &Expr,
        want: &Type,
        scopes: &Scopes,
        locals: &[(String, Ty)],
        line: usize,
    ) {
        // `List<Kind?>`, `Kind?`: what may be none is held like what is not.
        let want = want.solid();
        let mut base = want;
        while let Type::List(i) = base {
            base = i.solid();
        }
        if choices_of(base).is_none() {
            return;
        }
        if let Some(why) = self.mixed_in(e, scopes, locals) {
            self.err(
                line,
                format!("{why}: two kinds of choice are never {}", article(want)),
            );
            return;
        }
        let Type::List(inner) = want else { return };
        match e {
            Expr::List(items) => {
                for item in items {
                    self.member(item, &Some((**inner).clone()), line);
                    self.written_in(item, inner, scopes, locals, line);
                }
            }
            Expr::Binary(l, "+" | "++", r) => {
                self.written_in(l, want, scopes, locals, line);
                self.written_in(r, want, scopes, locals, line);
            }
            _ => {}
        }
    }

    /// The same, wherever a value written for a type goes into a `Json` of
    /// it: `{ page: "p1", children: [1, "x"] }`.
    fn mix_for(&mut self, e: &Expr, want: &Type) {
        if crate::json::within(want) {
            return self.mix(e);
        }
        match (e, want.solid()) {
            (Expr::List(items), Type::List(t)) => items.iter().for_each(|x| self.mix_for(x, t)),
            (Expr::Struct(_, items), Type::Named(n)) => {
                let Some(d) = self.f.type_decl(n) else { return };
                for it in items {
                    if let StructItem::Field(name, x) = it {
                        if let Some((_, t)) = d.fields.iter().find(|(f, _)| f == name) {
                            self.mix_for(x, t);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A list or a map written out where a `Json` is expected may hold values
    /// of several kinds, as JSON's do: what was said against it is taken back.
    fn mix(&mut self, e: &Expr) {
        if matches!(e, Expr::List(_)) {
            let at = e as *const Expr as usize;
            self.free.insert(at);
            if let Some(said) = self.kinds.remove(&at) {
                if let Some(i) = self.errs.iter().rposition(|m| *m == said) {
                    self.errs.remove(i);
                }
            }
        }
        for (x, _) in e.inner() {
            self.mix(x);
        }
    }

    /// Fields written with no name before them (`{ a: 1 }`) take the type
    /// they are written for: a text, a number or a yes has no fields.
    fn fields_for(&mut self, e: &Expr, want: &Type, line: usize) {
        match (e, want.solid()) {
            (Expr::List(items), Type::List(t)) => {
                items.iter().for_each(|x| self.fields_for(x, t, line))
            }
            (Expr::Struct(name, items), Type::Map(t)) if name.is_empty() => {
                for it in items {
                    if let StructItem::Field(_, x) = it {
                        self.member(x, &Some((**t).clone()), line);
                    }
                }
            }
            (Expr::Struct(name, items), Type::Named(n))
                if name.is_empty() && self.record(n).is_some() =>
            {
                self.fields_of(e, items, n, line)
            }
            (Expr::Struct(name, _), t) if name.is_empty() => {
                let text = *t == Type::Text;
                let one =
                    text || matches!(
                        t,
                        Type::Int
                            | Type::Number
                            | Type::Bool
                            | Type::Url
                            | Type::Money
                            | Type::Duration
                    ) || crate::sent::is_file(t)
                        || choices_of(t).is_some();
                if one {
                    let how = match text {
                        true => ": `{ ... }.to_json` is the text of it, as JSON",
                        false => "",
                    };
                    let want = article(t);
                    self.err(
                        line,
                        format!("fields between braces are given, where {want} is expected{how}"),
                    );
                    if let Some(said) = self.errs.last() {
                        crate::about::note(said, e);
                    }
                }
            }
            _ => {}
        }
    }

    /// A text written out where one of a few texts is expected must be one
    /// of them.
    /// `draft: before`, in a question: what its answer may be.
    fn draft_of(&mut self, a: &crate::ast::AskStep, e: &Expr, scopes: &Scopes) {
        let of = self.expr(e, scopes, &mut vec![], a.line);
        self.unsaid(&of, a.line, "a question");
        let of_type = crate::expr::type_name(&a.out_type);
        if a.out_type == Type::Approval {
            return self.err(a.line, format!("`draft` is what an answer starts as, for a person to correct, and `{}: Approval` is a yes or a no: what it is about goes in `show`, and one that may be corrected is asked for as its type, `ask {} -> {}: Text {{ draft: … }}`", a.out_name, a.role, a.out_name));
        }
        if crate::sent::holds_a_file(&a.out_type, self.f) {
            return self.err(a.line, format!("`draft` starts an answer that is written, and `{}: {of_type}` holds a file, which is sent: `show` shows the one there is", a.out_name));
        }
        // One that may be none starts nothing where it is.
        let want = match &a.out_type {
            Type::Optional(_) => a.out_type.clone(),
            t => Type::Optional(Box::new(t.clone())),
        };
        self.member(e, &Some(want.clone()), a.line);
        let what = format!("the `draft` of `{}`", a.out_name);
        self.fits(&of, &want, a.line, &what);
    }

    fn member(&mut self, e: &Expr, want: &Ty, line: usize) {
        if let Some(want) = want {
            self.mix_for(e, want);
            self.usual_in(e, want, line);
            self.fields_for(e, want, line);
        }
        // A text written out, with nothing worked into it.
        let written = match e {
            Expr::Lit(serde_json::Value::String(s)) => Some(s.clone()),
            Expr::Str(parts) => parts
                .iter()
                .map(|p| match p {
                    Part::Lit(t) => Some(t.as_str()),
                    Part::Expr(_) => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(|all| all.concat()),
            _ => None,
        };
        let (Some(s), Some(t)) = (&written, want) else {
            return;
        };
        let t = t.solid();
        if let Some(choices) = choices_of(t) {
            if !choices.contains(s) {
                self.err(
                    line,
                    format!(
                        "{s:?} is not {}: it is one of {}",
                        article(t),
                        crate::expr::one_of(&choices)
                    ),
                );
            }
        } else if let Some(n) = self.open_name(t) {
            self.unexpected(Some(s.clone()), &n, line);
        }
    }

    /// Notes of which type this is, where that is a text that some words are
    /// expected of.
    fn expect_of(&mut self, e: &Expr, own: &Ty, scopes: &Scopes, locals: &[(String, Ty)]) {
        if self.opens.is_empty() {
            return;
        }
        let its = match (own.as_ref().map(Type::solid), e) {
            (Some(Type::Named(n)), _) if self.opens.contains_key(n) => Some(n.clone()),
            (_, Expr::Var(n)) if !locals.iter().any(|(l, _)| l == n) => {
                let scope = scopes.iter().rev().find(|s| s.contains_key(n));
                match scope.and_then(|s| s.get(&known_key(n))) {
                    Some(Some(Type::Named(t))) => Some(t.clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        let at = e as *const Expr as usize;
        match its {
            Some(t) => self.expects.insert(at, t),
            None => self.expects.remove(&at),
        };
    }

    /// The type that a name is given by such a value: its own, not only `Text`.
    fn as_expected(&self, t: Ty, its: Option<&String>) -> Ty {
        let Some(its) = its else { return t };
        let own = Type::Named(its.clone());
        match t {
            Some(Type::Text) => Some(own),
            Some(Type::Optional(of)) if *of == Type::Text => Some(Type::Optional(Box::new(own))),
            t => t,
        }
    }

    /// The name of a type that is a text some words are expected of.
    fn open_name(&self, t: &Type) -> Option<String> {
        match t {
            Type::Named(n) if self.opens.contains_key(n) => Some(n.clone()),
            _ => None,
        }
    }

    /// A word written out where one of these is expected, and is none of them:
    /// misspelt, most often, and never true. A test may give any.
    fn unexpected(&mut self, word: Option<String>, of: &str, line: usize) {
        let (Some(word), Some(known)) = (word, self.opens.get(of)) else {
            return;
        };
        if self.tests || known.contains(&word) {
            return;
        }
        let near = crate::check::near(&word, known.iter().map(String::as_str));
        let m = format!(
            "{word:?} is no word that `{of}` lists{near}: it has {}. Where it may be that too, add it to the type",
            crate::expr::one_of(known)
        );
        self.err(line, m);
    }

    fn boolean(&mut self, got: &Ty, line: usize, what: &str) {
        // A person's no fails the `ask` (and goes to `on fail`): past it,
        // an approval is always a yes, and a branch on it is dead.
        if got.as_ref() == Some(&Type::Approval) {
            self.err(
                line,
                format!(
                    "{what} is an Approval, which is always a yes once its `ask` is past: a rejection fails the `ask`, and what then happens is said by `on fail`. Leave the condition out, or, to let a person choose between ways forward, ask for one of a few words (`-> way: Route`, with `type Route = \"send\" | \"hold\"`)"
                ),
            );
            return;
        }
        if let Some(g) = got {
            if *plain(g) != Type::Bool {
                self.err(
                    line,
                    format!("{what} is {}: it must be true or false", article(g)),
                );
            }
        }
    }

    /// `given db shop holds 3`: it is given statements.
    fn wants_text(&mut self, got: &Ty, line: usize, what: &str) {
        let Some(g) = got else { return };
        if !matches!(plain(g), Type::Text | Type::Json) {
            self.err(
                line,
                format!(
                    "{what} is a text of statements (`create table ...`), not {}",
                    article(g)
                ),
            );
        }
    }

    /// `expect db shop "..." == 3`: a query gives rows.
    fn wants_rows(&mut self, got: &Ty, line: usize) {
        let Some(g) = got else { return };
        if !matches!(plain(g), Type::List(_) | Type::Json) {
            self.err(
                line,
                format!(
                    "a query gives rows, a list of them, not {}: `== [{{ n: 3 }}]`",
                    article(g)
                ),
            );
        }
    }

    /// `expect "Yes"`: a value that is neither true nor false never holds,
    /// whatever the run did. What may be a yes or a no is let through.
    fn expected(&mut self, e: &Expr, got: &Ty, line: usize, written: &str) {
        let Some(g) = got else { return };
        let of = match g {
            Type::Optional(of) => plain(of),
            g => plain(g),
        };
        let never = matches!(
            of,
            Type::Text
                | Type::Int
                | Type::Number
                | Type::Money
                | Type::Duration
                | Type::Url
                | Type::List(_)
                | Type::Map(_)
                | Type::Tuple(_)
        );
        if never {
            let say = match as_written(e) {
                Some(name) => format!("{name} == ..."),
                None => format!("result == {written}"),
            };
            self.err(
                line,
                format!(
                    "`expect {written}` is {}: it must be true or false (`expect {say}`)",
                    article(g)
                ),
            );
        }
    }

    /// The names a condition shows not to be none, when it holds (`when`)
    /// or when it does not: `note != none`, `a != none && b != none`,
    /// `!(note == none)`, `note.exists`. Each with the type it then has. A field of a
    /// name counts too (`lead.note != none`), under the path it is read by.
    fn known(
        &mut self,
        cond: &Expr,
        when: bool,
        scopes: &Scopes,
        locals: &[(String, Ty)],
    ) -> Vec<(String, Ty)> {
        let bound = |n: &str| {
            locals.iter().any(|(l, _)| l == n) || scopes.iter().any(|sc| sc.contains_key(n))
        };
        let none = |x: &Expr| match x {
            Expr::Lit(serde_json::Value::Null) => true,
            Expr::Var(n) => n == "none" && !bound(n),
            _ => false,
        };
        match cond {
            Expr::Binary(l, op, r) if (*op == "!=") == when && matches!(*op, "!=" | "==") => {
                let asked = if none(r) {
                    l
                } else if none(l) {
                    r
                } else {
                    return vec![];
                };
                let Some((names, key)) = self.path(asked) else {
                    return vec![];
                };
                // A name nothing bears is said elsewhere; a shape of an
                // `enum` written by its name is no name of a value.
                if names
                    .iter()
                    .any(|n| !bound(n) && n != "none" && self.f.variant(n).is_none())
                {
                    return vec![];
                }
                // What it is before the question, worked out in silence:
                // whatever is wrong with it has been said already.
                let said = self.errs.len();
                let was = self.expr(asked, scopes, &mut locals.to_vec(), 0);
                self.errs.truncate(said);
                let Some(Type::Optional(inner)) = was else {
                    return vec![];
                };
                let its = self.expects.get(&(asked.as_ref() as *const Expr as usize));
                let there = self.as_expected(Some(*inner), its);
                let mut all = vec![(key.clone(), there)];
                if let Expr::Var(n) = asked.as_ref() {
                    // Where the signal came, so did what came with it.
                    let with = crate::attributes::key(n);
                    if scopes.iter().any(|s| s.contains_key(&with)) {
                        all.push((with, Some(crate::attributes::ty(true))));
                    }
                    // The name is the same one, now known to be there:
                    // what was learnt of the values that read it comes
                    // along, and is not hidden behind it.
                    for (k, reads) in &self.asked {
                        if reads.contains(&key) {
                            if let Some(t) = Self::settled(scopes, locals, reads, k) {
                                all.push((k.clone(), t));
                            }
                        }
                    }
                } else {
                    self.asked.insert(key, names);
                }
                all
            }
            Expr::Binary(l, op, r) if (*op == "&&" && when) || (*op == "||" && !when) => {
                let mut all = self.known(l, when, scopes, locals);
                // The right side is asked knowing what the left one
                // settled: `lead != none && lead.note != none`.
                let mut with = locals.to_vec();
                with.extend(all.iter().cloned());
                all.extend(self.known(r, when, scopes, &with));
                // What was learnt of a name goes first: what was learnt of
                // a value that reads it (`pick(x)`, `x.note`) is looked for
                // before it, and is not taken for forgotten.
                all.sort_by_key(|(key, _)| key.contains(['.', '(']));
                all
            }
            Expr::Not(x) => self.known(x, !when, scopes, locals),
            // `note.exists` holds of what is there and is not empty: where
            // it does not hold, nothing is known.
            Expr::Field(x, name) if name == "exists" && when => {
                let there = Expr::Binary(
                    x.clone(),
                    "!=",
                    Box::new(Expr::Lit(serde_json::Value::Null)),
                );
                self.known(&there, true, scopes, locals)
            }
            _ => vec![],
        }
    }

    /// A value that is the same each time it is read, as the names it
    /// reads and the words it is remembered under: a name, a field of such
    /// a value (`lead.note`), what a method gives of one
    /// (`leads.at(1).note`), what an `fn` gives of some (`pick(x)`). A
    /// question asked of it holds for as long as those names are the same.
    /// Not a tool call (`check`), which may answer otherwise the next time.
    fn path(&self, e: &Expr) -> Option<(Vec<String>, String)> {
        let mut names = vec![];
        let key = self.still(e, &mut names, &mut vec![])?;
        // A value written out in full is not a question to remember.
        if !matches!(
            e,
            Expr::Var(_) | Expr::Field(..) | Expr::Call(..) | Expr::Rule(..) | Expr::Agent(_)
        ) {
            return None;
        }
        names.sort();
        names.dedup();
        Some((names, key))
    }

    /// The words a still value is remembered under, with the names it
    /// reads; `own` are the names its own `x => ...` give, which are no
    /// names of the program around it.
    fn still(&self, e: &Expr, names: &mut Vec<String>, own: &mut Vec<String>) -> Option<String> {
        let all = |xs: &[Expr], names: &mut Vec<String>, own: &mut Vec<String>| {
            xs.iter()
                .map(|x| self.still(x, names, own))
                .collect::<Option<Vec<String>>>()
        };
        Some(match e {
            Expr::Lit(v @ serde_json::Value::Object(_)) => crate::expr::text(v),
            Expr::Lit(v) => v.to_string(),
            Expr::Str(parts) => {
                let mut out = String::from("\"");
                for p in parts {
                    match p {
                        Part::Lit(t) => out.push_str(&t.replace('{', "{{")),
                        Part::Expr(x) => {
                            out.push('{');
                            out.push_str(&self.still(x, names, own)?);
                            out.push('}');
                        }
                    }
                }
                out + "\""
            }
            Expr::Var(n) => {
                if !own.contains(n) {
                    names.push(n.clone());
                }
                n.clone()
            }
            Expr::Field(o, name) => format!("{}.{name}", self.still(o, names, own)?),
            Expr::Call(o, method, args) => {
                let of = self.still(o, names, own)?;
                let mut given = vec![];
                for a in args {
                    given.push(match a {
                        Arg::Expr(x) => self.still(x, names, own)?,
                        Arg::Lambda(p, body) => {
                            own.push(p.clone());
                            let b = self.still(body, names, own);
                            own.pop();
                            format!("{p} => {}", b?)
                        }
                    });
                }
                format!("{of}.{method}({})", given.join(", "))
            }
            Expr::Rule(name, args) if self.f.func(name).is_some() => {
                format!("{name}({})", all(args, names, own)?.join(", "))
            }
            // A method, or an `fn` written out for each type: the same
            // value for the same values.
            Expr::Agent(AgentRef { name, args, .. }) if site(name).is_some() => {
                let called = site(name).map(|(c, _)| c).unwrap_or(name);
                format!("{called}({})", all(args, names, own)?.join(", "))
            }
            Expr::Agent(AgentRef {
                name,
                args,
                names: given,
                handed: false,
                path,
                ..
            }) if self.f.func(name).is_some() && path.is_empty() => {
                let values = all(args, names, own)?;
                let said: Vec<String> = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| match given.get(i).cloned().flatten() {
                        Some(n) => format!("{n}: {v}"),
                        None => v.clone(),
                    })
                    .collect();
                format!("{name}({})", said.join(", "))
            }
            Expr::Not(x) => format!("!({})", self.still(x, names, own)?),
            Expr::Neg(x) => format!("-({})", self.still(x, names, own)?),
            Expr::Binary(l, op, r) => format!(
                "({} {op} {})",
                self.still(l, names, own)?,
                self.still(r, names, own)?
            ),
            Expr::List(items) => format!("[{}]", all(items, names, own)?.join(", ")),
            _ => return None,
        })
    }

    /// What a question settled about a still value, if the names it reads
    /// are still the ones the question was asked of: a name given again
    /// nearer hides what was learnt of the one further out.
    fn settled(
        scopes: &Scopes,
        locals: &[(String, Ty)],
        names: &[String],
        key: &str,
    ) -> Option<Ty> {
        for (n, t) in locals.iter().rev() {
            if n == key {
                return Some(t.clone());
            }
            if names.contains(n) {
                return None;
            }
        }
        for sc in scopes.iter().rev() {
            if let Some(t) = sc.get(key) {
                return Some(t.clone());
            }
            if names.iter().any(|n| sc.contains_key(n)) {
                return None;
            }
        }
        None
    }

    /// Whether these steps never reach what follows them: they end on a
    /// `return`, a `fail`, a `break` or a `continue`, or on an `if` or a
    /// `match` whose every branch does.
    fn leaves(steps: &[Step]) -> bool {
        match steps.last() {
            Some(Step::Return(..) | Step::Fail(..) | Step::Break(_) | Step::Continue(_)) => true,
            Some(Step::Go(_)) => true,
            Some(Step::Stages(g)) => g.list.iter().all(|s| Self::leaves(&s.steps)),
            Some(Step::Run(r)) => r.again,
            Some(Step::If(i)) => Self::leaves(&i.then) && Self::leaves(&i.els),
            // A `match`: what it looks at, and the `if`s it stands for.
            Some(Step::Seq(list)) => Self::leaves(list),
            // A `try` that is not gone on without.
            Some(Step::For(f)) => {
                f.again.as_ref().is_some_and(|a| !a.skips()) && Self::leaves(&f.steps)
            }
            Some(s @ (Step::Hold(_) | Step::Race(_))) => s.blocks().into_iter().all(Self::leaves),
            Some(Step::Branches(b)) => {
                let mut played = b.list.iter().filter(|b| !b.maybe);
                played.any(|b| Self::leaves(&b.steps))
            }
            _ => false,
        }
    }

    /// The sides of a block (the branches of an `if`, the ways of a `race`)
    /// must yield one kind of thing, whichever of them is played. Returns
    /// what is said where they yield two sets of choices.
    fn alike(
        &mut self,
        types: &[Ty],
        line: usize,
        what: &str,
        name: &Option<String>,
        mix: Option<String>,
    ) -> Option<String> {
        // A side that yields `none` says that there may be nothing.
        let known: Vec<&Type> = types.iter().flatten().filter(|t| !t.is_nothing()).collect();
        let first = known.first()?;
        let whole = widest(&known);
        let first = whole.as_ref().unwrap_or(first);
        if let Some(other) = known.iter().find(|t| two_kinds_deep(t, first)) {
            let name = name.as_deref().unwrap_or("this `if`");
            return Some(format!(
                "one branch of `{name}` yields {}, another {}",
                article(first),
                article(other)
            ));
        }
        if let Some(other) = known.iter().find(|t| !compatible(t, first)) {
            self.err(
                line,
                format!(
                    "{what} yields {}, another {}",
                    article(first),
                    article(other)
                ),
            );
        }
        mix
    }

    /// What a block with no name yields goes to the block around it.
    fn handed_on(&mut self, types: Vec<Ty>, mix: Option<String>) {
        if let Some(open) = self.yields.last_mut() {
            open.extend(types);
        }
        if let (Some(m), Some(why)) = (self.yield_mix.last_mut(), mix) {
            m.get_or_insert(why);
        }
    }

    fn lookup(scopes: &Scopes, locals: &[(String, Ty)], name: &str) -> Ty {
        if let Some((_, t)) = locals.iter().rev().find(|(n, _)| n == name) {
            return t.clone();
        }
        scopes
            .iter()
            .rev()
            .find_map(|s| s.get(name))
            .cloned()
            .flatten()
    }

    fn parts(&mut self, parts: &[Part], scopes: &Scopes, line: usize) {
        for p in parts {
            if let Part::Expr(e) = p {
                let of = self.expr(e, scopes, &mut vec![], line);
                self.unsaid(&of, line, "a text");
            }
        }
    }

    /// What a request is made of can be sent as its tool says: a header is
    /// one line, a form has fields, and a text is no JSON.
    fn is_sent(&mut self, tool: &ApiTool, m: &WorkedOut, got: &Ty) {
        let Some(ty) = got.as_ref().filter(|t| !t.is_hole()) else {
            return;
        };
        let solid = self.f.solid(ty);
        let a_text = matches!(solid, Type::Text | Type::Url | Type::Secret);
        let list = matches!(solid, Type::List(_));
        let plain = matches!(
            solid,
            Type::Int | Type::Bool | Type::Number | Type::Money | Type::Duration
        );
        let media = tool.media.as_deref().unwrap_or("").to_ascii_lowercase();
        let why = if let Some(name) = &m.header {
            if a_text || crate::endpoint::in_an_address(solid, self.f) {
                return;
            }
            format!(
                "`headers {{ {name:?}: {} }}`: a header is one line of text, and this is {}",
                m.src,
                article(ty)
            )
        } else if crate::sent::holds_a_file(ty, self.f) {
            format!("`body {}` holds a file, which no body that is written out does: `body NAME` sends one alone, and `as parts` beside the others", m.src)
        } else if let Some(root) = tool.xml.as_ref().filter(|_| a_text || list || plain) {
            format!("`as xml {root:?}` puts what has fields into one element of that name, and `body {}` is {}{}", m.src, article(ty), match a_text {
                true => ": a text that is XML already is sent `as \"application/xml\"`",
                false => "",
            })
        } else if tool.form.is_some() && (list || plain) {
            format!(
                "`as form` sends fields with names, and `body {}` is {}",
                m.src,
                article(ty)
            )
        } else if !media.is_empty() && !media.contains("json") && !a_text {
            format!("`as {media:?}`: a value is sent as JSON, and that is none: what is sent so is a text, and `body {}` is {}", m.src, article(ty))
        } else {
            return;
        };
        self.err(m.line, format!("tool `{}`: {why}", tool.name));
    }

    /// A secret is said nowhere: not alone, and not with the record or the
    /// list it stands in.
    fn unsaid(&mut self, of: &Ty, line: usize, place: &str) {
        let Some(t) = (of.as_ref()).filter(|t| !self.sends && holds_secret(t, self.f)) else {
            return;
        };
        let what = match plain(t.solid()) {
            Type::Secret => "a `Secret` is".into(),
            _ => format!("{} holds a `Secret`, which is", article(t)),
        };
        self.err(line, format!("{what} written in no {}: a run only gives it on, `connect shop with token` or as an input of a tool", place.trim_start_matches("a ")));
    }

    /// What is asked of a value that is a secret or holds one.
    fn asked_of_secret(&mut self, t: &Type, method: &str, line: usize) -> bool {
        if matches!(method, "exists" | "or") || !holds_secret(t, self.f) {
            return false;
        }
        if matches!(t.solid(), Type::Secret) {
            self.err(line, format!("`.{method}` is asked of a `Secret`, and what it is nobody sees, the program neither: a run only gives it on, `connect shop with token` or as an input of a tool"));
            return true;
        }
        let field = match t.solid() {
            Type::Named(n) => {
                (self.f.type_decl(n)).is_some_and(|d| d.fields.iter().any(|(k, _)| k == method))
            }
            _ => false,
        };
        let written =
            !field && (crate::members::writes(method) || crate::json::JQ.contains(&method));
        if written {
            self.err(line, format!("`.{method}` is asked of {}, which holds a `Secret`: a secret is written in nothing. Take the fields that are wanted", article(t)));
        }
        written
    }

    /// `pairs.to_map`: a list of (key, value) pairs made a map.
    fn pairs_to_map(&mut self, of: &Ty, line: usize) -> Ty {
        match of {
            Some(Type::List(inner)) => match &**inner {
                Type::Tuple(parts) if parts.len() == 2 && compatible(&parts[0], &Type::Text) => {
                    Some(Type::Map(Box::new(parts[1].clone())))
                }
                t if t.is_hole() => Some(Type::Map(Box::new(Type::hole()))),
                other => {
                    self.err(line, format!("`.to_map` makes a map of (key, value) pairs, a key being a text, and this is a list of {}: `xs.to_map(x => key)` puts each item under the key it gives", crate::expr::type_name(other)));
                    None
                }
            },
            Some(other) => {
                self.err(
                    line,
                    format!(
                        "`.to_map` is asked of a list, and this is {}",
                        article(other)
                    ),
                );
                None
            }
            None => None,
        }
    }

    /// `Map { "a": 1, "{name}": n }`: each key a text, each value of one
    /// type, no key written twice.
    fn map_literal(
        &mut self,
        at: usize,
        pairs: &[Expr],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let mut value: Option<Type> = None;
        let mut written: Vec<String> = vec![];
        for p in pairs {
            let Expr::Tuple(kv) = p else { continue };
            let k = self.expr(&kv[0], scopes, locals, line);
            self.fits(&k, &Type::Text, line, "a key of a map");
            if let Some(s) = spelled(&kv[0]) {
                if written.contains(&s) {
                    self.err(line, format!("the key {s:?} is written twice in this map"));
                }
                written.push(s);
            }
            let v = self.expr(&kv[1], scopes, locals, line);
            match (&value, v) {
                (_, None) => {}
                (None, Some(v)) => value = Some(v),
                (Some(had), Some(v)) if v.is_nothing() => {
                    if !matches!(had, Type::Optional(_)) {
                        value = Some(Type::Optional(Box::new(had.clone())));
                    }
                }
                (Some(had), Some(v)) if had.is_nothing() => {
                    value = Some(match v {
                        Type::Optional(_) => v,
                        v => Type::Optional(Box::new(v)),
                    })
                }
                (Some(had), Some(v)) => {
                    if compatible(&v, had) {
                    } else if compatible(had, &v) {
                        value = Some(v);
                    } else if self.free.contains(&at) {
                        return Some(Type::Map(Box::new(Type::Json)));
                    } else {
                        self.err(
                            line,
                            format!(
                                "a map holds one type of value, and this one holds {} and {}",
                                article(had),
                                article(&v)
                            ),
                        );
                        if let Some(said) = self.errs.last() {
                            self.kinds.insert(at, said.clone());
                        }
                        return None;
                    }
                }
            }
        }
        Some(Type::Map(Box::new(value.unwrap_or_else(Type::hole))))
    }

    /// What is asked of a `Json` and takes nothing, read as a field:
    /// `page.kind`. None when any value has it (`.exists`, `.to_json`).
    fn json_field(&mut self, e: &Expr, name: &str, line: usize) -> Option<Ty> {
        if crate::json::BARE.contains(&name) {
            self.settled.json.insert(e as *const Expr as usize);
            return Some(Some(json_gives(name)));
        }
        if matches!(name, "exists" | "to_text" | "to_json") {
            return None;
        }
        let how = match crate::json::METHODS.iter().any(|(n, _, _)| *n == name) {
            true => format!(": `.{name}` is given something, `.{name}(...)`"),
            false => crate::json::hint(name),
        };
        self.err(line, format!("a Json has no field `.{name}`{how}"));
        Some(None)
    }

    /// What is asked of a `Json`: what it is given, and what it gives. None
    /// when any value has it.
    fn json_call(
        &mut self,
        at: usize,
        method: &str,
        args: &[Arg],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Option<Ty> {
        if matches!(
            method,
            "exists" | "to_text" | "to_json" | "to_xml" | "or" | "vouch"
        ) {
            return None;
        }
        let mut given = vec![];
        for a in args {
            match a {
                Arg::Expr(x) => given.push(self.expr(x, scopes, locals, line)),
                Arg::Lambda(p, body) => {
                    locals.push((p.clone(), None));
                    self.expr(body, scopes, locals, line);
                    locals.pop();
                }
            }
        }
        let wants: &[Type] = match method {
            "at" | "get" | "without" => &[Type::Text],
            "with" => &[Type::Text, Type::Json],
            m if crate::json::BARE.contains(&m) => &[],
            _ => {
                let hint = match args.is_empty() || matches!(args, [Arg::Lambda(..)]) {
                    true => crate::json::hint(method),
                    false => match crate::check::near(
                        method,
                        crate::json::METHODS.iter().map(|(n, _, _)| *n),
                    ) {
                        near if !near.is_empty() => near,
                        _ => ": `T.from_json(it)` makes it a value of a type".into(),
                    },
                };
                self.err(line, format!("a Json has no `.{method}`{hint}"));
                return Some(None);
            }
        };
        if given.len() != wants.len() || given.len() != args.len() {
            let how = match method {
                "with" => "a path and a value: `.with(\"title\", \"Q3\")`",
                "at" | "without" => "a path: `\"results.1.title\"`",
                "get" => "a key: `.get(\"title\")`",
                _ => "nothing",
            };
            self.err(line, format!("`.{method}` of a Json takes {how}"));
            return Some(None);
        }
        for (got, want) in given.iter().zip(wants) {
            self.fits(got, want, line, &format!("what is given to `.{method}`"));
        }
        if let ("with", [_, Arg::Expr(x)]) = (method, args) {
            self.member(x, &Some(Type::Json), line);
        }
        self.settled.json.insert(at);
        Some(Some(json_gives(method)))
    }

    /// `order.jq(r"map(select(.qty > $least))", least: 3)`: a jq program, read
    /// here as the run will read it, asked of any value that has a form
    /// outside the program.
    #[allow(clippy::too_many_arguments)]
    fn jq_call(
        &mut self,
        at: usize,
        of: &Ty,
        method: &str,
        args: &[&Expr],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        self.settled.json.insert(at);
        let gives = Some(json_gives(method));
        match of {
            Some(t @ Type::Optional(_)) => self.err(
                line,
                format!(
                    "`.{method}(...)` is asked of {}, which may be none: ask it with `?.{method}(...)`, say what stands for none with `??`, or `match` it",
                    article(t)
                ),
            ),
            Some(Type::Text) => self.err(
                line,
                format!("`.{method}(...)` is asked of a value, and this is a text: `Json.from_json(it)` reads the JSON it holds"),
            ),
            Some(t) if !crate::json::takes(t) => self.err(
                line,
                format!("`.{method}(...)` is asked of a value as JSON, and {} has no such form", article(t)),
            ),
            _ => {}
        }
        let (text, named) = match args {
            [text] => (*text, &[][..]),
            [text, Expr::List(named)] => (*text, named.as_slice()),
            _ => {
                self.err(
                    line,
                    format!("`.{method}(...)` takes a jq program, and by its name each value that comes with the run: `.{method}(r\"map(select(.qty > $least))\", least: 3)`"),
                );
                return gives;
            }
        };
        let mut names: Vec<String> = vec![];
        for one in named {
            let (name, value) = match one {
                Expr::Tuple(two) => match two.as_slice() {
                    [Expr::Lit(name), value] => (name.as_str().unwrap_or_default(), value),
                    _ => continue,
                },
                other => {
                    self.expr(other, scopes, locals, line);
                    self.err(line, format!("`.{method}(...)`: each value the jq program is given has a name, `least: 3`, and is read there as `$least`"));
                    return gives;
                }
            };
            let got = self.expr(value, scopes, locals, line);
            if let Some(t) = got.filter(|t| !crate::json::takes(plain(t))) {
                self.err(
                    line,
                    format!(
                        "`.{method}(...)`: `{name}` is {}, which has no form as JSON",
                        article(&t)
                    ),
                );
            }
            if names.iter().any(|n| n == name) {
                self.err(line, format!("`.{method}(...)` is given `{name}` twice"));
            }
            names.push(name.to_string());
        }
        let program = match text {
            Expr::Lit(serde_json::Value::String(t)) => t.clone(),
            Expr::Str(parts) if parts.iter().all(|p| matches!(p, Part::Lit(_))) => parts
                .iter()
                .map(|p| match p {
                    Part::Lit(t) => t.as_str(),
                    Part::Expr(_) => "",
                })
                .collect(),
            Expr::Str(_) => {
                self.err(line, crate::json::raw(method));
                return gives;
            }
            other => {
                // `r"join("-")"`: two texts, and a sign between them.
                if matches!(other, Expr::Binary(a, _, b) if [a, b].iter().all(|x| matches!(***x, Expr::Str(_))))
                {
                    self.err(line, format!("`.{method}(...)`: a raw text ends at its first `\"`: one that holds quotes is written between three, `r\"\"\"...\"\"\"`"));
                    return gives;
                }
                self.expr(other, scopes, locals, line);
                self.err(
                    line,
                    format!("`.{method}(...)`: a jq program is written where it is asked, `r\"...\"`, so that it is read before the run; what comes with the run is given by its name: `.{method}(r\"map(select(.qty > $least))\", least: 3)`"),
                );
                return gives;
            }
        };
        let program = crate::lexer::braces(&program);
        if let Err((place, why)) = crate::jq::read(&program, &names) {
            let place = place.min(program.len());
            let why = format!("`.{method}(...)`: {why}");
            crate::about::note_in(&format!("line {line}: {why}"), &program, place);
            self.err(line, why);
        }
        gives
    }

    /// `m.keys`, `m.len`: a method of a map that takes nothing, read as a
    /// field. None when it is not one (`.exists`, `.to_json`).
    fn map_field(&mut self, e: &Expr, value: &Type, name: &str, line: usize) -> Option<Ty> {
        if crate::maps::BARE.contains(&name) {
            self.settled.maps.insert(e as *const Expr as usize);
            return Some(Some(map_bare(value, name)));
        }
        if name == "exists" || matches!(name, "to_text" | "to_json") {
            return None;
        }
        let lower = name.to_lowercase();
        let how = if crate::maps::has_method(name) {
            format!(": `.{name}` is given something, `.{name}(...)`")
        } else if let Some((_, real)) = crate::maps::ALIASES.iter().find(|(a, _)| *a == lower) {
            format!(": a map has `.{real}`")
        } else {
            format!(": the value under a key is read with `.get(\"{name}\")`")
        };
        self.err(line, format!("a map has no field `.{name}`{how}"));
        Some(None)
    }

    /// A method of a map: what it is given, and what it gives. None when
    /// it is one any value has (`.to_text`, `.or`), for the rest to say.
    #[allow(clippy::too_many_arguments)]
    fn map_call(
        &mut self,
        at: usize,
        value: &Type,
        method: &str,
        args: &[Arg],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Option<Ty> {
        let map = |t: Type| Type::Map(Box::new(t));
        let exprs: Vec<&Expr> = args
            .iter()
            .filter_map(|a| match a {
                Arg::Expr(x) => Some(x),
                Arg::Lambda(..) => None,
            })
            .collect();
        let lambda = match args {
            [Arg::Lambda(p, body)] => Some((p, body)),
            _ => None,
        };
        let given: Vec<Ty> = exprs
            .iter()
            .map(|x| self.expr(x, scopes, locals, line))
            .collect();
        let takes = |n: usize, how: &str, me: &mut Self| -> bool {
            if lambda.is_none() && given.len() == n {
                return true;
            }
            me.err(line, format!("`.{method}` of a map takes {how}"));
            false
        };
        let t = match method {
            m if crate::maps::BARE.contains(&m) => {
                if !takes(0, "nothing", self) {
                    return Some(None);
                }
                self.settled.maps.insert(at);
                map_bare(value, m)
            }
            "get" | "has" | "without" => {
                if !takes(1, "a key: `.get(\"nord\")`", self) {
                    return Some(None);
                }
                self.fits(
                    &given[0],
                    &Type::Text,
                    line,
                    &format!("the key given to `.{method}`"),
                );
                match method {
                    "get" => match value {
                        Type::Optional(_) => value.clone(),
                        v => Type::Optional(Box::new(v.clone())),
                    },
                    "has" => Type::Bool,
                    _ => map(value.clone()),
                }
            }
            "with" => {
                if !takes(2, "a key and its value: `.with(\"nord\", 3)`", self) {
                    return Some(None);
                }
                self.fits(&given[0], &Type::Text, line, "the key given to `.with`");
                if value.is_hole() {
                    map(given[1].clone().unwrap_or_else(Type::hole))
                } else {
                    if let Some(x) = exprs.get(1) {
                        self.usual_in(x, value, line);
                    }
                    self.fits(&given[1], value, line, "the value `.with` puts in the map");
                    map(value.clone())
                }
            }
            "merge" => {
                if !takes(1, "another map: `.merge(other)`", self) {
                    return Some(None);
                }
                match &given[0] {
                    Some(Type::Map(other)) if value.is_hole() => map((**other).clone()),
                    Some(Type::Map(other)) => {
                        if !compatible(other, value) {
                            self.err(line, format!("`.merge` takes a map of the same values, and this one is {}, the other {}", article(&map(value.clone())), article(&map((**other).clone()))));
                        }
                        map(value.clone())
                    }
                    Some(other) if !loose(other) => {
                        self.err(
                            line,
                            format!("`.merge` takes another map, and this is {}", article(other)),
                        );
                        map(value.clone())
                    }
                    _ => map(value.clone()),
                }
            }
            "map_values" | "filter" => {
                let Some((p, body)) = lambda else {
                    let how = if method == "filter" {
                        "a condition, given each key and its value: `.filter((k, v) => v > 0)`"
                    } else {
                        "what each value becomes: `.map_values(v => v * 2)`"
                    };
                    self.err(line, format!("`.{method}` of a map takes {how}"));
                    return Some(None);
                };
                let item = if method == "filter" {
                    Type::Tuple(vec![Type::Text, value.clone()])
                } else {
                    value.clone()
                };
                locals.push((p.clone(), (!value.is_hole()).then_some(item)));
                let made = self.expr(body, scopes, locals, line);
                locals.pop();
                if method == "filter" {
                    self.boolean(&made, line, "the condition of `.filter`");
                    map(value.clone())
                } else {
                    map(made.unwrap_or_else(Type::hole))
                }
            }
            "exists" | "to_text" | "to_json" | "to_xml" | "or" | "vouch" => return None,
            _ => {
                self.err(
                    line,
                    format!(
                        "{} has no `.{method}`{}",
                        article(&map(value.clone())),
                        crate::maps::hint(method)
                    ),
                );
                // What it was given is still read.
                if let Some((p, body)) = lambda {
                    locals.push((p.clone(), None));
                    self.expr(body, scopes, locals, line);
                    locals.pop();
                }
                return Some(None);
            }
        };
        Some(Some(t))
    }

    fn field(&mut self, of: &Ty, name: &str, line: usize) -> Ty {
        note_read(of, name, line);
        let Some(t) = of else { return None };
        if t.is_hole() {
            return None;
        }
        // `pair.0`: a part of a tuple, by its place.
        if let Type::Tuple(parts) = t {
            return match name.parse::<usize>().ok().and_then(|i| parts.get(i)) {
                Some(part) if part.is_hole() => None,
                Some(part) => Some(part.clone()),
                None if name == "exists" => Some(Type::Bool),
                None => {
                    self.err(
                        line,
                        format!(
                            "{} has no `.{name}`: its parts are read by their place, `.0` to `.{}`, or taken apart with `let (a, b) = ...`",
                            article(t),
                            parts.len() - 1
                        ),
                    );
                    None
                }
            };
        }
        if name.chars().all(|c| c.is_ascii_digit()) {
            self.err(
                line,
                format!(
                    "`.{name}` reads a part of a tuple, and this is {} (`(a, b)` takes a tuple apart; anything else goes by one name, and a record's fields are read from it: `x.name`)",
                    article(t)
                ),
            );
            return None;
        }
        if let Type::Optional(_) = t {
            if name == "exists" {
                return Some(Type::Bool);
            }
            self.err(
                line,
                format!(
                    "`.{name}` is read of {}, which may be none: read it with `?.{name}`, say what stands for none with `??`, or `match` it and name what is there (`none => ..., it => it.{name}`)",
                    article(t)
                ),
            );
            return None;
        }
        if let Type::Param(p) = t {
            if name == "exists" {
                return Some(Type::Bool);
            }
            self.err(
                line,
                format!("`{p}` could be any type: `.{name}` is not read of it"),
            );
            return None;
        }
        if let Some(decl) = self.shapes(t) {
            return match name {
                "exists" => Some(Type::Bool),
                // Which shape it is, by name; and the whole of it, written.
                "is" | "to_json" | "to_text" => Some(Type::Text),
                _ => {
                    let shapes: Vec<&str> = decl.variants.iter().map(|v| v.tag()).collect();
                    self.err(
                        line,
                        format!(
                            "{} is one of several shapes ({}): `match` it to read `{name}`",
                            article(t),
                            shapes.join(", ")
                        ),
                    );
                    None
                }
            };
        }
        if let Type::Named(n) = t {
            if loose(t) {
                let fields = LOOSE
                    .with(|l| l.borrow().get(n).cloned())
                    .unwrap_or_default();
                if let Some((_, ty)) = fields.iter().find(|(f, _)| f == name) {
                    return (!ty.is_hole()).then(|| ty.clone());
                }
                if name != "exists" && crate::members::typed(name, t, 0).is_none() {
                    let known =
                        crate::names::all_as_written(fields.iter().map(|(f, _)| f.as_str()));
                    self.err(
                        line,
                        format!("this record has no field `{name}` (it has: {known})"),
                    );
                    return None;
                }
            }
            if let Some(decl) = self.decl(n).filter(|d| d.choices.is_empty()) {
                let own = decl.fields.iter().find(|(f, _)| f == name);
                // What a test reads of an item says more than a run is given.
                if self.tests && n.ends_with(".item") {
                    if let Some(ty) = crate::keep::told_in_a_test(name, own.map(|(_, t)| t)) {
                        return ty;
                    }
                }
                if let Some((_, ty)) = own {
                    return Some(ty.clone());
                }
                if name != "exists" && crate::members::typed(name, t, 0).is_none() {
                    let known =
                        crate::names::all_as_written(decl.fields.iter().map(|(f, _)| f.as_str()));
                    let its = decl.line == 0 && n == crate::ast::RECEIVED;
                    let past = [
                        "history", "hops", "path", "route", "lineage", "causes", "cause",
                    ]
                    .contains(&name)
                        || name.starts_with("correlation")
                        || name.starts_with("causation");
                    // The attributes of a CloudEvent, as others call them.
                    let plain = name.replace('_', "").to_lowercase();
                    let how = match (its, plain.as_str()) {
                        (true, _) if past => {
                            ": `.trail` is every signal and item that led to it".to_string()
                        }
                        (true, "datacontenttype" | "contenttype" | "dataschema") => {
                            let own = match plain.as_str() {
                                "dataschema" => "dataschema",
                                _ => "datacontenttype",
                            };
                            format!(": what else an event says of itself is in `.attributes.get(\"{own}\")`, a `Text?`")
                        }
                        (true, "data" | "payload" | "body" | "raw") => ": this is what came with it, and the name in the brackets is the value itself; one declared as a `Text` is given it as it came".to_string(),
                        _ => String::new(),
                    };
                    self.err(
                        line,
                        format!("{n} has no field `{name}` (it has: {known}){how}"),
                    );
                    return None;
                }
            }
        }
        match (name, plain(t)) {
            ("exists", _) => Some(Type::Bool),
            (
                "len",
                Type::List(_)
                | Type::Text
                | Type::Url
                | Type::Audio
                | Type::Image
                | Type::Video
                | Type::Document
                | Type::Model3D
                | Type::File,
            ) => Some(Type::Int),
            (
                "words",
                Type::Text
                | Type::Url
                | Type::Audio
                | Type::Image
                | Type::Video
                | Type::Document
                | Type::Model3D
                | Type::File,
            ) => Some(Type::Int),
            ("numbers", Type::Text) => Some(Type::List(Box::new(Type::Text))),
            (
                "lower" | "upper" | "trim",
                Type::Text
                | Type::Url
                | Type::Audio
                | Type::Image
                | Type::Video
                | Type::Document
                | Type::Model3D
                | Type::File,
            ) => Some(Type::Text),
            (
                "lines",
                Type::Text
                | Type::Url
                | Type::Audio
                | Type::Image
                | Type::Video
                | Type::Document
                | Type::Model3D
                | Type::File,
            ) => Some(Type::List(Box::new(Type::Text))),
            ("paragraphs" | "sentences" | "headings", Type::Text) => {
                Some(Type::List(Box::new(Type::Text)))
            }
            // The number a text spells, or none.
            ("int", Type::Text) => Some(Type::Optional(Box::new(Type::Int))),
            ("int", Type::Int) => Some(Type::Int),
            // Numbers by size and texts by the alphabet; anything else
            // has no order of its own, and says by what with `.sort_by`.
            ("sort", Type::List(inner))
                if !matches!(
                    plain(inner),
                    Type::Int | Type::Number | Type::Text | Type::Url | Type::Money
                ) && choices_of(inner).is_none()
                    && !inner.is_hole() =>
            {
                self.err(
                    line,
                    format!(
                        "`.sort` puts numbers or texts in order, and this is a list of {}: say by what with `.sort_by(x => ...)`",
                        crate::expr::type_name(inner)
                    ),
                );
                None
            }
            ("reverse" | "unique" | "sort", Type::List(_)) => Some(t.clone()),
            // Of an empty list there is no first and no last.
            ("first" | "last", Type::List(inner)) => Some(match **inner {
                Type::Optional(_) => (**inner).clone(),
                _ => Type::Optional(inner.clone()),
            }),
            ("sum", Type::List(inner)) if numeric(inner) => Some(plain(inner).clone()),
            // Of no amounts there is no sum: it would be in no currency.
            ("sum", Type::List(inner)) if **inner == Type::Money => {
                Some(Type::Optional(Box::new(Type::Money)))
            }
            ("host", Type::Url | Type::Text) => Some(Type::Text),
            // `.is_empty`, `.to_cents`, `.abs`: the language's own members,
            // with no value given, read like fields.
            (_, recv) if crate::members::typed(name, recv, 0).is_some() => {
                match crate::members::typed(name, recv, 0) {
                    Some(Ok((_, gives))) => Some(gives),
                    Some(Err(m)) => {
                        self.err(line, m);
                        None
                    }
                    None => None,
                }
            }
            (_, Type::Named(_)) => None,
            // What an agent is called, and what it is good for.
            ("name", Type::Agent) => Some(Type::Text),
            ("can", Type::Agent) => Some(Type::List(Box::new(Type::Text))),
            // A test tells one agent from another by its name.
            ("agent", Type::Agent) if self.tests => Some(Type::Text),
            _ => {
                self.err(
                    line,
                    format!(
                        "{} has no `.{name}`{}",
                        article(t),
                        crate::members::hint(Some(t), name)
                    ),
                );
                None
            }
        }
    }

    fn expr(
        &mut self,
        e: &Expr,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let before = self.errs.len();
        let own = self.typed(e, scopes, locals, line);
        self.expect_of(e, &own, scopes, locals);
        let mut t = own.map(|t| bare(&t));
        for said in self.errs.iter().skip(before) {
            crate::about::note(said, e);
        }
        if self.tests {
            while let Some(Type::Optional(inner)) = &t {
                if inner.is_hole() {
                    break;
                }
                t = Some((**inner).clone());
            }
        }
        // Said last, so that it speaks of this expression and not of one
        // inside it.
        self.few = self.few_ways.get(&(e as *const Expr as usize)).cloned();
        self.lit = self.texts_of(e, scopes, locals, &[]);
        if self.lit.is_some()
            && !matches!(e, Expr::Str(_) | Expr::Lit(_))
            && scopes.iter().any(|sc| sc.contains_key("none"))
        {
            self.lit = None;
        }
        t
    }

    fn typed(
        &mut self,
        e: &Expr,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        // `leads.at(1).note`, `pick(x)`, after `... != none` was asked of
        // it: what it is has been worked out, and said, where it was asked.
        let again = std::mem::take(&mut self.again);
        if matches!(e, Expr::Call(..) | Expr::Rule(..) | Expr::Agent(_)) && !again {
            if let Some((names, key)) = self.path(e) {
                if let Some(t) = Self::settled(scopes, locals, &names, &key) {
                    // What a method in it is a method of (an `fn`, a map, a
                    // `Json`, `Number`s) is still to be said of this place:
                    // read as written, for that alone.
                    let said = self.errs.len();
                    self.again = true;
                    self.expr(e, scopes, locals, line);
                    self.errs.truncate(said);
                    return t;
                }
            }
        }
        match e {
            Expr::Lit(v) => match v {
                serde_json::Value::Bool(_) => Some(Type::Bool),
                serde_json::Value::Number(n) if n.is_f64() => Some(Type::Number),
                serde_json::Value::Number(_) => Some(Type::Int),
                serde_json::Value::String(_) => Some(Type::Text),
                serde_json::Value::Null => Some(Type::nothing()),
                // `18.50 EUR`: the one record written without its type.
                serde_json::Value::Object(_) => Some(Type::Money),
                _ => None,
            },
            Expr::Str(parts) => {
                for p in parts {
                    if let Part::Expr(x) = p {
                        let of = self.expr(x, scopes, locals, line);
                        self.unsaid(&of, line, "a text");
                    }
                }
                Some(Type::Text)
            }
            Expr::Var(n) => {
                let bound = locals.iter().any(|(l, _)| l == n)
                    || scopes.iter().any(|sc| sc.contains_key(n));
                match self.f.variant(n) {
                    _ if !bound && n == "none" => Some(Type::nothing()),
                    Some((decl, _)) if !bound && !decl.params.is_empty() => Some(applied(
                        &decl.name,
                        decl.params.iter().map(|_| Type::hole()).collect(),
                    )),
                    Some((decl, _)) if !bound => Some(Type::Named(decl.name.clone())),
                    _ => Self::lookup(scopes, locals, n),
                }
            }
            Expr::If(cond, then, els) => {
                let c = self.expr(cond, scopes, locals, line);
                self.boolean(&c, line, "the condition of the `if`");
                // `if note != none { ... }`: in there, `note` is there.
                let before = locals.len();
                let there = self.known(cond, true, scopes, locals);
                locals.extend(there);
                let a = self.block(then, scopes, locals, line);
                locals.truncate(before);
                let there = self.known(cond, false, scopes, locals);
                locals.extend(there);
                let b = self.block(els, scopes, locals, line);
                locals.truncate(before);
                self.note_ways(e, &[a.clone(), b.clone()], scopes, locals);
                let t = self.one_type(vec![a, b], line, "the two branches of the `if`");
                self.mark_mixed(e);
                t
            }
            Expr::Match(of, arms, ruled) => {
                self.arms_give = vec![];
                let t = self.matched(of, arms, *ruled, scopes, locals, line);
                let gives = std::mem::take(&mut self.arms_give);
                self.note_ways(e, &gives, scopes, locals);
                self.mark_mixed(e);
                t
            }
            Expr::Agent(AgentRef {
                name, args, names, ..
            }) if site(name).is_some() => {
                let (called, n) = site(name).unwrap_or((name, 0));
                self.site = e as *const Expr as usize;
                self.site_call(called, n, args, names, scopes, locals, line)
            }
            Expr::Agent(AgentRef {
                name, args, names, ..
            }) if self.f.func(name).is_some() || self.f.variant(name).is_some() => {
                self.called(name, args, names, scopes, locals, line)
            }
            Expr::Rule(name, args)
                if self.f.func(name).is_some() || self.f.variant(name).is_some() =>
            {
                self.called(name, args, &[], scopes, locals, line)
            }
            Expr::Field(o, name) => {
                // `lead.note`, after `lead.note != none` was asked.
                if let Some((names, key)) = self.path(e).filter(|_| !again) {
                    if let Some(t) = Self::settled(scopes, locals, &names, &key) {
                        let said = self.errs.len();
                        self.again = true;
                        self.expr(e, scopes, locals, line);
                        self.errs.truncate(said);
                        return t;
                    }
                }
                let of = self.expr(o, scopes, locals, line);
                if of
                    .as_ref()
                    .is_some_and(|t| self.asked_of_secret(t, name, line))
                {
                    return None;
                }
                if let Some(Type::Map(value)) = &of {
                    if let Some(t) = self.map_field(e, value, name, line) {
                        return t;
                    }
                }
                if let Some(t) = self.of_durations(e, &of, name, 0) {
                    return Some(t);
                }
                if of == Some(Type::Json) {
                    if let Some(t) = self.json_field(e, name, line) {
                        return t;
                    }
                }
                // `pairs.to_map`, written without brackets.
                if name == "to_map" && matches!(of, Some(Type::List(_))) {
                    return self.pairs_to_map(&of, line);
                }
                self.mean(e, &of, name);
                self.field(&of, name, line)
            }
            Expr::Not(x) => {
                let t = self.expr(x, scopes, locals, line);
                self.boolean(&t, line, "what follows `!`");
                Some(Type::Bool)
            }
            Expr::Neg(x) => {
                let t = self.expr(x, scopes, locals, line);
                if matches!(t, Some(Type::Money | Type::Number | Type::Duration)) {
                    return t;
                }
                self.fits(&t, &Type::Int, line, "what follows `-`");
                Some(Type::Int)
            }
            Expr::Tuple(items) => {
                let parts: Vec<Type> = items
                    .iter()
                    .map(|i| {
                        self.expr(i, scopes, locals, line)
                            .unwrap_or_else(Type::hole)
                    })
                    .collect();
                Some(Type::Tuple(parts))
            }
            Expr::List(items) => {
                let types: Vec<Ty> = items
                    .iter()
                    .map(|i| self.expr(i, scopes, locals, line))
                    .collect();
                // Two kinds of choice in one list: never one list of either.
                let kinds: Vec<&Type> = types.iter().flatten().collect();
                if let Some(first) = kinds.first() {
                    if let Some(other) = kinds.iter().find(|t| two_kinds_deep(t, first)) {
                        self.mixed.insert(
                            e as *const Expr as usize,
                            format!("the list holds {} and {}", article(first), article(other)),
                        );
                    }
                }
                // A list holds one kind of value: `[1, "a"]` is refused.
                {
                    let known: Vec<&Type> = types
                        .iter()
                        .flatten()
                        .filter(|t| !t.is_nothing() && !t.is_hole())
                        .collect();
                    if let Some(first) = known.first() {
                        let texty = |t: &Type| {
                            matches!(
                                plain(t),
                                Type::Text
                                    | Type::Url
                                    | Type::Audio
                                    | Type::Image
                                    | Type::Video
                                    | Type::Document
                                    | Type::Model3D
                                    | Type::File
                            )
                        };
                        let json = known.iter().any(|t| **t == Type::Json);
                        if let Some(other) = known.iter().filter(|_| !json).find(|t| {
                            !compatible(t, first)
                                && !compatible(first, t)
                                && !(texty(t) && texty(first))
                        }) {
                            let at = e as *const Expr as usize;
                            if self.free.contains(&at) {
                                return Some(Type::List(Box::new(Type::Json)));
                            }
                            self.err(
                                line,
                                format!(
                                    "a list holds one kind of value, and this one holds {} and {}",
                                    article(first),
                                    article(other)
                                ),
                            );
                            if let Some(said) = self.errs.last() {
                                self.kinds.insert(at, said.clone());
                            }
                            return None;
                        }
                    }
                }
                // A list of one known kind; anything else is left to the run.
                let widest = types
                    .iter()
                    .flatten()
                    .find(|t| wide(t) && types.iter().flatten().all(|x| compatible(x, t)));
                match widest.or(types.first().and_then(Option::as_ref)).cloned() {
                    Some(first)
                        if types
                            .iter()
                            .all(|t| t.as_ref().is_some_and(|x| compatible(x, &first))) =>
                    {
                        let same = types.iter().all(|t| t.as_ref() == Some(&first));
                        // `[k, "billing"]`: one of the few, and members of
                        // it written out.
                        let chosen = types
                            .iter()
                            .flatten()
                            .find(|t| choices_of(t).is_some())
                            .cloned();
                        let all_members = chosen.as_ref().is_some_and(|c| {
                            let choices = choices_of(c).unwrap_or_default();
                            items.iter().zip(&types).all(|(item, t)| {
                                t.as_ref() == Some(c)
                                    || spelled(item).is_some_and(|s| choices.contains(&s))
                            })
                        });
                        Some(Type::List(Box::new(if same {
                            first
                        } else if all_members {
                            chosen.unwrap_or(first)
                        } else {
                            plain(&first).clone()
                        })))
                    }
                    _ => None,
                }
            }
            Expr::Check(tool, args) => {
                let declared = self.f.contract(tool);
                for (name, a) in args {
                    let got = self.expr(a, scopes, locals, line);
                    if let Some((_, want)) =
                        declared.and_then(|t| t.inputs.iter().find(|(n, _)| n == name))
                    {
                        self.usual_in(a, want, line);
                        self.fits(
                            &got,
                            want,
                            line,
                            &format!("`{name}`, given to `check {tool}`,"),
                        );
                    }
                }
                None
            }
            Expr::Agent(r) => self.agent_made(&r.name, &r.args, &r.names, scopes, locals, line),
            Expr::Rule(name, args)
                if self.f.rule(name).is_none() && self.f.agent(name).is_some() =>
            {
                self.agent_made(name, args, &[], scopes, locals, line)
            }
            Expr::Rule(name, args)
                if matches!(name.as_str(), "from_csv" | "from_json" | "from_xml")
                    && matches!(args.first(), Some(Expr::Lit(serde_json::Value::String(_)))) =>
            {
                let Some(Expr::Lit(serde_json::Value::String(t))) = args.first() else {
                    unreachable!()
                };
                if let Some(text) = args.get(1) {
                    let got = self.expr(text, scopes, locals, line);
                    // A `Json` is read already.
                    if name != "from_json" || got != Some(Type::Json) {
                        self.fits(&got, &Type::Text, line, &format!("what `{t}.{name}` reads"));
                    }
                }
                if t == "Json" && name != "from_csv" && self.f.type_decl(t).is_none() {
                    return Some(Type::Json);
                }
                let (t, a_list) = match crate::expr::listed(t) {
                    Some(of) => (of, true),
                    None => (t.as_str(), false),
                };
                let ok = match self.f.type_decl(t) {
                    Some(d)
                        if d.params.is_empty() && d.variants.is_empty() && d.choices.is_empty() =>
                    {
                        if name == "from_csv" {
                            for (f, ty) in &d.fields {
                                if crate::expr::from_cell(&Type::Text, "", ty, self.f).is_none() {
                                    self.err(
                                        line,
                                        format!("`{t}.{f}` is {}: a CSV column gives a text, a whole number, a yes or no, or none", article(ty)),
                                    );
                                }
                            }
                        }
                        true
                    }
                    Some(_) => {
                        self.err(
                            line,
                            format!("`{t}.{name}` makes records: `{t}` is not a record type"),
                        );
                        false
                    }
                    None => {
                        let read = match t {
                            "Int" => Some("to_int"),
                            "Number" => Some("to_number"),
                            _ => None,
                        };
                        let known = matches!(t, "Text" | "Bool" | "Url" | "Duration");
                        self.err(line, match (read, known) {
                            (Some(m), _) => format!("`{t}.{name}` reads a record, a list or a `Json` out of a text; one value is read by a method of the text: `text.{m}`"),
                            (_, true) => format!("`{t}.{name}` reads a record, a list or a `Json` out of a text: `Json.from_json(text)` reads any JSON, and what is in it is taken as what it is by a `let` with its type (`let x: {t} = json.at(\"x\")`)"),
                            _ => format!("type `{t}` is not declared"),
                        });
                        false
                    }
                };
                if a_list && name == "from_csv" {
                    self.err(line, format!("a CSV text is a list of records already: `{t}.from_csv(text)` gives a `List<{t}>`"));
                    return None;
                }
                let one = Type::Named(t.to_string());
                match (ok, name.as_str()) {
                    (false, _) => None,
                    (true, "from_json" | "from_xml") if a_list => Some(Type::List(Box::new(one))),
                    (true, "from_csv") => Some(Type::List(Box::new(one))),
                    (true, _) => Some(one),
                }
            }
            // What the name was a round or an item before: none the first time.
            Expr::Rule(name, args) if name == crate::expr::PREVIOUS => match args.as_slice() {
                [Expr::Var(n)] => {
                    let key = crate::expr::previous_key(n);
                    let at = scopes.iter().rposition(|sc| sc.contains_key(&key))?;
                    let ty = scopes[at][&key].clone();
                    if ty.is_none() {
                        self.unknown.push((at, n.clone()));
                    }
                    ty
                }
                _ => None,
            },
            // What the agent of a task did: known once the task has ended.
            Expr::Rule(name, args) if name == crate::expr::WORK => {
                match args.as_slice() {
                    [Expr::Var(n)] => {
                        let key = crate::expr::work_key(n);
                        if let Some(ty) = scopes.iter().rev().find_map(|sc| sc.get(&key)) {
                            return ty.clone();
                        }
                        let why = crate::work::refused(self.f, &self.wf, n);
                        self.err(line, why);
                        // Said once: nothing is known of what it would be.
                        return None;
                    }
                    _ => self.err(
                        line,
                        "`work` takes the name of one task, of what a `call` gives, or of an answer: `work(triage)`".into(),
                    ),
                }
                Some(crate::work::ty())
            }
            Expr::Rule(name, args) if crate::expr::is_built_in(name) => {
                let f = crate::math::function(name).expect("just asked");
                for (i, a) in args.iter().enumerate() {
                    let got = self.expr(a, scopes, locals, line);
                    if let Some((p, kind)) = f.params.get(i) {
                        // `json(value)` takes any value at all.
                        if matches!(kind, crate::math::Kind::Any) {
                            continue;
                        }
                        self.fits(
                            &got,
                            &kind.ty(),
                            line,
                            &format!("`{p}`, given to `{name}`,"),
                        );
                    }
                }
                Some(f.gives.ty())
            }
            Expr::Rule(name, args) => {
                let rule = self.f.rule(name);
                for (i, a) in args.iter().enumerate() {
                    let got = self.expr(a, scopes, locals, line);
                    if let Some(p) = rule.and_then(|r| r.params.get(i)) {
                        self.usual_in(a, &p.ty, line);
                        self.fits(
                            &got,
                            &p.ty,
                            line,
                            &format!("`{}`, given to the rule `{name}`,", p.name),
                        );
                    }
                }
                // One of no name the program knows is said so elsewhere.
                rule.map(|_| Type::Bool)
            }
            Expr::Struct(..) => self.typed_record(e, scopes, locals, line),
            Expr::Binary(..) => self.typed_two(e, scopes, locals, line),
            Expr::Call(..) => self.typed_method(e, scopes, locals, line),
        }
    }

    /// A method of a value, `typed` for it.
    #[inline(never)]
    fn typed_method(
        &mut self,
        e: &Expr,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let Expr::Call(o, method, args) = e else {
            return None;
        };
        match method.as_str() {
            crate::span::WRITTEN => return Some(Type::Duration),
            crate::span::MS => {
                self.span_of(o, scopes, line, "it is");
                return Some(Type::Int);
            }
            _ => {}
        }
        // `Map { "a": 1 }`, read as `[("a", 1)].to_map`: said of
        // as the map it is written as.
        if let (Expr::List(pairs), "to_map", []) = (&**o, method.as_str(), args.as_slice()) {
            if pairs
                .iter()
                .all(|p| matches!(p, Expr::Tuple(x) if x.len() == 2))
            {
                let at = &**o as *const Expr as usize;
                return self.map_literal(at, pairs, scopes, locals, line);
            }
        }
        // One of a few texts has a text's methods; `.or` gives back
        // one of the few when what stands in for it is one.
        let whole = self.expr(o, scopes, locals, line);
        if whole
            .as_ref()
            .is_some_and(|t| self.asked_of_secret(t, method, line))
        {
            return None;
        }
        if crate::json::JQ.contains(&method.as_str()) {
            let at = e as *const Expr as usize;
            let given = args.iter().map(|a| match a {
                Arg::Expr(x) | Arg::Lambda(_, x) => x,
            });
            let given: Vec<&Expr> = given.collect();
            return self.jq_call(at, &whole, method, &given, scopes, locals, line);
        }
        if whole == Some(Type::Json) {
            let at = e as *const Expr as usize;
            if let Some(t) = self.json_call(at, method, args, scopes, locals, line) {
                return t;
            }
        }
        if let Some(gives) = self.of_durations(e, &whole, method, args.len()) {
            for a in args {
                if let Arg::Expr(x) = a {
                    let got = self.expr(x, scopes, locals, line);
                    let want = match method.as_str() {
                        "contains" => Type::Duration,
                        _ => Type::List(Box::new(Type::Duration)),
                    };
                    self.fits(&got, &want, line, &format!("what is given to `.{method}`"));
                }
            }
            return Some(gives);
        }
        if let Some(Type::Map(value)) = &whole {
            let at = e as *const Expr as usize;
            if let Some(t) = self.map_call(at, value, method, args, scopes, locals, line) {
                return t;
            }
        }
        if let Some(Type::Optional(inner)) = &whole {
            if let ("or", [Arg::Expr(x)]) = (method.as_str(), args.as_slice()) {
                let other = self.expr(x, scopes, locals, line);
                self.member(x, &Some((**inner).clone()), line);
                self.fits(&other, inner, line, "what `.or` gives instead");
                return Some((**inner).clone());
            }
            self.err(
                line,
                format!(
                    "`.{method}(...)` is asked of {}, which may be none: ask it with `?.{method}(...)`, say what stands for none with `??`, or `match` it",
                    article(&Type::Optional(inner.clone()))
                ),
            );
            for a in args {
                match a {
                    Arg::Expr(x) => {
                        self.expr(x, scopes, locals, line);
                    }
                    Arg::Lambda(p, body) => {
                        locals.push((p.clone(), None));
                        self.expr(body, scopes, locals, line);
                        locals.pop();
                    }
                }
            }
            return None;
        }
        if let (Some(t), "or", [Arg::Expr(x)]) = (&whole, method.as_str(), args.as_slice()) {
            if choices_of(t).is_some() {
                let other = self.expr(x, scopes, locals, line);
                self.fits(&other, t, line, "what `.or` gives instead");
                return whole;
            }
        }
        let of = whole.map(|t| {
            if choices_of(&t).is_some() {
                Type::Text
            } else {
                t
            }
        });
        match (method.as_str(), args.as_slice()) {
            // A list made a map: its pairs, or each item under the
            // key it gives.
            ("to_map", []) => return self.pairs_to_map(&of, line),
            ("to_map", [Arg::Lambda(p, body)]) => {
                let item = match &of {
                    Some(Type::List(inner)) => Some((**inner).clone()),
                    Some(other) => {
                        self.err(
                            line,
                            format!(
                                "`.to_map` goes through a list, and this is {}",
                                article(other)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                locals.push((p.clone(), item.clone()));
                let k = self.expr(body, scopes, locals, line);
                locals.pop();
                self.fits(&k, &Type::Text, line, "the key `.to_map` gives an item");
                return item.map(|t| Type::Map(Box::new(t)));
            }
            ("all" | "any", [Arg::Lambda(p, body)]) => {
                let item = match &of {
                    Some(Type::List(inner)) => Some((**inner).clone()),
                    Some(other) => {
                        self.err(
                            line,
                            format!(
                                "`.{method}` goes through a list, and this is {}",
                                article(other)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                locals.push((p.clone(), item));
                let cond = self.expr(body, scopes, locals, line);
                locals.pop();
                self.boolean(&cond, line, &format!("the condition of `.{method}`"));
            }
            ("contains" | "starts_with" | "ends_with", [Arg::Expr(x)]) => {
                let needle = self.expr(x, scopes, locals, line);
                match (&of, method.as_str()) {
                    (
                        Some(
                            Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File,
                        ),
                        _,
                    ) => self.fits(
                        &needle,
                        &Type::Text,
                        line,
                        &format!("what `.{method}` looks for"),
                    ),
                    (Some(Type::List(inner)), "contains") => {
                        let inner = (**inner).clone();
                        self.fits(&needle, &inner, line, "what `.contains` looks for");
                    }
                    (Some(other), _) => self.err(
                        line,
                        format!(
                            "{} has no `.{method}(...)`{}",
                            article(other),
                            crate::members::hint(Some(other), method)
                        ),
                    ),
                    (None, _) => {}
                }
            }
            ("map" | "filter", [Arg::Lambda(p, body)]) => {
                let item = match &of {
                    Some(Type::List(inner)) => Some((**inner).clone()),
                    Some(other) => {
                        self.err(
                            line,
                            format!(
                                "`.{method}` goes through a list, and this is {}",
                                article(other)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                locals.push((p.clone(), item.clone()));
                let made = self.expr(body, scopes, locals, line);
                locals.pop();
                return if method == "map" {
                    made.map(|t| Type::List(Box::new(t)))
                } else {
                    self.boolean(&made, line, "the condition of `.filter`");
                    item.map(|t| Type::List(Box::new(t)))
                };
            }
            (
                "find" | "position" | "sum_by" | "max_by" | "min_by" | "sort_by",
                [Arg::Lambda(p, body)],
            ) => {
                let item = match &of {
                    Some(Type::List(inner)) => Some((**inner).clone()),
                    Some(other) => {
                        self.err(
                            line,
                            format!(
                                "`.{method}` goes through a list, and this is {}",
                                article(other)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                locals.push((p.clone(), item.clone()));
                let made = self.expr(body, scopes, locals, line);
                locals.pop();
                let what = format!("what `.{method}` is given for each item");
                return match method.as_str() {
                    "find" | "position" => {
                        self.boolean(&made, line, &format!("the condition of `.{method}`"));
                        if method == "find" {
                            item.map(|t| Type::Optional(Box::new(t)))
                        } else {
                            Some(Type::Optional(Box::new(Type::Int)))
                        }
                    }
                    "sum_by" if made == Some(Type::Money) => {
                        Some(Type::Optional(Box::new(Type::Money)))
                    }
                    "sum_by" if made == Some(Type::Number) => made,
                    "sum_by" => {
                        self.fits(&made, &Type::Int, line, &what);
                        Some(Type::Int)
                    }
                    _ => {
                        if let Some(k) = made.as_ref().map(plain) {
                            if !matches!(k, Type::Int | Type::Number | Type::Text | Type::Money) {
                                self.err(
                                    line,
                                    format!(
                                        "{what} is {}: it compares numbers or texts",
                                        article(k)
                                    ),
                                );
                            }
                        }
                        if method == "sort_by" {
                            item.map(|t| Type::List(Box::new(t)))
                        } else {
                            item.map(|t| Type::Optional(Box::new(t)))
                        }
                    }
                };
            }
            (
                "flat_map" | "filter_map" | "group_by" | "take_while" | "skip_while" | "unique_by"
                | "partition",
                [Arg::Lambda(p, body)],
            ) => {
                let item = match &of {
                    Some(Type::List(inner)) => Some((**inner).clone()),
                    Some(other) => {
                        self.err(
                            line,
                            format!(
                                "`.{method}` goes through a list, and this is {}",
                                article(other)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                locals.push((p.clone(), item.clone()));
                let made = self.expr(body, scopes, locals, line);
                locals.pop();
                let list = |t: Type| Type::List(Box::new(t));
                return match method.as_str() {
                    "flat_map" => match made {
                        Some(Type::List(inner)) => Some(list(*inner)),
                        Some(other) => {
                            self.err(
                                line,
                                format!(
                                    "`.flat_map` makes a list of each item, and this makes {}",
                                    article(&other)
                                ),
                            );
                            None
                        }
                        None => None,
                    },
                    "filter_map" => match made {
                        Some(Type::Optional(inner)) => Some(list(*inner)),
                        Some(other) => Some(list(other)),
                        None => None,
                    },
                    "group_by" => match (made, item) {
                        (Some(k), Some(t)) => Some(list(Type::Tuple(vec![k, list(t)]))),
                        _ => None,
                    },
                    "partition" => {
                        self.boolean(&made, line, "the condition of `.partition`");
                        item.map(|t| Type::Tuple(vec![list(t.clone()), list(t)]))
                    }
                    "unique_by" => item.map(list),
                    _ => {
                        self.boolean(&made, line, &format!("the condition of `.{method}`"));
                        item.map(list)
                    }
                };
            }
            ("zip", [Arg::Expr(x)]) => {
                let other = self.expr(x, scopes, locals, line);
                return match (&of, &other) {
                    (Some(Type::List(a)), Some(Type::List(b))) => {
                        Some(Type::List(Box::new(Type::Tuple(vec![
                            (**a).clone(),
                            (**b).clone(),
                        ]))))
                    }
                    (Some(Type::List(_)), Some(o)) | (Some(o), _) => {
                        self.err(
                            line,
                            format!(
                                "`.zip` puts two lists side by side, and this is {}",
                                article(o)
                            ),
                        );
                        None
                    }
                    _ => None,
                };
            }
            ("count", [Arg::Lambda(p, body)]) => {
                let item = match &of {
                    Some(Type::List(inner)) => Some((**inner).clone()),
                    Some(other) => {
                        self.err(
                            line,
                            format!(
                                "`.count` goes through a list, and this is {}",
                                article(other)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                locals.push((p.clone(), item));
                let cond = self.expr(body, scopes, locals, line);
                locals.pop();
                self.boolean(&cond, line, "the condition of `.count`");
                return Some(Type::Int);
            }
            ("or", [Arg::Expr(x)]) => {
                let other = self.expr(x, scopes, locals, line);
                if let Some(t) = &of {
                    self.fits(&other, t, line, "what `.or` gives instead");
                }
                return of.or(other);
            }
            ("split", [Arg::Expr(x)]) => {
                let sep = self.expr(x, scopes, locals, line);
                self.fits(&sep, &Type::Text, line, "what `.split` cuts at");
                if let Some(other) = of.as_ref().filter(|t| {
                    !matches!(
                        t,
                        Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File
                    )
                }) {
                    self.err(
                        line,
                        format!("`.split` cuts a text, and this is {}", article(other)),
                    );
                }
                return Some(Type::List(Box::new(Type::Text)));
            }
            ("replace", [Arg::Expr(x), Arg::Expr(y)]) => {
                for (e, what) in [
                    (x, "what `.replace` looks for"),
                    (y, "what `.replace` puts"),
                ] {
                    let got = self.expr(e, scopes, locals, line);
                    self.fits(&got, &Type::Text, line, what);
                }
                if let Some(other) = of.as_ref().filter(|t| {
                    !matches!(
                        t,
                        Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File
                    )
                }) {
                    self.err(
                        line,
                        format!("`.replace` works on a text, and this is {}", article(other)),
                    );
                }
                return Some(Type::Text);
            }
            ("pieces", [Arg::Expr(x), again @ ..]) if again.len() < 2 => {
                let n = self.expr(x, scopes, locals, line);
                if let [Arg::Expr(again)] = again {
                    let again = self.expr(again, scopes, locals, line);
                    self.fits(
                        &again,
                        &Type::Int,
                        line,
                        "the number of words `.pieces` says again",
                    );
                }
                self.fits(
                    &n,
                    &Type::Int,
                    line,
                    "the number of words given to `.pieces`",
                );
                self.fits(&of, &Type::Text, line, "what `.pieces` is asked of");
                return Some(Type::List(Box::new(Type::Text)));
            }
            ("section", [Arg::Expr(x)]) => {
                let title = self.expr(x, scopes, locals, line);
                self.fits(&title, &Type::Text, line, "the heading given to `.section`");
                self.fits(&of, &Type::Text, line, "what `.section` is asked of");
                return Some(Type::Text);
            }
            ("first_words", [Arg::Expr(x)]) => {
                let n = self.expr(x, scopes, locals, line);
                self.fits(&n, &Type::Int, line, "the number given to `.first_words`");
                self.fits(&of, &Type::Text, line, "what `.first_words` is asked of");
                return Some(Type::Text);
            }
            ("take" | "skip", [Arg::Expr(x)]) => {
                let n = self.expr(x, scopes, locals, line);
                self.fits(
                    &n,
                    &Type::Int,
                    line,
                    &format!("the number given to `.{method}`"),
                );
                if let Some(other) = of.as_ref().filter(|t| !matches!(t, Type::List(_))) {
                    self.err(
                        line,
                        format!(
                            "`.{method}` works on a list, and this is {}",
                            article(other)
                        ),
                    );
                }
                return of;
            }
            ("join", [Arg::Expr(x)]) => {
                let sep = self.expr(x, scopes, locals, line);
                self.fits(
                    &sep,
                    &Type::Text,
                    line,
                    "what `.join` puts between the items",
                );
                if let Some(other) = of.as_ref().filter(|t| !matches!(t, Type::List(_))) {
                    self.err(
                        line,
                        format!(
                            "`.join` goes through a list, and this is {}",
                            article(other)
                        ),
                    );
                }
                return Some(Type::Text);
            }
            ("at", [Arg::Expr(x)]) => {
                let n = self.expr(x, scopes, locals, line);
                // `body.at("user")`: a field of what the text holds.
                if matches!((&of, &n), (Some(Type::Text), Some(Type::Text))) {
                    self.err(
                        line,
                        "`.at` takes an item of a list by its number: a field of a JSON text is read with `json_at(text, \"user.name\")`, and the whole of it by its type, `User.from_json(text)`".into(),
                    );
                    return None;
                }
                if matches!(of, Some(Type::List(_))) {
                    self.fits(&n, &Type::Int, line, "the number given to `.at`");
                }
                return match of {
                    Some(Type::List(inner)) => Some(*inner),
                    Some(other) => {
                        self.err(
                            line,
                            format!("`.at` takes from a list, and this is {}", article(&other)),
                        );
                        None
                    }
                    None => None,
                };
            }
            // `s.len()` is `s.len`: the language's methods that
            // take nothing are written with brackets or without.
            _ if args.is_empty()
                && crate::members::FIELDS.contains(&method.as_str())
                && !matches!(&of, Some(Type::Named(n))
                    if self.decl(n).is_some_and(|d| d.fields.iter().any(|(f, _)| f == method))) =>
            {
                return self.field(&of, method, line);
            }
            _ => {
                let given: Vec<Ty> = args
                    .iter()
                    .map(|a| match a {
                        Arg::Expr(x) => self.expr(x, scopes, locals, line),
                        Arg::Lambda(..) => None,
                    })
                    .collect();
                // `.to_cents()`, `.is_digits()`, `.clamp(0, 10)`: the
                // language's own members, as Rust has them.
                if let Some(recv) = &of {
                    if let Some(found) = crate::members::typed(method, plain(recv), args.len()) {
                        return match found {
                            Ok((params, gives)) => {
                                self.mean(e, &of, method);
                                for (i, (g, p)) in given.iter().zip(&params).enumerate() {
                                    if i == 0
                                        && crate::members::a_rate(method)
                                        && *g == Some(Type::Text)
                                    {
                                        continue;
                                    }
                                    self.fits(
                                        g,
                                        p,
                                        line,
                                        &format!("value {} given to `.{method}`", i + 1),
                                    );
                                }
                                Some(gives)
                            }
                            Err(m) => {
                                self.err(line, m);
                                None
                            }
                        };
                    }
                    // A method of a map, or one that goes through a
                    // list, asked of a value that is neither: the run
                    // would refuse it, so it is refused here. One the
                    // program writes was looked for before this.
                    let ours = self.f.methods(method).is_empty()
                        && !self
                            .f
                            .traits
                            .iter()
                            .any(|t| t.methods.iter().any(|m| &m.name == method));
                    if crate::members::known(method) || ours {
                        self.err(
                            line,
                            format!(
                                "{} has no `.{method}(...)`{}",
                                article(recv),
                                crate::members::hint(Some(recv), method)
                            ),
                        );
                    }
                }
                // What it was given is still read.
                for a in args {
                    if let Arg::Lambda(p, body) = a {
                        locals.push((p.clone(), None));
                        self.expr(body, scopes, locals, line);
                        locals.pop();
                    }
                }
                return None;
            }
        }
        Some(Type::Bool)
    }

    /// A record written out, `typed` for it: out of line, so that what is
    /// written inside something else costs the stack no more than it needs.
    #[inline(never)]
    fn typed_record(
        &mut self,
        e: &Expr,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let Expr::Struct(name, items) = e else {
            return None;
        };
        // `Page { items: [lead] }`: which `Page` it is, from what
        // its fields are given.
        let (holder, shown);
        let (decl, name): (Option<&TypeDecl>, &String) = match self.f.type_decl(name) {
            Some(d) if d.held.is.is_some() => {
                self.err(
                    line,
                    format!(
                        "`{name}` is {}, and has no fields to be made with: write the value itself",
                        d.held.is.as_ref().map(article).unwrap_or_default()
                    ),
                );
                return None;
            }
            Some(d) if !d.params.is_empty() => {
                let (mut found, mut clash) = (vec![], vec![]);
                for it in items {
                    let StructItem::Field(fname, x) = it else {
                        continue;
                    };
                    let Some((_, want)) = d.fields.iter().find(|(f, _)| f == fname) else {
                        continue;
                    };
                    let said = self.errs.len();
                    let got = self.expr(x, scopes, locals, line);
                    self.errs.truncate(said);
                    if let Some(g) = got {
                        unify(want, &g, &d.params, &mut found, &mut clash);
                    }
                }
                for (p, one, other) in clash {
                    self.err(
                        line,
                        format!(
                            "{name} takes one type as `{p}`: it is given {} in one field and {} in another",
                            article(&one),
                            article(&other)
                        ),
                    );
                }
                let args: Vec<Type> = d
                    .params
                    .iter()
                    .map(|p| {
                        let t = found.iter().find(|(n, _)| n == p).map(|(_, t)| t.clone());
                        t.unwrap_or_else(Type::hole)
                    })
                    .collect();
                shown = type_name(&applied(&d.name, args));
                holder = self.decl(&shown);
                (holder.as_deref(), &shown)
            }
            other => (other, name),
        };
        if let Some(d) = decl.filter(|d| !d.variants.is_empty()) {
            let shapes: Vec<&str> = d.variants.iter().map(|v| v.tag()).collect();
            self.err(
                line,
                format!(
                    "`{name}` is an enum: a value of it is one of its shapes ({}), written `{}(...)`",
                    shapes.join(", "),
                    shapes.first().copied().unwrap_or("Shape")
                ),
            );
            return Some(Type::Named(name.clone()));
        }
        let mut given: Vec<String> = vec![];
        let mut typed: Vec<(String, Ty)> = vec![];
        let mut open = false;
        for it in items {
            match it {
                StructItem::Spread(x) => match self.expr(x, scopes, locals, line) {
                    Some(Type::Named(n)) if loose(&Type::Named(n.clone())) => {
                        let fields = LOOSE
                            .with(|l| l.borrow().get(&n).cloned())
                            .unwrap_or_default();
                        for (f, t) in fields {
                            typed.retain(|(g, _)| *g != f);
                            given.push(f.clone());
                            typed.push((f, Some(t)));
                        }
                    }
                    Some(Type::Named(n)) => match self.decl(&n) {
                        Some(src) => {
                            for (f, t) in &src.fields {
                                typed.retain(|(g, _)| g != f);
                                typed.push((f.clone(), Some(t.clone())));
                            }
                            // What a spread brings must fit where it
                            // lands, unless a field written out
                            // replaces it.
                            for (fname, got) in &src.fields {
                                let replaced = items
                                    .iter()
                                    .any(|i| matches!(i, StructItem::Field(f, _) if f == fname));
                                let want =
                                    decl.and_then(|d| d.fields.iter().find(|(f, _)| f == fname));
                                if let (false, Some((_, want))) = (replaced, want) {
                                    self.lit = None;
                                    self.fits(
                                        &Some(got.clone()),
                                        want,
                                        line,
                                        &format!("`{fname}` of {name}, brought by `...{n}`,"),
                                    );
                                }
                            }
                            given.extend(src.fields.iter().map(|(f, _)| f.clone()))
                        }
                        None => open = true,
                    },
                    _ => open = true,
                },
                StructItem::Field(fname, x) => {
                    let got = self.expr(x, scopes, locals, line);
                    if name.is_empty() {
                        let put = (got.clone(), self.lit.clone(), self.few.clone());
                        self.put.insert(x as *const Expr as usize, put);
                    }
                    given.push(fname.clone());
                    typed.retain(|(g, _)| g != fname);
                    typed.push((fname.clone(), got.clone()));
                    if let Some(d) = decl {
                        match d.fields.iter().find(|(f, _)| f == fname) {
                            Some((_, want)) => {
                                self.member(x, &Some(want.clone()), line);
                                // A list no one type was found for
                                // (`["zzz", none]`): what is written
                                // out in it is held all the same.
                                if got.is_none() {
                                    let own: Vec<(String, Ty)> = locals.clone();
                                    self.written_in(x, want, scopes, &own, line);
                                }
                                self.fits(&got, want, line, &format!("`{fname}` of {name}"))
                            }
                            None => {
                                let known = crate::names::all_as_written(
                                    d.fields.iter().map(|(f, _)| f.as_str()),
                                );
                                self.err(
                                    line,
                                    format!("{name} has no field `{fname}` (it has: {known})"),
                                );
                            }
                        }
                    }
                }
            }
        }
        // `{ name: "x" }`: a record of no type the program declares,
        // whose fields are known all the same.
        if decl.is_none() && name.is_empty() && !open {
            let fields: Vec<(String, Type)> = typed
                .into_iter()
                .map(|(f, t)| (f, t.unwrap_or_else(Type::hole)))
                .collect();
            let key = format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|(f, t)| format!("{f}: {}", type_name(t)))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            LOOSE.with(|l| l.borrow_mut().insert(key.clone(), fields));
            if self.f.has_defaults() {
                let to = self.made_of.entry(e as *const Expr as usize).or_default();
                to.0 = Some(key.clone());
                for (name, line) in to.1.clone() {
                    self.filled.insert((key.clone(), name, line));
                }
            }
            return Some(Type::Named(key));
        }
        let d = decl?;
        // One whose every value is written out here is held to its type's
        // `require`s before anything runs. (A test may write one to see it
        // refused.)
        if !d.guards.is_empty() && !self.tests && !open {
            let out: Option<serde_json::Map<String, serde_json::Value>> = (items.iter())
                .map(|i| match i {
                    StructItem::Field(n, x) => spelt(x).map(|v| (n.clone(), v)),
                    StructItem::Spread(_) => None,
                })
                .collect();
            let whole = |mut v: serde_json::Map<String, serde_json::Value>| {
                let usual = d.held.usual.iter().filter(|(f, _)| !given.contains(f));
                v.extend(usual.cloned());
                v
            };
            if let Some(why) = out.and_then(|v| crate::expr::never(d, &whole(v), self.f)) {
                self.err(line, format!("this {name} can never be made: {why}"));
            }
        }
        if !open {
            // What may be none may be left out, and what has a default.
            let missing: Vec<&str> = d
                .fields
                .iter()
                .filter(|(f, ty)| !d.may_leave(f, ty))
                .map(|(f, _)| f.as_str())
                .filter(|f| !given.iter().any(|g| g == f))
                .collect();
            if !missing.is_empty() {
                self.err(
                    line,
                    format!("this {name} is missing: {}", missing.join(", ")),
                );
            }
        }
        Some(Type::Named(name.clone()))
    }

    /// Two values and what stands between them, `typed` for them.
    #[inline(never)]
    fn typed_two(
        &mut self,
        e: &Expr,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let Expr::Binary(l, op, r) = e else {
            return None;
        };
        let a = self.expr(l, scopes, locals, line);
        // `note != none && note.len > 2`: the right side is only
        // worked out when the left one let it be, and knows what
        // the left one asked.
        let before = locals.len();
        if matches!(*op, "&&" | "||") {
            let there = self.known(l, *op == "&&", scopes, locals);
            locals.extend(there);
        }
        let b = self.expr(r, scopes, locals, line);
        locals.truncate(before);
        // `none` itself, where the program gave that name to nothing.
        let named = locals.iter().any(|(l, _)| l == "none")
            || scopes.iter().any(|sc| sc.contains_key("none"));
        let none_written = |x: &Expr| none_written(x) && !(named && matches!(x, Expr::Var(_)));
        // `[first, ...others]`: the one put in is a list too.
        if let ("++", Some(t)) = (*op, &b) {
            if !matches!(plain(t), Type::List(_)) && !t.is_hole() {
                let hint = match t {
                    Type::Optional(i) if matches!(plain(i), Type::List(_)) => {
                        ": say what stands for none, `...(xs ?? [])`"
                    }
                    _ => "",
                };
                self.err(
                    line,
                    format!(
                        "`...` puts the items of a list among those written, and this is {}{hint}",
                        article(t)
                    ),
                );
                return a;
            }
        }
        match if *op == "++" { "+" } else { *op } {
            "??" => match &a {
                Some(t) if t.is_nothing() => b,
                // `(pet ?? {}).jq(...)`: the pet, or a record with nothing in
                // it, which is no `Pet`. It is read as what may hold anything.
                Some(Type::Optional(inner)) if self.nothing_for(r, inner) => Some(Type::Json),
                Some(Type::Optional(inner)) => {
                    self.member(r, &Some((**inner).clone()), line);
                    match &b {
                        Some(Type::Optional(_)) => {
                            let want = Type::Optional(inner.clone());
                            self.fits(&b, &want, line, "what stands for none, after `??`,");
                            a.clone()
                        }
                        _ => {
                            self.fits(&b, inner, line, "what stands for none, after `??`,");
                            Some((**inner).clone())
                        }
                    }
                }
                Some(t) => {
                    self.never_none(
                            Some(l),
                            line,
                            format!(
                                "the left of `{}??` is {}, which is never none: `??` has nothing to stand in for",
                                as_written(l).map(|w| w + " ").unwrap_or_default(),
                                article(t)
                            ),
                        );
                    a.clone()
                }
                None => b,
            },
            "==" | "!=" if none_written(l) || none_written(r) => {
                let (other, asked) = if none_written(l) { (&b, r) } else { (&a, l) };
                if let Some(t) = other {
                    if !matches!(t, Type::Optional(_)) {
                        self.never_none(
                            Some(asked),
                            line,
                            format!(
                                "`{op} none` is asked of {}, which is never none: only a type written with `?` may be",
                                article(t)
                            ),
                        );
                    }
                }
                Some(Type::Bool)
            }
            "==" | "!="
                if matches!(&a, Some(Type::Optional(_)))
                    || matches!(&b, Some(Type::Optional(_))) =>
            {
                let maybe = if matches!(&a, Some(Type::Optional(_))) {
                    &a
                } else {
                    &b
                };
                self.err(
                    line,
                    format!(
                        "`{op}` compares {}, which may be none: ask `{op} none`, or say what stands for none with `??`, before comparing it with a value",
                        maybe.as_ref().map(article).unwrap_or_default()
                    ),
                );
                Some(Type::Bool)
            }
            // By how long they are: 60s is 1m.
            "==" | "!=" if a == Some(Type::Duration) && b == Some(Type::Duration) => {
                self.settled.spans.insert(e as *const Expr as usize);
                Some(Type::Bool)
            }
            "&&" | "||" => {
                self.boolean(&a, line, &format!("the left of `{op}`"));
                self.boolean(&b, line, &format!("the right of `{op}`"));
                Some(Type::Bool)
            }
            "==" | "!=" => {
                // Compared with a text it can never be: a misspelt
                // choice would otherwise just be false, for ever.
                self.member(r, &a, line);
                self.member(l, &b, line);
                // `ks == ["bug", "zzz"]`: each text written out in a
                // list compared with a list of choices.
                if let Some(t) = &a {
                    self.written_in(r, t, scopes, locals, line);
                }
                if let Some(t) = &b {
                    self.written_in(l, t, scopes, locals, line);
                }
                for (word, of) in [(r, l), (l, r)] {
                    let of = of.as_ref() as *const Expr as usize;
                    if let Some(of) = self.expects.get(&of).cloned() {
                        self.unexpected(spelled(word), &of, line);
                    }
                }
                if let (Some(x), Some(y)) = (&a, &b) {
                    // Through lists too: a list of one is never a
                    // list of the other.
                    let (mut x, mut y) = (x, y);
                    while let (Type::List(i), Type::List(j)) = (x, y) {
                        (x, y) = (i, j);
                    }
                    if x != y && choices_of(x).is_some() && choices_of(y).is_some() {
                        self.err(
                            line,
                            format!(
                                "`{op}` compares {} with {}: two different types, even where they share a word",
                                article(x),
                                article(y)
                            ),
                        );
                    }
                }
                // Two agents are the same when they are the same
                // agent, given the same things.
                if let (Some(x), Some(y)) = (&a, &b) {
                    // In a test a secret is the text it was given as.
                    let told = self.tests
                        && matches!(
                            (x, y),
                            (Type::Secret, Type::Text) | (Type::Text, Type::Secret)
                        );
                    if !told && !comparable(x, y) {
                        self.err(
                            line,
                            format!(
                                "`{op}` compares {} with {}: they are never equal",
                                article(x),
                                article(y)
                            ),
                        );
                    }
                }
                Some(Type::Bool)
            }
            ">" | "<" | ">=" | "<=" | "+" | "-" | "*" | "/" | "%"
                if a == Some(Type::Duration) || b == Some(Type::Duration) =>
            {
                self.span_op(e, op, &a, &b, line)
            }
            ">" | "<" | ">=" | "<=" | "+" | "-" | "*" | "/" | "%"
                if a == Some(Type::Money) || b == Some(Type::Money) =>
            {
                // Two currencies written out: known before any run.
                if let ("+" | "-" | ">" | "<" | ">=" | "<=", Expr::Lit(x), Expr::Lit(y)) =
                    (*op, &**l, &**r)
                {
                    if let Some(why) = crate::money::two_currencies(x, y) {
                        self.err(line, why);
                    }
                }
                self.money_op(op, &a, &b, line)
            }
            // One of them a number that need not be whole: worked
            // out in decimal, and so is what comes of it.
            ">" | "<" | ">=" | "<=" | "-" | "*" | "/" | "%"
                if a == Some(Type::Number) || b == Some(Type::Number) =>
            {
                self.fits(&a, &Type::Number, line, &format!("the left of `{op}`"));
                self.fits(&b, &Type::Number, line, &format!("the right of `{op}`"));
                if matches!(*op, ">" | "<" | ">=" | "<=") {
                    return Some(Type::Bool);
                }
                self.settled.numbers.insert(e as *const Expr as usize);
                Some(Type::Number)
            }
            ">" | "<" | ">=" | "<=" if texts(&a) && texts(&b) => {
                self.err(
                    line,
                    format!("`{op}` puts numbers and amounts in order, not texts: of two days or two moments, `a.is_before(b)` says that `b` is later; texts are put in order by `xs.sort`"),
                );
                Some(Type::Bool)
            }
            ">" | "<" | ">=" | "<=" => {
                self.fits(&a, &Type::Int, line, &format!("the left of `{op}`"));
                self.fits(&b, &Type::Int, line, &format!("the right of `{op}`"));
                Some(Type::Bool)
            }
            "+" if matches!(&a, Some(Type::Optional(_)))
                || matches!(&b, Some(Type::Optional(_))) =>
            {
                let (maybe, side) = if matches!(&a, Some(Type::Optional(_))) {
                    (&a, "left")
                } else {
                    (&b, "right")
                };
                self.err(
                    line,
                    format!(
                        "the {side} of `+` may be none (it is {}): say what stands for none with `??`, or `match` it",
                        maybe.as_ref().map(article).unwrap_or_default()
                    ),
                );
                None
            }
            "+" => match (&a, &b) {
                (Some(Type::Int), Some(Type::Int)) => Some(Type::Int),
                (Some(x), Some(y)) if numeric(x) && numeric(y) => Some(Type::Number),
                // One of a few texts joined with any text: texts.
                (Some(Type::List(x)), Some(Type::List(y))) if compatible(x, y) => {
                    if two_kinds_deep(x, y) {
                        self.mixed.insert(
                            e as *const Expr as usize,
                            format!(
                                "`+` joins a list of {} and a list of {}",
                                type_name(x),
                                type_name(y)
                            ),
                        );
                    }
                    // Some of a few texts, and others written out
                    // that are of them too: `steps + ["store"]`.
                    let of_it = |t: &Type, e: &Expr| {
                        let some = choices_of(t).zip(written(e));
                        some.is_some_and(|(c, all)| all.iter().all(|s| c.contains(s)))
                    };
                    if **y == Type::Text && of_it(x, r) {
                        a.clone()
                    } else if **x == Type::Text && of_it(y, l) {
                        b.clone()
                    } else if x == y || y.is_hole() {
                        a.clone()
                    } else if x.is_hole() {
                        b.clone()
                    } else {
                        Some(Type::List(Box::new(plain(x).clone())))
                    }
                }
                // `(previous(all) ?? []) + notes`: a list is added to
                // a list, and holds what the one known holds.
                (Some(Type::List(_)), None) => a.clone(),
                (None, Some(Type::List(_))) => b.clone(),
                // Texts joined; a number or anything else is written
                // into a text, not added to one.
                (
                    Some(
                        Type::Text
                        | Type::Url
                        | Type::Audio
                        | Type::Image
                        | Type::Video
                        | Type::Document
                        | Type::Model3D
                        | Type::File,
                    )
                    | None,
                    Some(
                        Type::Text
                        | Type::Url
                        | Type::Audio
                        | Type::Image
                        | Type::Video
                        | Type::Document
                        | Type::Model3D
                        | Type::File,
                    )
                    | None,
                ) if a.is_some() || b.is_some() => Some(Type::Text),
                (Some(x), Some(y))
                    if matches!(
                        plain(x),
                        Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File
                    ) || matches!(
                        plain(y),
                        Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File
                    ) =>
                {
                    if matches!(
                        plain(x),
                        Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File
                    ) && matches!(
                        plain(y),
                        Type::Text
                            | Type::Url
                            | Type::Audio
                            | Type::Image
                            | Type::Video
                            | Type::Document
                            | Type::Model3D
                            | Type::File
                    ) {
                        return Some(Type::Text);
                    }
                    self.err(
                        line,
                        format!(
                            "`+` cannot add {} and {}: {}",
                            article(x),
                            article(y),
                            match (x, y) {
                                (Type::List(_), Type::Text) =>
                                    "one more item is joined as a list, `items + [item]`",
                                (Type::Text, Type::List(_)) =>
                                    "an item put first is joined as a list, `[item] + items`",
                                _ => "`+` joins two texts; write the other value into the text, `\"{a}{b}\"`",
                            }
                        ),
                    );
                    None
                }
                (Some(x), Some(y)) => {
                    self.err(
                        line,
                        format!(
                            "`+` cannot add {} and {}{}",
                            article(x),
                            article(y),
                            match (x, y) {
                                (Type::List(of), y) if **of == *y =>
                                    ": one more item is joined as a list, `items + [item]`",
                                _ => "",
                            }
                        ),
                    );
                    None
                }
                _ => None,
            },
            _ => {
                self.fits(&a, &Type::Int, line, &format!("the left of `{op}`"));
                self.fits(&b, &Type::Int, line, &format!("the right of `{op}`"));
                Some(Type::Int)
            }
        }
    }

    /// What is asked whether it is none, or given something in place of
    /// none, and never is. Not said in a test, where every value is read as
    /// if it were there.
    fn never_none(&mut self, of: Option<&Expr>, line: usize, m: String) {
        let spared = matches!(of, Some(Expr::Var(n)) if self.surely.contains(n));
        if !self.tests && !self.by_schema && !spared {
            self.err(line, m);
        }
    }

    /// `.average` of `Number`s: never brought to a whole number, whatever
    /// its items are held as.
    fn mean(&mut self, e: &Expr, of: &Ty, method: &str) {
        if method == "average" && matches!(of, Some(Type::List(inner)) if **inner == Type::Number) {
            self.settled.numbers.insert(e as *const Expr as usize);
        }
    }

    /// The words a hook says to people, held to the types like any other text.
    /// The type of a block: its names, each from those before, then its
    /// last line.
    fn block(
        &mut self,
        b: &Block,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let before = locals.len();
        for (name, e) in &b.lets {
            let t = self.expr(e, scopes, locals, line);
            let t = self.apart(name, t, line);
            let two = self.mixed_in(e, scopes, locals);
            let texts = self.texts_mark(e, scopes, locals);
            let its = self.expects.get(&(e as *const Expr as usize));
            let t = self.as_expected(t, its);
            locals.push((name.clone(), t));
            if let Some(why) = two {
                locals.push((mixed_key(name), Some(Type::Named(why))));
            }
            if texts.is_some() {
                locals.push((texts_key(name), texts));
            }
        }
        let t = self.expr(&b.value, scopes, locals, line);
        // What the block gives is what its last value is: its mark too.
        if let Some(why) = self.mixed_in(&b.value, scopes, locals) {
            self.mixed.insert(&b.value as *const Expr as usize, why);
        }
        locals.truncate(before);
        t
    }

    /// An `if` or a `match` whose ways give two kinds of choice keeps the
    /// mark of it, as a list does.
    fn mark_mixed(&mut self, e: &Expr) {
        if let Some(why) = self.one_mix.take() {
            self.mixed.insert(e as *const Expr as usize, why);
        }
    }

    /// `if s == "queued" { "running" } else { s }`: a State one way, and the
    /// other a text written out, which is held to be one where a State is
    /// wanted.
    fn note_ways(&mut self, e: &Expr, types: &[Ty], scopes: &Scopes, locals: &[(String, Ty)]) {
        let all = ways(e, &[]);
        if all.len() != types.len() {
            return;
        }
        let mut kind: Option<Type> = None;
        let mut texts = vec![];
        for ((value, hidden), ty) in all.iter().zip(types) {
            if none_written(value) {
                continue;
            }
            let Some(ty) = ty.as_ref().map(Type::solid) else {
                return;
            };
            let its = if choices_of(ty).is_some() {
                Some(ty.clone())
            } else if let Some(said) = self.texts_of(value, scopes, locals, hidden) {
                texts.extend(said);
                None
            } else if let Some((k, said)) = self.few_ways.get(&(*value as *const Expr as usize)) {
                texts.extend(said.iter().cloned());
                Some(k.clone())
            } else {
                return;
            };
            match (&kind, its) {
                (Some(k), Some(its)) if *k != its => return,
                (None, Some(its)) => kind = Some(its),
                _ => {}
            }
        }
        if let Some(kind) = kind.filter(|_| !texts.is_empty()) {
            self.few_ways
                .insert(e as *const Expr as usize, (kind, texts));
        }
    }

    /// The one type several values have, when one or the other is given:
    /// optional as soon as one of them may be none.
    fn one_type(&mut self, types: Vec<Ty>, line: usize, what: &str) -> Ty {
        let known: Vec<Type> = types.iter().cloned().collect::<Option<Vec<_>>>()?;
        let maybe = known.iter().any(|t| matches!(t, Type::Optional(_)));
        let solid: Vec<Type> = known
            .iter()
            .filter(|t| !t.is_nothing())
            .map(|t| t.solid().clone())
            .collect();
        let Some(first) = solid.first().cloned() else {
            return Some(Type::nothing());
        };
        let json = solid.contains(&Type::Json);
        if let Some(other) = solid
            .iter()
            .filter(|_| !json)
            .find(|t| !compatible(t, &first) && !compatible(&first, t))
        {
            self.err(
                line,
                format!(
                    "{what} give {} and {}: a value has one type",
                    article(&first),
                    article(other)
                ),
            );
            return None;
        }
        // A Kind one way and a Tone the other: a text, and never either.
        self.one_mix = solid
            .iter()
            .find(|t| two_kinds_deep(t, &first))
            .map(|other| format!("{what} give {} and {}", article(&first), article(other)));
        let same = solid.iter().all(|t| *t == first);
        // `[1, 2.5]` is of numbers, whichever comes first.
        let widest = solid
            .iter()
            .find(|t| wide(t) && solid.iter().all(|o| compatible(o, t)))
            .unwrap_or(&first);
        let one = if same { first } else { plain(widest).clone() };
        Some(if maybe {
            Type::Optional(Box::new(one))
        } else {
            one
        })
    }

    /// `total(3, price: 9)` or `Sent(to: "ana")`: what an `fn` gives, or
    /// the enum a shape is of, each value held to the input it is for.
    fn called(
        &mut self,
        name: &str,
        args: &[Expr],
        names: &[Option<String>],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let (params, out, what, open) = match (self.f.func(name), self.f.variant(name)) {
            (Some(d), _) => (
                d.params.clone(),
                d.out.clone(),
                format!("`{name}`"),
                d.generics.iter().map(|g| g.name.clone()).collect(),
            ),
            // A shape of an enum that takes types: which enum it makes is
            // worked out from what the shape is given.
            (None, Some((decl, shape))) => (
                shape.params(),
                if decl.params.is_empty() {
                    Type::Named(decl.name.clone())
                } else {
                    applied(
                        &decl.name,
                        decl.params.iter().map(|p| Type::Param(p.clone())).collect(),
                    )
                },
                format!("`{}`", shape.tag()),
                decl.params.clone(),
            ),
            (None, None) => return None,
        };
        self.given(
            &params, &out, &open, &what, args, names, scopes, locals, line,
        )
        .0
    }

    /// What a pattern must be shown, and the names it gives, each with its
    /// type.
    fn pattern(&mut self, p: &Pattern, of: &Ty, line: usize, binds: &mut Vec<(String, Ty)>) {
        match p {
            Pattern::Wild => {}
            Pattern::Bind(n) => binds.push((n.clone(), of.clone())),
            Pattern::Tuple(parts) => {
                let types = match of.as_ref().map(Type::solid) {
                    Some(Type::Tuple(types)) if types.len() == parts.len() => Some(types.clone()),
                    Some(t) if t.is_hole() => None,
                    Some(t) => {
                        self.err(
                            line,
                            format!(
                                "this arm takes a tuple of {} parts, and what is matched is {}",
                                parts.len(),
                                article(t)
                            ),
                        );
                        None
                    }
                    None => None,
                };
                for (i, sub) in parts.iter().enumerate() {
                    let part = types
                        .as_ref()
                        .map(|t| t[i].clone())
                        .filter(|t| !t.is_hole());
                    self.pattern(sub, &part, line, binds);
                }
            }
            Pattern::Lit(v) => {
                let Some(t) = of else { return };
                let solid = t.solid();
                let shown = match v {
                    serde_json::Value::String(s) => format!("{s:?}"),
                    serde_json::Value::Null => "none".into(),
                    other => other.to_string(),
                };
                match v {
                    serde_json::Value::Null => {
                        if !matches!(t, Type::Optional(_)) {
                            self.never_none(
                                None,
                                line,
                                format!(
                                    "this arm takes `none`, and what is matched is {}, which is never none",
                                    article(t)
                                ),
                            );
                        }
                    }
                    serde_json::Value::String(s) => {
                        if let Some(choices) = choices_of(solid) {
                            if !choices.contains(s) {
                                self.err(
                                    line,
                                    format!(
                                        "{s:?} is not {}: it is one of {}",
                                        article(solid),
                                        crate::expr::one_of(&choices)
                                    ),
                                );
                            }
                        } else if let Some(n) = self.open_name(solid) {
                            // Inside what an arm takes apart.
                            self.unexpected(Some(s.clone()), &n, line);
                        } else if !matches!(
                            plain(&bare(solid)),
                            Type::Text
                                | Type::Url
                                | Type::Audio
                                | Type::Image
                                | Type::Video
                                | Type::Document
                                | Type::Model3D
                                | Type::File
                        ) {
                            self.err(
                                line,
                                format!(
                                    "this arm takes the text {shown}, and what is matched is {}",
                                    article(t)
                                ),
                            );
                        }
                    }
                    serde_json::Value::Bool(_) => {
                        if *plain(solid) != Type::Bool {
                            self.err(
                                line,
                                format!(
                                    "this arm takes `{shown}`, and what is matched is {}",
                                    article(t)
                                ),
                            );
                        }
                    }
                    _ => {
                        if !numeric(solid) {
                            self.err(
                                line,
                                format!(
                                    "this arm takes the number {shown}, and what is matched is {}",
                                    article(t)
                                ),
                            );
                        }
                    }
                }
            }
            Pattern::Variant(name, parts) => {
                let Some((decl, shape)) = self.f.variant(name) else {
                    // The checker has said that no enum has this shape.
                    for (_, sub) in parts {
                        self.pattern(sub, &None, line, binds);
                    }
                    return;
                };
                // Of an enum that takes types: the shape as the type that
                // is matched has it.
                let inst = match of.as_ref().map(Type::solid) {
                    Some(Type::Named(n)) if origin(n).is_some_and(|(b, _)| b == decl.name) => {
                        self.decl(n)
                    }
                    _ => None,
                };
                let lone: Variant;
                let shape = match &inst {
                    Some(d) => d
                        .variants
                        .iter()
                        .find(|v| v.tag() == shape.tag())
                        .unwrap_or(shape),
                    None if !decl.params.is_empty() => {
                        let none: Vec<(String, Type)> = decl
                            .params
                            .iter()
                            .map(|p| (p.clone(), Type::hole()))
                            .collect();
                        lone = Variant {
                            name: shape.name.clone(),
                            fields: shape
                                .fields
                                .iter()
                                .map(|(f, t)| (f.clone(), put(t, &none)))
                                .collect(),
                            line: shape.line,
                        };
                        &lone
                    }
                    None => shape,
                };
                if let Some(t) = of {
                    if inst.is_none()
                        && !t.solid().is_hole()
                        && *t.solid() != Type::Named(decl.name.clone())
                    {
                        self.err(
                            line,
                            format!(
                                "`{}` is a shape of {}, and what is matched is {}",
                                shape.tag(),
                                decl.name,
                                article(t)
                            ),
                        );
                    }
                }
                for (i, (by_name, sub)) in parts.iter().enumerate() {
                    let field = match by_name {
                        Some(n) => shape.fields.iter().find(|(f, _)| f == n),
                        None => shape.fields.get(i),
                    };
                    let part = field.map(|(_, t)| t.clone()).filter(|t| !t.is_hole());
                    self.pattern(sub, &part, line, binds);
                }
            }
        }
    }

    /// A `match`: every arm is shown what it can take, the arms take every
    /// value between them, none is written where it can never be reached,
    /// and they give one type.
    fn matched(
        &mut self,
        of: &Expr,
        arms: &[Arm],
        ruled: Option<usize>,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let whole = self.expr(of, scopes, locals, line);
        // Still asked whether it is none, where it surely is not.
        let asked = |p: &Pattern| matches!(p, Pattern::Lit(serde_json::Value::Null));
        let whole = match of {
            Expr::Var(n)
                if self.surely.contains(n) && arms.iter().any(|a| a.pats.iter().any(asked)) =>
            {
                whole.map(|t| Type::Optional(Box::new(t.solid().clone())))
            }
            _ => whole,
        };
        let skip = ruled.unwrap_or(0);
        // `lead?.company`, written by the parser as a `match` on the lead.
        let chained = matches!(arms, [_, Arm { pats, .. }]
            if matches!(pats.as_slice(), [Pattern::Bind(n)] if n == crate::parser::MAYBE));
        if chained {
            if let Some(t) = whole.as_ref().filter(|t| !matches!(t, Type::Optional(_))) {
                self.never_none(
                    Some(of),
                    line,
                    format!(
                        "`{}?.` is asked of {}, which is never none{}: a plain `.` reads it",
                        as_written(of).unwrap_or_default(),
                        article(t),
                        match of {
                            Expr::Var(_) | Expr::Field(..) => " here",
                            _ => "",
                        },
                    ),
                );
                locals.push((crate::parser::MAYBE.into(), whole.clone()));
                let got = self.block(&arms[1].body, scopes, locals, line);
                locals.pop();
                return got;
            }
        }
        // What is left of the value by the time an arm is reached: once an
        // arm has taken `none`, the ones after it are shown a value.
        let mut left = whole.clone();
        let mut all_taken = false;
        let mut lits: Vec<serde_json::Value> = vec![];
        let mut shapes: Vec<String> = vec![];
        let mut gives: Vec<Ty> = vec![];
        // The parts an arm above took as `none`, all else taken whole
        // (`Refund(a, order: none)`, `(none, _)`): by the shape and the
        // part's name, or by `#` and its place in a tuple. In the arms
        // after it, a name given that part is known to be there.
        let mut none_taken: Vec<(String, String)> = vec![];
        let takes_whole = |p: &Pattern| match p {
            Pattern::Variant(_, parts) => parts.iter().all(|(_, sub)| sub.takes_all()),
            _ => false,
        };
        // A shape by the name it was declared under, however it is said
        // here: `Sent`, or `Outcome::Sent`.
        let program = self.f;
        let shape_name = |n: &String| {
            program
                .variant(n)
                .map(|(_, v)| v.name.clone())
                .unwrap_or_else(|| n.clone())
        };
        // Each part of a pattern that takes a value apart: its key, and
        // what it is.
        let parts_of = |p: &Pattern| -> Vec<((String, String), Pattern)> {
            match p {
                Pattern::Variant(n, parts) => {
                    let shape = program.variant(n).map(|(_, v)| v);
                    parts
                        .iter()
                        .enumerate()
                        .filter_map(|(i, (by, sub))| {
                            let field = match by {
                                Some(f) => Some(f.clone()),
                                None => shape.and_then(|s| s.fields.get(i)).map(|(f, _)| f.clone()),
                            }?;
                            Some(((shape_name(n), field), sub.clone()))
                        })
                        .collect()
                }
                Pattern::Tuple(parts) => parts
                    .iter()
                    .enumerate()
                    .map(|(i, sub)| (("#".to_string(), i.to_string()), sub.clone()))
                    .collect(),
                _ => vec![],
            }
        };
        let expects = self.expects.get(&(of as *const Expr as usize)).cloned();
        for (i, arm) in arms.iter().enumerate() {
            let at = if arm.line > 0 { arm.line } else { line };
            let said = i >= skip;
            for p in arm.pats.iter().filter(|_| said) {
                if let (Pattern::Lit(v), Some(its)) = (p, &expects) {
                    self.unexpected(v.as_str().map(String::from), its, at);
                }
            }
            let before_errs = self.errs.len();
            if said && ruled.is_none() {
                let spent = |p: &Pattern| match p {
                    Pattern::Lit(v) => lits.contains(v),
                    Pattern::Variant(n, _) => shapes.contains(&shape_name(n)),
                    _ => false,
                };
                if all_taken {
                    self.err(
                        at,
                        "this arm is never reached: an arm above it takes everything".into(),
                    );
                } else if arm.pats.iter().all(spent) {
                    self.err(
                        at,
                        "this arm is never reached: what it takes is taken by an arm above it"
                            .into(),
                    );
                }
            }
            let mut binds = vec![];
            for (k, p) in arm.pats.iter().enumerate() {
                let mut names = vec![];
                let from = names.len();
                self.pattern(p, &left, at, &mut names);
                if let (Pattern::Bind(_), Some((_, t))) = (p, names.get_mut(from)) {
                    *t = self.as_expected(t.take(), expects.as_ref());
                }
                // A part an arm above took as `none` is there.
                for (key, sub) in parts_of(p) {
                    if let (true, Pattern::Bind(x)) = (none_taken.contains(&key), &sub) {
                        for (n, t) in names.iter_mut() {
                            if n == x {
                                if let Some(Type::Optional(inner)) = t.clone() {
                                    *t = Some(*inner);
                                }
                            }
                        }
                    }
                }
                if k == 0 {
                    binds = names;
                }
            }
            if !said {
                // An arm already ruled out: said of where it was written.
                self.errs.truncate(before_errs);
            }
            let before = locals.len();
            locals.extend(binds);
            if let Some(g) = &arm.guard {
                let c = self.expr(g, scopes, locals, at);
                if said {
                    self.boolean(&c, at, "the `if` of the arm");
                }
            }
            if said {
                gives.push(self.block(&arm.body, scopes, locals, at));
            }
            locals.truncate(before);
            if arm.guard.is_none() {
                for p in &arm.pats {
                    let parts = parts_of(p);
                    let nones: Vec<&(String, String)> = parts
                        .iter()
                        .filter(|(_, sub)| matches!(sub, Pattern::Lit(serde_json::Value::Null)))
                        .map(|(k, _)| k)
                        .collect();
                    if nones.len() == 1
                        && parts
                            .iter()
                            .all(|(k, sub)| k == nones[0] || sub.takes_all())
                    {
                        none_taken.push(nones[0].clone());
                    }
                    match p {
                        Pattern::Wild | Pattern::Bind(_) => all_taken = true,
                        Pattern::Lit(serde_json::Value::Null) => {
                            lits.push(serde_json::Value::Null);
                            if let Some(Type::Optional(inner)) = &left {
                                left = Some((**inner).clone());
                            }
                        }
                        Pattern::Lit(v) => lits.push(v.clone()),
                        Pattern::Variant(n, _) if takes_whole(p) => shapes.push(shape_name(n)),
                        Pattern::Tuple(_) if p.takes_all() => all_taken = true,
                        Pattern::Variant(..) | Pattern::Tuple(_) => {}
                    }
                }
            }
        }
        if ruled.is_none() && !all_taken {
            let mut missing: Vec<String> = vec![];
            match &whole {
                None => {
                    missing.push("whatever is left (its type is not known before the run)".into())
                }
                Some(t) => {
                    if matches!(t, Type::Optional(_))
                        && !t.is_nothing()
                        && !lits.contains(&serde_json::Value::Null)
                    {
                        missing.push("`none`".into());
                    }
                    let solid = t.solid();
                    if let Some(choices) = choices_of(solid) {
                        for c in choices {
                            if !lits.contains(&serde_json::Value::String(c.clone())) {
                                missing.push(format!("{c:?}"));
                            }
                        }
                    } else if let Some(decl) = self.shapes(solid) {
                        for v in &decl.variants {
                            if !shapes.contains(&v.name) {
                                missing.push(format!("`{}`", v.tag()));
                            }
                        }
                    } else if *plain(solid) == Type::Bool {
                        for b in [true, false] {
                            if !lits.contains(&serde_json::Value::Bool(b)) {
                                missing.push(format!("`{b}`"));
                            }
                        }
                    } else if let Some(its) = &expects {
                        missing.push(format!("any text that `{its}` does not list"));
                    } else if !t.is_nothing() {
                        missing.push(format!("every other {}", type_name(solid)));
                    }
                }
            }
            // Arms that take a value apart (a tuple, a shape and what it
            // carries) are held together: what one leaves, another may take.
            let apart = |p: &Pattern| match p {
                Pattern::Tuple(_) => true,
                Pattern::Variant(_, parts) => parts.iter().any(|(_, sub)| !sub.takes_all()),
                _ => false,
            };
            if !missing.is_empty()
                && whole.is_some()
                && arms.iter().any(|a| a.pats.iter().any(apart))
            {
                let rows: Vec<Vec<Pattern>> = arms
                    .iter()
                    .filter(|a| a.guard.is_none())
                    .flat_map(|a| a.pats.iter().map(|p| vec![p.clone()]))
                    .collect();
                missing = match self.untaken(&rows, std::slice::from_ref(&whole)) {
                    Some(w) => vec![format!("`{}`", w.join(", "))],
                    None => vec![],
                };
            }
            if !missing.is_empty() {
                let about = match &whole {
                    Some(t) => format!(" on {}", article(t)),
                    None => String::new(),
                };
                // Said where the `match` is written, not where the `fn`
                // or the step that holds it begins.
                let at = arms
                    .first()
                    .map(|a| a.head)
                    .filter(|h| *h > 0)
                    .unwrap_or(line);
                self.err(
                    at,
                    format!(
                        "this `match`{about} leaves out {}: give each an arm, or end with `_ => ...` for the rest",
                        missing.join(", ")
                    ),
                );
            }
        }
        if chained {
            // The field, or none.
            return match gives.get(1).cloned().flatten() {
                Some(t) if matches!(t, Type::Optional(_)) => Some(t),
                Some(t) => Some(Type::Optional(Box::new(t))),
                None => None,
            };
        }
        self.arms_give = gives.clone();
        self.one_type(gives, line, "the arms of the `match`")
    }

    /// A value none of these rows takes, written as an arm would write
    /// it, or nothing when every value is taken. A row is what one arm
    /// takes, part by part; `types` is what each part is.
    fn untaken(&self, rows: &[Vec<Pattern>], types: &[Ty]) -> Option<Vec<String>> {
        let Some(first) = types.first() else {
            return rows.is_empty().then(Vec::new);
        };
        let open = |p: &Pattern| matches!(p, Pattern::Wild | Pattern::Bind(_));
        let rest_of = |r: &Vec<Pattern>| r[1..].to_vec();
        // The rows that take this part whatever it is, without it.
        let whatever = |rows: &[Vec<Pattern>]| -> Vec<Vec<Pattern>> {
            rows.iter().filter(|r| open(&r[0])).map(rest_of).collect()
        };
        let any = |this: &Self, shown: &str| -> Option<Vec<String>> {
            let mut w = this.untaken(&whatever(rows), &types[1..])?;
            w.insert(0, shown.to_string());
            Some(w)
        };
        // No row says anything of this part: nothing to split on.
        if rows.iter().all(|r| open(&r[0])) {
            return any(self, "_");
        }
        let Some(t) = first else {
            return any(self, "_");
        };
        // What may be none: `none`, then what it is when it is there.
        if let Type::Optional(inner) = t {
            if !t.is_nothing() {
                let null = serde_json::Value::Null;
                let none: Vec<Vec<Pattern>> = rows
                    .iter()
                    .filter(|r| open(&r[0]) || matches!(&r[0], Pattern::Lit(v) if *v == null))
                    .map(rest_of)
                    .collect();
                if let Some(mut w) = self.untaken(&none, &types[1..]) {
                    w.insert(0, "none".into());
                    return Some(w);
                }
                let there: Vec<Vec<Pattern>> = rows
                    .iter()
                    .filter(|r| !matches!(&r[0], Pattern::Lit(v) if *v == null))
                    .cloned()
                    .collect();
                let mut inner_types = types.to_vec();
                inner_types[0] = Some((**inner).clone());
                return self.untaken(&there, &inner_types);
            }
        }
        // A tuple: its parts, side by side.
        if let Type::Tuple(parts) = t {
            let split: Vec<Vec<Pattern>> = rows
                .iter()
                .filter_map(|r| {
                    let mut row = match &r[0] {
                        Pattern::Tuple(ps) if ps.len() == parts.len() => ps.clone(),
                        p if open(p) => vec![Pattern::Wild; parts.len()],
                        _ => return None,
                    };
                    row.extend(rest_of(r));
                    Some(row)
                })
                .collect();
            let mut all: Vec<Ty> = parts.iter().cloned().map(Some).collect();
            all.extend(types[1..].iter().cloned());
            let mut w = self.untaken(&split, &all)?;
            let rest = w.split_off(parts.len());
            let mut out = vec![format!("({})", w.join(", "))];
            out.extend(rest);
            return Some(out);
        }
        // One of a few written values: each in turn.
        let few: Option<Vec<serde_json::Value>> = if let Some(choices) = choices_of(t) {
            Some(choices.into_iter().map(serde_json::Value::String).collect())
        } else if *plain(t) == Type::Bool {
            Some(vec![true.into(), false.into()])
        } else {
            None
        };
        if let Some(values) = few {
            for v in values {
                let split: Vec<Vec<Pattern>> = rows
                    .iter()
                    .filter(|r| open(&r[0]) || matches!(&r[0], Pattern::Lit(x) if *x == v))
                    .map(rest_of)
                    .collect();
                if let Some(mut w) = self.untaken(&split, &types[1..]) {
                    let shown = match &v {
                        serde_json::Value::String(s) => format!("{s:?}"),
                        other => other.to_string(),
                    };
                    w.insert(0, shown);
                    return Some(w);
                }
            }
            return None;
        }
        // An enum: each shape, and what it carries.
        if let Some(decl) = self.shapes(t).filter(|d| !d.variants.is_empty()) {
            for v in &decl.variants {
                let n = v.fields.len();
                let split: Vec<Vec<Pattern>> = rows
                    .iter()
                    .filter_map(|r| {
                        let mut row = match &r[0] {
                            Pattern::Variant(name, parts) => {
                                let said = self.f.variant(name).map(|(_, x)| x.name.clone());
                                if said.as_deref().unwrap_or(name) != v.name {
                                    return None;
                                }
                                let mut row = vec![Pattern::Wild; n];
                                for (i, (by, p)) in parts.iter().enumerate() {
                                    let at = match by {
                                        Some(f) => v.fields.iter().position(|(x, _)| x == f),
                                        None => Some(i),
                                    };
                                    if let Some(slot) = at.and_then(|at| row.get_mut(at)) {
                                        *slot = p.clone();
                                    }
                                }
                                row
                            }
                            p if open(p) => vec![Pattern::Wild; n],
                            _ => return None,
                        };
                        row.extend(rest_of(r));
                        Some(row)
                    })
                    .collect();
                let mut all: Vec<Ty> = v.fields.iter().map(|(_, t)| Some(t.clone())).collect();
                all.extend(types[1..].iter().cloned());
                if let Some(mut w) = self.untaken(&split, &all) {
                    let rest = w.split_off(n);
                    let shown = if n == 0 {
                        v.tag().to_string()
                    } else {
                        format!("{}({})", v.tag(), w.join(", "))
                    };
                    let mut out = vec![shown];
                    out.extend(rest);
                    return Some(out);
                }
            }
            return None;
        }
        // Any number, any text: only an arm that takes whatever it is.
        any(self, &format!("another {}", type_name(t)))
    }

    /// What an `emit` sends is of its signal's type.
    fn emitted(&mut self, e: &crate::ast::Emit, scopes: &Scopes) {
        let got = self.expr(&e.value, scopes, &mut vec![], e.line);
        if let Some(sig) = self.f.signal(&e.signal) {
            self.member(&e.value, &Some(sig.ty.clone()), e.line);
            let what = format!("what `emit {}` sends", e.signal);
            self.fits(&got, &sig.ty, e.line, &what);
        }
        if let Some(said) = &e.said {
            self.said_with(&e.signal, said, scopes, e.line);
        }
        if let Some(w) = &e.sent {
            self.lasts(&w.how, scopes, e.line, "a signal may take to go out");
        }
    }

    /// What is said of a signal beside its value.
    fn said_with(
        &mut self,
        signal: &str,
        said: &crate::attributes::Said,
        scopes: &Scopes,
        line: usize,
    ) {
        for (name, x) in said.exprs() {
            if let ("expires", Some(Due::Times(_, unit))) = (name, &said.expires) {
                self.times(x, unit, scopes, line, "`expires` is from now");
                continue;
            }
            let got = self.expr(x, scopes, &mut vec![], line);
            let what = format!("`{name}` of `emit {signal}`");
            let want = Type::Optional(Box::new(Type::Text));
            if name == "attributes" {
                self.fits(&got, &Type::Map(Box::new(Type::Text)), line, &what);
                continue;
            }
            if name == "expires" && got == Some(Type::Duration) {
                continue;
            }
            // An id, or what it is about, may be a number: it is written out.
            if !matches!(&got, Some(Type::Int)) || ["time", "expires"].contains(&name) {
                self.fits(&got, &want, line, &what);
            }
        }
    }

    /// A condition on a signal, by the name it has there: `skip r when ...`.
    fn on_signal(&mut self, w: &Workflow, l: &crate::ast::Listen, scopes: &Scopes) {
        // Which of several belong together, by the inputs they are given as.
        if let Some((cond, src)) = &l.joins {
            let mut inner = scopes.clone();
            for (p, _) in w.params.iter().zip(l.signals()) {
                inner.push(came(&p.name, Some(p.ty.clone())));
            }
            let got = self.expr(cond, &inner, &mut vec![], l.line);
            self.boolean(&got, l.line, &format!("`where {src}`"));
        }
        if let (Some((cond, src)), Some(p)) = (&l.enough, w.params.first()) {
            let mut inner = scopes.clone();
            inner.push(came(&p.name, Some(p.ty.clone())));
            let got = self.expr(cond, &inner, &mut vec![], l.line);
            self.boolean(&got, l.line, &format!("`gather ... until {src}`"));
        }
        let sig = self.f.signal(&l.signal).map(|s| s.ty.clone());
        for (word, on) in [("skip", &l.skip), ("urgent", &l.urgent)] {
            let Some((bound, cond, src)) = on else {
                continue;
            };
            let mut inner = scopes.clone();
            inner.push(came(bound, sig.clone()));
            let got = self.expr(cond, &inner, &mut vec![], l.line);
            self.boolean(&got, l.line, &format!("`{word} {bound} when {src}`"));
        }
    }

    /// The items it begins no run for: `on ready jobs as clerk skip j when`.
    fn on_ready(&mut self, l: &crate::ast::ReadyListen, scopes: &Scopes) {
        let (Some((bound, cond, src)), Some(q)) = (&l.skip, self.f.queue(&l.queue)) else {
            return;
        };
        let mut inner = scopes.clone();
        let item = Some(Type::Named(q.item_type()));
        inner.push(HashMap::from([(bound.clone(), item)]));
        let got = self.expr(cond, &inner, &mut vec![], l.line);
        self.boolean(&got, l.line, &format!("`skip {bound} when {src}`"));
    }

    fn actions(&mut self, acts: &[Action], scopes: &Scopes, line: usize) {
        // What a failure says of itself reads as text, under a name the
        // program has not taken.
        let mut scopes = scopes.clone();
        scopes.insert(
            0,
            crate::failure::NAMES
                .iter()
                .map(|n| (n.to_string(), Some(Type::Text)))
                .chain([(crate::failure::STOPPED.to_string(), Some(Type::Bool))])
                .collect(),
        );
        let scopes = &scopes;
        for a in acts {
            if let Action::Notify(_, msg) | Action::Ask(_, msg, _) = a {
                self.parts(msg, scopes, line);
            }
            if let Action::Escalate(r) = a {
                self.agent_ref(r, scopes);
            }
            if let Action::Emit(e) = a {
                self.emitted(e, scopes);
            }
            if let Action::Kind(_, at, Some(w)) = a {
                let t = self.expr(&w.cond, scopes, &mut vec![], *at);
                self.boolean(&t, *at, &format!("`on fail ... when {}`", w.src));
            }
            for p in a.pauses() {
                self.lasts(&p.how, scopes, line, "`on fail` waits");
            }
        }
    }

    /// A piece of work that is played again when it fails, or gone on
    /// without: what it gives, and what is known of how it went.
    fn again(
        &mut self,
        f: &crate::ast::For,
        a: &crate::ast::Again,
        (made, mix): (Ty, Option<String>),
        scopes: &mut Scopes,
    ) {
        self.actions(&a.acts, scopes, f.line);
        match &f.bind {
            Some(b) => {
                let made = match a.skips() {
                    true => made.map(|t| match t {
                        Type::Optional(_) => t,
                        t => Type::Optional(Box::new(t)),
                    }),
                    false => made,
                };
                bind(scopes, b, made, mix);
            }
            None if crate::ast::yields(&f.steps, false) => self.handed_on(vec![made], mix),
            None => {}
        }
        if let (Some(w), true) = (&a.work, self.f.asked.contains(crate::work::WORK)) {
            bind(scopes, w, Some(crate::work::ty()), None);
        }
    }

    /// A program's own type `Failure` says why in a `reason`.
    fn says_why(&mut self, line: usize) {
        let own = |t: &&crate::ast::TypeDecl| t.name == crate::failure::FAILURE;
        let says = |t: &crate::ast::TypeDecl| {
            (t.fields.iter()).any(|(n, t)| n == "reason" && *t == Type::Text)
        };
        if self.f.types.iter().find(own).is_some_and(|t| !says(t)) {
            self.err(line, "this program has a type `Failure` of its own, with no `reason: Text`: a run that failed with one would not say why. Give it that field, or give the type another name and write `fail \"...\" as other code \"...\" title \"...\"`".to_string());
        }
    }

    /// `fail "..."`, `fail <a failure>`.
    /// Two types called the same in two modules are two types. Said where a
    /// module, such as a package, reads what a tool answers as its own type.
    fn of_a_module(&self, read: &str, says: &str, tool: &str) -> String {
        let last = |t: &str| t.rsplit("::").next().unwrap_or("").to_string();
        if !read.contains("::") || last(read) != last(says) {
            return String::new();
        }
        let set = self.f.full_tool(tool).unwrap_or_else(|| tool.to_string());
        let set = set.rsplit_once('.').map_or("", |(set, _)| set);
        format!(", a type of the same name that another module declares: write `-> {read}` on the line of `{tool}` in `{set}`")
    }

    fn fails(&mut self, x: &crate::ast::Fail, scopes: &Scopes) {
        use crate::ast::Why;
        match &x.why {
            Why::Words(words, _, named) => {
                self.parts(words, scopes, x.line);
                for said in named.all() {
                    self.parts(said, scopes, x.line);
                }
            }
            Why::Failure(e) => {
                let got = self.expr(e, scopes, &mut vec![], x.line);
                let is = |t: &Type| matches!(t, Type::Named(n) if n == crate::failure::FAILURE);
                let ok = match &got {
                    Some(Type::Optional(t)) => is(t) || t.is_hole(),
                    Some(t) => is(t),
                    None => true,
                };
                if ok {
                    self.says_why(x.line);
                    return;
                }
                let got = got.as_ref().map(crate::expr::type_name).unwrap_or_default();
                let hint = match got.as_str() {
                    "Text" => "; a text stands between quotes: `fail \"{why}\"`",
                    _ => "",
                };
                self.err(x.line, format!("`fail` takes why it fails, as words (`fail \"no stock of {{sku}}\"`) or as a `Failure` (`fail work(paid).failure`, `fail Failure {{ kind: \"quota\", reason: \"...\" }}`), and this is a {got}{hint}"));
            }
        }
    }

    /// A number of times a duration, or one that is a value.
    fn times(&mut self, e: &Expr, unit: &str, scopes: &Scopes, line: usize, what: &str) {
        match e {
            Expr::Call(e, ms, _) if ms == crate::span::MS => self.span_of(e, scopes, line, what),
            e => {
                let got = self.expr(e, scopes, &mut vec![], line);
                if got != Some(Type::Int) {
                    let what = format!("how many times {unit} {what}");
                    self.fits(&got, &Type::Number, line, &what);
                }
            }
        }
    }

    /// How long something lasts: a number of times a duration, or up to a
    /// moment. `what`: `it waits`, `the call may take`.
    fn lasts(&mut self, how: &Lasts, scopes: &Scopes, line: usize, what: &str) {
        match how {
            Lasts::Fixed => {}
            Lasts::Times(e, unit) => self.times(e, unit, scopes, line, what),
            Lasts::Until(e) => {
                let got = self.expr(e, scopes, &mut vec![], line);
                if got == Some(Type::Bool) {
                    return self.err(line, UNTIL_WHAT.into());
                }
                let what = "`until`, a date or a moment written as a text,";
                self.fits(&got, &Type::Text, line, what);
            }
        }
    }

    fn ensure(&mut self, en: &Ensure, scopes: &Scopes, line: usize) {
        match en {
            Ensure::Expr(e, src, words) => {
                let t = self.expr(e, scopes, &mut vec![], line);
                self.boolean(&t, line, &format!("`ensure {src}`"));
                let Some(words) = words else { return };
                let own = scopes.iter().any(|s| s.contains_key(ANSWERED));
                match (crate::expr::checks_in(e).as_slice(), own) {
                    ([tool], false) => {
                        let mut here = scopes.clone();
                        let of = self.f.contract(tool).and_then(|c| c.output.clone());
                        here.push(HashMap::from([(ANSWERED.to_string(), of)]));
                        self.parts(words, &here, line);
                    }
                    _ => self.parts(words, scopes, line),
                }
            }
            Ensure::Should(e, src, words) => {
                let t = self.expr(e, scopes, &mut vec![], line);
                self.boolean(&t, line, &format!("`should {src}`"));
                self.parts(words.as_deref().unwrap_or(&[]), scopes, line);
            }
            Ensure::Judge(parts, _, by, words) => {
                self.parts(parts, scopes, line);
                self.parts(words.as_deref().unwrap_or(&[]), scopes, line);
                let judges = by.iter().flat_map(|b| &b.agents).filter(|r| !r.handed);
                let judges = judges.map(|r| r.name.clone());
                self.settled.agents_named.extend(judges);
                // What a judge is shown: pictures, and texts that stand for
                // what is not one (a transcript).
                if let Some((e, src)) = by.as_ref().and_then(|b| b.with.as_ref()) {
                    let named = match e {
                        Expr::List(items) => items.iter().collect(),
                        one => vec![one],
                    };
                    let mut pictures = false;
                    for x in named {
                        let t = self.expr(x, scopes, &mut vec![], line);
                        let of = match t.as_ref().map(plain) {
                            Some(Type::List(i)) => Some(plain(i).clone()),
                            other => other.cloned(),
                        };
                        // A picture is looked at; one inside a record would
                        // be the path of a file, and a recording is not
                        // heard. All else is read as words.
                        let hidden = |t: &Type| {
                            !matches!(t, Type::Image)
                                && crate::reuse::holds_file(self.f, t, &mut vec![])
                        };
                        if let Some(t) = t.as_ref().filter(|_| of.as_ref().is_some_and(hidden)) {
                            self.err(
                                line,
                                format!(
                                    "`with {src}` holds {}: a judge is shown pictures (`Image`, `Url`) one by one or as a list of them, and what can be read as words. Name the picture itself, or say in a text what the file holds",
                                    article(t)
                                ),
                            );
                            return;
                        }
                        pictures |= t.is_none_or(|t| self.may_be_a_picture(x, &t, scopes, line));
                    }
                    if pictures {
                        // One that is shown words alone need not see.
                        for r in by.iter().flat_map(|b| &b.agents).filter(|r| !r.handed) {
                            let Some(a) = self.f.agent(&r.name) else {
                                continue;
                            };
                            if let Some(why) = crate::media::cannot_see(self.f, a) {
                                self.err(
                                    r.line,
                                    format!(
                                        "judge `{}` is shown media (`with {src}`) and {why}",
                                        a.name
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether what a judge is shown may hold a picture: an `Image`, a `Url`,
    /// or a text written in the program that names the file of one. Any other
    /// text is said in words.
    fn may_be_a_picture(&mut self, e: &Expr, t: &Type, scopes: &Scopes, line: usize) -> bool {
        if let Expr::List(items) = e {
            return items.iter().any(|x| {
                let of = self.expr(x, scopes, &mut vec![], line);
                of.is_none_or(|of| self.may_be_a_picture(x, &of, scopes, line))
            });
        }
        if let Expr::Str(parts) = e {
            let said = |p: &Part| matches!(p, Part::Lit(t) if crate::media::named_as(t, &crate::media::IMAGE));
            return parts.last().is_some_and(said);
        }
        let of = match plain(t) {
            Type::List(i) => plain(i),
            other => other,
        };
        matches!(of, Type::Image | Type::Url) || of.is_hole()
    }

    /// `senior(company, effort: "high")` as a value: what it is given is of
    /// the types the agent takes.
    fn agent_made(
        &mut self,
        name: &str,
        args: &[Expr],
        names: &[Option<String>],
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        let agent = self.f.agent(name)?;
        if !self.tests {
            self.settled.agents_held.insert(name.to_string());
        }
        let ordered =
            crate::link::in_order("", args, names, &agent.params).unwrap_or_else(|_| args.to_vec());
        for (x, p) in ordered.iter().zip(&agent.params) {
            let got = self.expr(x, scopes, locals, line);
            self.member(x, &Some(p.ty.clone()), line);
            self.fits(
                &got,
                &p.ty,
                line,
                &format!("`{}`, given to agent `{name}`,", p.name),
            );
        }
        Some(Type::Agent)
    }

    /// What an agent is given, where it is named, is of the types it takes.
    /// A value named there holds an agent.
    fn agent_ref(&mut self, r: &AgentRef, scopes: &Scopes) {
        if r.handed {
            let mut of = Self::lookup(scopes, &[], &r.name);
            for f in &r.path {
                of = self.field(&of, f, r.line);
            }
            // The first or last of a list of agents: a list with none
            // stops the run where the agent is wanted, as `.at(n)` does.
            if of == Some(Type::Optional(Box::new(Type::Agent)))
                && matches!(r.path.last().map(String::as_str), Some("first" | "last"))
            {
                of = Some(Type::Agent);
            }
            if let Some(t) = of.filter(|t| *t != Type::Agent) {
                self.err(
                    r.line,
                    format!(
                        "`{}` is {}: where an agent works, an agent is named, or a value that holds one",
                        r.spelled(),
                        article(&t)
                    ),
                );
            }
            return;
        }
        // One name, one thing: a value that holds an agent is not named
        // like an agent of the program.
        if Self::lookup(scopes, &[], &r.name) == Some(Type::Agent) {
            self.err(
                r.line,
                format!(
                    "`{}` is an agent of the program and, here, a value that holds one: give the value another name",
                    r.name
                ),
            );
        }
        self.settled.agents_named.insert(r.name.clone());
        let agent = self.f.agent(&r.name);
        for (i, x) in r.args.iter().enumerate() {
            let got = self.expr(x, scopes, &mut vec![], r.line);
            if let Some(p) = agent.and_then(|a| a.params.get(i)) {
                self.member(x, &Some(p.ty.clone()), r.line);
                self.fits(
                    &got,
                    &p.ty,
                    r.line,
                    &format!("`{}`, given to agent `{}`,", p.name, r.name),
                );
            }
        }
    }

    fn workflow(&mut self, w: &'a Workflow, scopes: &mut Scopes) {
        // Who performs the tasks below: the first agent named here, or
        // whoever does around it. An agent held as a value is not known.
        let performer = match w.body.agents.first() {
            Some(r) if r.handed => None,
            Some(r) => Some(r.name.clone()),
            None => self.performers.last().cloned().flatten(),
        };
        self.performers.push(performer);
        self.workflow_inner(w, scopes);
        self.performers.pop();
    }

    /// The values a task reads that are files, kept for the engine to show
    /// them to the model; and refused here, where the agent is known, what
    /// its model can never be shown: a recording to a model that is not
    /// sent recordings and has nobody to write them down (`hears:`), a
    /// video to one sent neither pictures nor what is said.
    fn files_read(&mut self, t: &Task, scopes: &Scopes) {
        let mut names = vec![];
        let mut kinds = vec![];
        for n in &t.reads {
            let Some(ty) = Self::lookup(scopes, &[], n) else {
                continue;
            };
            if holds_secret(&ty, self.f) {
                self.err(t.line, format!("task `{}` reads `{n}`, which {} a `Secret`: an agent is told of none. Give it to the tool that needs it, `tools: [send(key: {n})]`", t.name, match ty.solid() {
                    Type::Secret => "is",
                    _ => "holds",
                }));
                continue;
            }
            let files = crate::sent::files_of(n, &ty, self.f);
            if !files.is_empty() {
                names.push((n.clone(), ty));
                kinds.extend(files);
            }
        }
        if names.is_empty() {
            return;
        }
        self.settled
            .files_read
            .entry(format!("{}@{}", t.name, t.line))
            .or_default()
            .extend(names);
        let performer = match &t.by {
            Some(b) if b.handed => None,
            Some(b) => Some(b.name.clone()),
            None => self.performers.last().cloned().flatten(),
        };
        let Some(agent) = performer.and_then(|n| self.f.agent(&n)) else {
            return;
        };
        let crate::seen::Reach::Files(takes) = crate::seen::reach(self.f, agent) else {
            return;
        };
        let hears = agent.hears.is_some();
        for (n, k) in kinds {
            let why = match k {
                Type::Audio if !takes.audio && !hears => Some(format!(
                    "`{n}` is a recording, and the `{}` provider is not sent recordings{}: give `{}` `hears:` an agent that writes down speech (`does: speech_to_text`)",
                    agent.provider,
                    if crate::seen::can_take(&agent.provider).contains(&"audio") {
                        " unless the agent says so (`takes: [audio]`)"
                    } else {
                        ""
                    },
                    agent.name
                )),
                Type::Video if !takes.video && !takes.image && !hears => Some(format!(
                    "`{n}` is a video, and `{}` is sent neither pictures (`takes`) nor what is said (`hears:`)",
                    agent.name
                )),
                _ => None,
            };
            if let Some(mut why) = why {
                // In a record, the task may do with the rest of it.
                if let Some((of, _)) = n.split_once('.') {
                    why.push_str(&format!(
                        ". Or name what else of `{of}` it needs above the task, and leave `{of}` out of its `reads`"
                    ));
                }
                self.err(t.line, format!("task `{}` reads {why}", t.name));
            }
        }
    }

    /// A task given to a model that hears, speaks or draws: what it reads
    /// and what it hands in are those of the model's kind.
    fn media_task(&mut self, t: &Task, scopes: &Scopes) {
        use crate::catalogue::Kind;
        let performer = match &t.by {
            Some(b) if b.handed => None,
            Some(b) => Some(b.name.clone()),
            None => self.performers.last().cloned().flatten(),
        };
        let Some(agent) = performer.and_then(|n| self.f.agent(&n)) else {
            return;
        };
        if let (Some(_), Some(why)) = (&t.quiet, agent.answers_whole()) {
            self.err(
                t.line,
                format!(
                    "task `{}`: `quiet` is how long a model may say nothing while it answers, and it is given to `{}`: {why}",
                    t.name, agent.name
                ),
            );
        }
        let Some(kind) = agent.does else { return };
        let who = format!(
            "task `{}` is given to `{}`, which {}",
            t.name,
            agent.name,
            kind.says()
        );
        for (what, names) in [
            ("tools", &t.tools_of(&agent.name)),
            ("requires", &t.requires),
            ("answer", &t.answer_from),
        ] {
            if !names.is_empty() {
                self.err(
                    t.line,
                    format!(
                        "{who}: it calls no tool, so `{what}: [{}]` has no place here",
                        names.join(", ")
                    ),
                );
            }
        }
        if t.history.is_some() {
            self.err(
                t.line,
                format!("{who}: it holds no conversation, so `history` has no place here"),
            );
        }
        if t.ensures.iter().any(|e| matches!(e, Ensure::Judge(..))) {
            self.err(
                t.line,
                format!("{who}: it cannot judge its own result, so the task's checks are ones the engine computes"),
            );
        }
        let out = plain(&t.out_type);
        // Gone on without where it fails, its value may be none.
        let skips = t.may_be_left();
        let hands_in = |want: &Type, word: &str| {
            let maybe = matches!(out, Type::Optional(t) if skips && **t == *want);
            (out != want && !maybe).then(|| {
                format!(
                    "{who}: it hands in {word} (`-> {}: {}`), not {}",
                    t.out_name,
                    type_name(want),
                    article(&t.out_type)
                )
            })
        };
        let wrong = match kind {
            Kind::Text => None,
            // It performs no task: it is named by a knowledge source or a
            // memory (`index: meaning by it`, `recall by it`).
            Kind::Embedding => Some(format!(
                "{who}: it performs no task; it is named by a knowledge source (`index: meaning by {}`) or a memory (`recall by {}`)",
                agent.name, agent.name
            )),
            Kind::TextToSpeech => hands_in(&Type::Audio, "a recording"),
            Kind::TextToImage => hands_in(&Type::Image, "a picture"),
            // A recording in which nobody speaks: `Text?`, and `none`.
            Kind::SpeechToText if t.out_type == Type::Optional(Box::new(Type::Text)) => None,
            Kind::SpeechToText => hands_in(&Type::Text, "a text"),
        };
        if let Some(why) = wrong {
            self.err(t.line, why);
        }
        if kind == Kind::SpeechToText {
            {
                // The one recording it is given, by name.
                let heard: Vec<&String> = t
                    .reads
                    .iter()
                    .filter(|n| {
                        Self::lookup(scopes, &[], n).is_some_and(|ty| *plain(&ty) == Type::Audio)
                    })
                    .collect();
                if heard.len() != 1 {
                    self.err(
                        t.line,
                        format!(
                            "{who}: it is given one recording, an `Audio`, by `reads: [name]`; this task gives it {}",
                            match heard.len() {
                                0 => "none".to_string(),
                                n => format!(
                                    "{n} ({})",
                                    heard.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
                                ),
                            }
                        ),
                    );
                }
            }
        }
    }

    fn workflow_inner(&mut self, w: &'a Workflow, scopes: &mut Scopes) {
        for r in &w.body.agents {
            self.agent_ref(r, scopes);
        }
        if let Some(s) = &w.body.system {
            self.parts(s, scopes, w.line);
        }
        for h in &w.body.hooks {
            match h {
                Hook::Gate(_, cond, src) => {
                    let t = self.expr(cond, scopes, &mut vec![], w.line);
                    self.boolean(&t, w.line, &format!("`require {src}`"));
                }
                Hook::Before(_, acts) | Hook::After(_, acts) | Hook::OnEvent(_, acts) => {
                    self.actions(acts, scopes, w.line)
                }
                Hook::OnError(acts)
                | Hook::OnCancel(acts)
                | Hook::OnFinalize(acts)
                | Hook::OnFail(acts, _) => self.actions(acts, scopes, w.line),
            }
        }
        self.steps(&w.body.steps, scopes, &w.out_type, &w.name);
        // A workflow that hands out a named value hands out one of its type.
        if let Some(name) = &w.out_name {
            if !crate::ast::ends(&w.body.steps) {
                let got = Self::lookup(scopes, &[], name);
                self.lit = None;
                self.fits(
                    &got,
                    &w.out_type,
                    w.line,
                    &format!("`{name}`, the output of `{}`,", w.name),
                );
            }
        }
    }

    /// The one type a block's `yield`s agree on, if they do.
    fn yielded(types: Vec<Ty>) -> Ty {
        // `none` in one and a value in the others: what may be none.
        let nothing = |t: &Ty| t.as_ref().is_some_and(|t| t.is_nothing());
        if types.iter().any(nothing) && !types.iter().all(nothing) {
            let some = types.into_iter().filter(|t| !nothing(t)).collect();
            return Self::yielded(some).map(|t| match t {
                Type::Optional(_) => t,
                t => Type::Optional(Box::new(t)),
            });
        }
        let known: Option<Vec<&Type>> = types.iter().map(Option::as_ref).collect();
        let known = known?;
        let first = widest(&known).or_else(|| known.first().copied().cloned())?;
        let agree = known.iter().all(|x| compatible(x, &first));
        // One of a few texts in one branch and any text in another: the
        // value is a text, not one of the few.
        let same = types.iter().all(|t| t.as_ref() == Some(&first));
        agree.then(|| if same { first } else { plain(&first).clone() })
    }

    /// The names a task reads of what the program remembers and knows, with
    /// their types; the keys and queries are typed where the task stands.
    fn kept_names(&mut self, t: &Task, scopes: &mut Scopes) -> HashMap<String, Ty> {
        let mut names = HashMap::new();
        for (s, what) in (t.tools_when.iter().map(|s| (s, "tools")))
            .chain(t.without.iter().map(|s| (s, "without")))
        {
            if let Some((e, src)) = &s.when {
                // Which try this is, for its tools.
                let tries = match what {
                    "tools" => attempt_in(scopes),
                    _ => HashMap::new(),
                };
                scopes.push(tries);
                let got = self.expr(e, scopes, &mut vec![], s.line);
                scopes.pop();
                let what = format!("`{what}: [{} when {src}]`", s.name);
                self.fits(&got, &Type::Bool, s.line, &what);
            }
        }
        for r in &t.kept.reads {
            if let Some(w) = &r.when {
                let got = self.expr(w, scopes, &mut vec![], r.line);
                let what = format!("`reads: {} ... when`", r.name);
                self.fits(&got, &Type::Bool, r.line, &what);
            }
            if let Some(ty) = self.recalled(r, scopes, "reads: ") {
                names.insert(r.name.clone(), Some(ty));
            }
        }
        for k in &t.kept.knows {
            if let Some((e, src)) = &k.about {
                let got = self.expr(e, scopes, &mut vec![], k.line);
                self.fits(&got, &Type::Text, k.line, &format!("`about {src}`"));
            }
            if k.of.is_none() && self.f.knowledge_of(&k.source).is_some() {
                names.insert(k.source.clone(), Some(Type::List(Box::new(Type::Text))));
            }
        }
        names
    }

    /// What a task proposes to write: each value is of the field's type.
    fn remembers(&mut self, t: &Task, scopes: &mut Scopes) {
        for r in &t.kept.remembers {
            self.written(r, scopes, "remembers: ");
        }
    }

    /// The subject something is remembered of: a text or a number.
    fn subject(&mut self, key: &Expr, shown: &str, scopes: &mut Scopes, line: usize) {
        let got = self.expr(key, scopes, &mut vec![], line);
        if let Some(g) = &got {
            if !matches!(g.solid(), Type::Text | Type::Int) {
                self.err(
                    line,
                    format!(
                        "`{shown}`: a subject is named by a text or a number, and this is {}",
                        article(g)
                    ),
                );
            }
        }
    }

    /// What is read of a memory or a session: one subject, or several.
    fn recalled(&mut self, r: &KeptRef, scopes: &mut Scopes, how: &str) -> Option<Type> {
        let ty = crate::memory::read_type(self.f, &r.name);
        if let Some((e, src)) = &r.filter {
            scopes.push(HashMap::from([(r.name.clone(), ty.clone())]));
            let got = self.expr(e, scopes, &mut vec![], r.line);
            scopes.pop();
            let what = format!("`{} where {src}`", r.name);
            self.fits(&got, &Type::Bool, r.line, &what);
        }
        if r.similar.is_none() {
            let shown = format!("{how}{}({})", r.name, r.src);
            self.subject(&r.key, &shown, scopes, r.line);
            return ty;
        }
        if !r.any {
            // What the subjects are compared with: a text.
            let got = self.expr(&r.key, scopes, &mut vec![], r.line);
            let what = format!("`{} similar({})`", r.name, r.src);
            self.fits(&got, &Type::Text, r.line, &what);
        }
        ty.map(|t| Type::List(Box::new(t)))
    }

    /// What is proposed to be written: each value is of the field's type.
    fn written(&mut self, r: &Remembers, scopes: &mut Scopes, how: &str) {
        self.subject(
            &r.key,
            &format!("{how}{}({})", r.name, r.src),
            scopes,
            r.line,
        );
        for (field, e, src) in &r.fields {
            let want = match (self.f.memory(&r.name), self.f.session(&r.name)) {
                (Some(m), _) => match &m.ty {
                    Type::Named(base) => self
                        .f
                        .type_decl(base)
                        .and_then(|d| d.fields.iter().find(|(n, _)| n == field))
                        .map(|(_, ty)| ty.clone()),
                    _ => None,
                },
                // A turn in which nothing was called says so.
                (None, Some(_)) if ["calls", "from", "by"].contains(&field.as_str()) => {
                    Some(Type::Optional(Box::new(Type::Text)))
                }
                (None, Some(_)) => Some(Type::Text),
                _ => None,
            };
            let Some(want) = want else { continue };
            self.member(e, &Some(want.clone()), r.line);
            let got = self.expr(e, scopes, &mut vec![], r.line);
            self.fits(
                &got,
                &want,
                r.line,
                &format!("`{field}: {src}`, which `{}` remembers,", r.name),
            );
        }
    }

    /// The key of a lock is held to what its declaration says; how many
    /// values it takes is said in `lock.rs`.
    fn held(&mut self, on: &HoldOn, scopes: &Scopes, line: usize) {
        let params = self.f.lock(&on.lock).map(|l| l.params.clone());
        for (i, a) in on.args.iter().enumerate() {
            let got = self.expr(a, scopes, &mut vec![], line);
            if let Some((name, ty)) = params.as_ref().and_then(|p| p.get(i)) {
                if on.one == Some(i) {
                    let ty = Type::List(Box::new(ty.clone()));
                    self.member(a, &Some(ty.clone()), line);
                    self.fits(
                        &got,
                        &ty,
                        line,
                        &format!("`one of` for `{name}` of `{}`", on.lock),
                    );
                    continue;
                }
                self.member(a, &Some(ty.clone()), line);
                self.fits(&got, ty, line, &format!("`{name}` of `{}`", on.lock));
            }
        }
    }

    fn hold(&mut self, h: &'a Hold, scopes: &mut Scopes, out: &Type, wf: &str) {
        for on in &h.on {
            self.held(on, scopes, h.line);
        }
        if let Some(w) = &h.within {
            self.lasts(&w.how, scopes, h.line, "a lock is waited for");
        }
        // With no name, what it yields is the block's around it.
        if h.bind.is_some() {
            self.yields.push(vec![]);
            self.yield_mix.push(None);
        }
        // Which of several it was, of the type the lock is held by.
        let who = |scopes: &mut Scopes, f: &File| {
            let of = h.on.iter().find_map(|o| Some((o, o.one?)));
            if let (Some(name), Some((on, i))) = (&h.who, of) {
                let ty = f.lock(&on.lock).and_then(|l| l.params.get(i));
                bind(scopes, name, ty.map(|p| p.1.clone()), None);
            }
        };
        match &h.els {
            None => {
                who(scopes, self.f);
                self.steps(&h.steps, scopes, out, wf)
            }
            Some(els) => {
                for (i, b) in [&h.steps, els].into_iter().enumerate() {
                    scopes.push(HashMap::new());
                    if i == 0 {
                        who(scopes, self.f);
                    }
                    self.steps(b, scopes, out, wf);
                    scopes.pop();
                }
            }
        }
        let Some(name) = &h.bind else {
            return;
        };
        let types = self.yields.pop().unwrap_or_default();
        let mut mixed = self.yield_mix.pop().flatten();
        // A side that yields `none` says that there may be nothing.
        let known: Vec<&Type> = types.iter().flatten().filter(|t| !t.is_nothing()).collect();
        if let Some(first) = known.first() {
            let said = |other: &Type| {
                let (a, b) = (article(first), article(other));
                format!("one `yield` of `{name}` gives {a}, another {b}")
            };
            if let Some(other) = known.iter().find(|t| two_kinds_deep(t, first)) {
                mixed = Some(said(other));
            } else if let Some(other) = known.iter().find(|t| !compatible(t, first)) {
                self.err(h.line, said(other));
            }
        }
        bind(scopes, name, Self::yielded(types), mixed);
    }

    /// `when desk.free < 3 as owner`, `on change desk.free as owner`: what
    /// stands there, and what the run it begins is given.
    fn when_listen(&mut self, w: &Workflow, l: &crate::ast::WhenListen, scopes: &Scopes) {
        let said = format!("`{} {}`", l.word(), l.src);
        let ty = match l.memory(self.f) {
            Some(m) => Some(m.ty.clone()),
            None => {
                let mut inner = scopes.clone();
                inner.push(HashMap::new());
                for q in &l.looks {
                    let of = match &q.key {
                        Some(key) => {
                            self.queue_key(&q.queue, key, scopes, l.line);
                            crate::ast::ITEM_STATUS
                        }
                        None => crate::ast::FIGURES,
                    };
                    bind(&mut inner, &q.bind, Some(Type::Named(of.into())), None);
                }
                self.expr(&l.on, &inner, &mut vec![], l.line)
            }
        };
        if l.holds {
            self.boolean(&ty, l.line, &said);
        }
        for (i, p) in w.params.iter().enumerate() {
            match (&ty, i == 0 && !l.holds) {
                (Some(ty), true) if p.default.is_none() || p.ty == *ty => {
                    if p.ty != *ty {
                        let (is, wants) =
                            (crate::expr::type_name(ty), crate::expr::type_name(&p.ty));
                        self.err(l.line, format!("{said}: the first input of `{}` is given what changed, which is of type `{is}`, and `{}` is `{wants}`", w.name, p.name));
                    }
                }
                (None, true) => {}
                _ if p.default.is_none() => {
                    let given = match l.holds {
                        true => "a run it begins is given no inputs",
                        false => "a run it begins is given what changed and nothing else",
                    };
                    self.err(l.line, format!("{said}: {given}, so `{}` of `{}` needs a default. The run reads what it needs itself", p.name, w.name));
                }
                _ => {}
            }
        }
    }

    /// `require note != none` in a task: true or false, and past it known.
    fn holds_past(&mut self, on: &Expr, src: &str, line: usize, scopes: &mut Scopes) {
        let got = self.expr(on, scopes, &mut vec![], line);
        self.boolean(&got, line, &format!("`require {src}`"));
        let known = self.known(on, true, scopes, &[]);
        if let Some(here) = scopes.last_mut() {
            here.extend(known);
        }
    }

    /// What a task requires that fails the step, or that is waited for.
    fn needs(&mut self, needs: &'a [Step], scopes: &mut Scopes, out: &Type, wf: &str) {
        for s in needs {
            match s {
                Step::Ensure(Ensure::Expr(on, src, says), line, ..) => {
                    self.holds_past(on, src, *line, scopes);
                    self.parts(says.as_deref().unwrap_or(&[]), scopes, *line);
                }
                s => self.step(s, scopes, out, wf),
            }
        }
    }

    /// One of the people a question is for: a name, or a list of them.
    fn asked_of(&mut self, role: &str, p: &crate::ast::AskedOf, scopes: &mut Scopes, line: usize) {
        let Some(e) = &p.who else { return };
        let got = self.expr(e, scopes, &mut vec![], line);
        // Nobody named would be anybody of the role: that is said.
        if let (false, Some(Type::Optional(_))) = (p.not, &got) {
            self.err(
                line,
                format!(
                    "`{0}` may be none, and then nobody is named: say who is asked instead, `{0} ?? \"{1}\"` for anyone who is `{1}`, or a person's name",
                    p.src, role
                ),
            );
            return;
        }
        let bare = |t: &Type| match t {
            Type::Optional(t) => (**t).clone(),
            t => t.clone(),
        };
        match got.as_ref().map(bare) {
            None | Some(Type::Text) => {}
            Some(Type::List(t)) if *t == Type::Text => {}
            Some(t) => self.err(
                line,
                format!(
                    "`{}` is {}: who is asked is a name, or a list of names",
                    p.src,
                    article(&t)
                ),
            ),
        }
    }

    fn steps(&mut self, steps: &'a [Step], scopes: &mut Scopes, out: &Type, wf: &str) {
        for s in steps {
            self.wf = wf.to_string();
            self.step(s, scopes, out, wf);
            // What the agents of its tasks did is there to be read from here.
            for did in crate::work::tasks_of(s) {
                if self.f.asked.contains(did.name) {
                    let key = crate::expr::work_key(did.name);
                    let here = scopes.last_mut().unwrap();
                    here.insert(key, Some(did.ty()));
                }
            }
        }
    }

    /// The steps of a loop, read in a scope of their own that begins with
    /// `before`: what a round yields, and the mark it carries.
    ///
    /// `previous(name)` may read a name that is made further down, by a step
    /// that does not say its type (`run`, `x = for`, `let`): it is known once
    /// they have all been read, and they are then read again, knowing it.
    fn rounds(
        &mut self,
        steps: &[Step],
        before: HashMap<String, Ty>,
        scopes: &mut Scopes,
        read: &mut dyn FnMut(&mut Self, &mut Scopes),
    ) -> (Ty, Option<String>) {
        let place = steps.as_ptr() as usize;
        let at = scopes.len();
        let (errs, told) = (self.errs.len(), told());
        loop {
            let mut scope = before.clone();
            for (n, t) in self.learned.get(&place).into_iter().flatten() {
                scope.insert(crate::expr::previous_key(n), Some(t.clone()));
            }
            scopes.push(scope);
            self.yields.push(vec![]);
            self.yield_mix.push(None);
            let asked = self.unknown.len();
            read(self, scopes);
            let made = Self::yielded(self.yields.pop().unwrap_or_default());
            let mix = self.yield_mix.pop().flatten();
            let known = scopes.pop().unwrap_or_default();
            let mut new = false;
            let mut wanted = self.unknown.split_off(asked);
            wanted.retain(|(of, n)| {
                if *of != at {
                    return true;
                }
                if let Some(Some(t)) = known.get(n).filter(|t| settled(t)) {
                    let t = match t {
                        Type::Optional(_) => t.clone(),
                        t => Type::Optional(Box::new(t.clone())),
                    };
                    let here = self.learned.entry(place).or_default();
                    new |= here.insert(n.clone(), t).is_none();
                }
                false
            });
            if !new {
                self.unknown.extend(wanted);
                return (made, mix);
            }
            // What was said of the first reading is said again by the next.
            self.errs.truncate(errs);
            forget(told);
            (self.lit, self.one_mix) = (None, None);
        }
    }

    fn step(&mut self, s: &'a Step, scopes: &mut Scopes, out: &Type, wf: &str) {
        match s {
            Step::Task(t) => {
                if let Some(places) = self.stands.get_mut(&t.name) {
                    places.insert(t as *const Task as usize, scopes.clone());
                }
                // What its `require`s ask is known to hold inside it, and
                // there alone.
                scopes.push(HashMap::new());
                let mut from = 0;
                for u in &t.unless {
                    self.needs(&t.needs[from..u.after], scopes, out, wf);
                    from = u.after;
                    self.holds_past(&u.on, &u.src, u.line, scopes);
                }
                self.needs(&t.needs[from..], scopes, out, wf);
                let to = t.hands.iter().flat_map(|h| &h.to);
                for by in t.by.iter().chain(to) {
                    self.agent_ref(by, scopes);
                }
                for (role, p) in t.hands.iter().flat_map(|h| h.named()) {
                    self.asked_of(role, p, scopes, t.line);
                }
                if let Some(b) = t.best.as_ref().filter(|b| !b.by.handed) {
                    self.settled.agents_named.insert(b.by.name.clone());
                }
                self.media_task(t, scopes);
                self.files_read(t, scopes);
                // What it reads of memory, sessions and knowledge: the
                // keys are read here, the names are the task's own.
                let kept_names = self.kept_names(t, scopes);
                let kept_pushed = !kept_names.is_empty();
                if kept_pushed {
                    scopes.push(kept_names);
                }
                // `{checks}` and, in a `repeat`, `{rounds}`: what the
                // engine tells the task, as texts its goal may place.
                let mut said = HashMap::new();
                for (name, there) in [
                    ("checks", !t.ensures.is_empty()),
                    ("rounds", scopes.iter().any(|sc| sc.contains_key("round"))),
                ] {
                    if there && !scopes.iter().any(|sc| sc.contains_key(name)) {
                        said.insert(name.to_string(), Some(Type::Text));
                    }
                }
                said.extend(attempt_in(scopes));
                scopes.push(said);
                self.parts(&t.goal, scopes, t.line);
                scopes.pop();
                if let Some((said, src)) = &t.history {
                    let got = self.expr(said, scopes, &mut vec![], t.line);
                    if let Some(why) = got.and_then(|t| crate::history::problem(&t, self.f)) {
                        self.err(t.line, format!("`history: {src}`: {why}"));
                    }
                }
                if let Some((which, src)) = &t.conversation {
                    let got = self.expr(which, scopes, &mut vec![], t.line);
                    let want = Type::Optional(Box::new(Type::Text));
                    self.fits(&got, &want, t.line, &format!("`conversation: {src}`"));
                }
                if let Some(sys) = &t.system {
                    self.parts(sys, scopes, t.line);
                }
                if let Some(b) = &t.best {
                    self.parts(&b.prompt, scopes, b.line);
                }
                if let Some(acts) = &t.on_fail {
                    self.actions(acts, scopes, t.line);
                }
                for x in &t.fixed {
                    let takes = self.f.contract(&x.tool);
                    for (name, e) in &x.args {
                        let got = self.expr(e, scopes, &mut vec![], x.line);
                        let want = takes.and_then(|c| c.inputs.iter().find(|(n, _)| n == name));
                        if let Some((_, want)) = want {
                            self.member(e, &Some(want.clone()), x.line);
                            let what = format!("`{name}`, given to `{}`,", x.tool);
                            self.fits(&got, want, x.line, &what);
                        }
                    }
                }
                if let Some((example, src)) = &t.example {
                    let got = self.expr(example, scopes, &mut vec![], t.line);
                    self.fits(&got, &t.out_type, t.line, &format!("`example: {src}`"));
                }
                scopes.push(HashMap::from([
                    (WORKED_OUT.to_string(), Some(Type::Text)),
                    (t.out_name.clone(), Some(t.out_type.clone())),
                ]));
                if let Some(w) = &t.within {
                    self.lasts(&w.how, scopes, t.line, "an attempt may take");
                }
                if let Some(w) = &t.quiet {
                    self.lasts(&w.how, scopes, t.line, "an attempt may say nothing");
                }
                for (fix, src) in &t.fixes {
                    let got = self.expr(fix, scopes, &mut vec![], t.line);
                    // A fix on one of a few texts works on it as a text
                    // (`out.lower.trim`, `out.map(x => x.trim)` for a
                    // list); the choices are held after it. A text
                    // written out is held now, and another kind of
                    // choice is never one of these.
                    self.member(fix, &Some(t.out_type.clone()), t.line);
                    self.written_in(fix, &t.out_type, scopes, &[], t.line);
                    let want = match (&got, as_text(&t.out_type)) {
                        (Some(g), Some(text)) if !two_kinds_deep(g, &t.out_type) => text,
                        _ => t.out_type.clone(),
                    };
                    self.fits(
                        &got,
                        &want,
                        t.line,
                        &format!("`fix: {src}`, which stands for `{}`,", t.out_name),
                    );
                }
                for en in &t.ensures {
                    self.ensure(en, scopes, t.line);
                }
                self.remembers(t, scopes);
                scopes.pop();
                if kept_pushed {
                    scopes.pop();
                }
                scopes.pop();
                bind(scopes, &t.out_name, Some(t.out_type.clone()), None);
            }
            Step::Workflow(w) => {
                let mut own = HashMap::new();
                for p in &w.params {
                    if let Some(d) = &p.default {
                        self.member(d, &Some(p.ty.clone()), w.line);
                        let got = self.expr(d, scopes, &mut vec![], w.line);
                        self.fits(
                            &got,
                            &p.ty,
                            w.line,
                            &format!("`{}`, an input of `{}`,", p.name, w.name),
                        );
                    }
                    own.insert(p.name.clone(), Some(p.ty.clone()));
                }
                scopes.push(own);
                for r in &w.body.requires {
                    let got = self.expr(&r.on, scopes, &mut vec![], r.line);
                    self.boolean(&got, r.line, &format!("`require {}`", r.src));
                    let says = self.expr(&r.says, scopes, &mut vec![], r.line);
                    self.fits(&says, &Type::Text, r.line, "what a `require` says");
                }
                if let Some((e, c)) = w.body.budget.as_ref().and_then(|b| b.worked_out()) {
                    let got = self.expr(e, scopes, &mut vec![], c.line);
                    self.fits(&got, &Type::Money, c.line, "the `cost` of a budget");
                }
                self.workflow(w, scopes);
                scopes.pop();
                if let Some(n) = &w.out_name {
                    bind(scopes, n, Some(w.out_type.clone()), None);
                }
            }
            Step::Run(r) => {
                let target = self.f.workflow(&r.target);
                for (role, p) in crate::ast::named_in(&r.whom) {
                    self.asked_of(role, p, scopes, r.line);
                }
                for (i, a) in r.args.iter().enumerate() {
                    // What goes to an `Agent` input names an agent,
                    // given what that agent takes.
                    if let Some(agent) = r.agents.get(i).and_then(|x| x.as_ref()) {
                        self.agent_ref(agent, scopes);
                        continue;
                    }
                    let got = self.expr(a, scopes, &mut vec![], r.line);
                    if let Some(p) = target.and_then(|t| t.params.get(i)) {
                        self.member(a, &Some(p.ty.clone()), r.line);
                        self.fits(
                            &got,
                            &p.ty,
                            r.line,
                            &format!("`{}`, given to `run {}`,", p.name, r.target),
                        );
                    }
                }
                // A spawned run hands back its id, not its result.
                let made = if r.background {
                    Some(Type::Text)
                } else {
                    target.map(|t| t.out_type.clone())
                };
                bind(scopes, &r.out_name, made, None);
            }
            Step::Ask(a) => {
                if let Some(places) = self.stands.get_mut(&a.out_name) {
                    places.insert(a as *const _ as usize, scopes.clone());
                }
                self.pressing(&a.press, scopes, a.line);
                for (role, p) in a.named() {
                    self.asked_of(role, p, scopes, a.line);
                }
                if let Some(e) = &a.show {
                    let of = self.expr(e, scopes, &mut vec![], a.line);
                    self.unsaid(&of, a.line, "a question");
                }
                if let Some(e) = &a.draft {
                    self.draft_of(a, e, scopes);
                }
                if let Some((_, acts)) = &a.timeout {
                    self.actions(acts, scopes, a.line);
                }
                if !a.ensures.is_empty() {
                    // They hold an answer that is given: one that may be
                    // declined is there when they are asked.
                    scopes.push(Default::default());
                    let given = match &a.out_type {
                        Type::Optional(t) => (**t).clone(),
                        t => t.clone(),
                    };
                    bind(scopes, &a.out_name, Some(given), None);
                    for (en, line) in &a.ensures {
                        self.ensure(en, scopes, *line);
                    }
                    scopes.pop();
                }
                bind(scopes, &a.out_name, Some(a.out_type.clone()), None);
            }
            Step::For(f) => {
                let item = match self.expr(&f.iter, scopes, &mut vec![], f.line) {
                    Some(Type::List(inner)) => Some(*inner),
                    Some(Type::Map(_)) if f.coming => {
                        self.err(f.line, "`as it comes` goes through a list or the pieces of a text: what a map holds is known once it is whole".into());
                        None
                    }
                    // A map: each key with its value, `for (k, v) in m`.
                    Some(Type::Map(inner)) => Some(Type::Tuple(vec![Type::Text, *inner])),
                    Some(other) => {
                        self.err(
                            f.line,
                            format!(
                                "`for {} in ...` goes through a list, and this is {}{}",
                                f.var,
                                article(&other),
                                match other {
                                    Type::Json => ": `.items` is what it lists",
                                    _ => "",
                                }
                            ),
                        );
                        None
                    }
                    None => None,
                };
                if let Some(k) = &f.first {
                    let got = self.expr(k, scopes, &mut vec![], f.line);
                    self.fits(&got, &Type::Int, f.line, "how many items `first` waits for");
                }
                if let Some(Width::Of(e, _)) = &f.parallel {
                    let got = self.expr(e, scopes, &mut vec![], f.line);
                    self.fits(
                        &got,
                        &Type::Int,
                        f.line,
                        "how many items `parallel` plays at once",
                    );
                }
                for t in &f.trip {
                    let Width::Of(e, _) = &t.n else { continue };
                    let got = self.expr(e, scopes, &mut vec![], f.line);
                    let (ty, what) = match t.at.is_share() {
                        true => (Type::Number, "the share of the items that fail, of `trip`"),
                        false => (Type::Int, "how many failures `trip` counts to"),
                    };
                    self.fits(&got, &ty, f.line, what);
                }
                if let Some(m) = &f.more {
                    let sig = self.f.signal(&m.signal).map(|s| s.ty.clone());
                    if let Some(item) = &item {
                        self.fits(
                            &sig,
                            item,
                            m.line,
                            &format!("an item of this loop (`and each signal {}`)", m.signal),
                        );
                    }
                    if let Some(c) = &m.cond {
                        let mut inner = scopes.clone();
                        inner.push(HashMap::from([(f.var.clone(), sig)]));
                        let cond = self.expr(c, &inner, &mut vec![], m.line);
                        self.boolean(&cond, m.line, &format!("`where {}`", m.cond_src));
                    }
                    if let Some(MoreUntil::Holds(c, src)) = &m.until {
                        let cond = self.expr(c, scopes, &mut vec![], m.line);
                        self.boolean(&cond, m.line, &format!("`until {src}`"));
                    }
                }
                let over_mix = self.mixed_in(&f.iter, scopes, &[]);
                let before = match f.parallel {
                    None => carried(&f.steps),
                    Some(_) => HashMap::new(),
                };
                let (made, yielded_mix) =
                    self.rounds(&f.steps, before, scopes, &mut |own, scopes| {
                        bind(scopes, &f.var, item.clone(), over_mix.clone());
                        if crate::attributes::of_a_queue(&f.iter) {
                            let ty = Some(crate::attributes::ty(true));
                            bind(scopes, &crate::attributes::key(&f.var), ty, None);
                        }
                        own.steps(&f.steps, scopes, out, wf);
                    });
                if let Some(a) = &f.again {
                    self.again(f, a, (made, yielded_mix), scopes);
                    return;
                }
                let made = made.map(|t| Type::List(Box::new(t)));
                if let Some(b) = &f.bind {
                    bind(scopes, b, made, yielded_mix);
                }
                // The items set aside: where each was, and why.
                if let Some(b) = &f.isolated {
                    bind(scopes, b, Some(set_aside(f.isolated_with)), None);
                }
            }
            Step::Race(r) => {
                self.yields.push(vec![]);
                self.yield_mix.push(None);
                for way in &r.ways {
                    scopes.push(HashMap::new());
                    self.steps(way, scopes, out, wf);
                    scopes.pop();
                }
                let types = self.yields.pop().unwrap_or_default();
                let mix = self.yield_mix.pop().flatten();
                let mix = self.alike(&types, r.line, "one way of this `race`", &r.bind, mix);
                match &r.bind {
                    Some(b) => bind(scopes, b, Self::yielded(types), mix),
                    None => self.handed_on(types, mix),
                }
                if let Some(b) = &r.isolated {
                    bind(scopes, b, Some(set_aside(r.isolated_with)), None);
                }
            }
            Step::Stages(g) => self.stages(g, scopes, out, wf),
            Step::Go(go) => {
                if let Some(g) = self.stands_in.last().copied() {
                    let said = format!("go to {}", go.to);
                    self.goes_with(g, &go.to, &go.args, scopes, go.line, &said);
                }
            }
            Step::Listen(l) => {
                for (t, _) in l.timeout.iter().chain(&l.quiet) {
                    self.lasts(t, scopes, l.line, "it listens for");
                }
                let mut round = HashMap::from([("round".to_string(), Some(Type::Int))]);
                // What was heard so far has the type of the whole, which the
                // first reading finds and the second goes by.
                let (errs, told) = (self.errs.len(), told());
                let lists = |t: Type| Type::List(Box::new(t));
                let mut found: (Ty, Option<String>) = (None, None);
                for second in [false, true] {
                    if second {
                        self.errs.truncate(errs);
                        forget(told);
                        (self.lit, self.one_mix) = (None, None);
                    }
                    if let Some(b) = &l.bind {
                        round.insert(b.clone(), found.0.clone().map(lists));
                    }
                    scopes.push(round.clone());
                    self.yields.push(vec![]);
                    self.yield_mix.push(None);
                    for ear in &l.ears {
                        scopes.push(HashMap::new());
                        self.steps(&ear.steps, scopes, out, wf);
                        scopes.pop();
                    }
                    scopes.pop();
                    let types = self.yields.pop().unwrap_or_default();
                    let mix = self.yield_mix.pop().flatten();
                    let what = "one signal of this `listen`";
                    let mix = self.alike(&types, l.line, what, &l.bind, mix);
                    found = (Self::yielded(types), mix);
                    // Read once, where nothing reads what was heard so far.
                    if found.0.is_none() || l.bind.is_none() {
                        break;
                    }
                }
                let all = found.0.map(lists);
                if let Some((until, src)) = &l.until {
                    if let Some(b) = &l.bind {
                        round.insert(b.clone(), all.clone());
                    }
                    scopes.push(round);
                    let cond = self.expr(until, scopes, &mut vec![], l.line);
                    self.boolean(&cond, l.line, &format!("`until {src}`"));
                    scopes.pop();
                }
                if let Some(b) = &l.bind {
                    bind(scopes, b, all, found.1);
                }
            }
            Step::If(i) => {
                let cond = self.expr(&i.cond, scopes, &mut vec![], i.line);
                self.boolean(&cond, i.line, &format!("`if {}`", i.src));
                self.yields.push(vec![]);
                self.yield_mix.push(None);
                for (branch, when) in [(&i.then, true), (&i.els, false)] {
                    // `if note != none { ... }`: in there, `note` is there.
                    let known = self.known(&i.cond, when, scopes, &[]);
                    scopes.push(known.into_iter().collect());
                    self.steps(branch, scopes, out, wf);
                    scopes.pop();
                }
                // `if note == none { fail "..." }`: past it, `note` is
                // there, since the run does not go on without it.
                for (branch, when) in [(&i.then, false), (&i.els, true)] {
                    if Self::leaves(branch) {
                        let known = self.known(&i.cond, when, scopes, &[]);
                        if let Some(here) = scopes.last_mut() {
                            here.extend(known);
                        }
                    }
                }
                let types = self.yields.pop().unwrap_or_default();
                let mix = self.yield_mix.pop().flatten();
                // Both branches must hand out the same kind of thing. An
                // `if` the engine wrote for a `match` is spoken of as
                // what was written.
                let what = if matches!(i.cond, Expr::Match(_, _, Some(_))) {
                    "one arm of this `match`"
                } else {
                    "one branch of this `if`"
                };
                let mix = self.alike(&types, i.line, what, &i.bind, mix);
                match &i.bind {
                    Some(b) => bind(scopes, b, Self::yielded(types), mix),
                    None => self.handed_on(types, mix),
                }
            }
            Step::Repeat(r) => {
                if let Width::Of(e, _) = &r.max {
                    let got = self.expr(e, scopes, &mut vec![], r.line);
                    self.fits(&got, &Type::Int, r.line, "how many rounds `up to` allows");
                }
                let mut round = carried(&r.steps);
                round.insert("round".to_string(), Some(Type::Int));
                // `found = repeat until answer != none { ... yield answer }`:
                // the loop ends on an answer, so `found` is one.
                let handed = handed_at_its_end(&r.steps);
                let mut sure: Option<Type> = None;
                let (made, yielded_mix) =
                    self.rounds(&r.steps, round, scopes, &mut |own, scopes| {
                        own.steps(&r.steps, scopes, out, wf);
                        let cond = own.expr(&r.until, scopes, &mut vec![], r.line);
                        own.boolean(&cond, r.line, &format!("`until {}`", r.src));
                        let known = own.known(&r.until, true, scopes, &[]);
                        sure = known
                            .into_iter()
                            .find(|(n, _)| handed == Some(n.as_str()))
                            .and_then(|(_, t)| t);
                    });
                if let Some(b) = &r.bind {
                    if let (Some(t), Some(Type::Optional(_))) = (&sure, &made) {
                        if !matches!(t, Type::Optional(_)) {
                            self.surely.insert(b.clone());
                        }
                    }
                    bind(scopes, b, sure.or(made), yielded_mix);
                }
            }
            Step::WaitHeld(w) => {
                self.lasts(&w.long, scopes, w.line, "it is waited for");
                let mut inner = scopes.clone();
                inner.push(HashMap::new());
                for l in &w.looks {
                    if let (Some(key), Some(_)) = (&l.key, &w.connect) {
                        self.subject(key, &format!("connect {} for ...", l.queue), scopes, w.line);
                        bind(&mut inner, &l.bind, Some(Type::Bool), None);
                        continue;
                    }
                    if let (Some(key), Some(m)) = (&l.key, self.f.memory(&l.queue)) {
                        self.subject(key, &format!("{}(...)", l.queue), scopes, w.line);
                        let ty = Type::Optional(Box::new(m.ty.clone()));
                        bind(&mut inner, &l.bind, Some(ty), None);
                        continue;
                    }
                    if let (Some(which), Some(_)) = (&l.key, self.f.workflow(&l.queue)) {
                        self.which_run(&l.queue, which, scopes, w.line);
                        let ty = Type::Named(crate::others::type_name(&l.queue));
                        bind(&mut inner, &l.bind, Some(ty), None);
                        continue;
                    }
                    let of = match &l.key {
                        Some(key) => {
                            self.queue_key(&l.queue, key, scopes, w.line);
                            crate::ast::ITEM_STATUS
                        }
                        None => crate::ast::FIGURES,
                    };
                    bind(&mut inner, &l.bind, Some(Type::Named(of.into())), None);
                }
                let cond = self.expr(&w.cond, &inner, &mut vec![], w.line);
                self.boolean(&cond, w.line, &format!("`{}`", w.shown()));
                if let Some(why) = w.connect.as_ref().and_then(|c| c.why.as_ref()) {
                    self.parts(why, scopes, w.line);
                }
                if let Some(b) = &w.out_name {
                    bind(scopes, b, Some(Type::Bool), None);
                }
            }
            Step::WaitSignal(w) => {
                self.lasts(&w.long, scopes, w.line, "it is waited for");
                let of = |signal: &str| self.f.signal(signal).map(|s| s.ty.clone());
                let all: Vec<(&str, Ty)> = w.each().map(|(s, n)| (n, of(s))).collect();
                if let Some(c) = &w.cond {
                    let mut inner = scopes.clone();
                    for (name, sig) in &all {
                        inner.push(came(name, sig.clone()));
                    }
                    let cond = self.expr(c, &inner, &mut vec![], w.line);
                    self.boolean(&cond, w.line, &format!("`where {}`", w.cond_src));
                }
                for (name, sig) in all {
                    let sig = match w.open {
                        true => sig,
                        false => sig.map(|t| Type::Optional(Box::new(t))),
                    };
                    bind(scopes, name, sig, None);
                    let ty = Some(crate::attributes::ty(w.open));
                    bind(scopes, &crate::attributes::key(name), ty, None);
                }
            }
            Step::Follow(f) => {
                self.steps(&f.look, scopes, out, wf);
                let cond = self.expr(&f.until, scopes, &mut vec![], f.line);
                self.boolean(&cond, f.line, &format!("`until {}`", f.until_src));
                if let Some(w) = &f.wake {
                    if let Some(c) = &w.cond {
                        let sig = self.f.signal(&w.signal).map(|s| s.ty.clone());
                        let mut inner = scopes.clone();
                        inner.push(came(&w.bind, sig));
                        let cond = self.expr(c, &inner, &mut vec![], f.line);
                        self.boolean(&cond, f.line, &format!("`where {}`", w.cond_src));
                    }
                }
                scopes.push(HashMap::new());
                self.steps(&f.steps, scopes, out, wf);
                scopes.pop();
            }
            Step::Watch(w) => {
                self.steps(&w.look, scopes, out, wf);
                let item = match scopes.iter().rev().find_map(|s| s.get("seen_now")) {
                    Some(Some(Type::List(t))) => Some((**t).clone()),
                    _ => None,
                };
                let mut inner = scopes.clone();
                inner.push(HashMap::from([(w.item.clone(), item)]));
                self.expr(&w.key, &inner, &mut vec![], w.line);
                let got = self.expr(&w.value, &inner, &mut vec![], w.line);
                if let Some(sig) = self.f.signal(&w.signal) {
                    self.usual_in(&w.value, &sig.ty, w.line);
                    self.fits(
                        &got,
                        &sig.ty,
                        w.line,
                        &format!("what the watch emits as `{}`", w.signal),
                    );
                }
                bind(scopes, "sent", Some(Type::Int), None);
            }
            Step::Seq(list) => self.steps(list, scopes, out, wf),
            Step::Hold(h) => self.hold(h, scopes, out, wf),
            Step::Undo(u) => {
                // Why it is played, for a program with no such names of its own.
                let why = [
                    (crate::failure::REASON, Type::Text),
                    (crate::failure::STOPPED, Type::Bool),
                ];
                let own = |n: &str| scopes.iter().any(|s| s.contains_key(n));
                scopes.push(
                    why.into_iter()
                        .filter(|(n, _)| !own(n))
                        .map(|(n, t)| (n.to_string(), Some(t)))
                        .collect(),
                );
                self.steps(&u.steps, scopes, out, wf);
                scopes.pop();
            }
            Step::Made(u) if u.what == Making::Talk => {
                if let Some(key) = u.args.get(1) {
                    let shown = crate::talk::shown(u).unwrap_or_default();
                    self.subject(key, &shown, scopes, u.line);
                }
                bind(scopes, &u.name, u.ty(), None)
            }
            Step::Made(u) => {
                if let Some(seed) = u.seed() {
                    let got = self.expr(seed, scopes, &mut vec![], u.line);
                    if !matches!(got.as_ref().map(bare), Some(Type::Int)) {
                        let what = "the `seed` of `random`, an Int or a Text,";
                        self.fits(&got, &Type::Text, u.line, what);
                    }
                }
                if let Some(list) = u.of_list() {
                    let got = self.expr(list, scopes, &mut vec![], u.line);
                    if u.what == Making::Least {
                        self.people_listed(&got, u.what.word(), u.line);
                    }
                    let ty = match &got {
                        Some(Type::List(i)) => Some((**i).clone()),
                        Some(t) if !t.is_hole() => {
                            let m = format!(
                                "`{}` gives one of a list, not of {}{}",
                                u.what.word(),
                                article(t),
                                match u.what {
                                    Making::Chance | Making::Seeded =>
                                        ": `random(team)`, or a number between two, `random(1, 6)`",
                                    _ => ": `in_turn(team)`",
                                }
                            );
                            self.err(u.line, m);
                            None
                        }
                        _ => None,
                    };
                    bind(scopes, &u.name, ty, None);
                    return;
                }
                if let Some(list) = u.some_of() {
                    let got = self.expr(list, scopes, &mut vec![], u.line);
                    self.people_listed(&got, u.what.word(), u.line);
                    bind(scopes, &u.name, got, None);
                    return;
                }
                if let (Making::Worked, Some(e)) = (u.what, u.args.first()) {
                    let got = self.expr(e, scopes, &mut vec![], u.line);
                    self.people_listed(&got, u.what.word(), u.line);
                    if let Some(e) = u
                        .args
                        .get(1)
                        .filter(|e| !matches!(e, Expr::Lit(serde_json::Value::Null)))
                    {
                        let got = self.expr(e, scopes, &mut vec![], u.line);
                        self.fits(&got, &Type::Text, u.line, "the step `worked` counts (`of`)");
                        if let Some(m) = crate::staff::no_step(self.f, e) {
                            self.err(u.line, m);
                        }
                    }
                }
                let ends = match u.what {
                    Making::Chance => &u.args[..],
                    Making::Seeded => &u.args[1..],
                    _ => &[],
                };
                if !u.keys.is_empty() {
                    for (e, what) in u.args.iter().zip(["the text", "the mark"]) {
                        let got = self.expr(e, scopes, &mut vec![], u.line);
                        let what = format!("{what} that `{}` is given", u.what.word());
                        self.fits(&got, &Type::Text, u.line, &what);
                    }
                }
                if let (Making::Setting, Some(e)) = (u.what, u.args.get(1)) {
                    let got = self.expr(e, scopes, &mut vec![], u.line);
                    let what = "what stands for a variable that is not set";
                    self.fits(&got, &Type::Text, u.line, what);
                }
                for (e, end) in ends.iter().zip(["first", "last"]) {
                    let got = self.expr(e, scopes, &mut vec![], u.line);
                    self.fits(
                        &got,
                        &Type::Int,
                        u.line,
                        &format!("the {end} number `random` may draw"),
                    );
                }
                bind(scopes, &u.name, u.ty(), None)
            }
            Step::Let(name, e, line, ty) => {
                let got = self.expr(e, scopes, &mut vec![], *line);
                if let Some(set) = crate::accounts::set_of_key(name) {
                    let what = format!("`connect {set} with ...`: what it is given");
                    self.fits(&got, &Type::Secret, *line, &what);
                    return;
                }
                let got = self.apart(name, got, *line);
                if let Some(t) = ty {
                    // `[k, "zzz"]`, `ks + ["zzz"]`: what is written out
                    // in it is held now, whatever stands beside it.
                    self.written_in(e, t, scopes, &[], *line);
                    self.mix_for(e, t);
                    self.usual_in(e, t, *line);
                    self.as_it_runs = true;
                    self.fields_for(e, t, *line);
                    self.as_it_runs = false;
                    if let Some(n) = self.open_name(t.solid()) {
                        self.unexpected(spelled(e), &n, *line);
                    }
                }
                let (two, texts) = if ty.is_none() {
                    let texts = self.texts_mark(e, scopes, &[]);
                    (self.mixed_in(e, scopes, &[]), texts)
                } else {
                    (None, None)
                };
                let got = match ty {
                    // Held to its type when the run gets there. For one
                    // of a few texts this is the way in from any text:
                    // written out, it is checked now; worked out, then.
                    Some(t) => {
                        if let Some(g) = &got {
                            // Through lists: `List<Kind>` from a list.
                            // And through what may be none: `Kind?`.
                            let (mut ig, mut it) = (g, t);
                            loop {
                                match (ig, it) {
                                    (Type::List(x), Type::List(y)) => (ig, it) = (x, y),
                                    (_, Type::Optional(y)) if !ig.is_nothing() => {
                                        it = y;
                                        if let Type::Optional(x) = ig {
                                            ig = x;
                                        }
                                    }
                                    _ => break,
                                }
                            }
                            let to_few = choices_of(it).is_some();
                            // Written out, or one of a few already: held
                            // now, like anywhere else.
                            let few = self.few.as_ref().is_some_and(|(k, _)| k == it);
                            if to_few && (few || self.lit.is_some() || choices_of(ig).is_some()) {
                                self.fits(&got, t, *line, &format!("`{name}`"));
                            }
                            let via_text = to_few
                                && matches!(
                                    plain(ig),
                                    Type::Text
                                        | Type::Url
                                        | Type::Audio
                                        | Type::Image
                                        | Type::Video
                                        | Type::Document
                                        | Type::Model3D
                                        | Type::File
                                );
                            let ends = |k: Type| *plain(it) == k || *plain(ig) == k;
                            let hidden = *plain(it) == Type::Json && holds_secret(ig, self.f);
                            if hidden || (ends(Type::Secret) && !compatible(g, t)) {
                                self.fits(&got, t, *line, &format!("`{name}`"));
                            } else {
                                self.unnamed(g, t, *line);
                                if !via_text && !compatible(g, t) {
                                    self.err(
                                        *line,
                                        format!(
                                            "`{name}` is said to be {}, and is given {}",
                                            article(t),
                                            article(g)
                                        ),
                                    );
                                }
                            }
                        }
                        Some(t.clone())
                    }
                    None => got,
                };
                if let Some(t) = &got {
                    let key = format!("{name}@{line}");
                    self.settled.lets.insert(key, t.clone());
                }
                bind(scopes, name, got, two);
                if let (Some(scope), true) = (scopes.last_mut(), texts.is_some()) {
                    scope.insert(texts_key(name), texts);
                }
                let its = self.expects.get(&(e as *const Expr as usize));
                if let (Some(scope), Some(its), None) = (scopes.last_mut(), its, ty) {
                    scope.insert(known_key(name), Some(Type::Named(its.clone())));
                }
            }
            Step::Say(say) => self.parts(&say.text, scopes, say.line),
            Step::Wait(w) => {
                let what = match w.limit {
                    true => "its steps may take",
                    false => "it waits",
                };
                self.lasts(&w.how, scopes, w.line, what)
            }
            Step::Fail(x) => self.fails(x, scopes),
            Step::Call(c) => {
                if let Some(acts) = &c.on_fail {
                    self.actions(acts, scopes, c.line);
                }
                if let Some(w) = &c.within {
                    self.lasts(&w.how, scopes, c.line, "the call may take");
                }
                if let Some(w) = &c.quiet {
                    self.lasts(&w.how, scopes, c.line, "the call may say nothing");
                }
                // An api's tool says what it takes: held to it here,
                // not on the wire.
                let declared = self.f.contract(&c.tool);
                // What the step says it gets is what the tool says it
                // answers: two words for it could not both be held.
                let said = declared.filter(|_| !c.unread());
                if let Some(out) = said.and_then(|t| t.output.as_ref()) {
                    // Gone on without, its value is `none`.
                    let read = match &c.out_type {
                        Type::Optional(t)
                            if c.on_fail.as_deref().is_some_and(crate::failure::skips) =>
                        {
                            t
                        }
                        t => t,
                    };
                    // A program that ends may be read as all it gives back.
                    let all = crate::reply::is(read)
                        && self.f.asked.contains(crate::reply::REPLY)
                        && (self.f.full_tool(&c.tool))
                            .is_some_and(|full| crate::reply::ends(self.f, &full));
                    if out != read && out != &c.out_type && !all {
                        let read = crate::expr::type_name(&c.out_type);
                        let says = crate::expr::type_name(out);
                        let own = self.of_a_module(&read, &says, &c.tool);
                        self.err(
                            c.line,
                            format!("`call {}` is read as {read}, but the tool's contract says it answers {says}{own}", c.tool),
                        );
                    }
                }
                scopes.push(attempt_in(scopes));
                for (name, x) in &c.args {
                    let got = self.expr(x, scopes, &mut vec![], c.line);
                    if let Some((_, want)) =
                        declared.and_then(|t| t.inputs.iter().find(|(n, _)| n == name))
                    {
                        self.member(x, &Some(want.clone()), c.line);
                        self.fits(
                            &got,
                            want,
                            c.line,
                            &format!("`{name}`, given to `call {}`,", c.tool),
                        );
                    }
                }
                scopes.pop();
                // A call whose every value is written out here is held to
                // the tool's `require`s before anything runs.
                if let Some(t) = declared.filter(|t| !t.guards.is_empty()) {
                    let mut given = serde_json::Map::new();
                    for (name, x) in &c.args {
                        if let Some(v) = spelt(x) {
                            given.insert(name.clone(), v);
                        }
                    }
                    if t.inputs.iter().all(|(n, _)| given.contains_key(n)) {
                        if let Some(why) = crate::expr::guard_failure(&given, t, self.f) {
                            self.err(
                                c.line,
                                format!("`call {}` can never be made: {why}", c.tool),
                            );
                        }
                    }
                }
                bind(scopes, &c.out_name, Some(c.out_type.clone()), None);
            }
            Step::Emit(e) => self.emitted(e, scopes),
            Step::Keep(k) => {
                use crate::ast::{KeepOp, Until};
                for l in k.lates() {
                    if let Some((_, m)) = &l.notify {
                        let got = self.expr(m, scopes, &mut vec![], k.line);
                        self.fits(&got, &Type::Text, k.line, "what `else notify` says");
                    }
                }
                for (signal, v) in k.later_signals() {
                    let ty = self.f.signal(signal).map(|s| s.ty.clone());
                    self.member(v, &ty, k.line);
                    let got = self.expr(v, scopes, &mut vec![], k.line);
                    if let Some(ty) = ty {
                        let what = format!("what `emit {signal}` sends");
                        self.fits(&got, &ty, k.line, &what);
                    }
                }
                let text = Some(Type::Text);
                match &k.op {
                    KeepOp::Note {
                        set,
                        name,
                        value,
                        add,
                        ..
                    } => {
                        let decl = self.f.note_decl(wf, set.as_deref(), name);
                        if let Some(d) = decl {
                            self.member(value, &Some(d.ty.clone()), k.line);
                            let got = self.expr(value, scopes, &mut vec![], k.line);
                            let want = match (&d.ty, add) {
                                // `+=` on a list adds an item or a list.
                                (Type::List(inner), true)
                                    if got
                                        .as_ref()
                                        .is_some_and(|g| !matches!(g, Type::List(_))) =>
                                {
                                    (**inner).clone()
                                }
                                (t, _) => t.clone(),
                            };
                            self.usual_in(value, &want, k.line);
                            self.fits(
                                &got,
                                &want,
                                k.line,
                                &format!("what is written to note `{name}`"),
                            );
                        }
                    }
                    KeepOp::Put {
                        queue,
                        item,
                        reason,
                        ..
                    }
                    | KeepOp::Close {
                        queue,
                        item,
                        reason,
                        ..
                    }
                    | KeepOp::Hand {
                        queue,
                        item,
                        reason,
                        ..
                    } => {
                        if let Some(q) = self.f.queue(queue) {
                            self.member(item, &Some(q.ty.clone()), k.line);
                            let got = self.expr(item, scopes, &mut vec![], k.line);
                            // An item taken from the queue is an item, and
                            // so is one taken from a queue of the same type.
                            let item_of_same = |g: &Option<Type>| match g {
                                Some(Type::Named(n)) => n
                                    .strip_suffix(".item")
                                    .and_then(|qn| self.f.queue(qn))
                                    .is_some_and(|o| o.ty == q.ty),
                                _ => false,
                            };
                            if let Some(w) = k.work() {
                                self.work_types(w, q, scopes, k.line);
                            }
                            // Handed on with its own queue forgotten, it
                            // would stay open there too.
                            if let (KeepOp::Hand { from: None, .. }, Some(Type::Named(n))) =
                                (&k.op, &got)
                            {
                                if let Some(own) = n.strip_suffix(".item").filter(|o| o != queue) {
                                    self.err(
                                        k.line,
                                        format!(
                                            "`hand ... to {queue}`: this is an item of `{own}`, and would be open in both: `hand {own} ... to {queue}` closes it there"
                                        ),
                                    );
                                }
                            }
                            if !item_of_same(&got) {
                                self.fits(
                                    &got,
                                    &q.ty,
                                    k.line,
                                    &format!("what `{}` is given", k.label()),
                                );
                            }
                        }
                        if let Some(r) = reason {
                            let got = self.expr(r, scopes, &mut vec![], k.line);
                            self.fits(&got, &Type::Text, k.line, "a reason");
                        }
                        match until_of(&k.op) {
                            Some(Until::At(e)) => {
                                let got = self.expr(e, scopes, &mut vec![], k.line);
                                if got == Some(Type::Bool) {
                                    self.err(k.line, "an item is put off `until` a day (`until due`), or until a rule holds, by its name: `rule arrived(id: Text) { ... }`, `defer q x until arrived(x.id)`".into());
                                } else {
                                    let what = "`until`, a date or a moment written as a text,";
                                    self.fits(&got, &Type::Text, k.line, what);
                                }
                            }
                            Some(Until::Rule(rule, args)) => {
                                if let Some(r) = self.f.rule(rule) {
                                    for (p, a) in r.params.iter().zip(args) {
                                        self.member(a, &Some(p.ty.clone()), k.line);
                                        let got = self.expr(a, scopes, &mut vec![], k.line);
                                        self.fits(
                                            &got,
                                            &p.ty,
                                            k.line,
                                            &format!("`{}` of rule `{rule}`", p.name),
                                        );
                                    }
                                }
                            }
                            _ => {}
                        }
                        let _ = &text;
                    }
                    KeepOp::Mark { queue, item, work } => {
                        if let Some(q) = self.f.queue(queue) {
                            self.item_fits(q, item, scopes, k.line, &k.label());
                            self.work_types(work, q, scopes, k.line);
                        }
                    }
                    KeepOp::Refuse {
                        queue,
                        item,
                        reason,
                    } => {
                        if let Some(q) = self.f.queue(queue) {
                            self.item_fits(q, item, scopes, k.line, &k.label());
                        }
                        let got = self.expr(reason, scopes, &mut vec![], k.line);
                        self.fits(&got, &Type::Text, k.line, "a reason");
                    }
                    KeepOp::Show { value } => {
                        // `wf` may be one nested in the workflow that shows.
                        let ty = self
                            .f
                            .workflow(&self.wf)
                            .or_else(|| self.f.workflow(wf))
                            .and_then(|w| w.body.shows.clone());
                        if let Some((ty, _)) = ty {
                            self.member(value, &Some(ty.clone()), k.line);
                            let got = self.expr(value, scopes, &mut vec![], k.line);
                            self.fits(&got, &ty, k.line, "what is shown");
                        }
                    }
                    KeepOp::Stand {
                        workflow,
                        which,
                        bind: name,
                    } => {
                        self.which_run(workflow, which, scopes, k.line);
                        let made = self
                            .f
                            .workflow(workflow)
                            .map(|_| Type::Named(crate::others::type_name(workflow)));
                        bind(scopes, name, made, None);
                    }
                    KeepOp::Stop {
                        workflow,
                        which,
                        reason,
                        bind: name,
                    } => {
                        self.which_run(workflow, which, scopes, k.line);
                        if let Some(r) = reason {
                            let got = self.expr(r, scopes, &mut vec![], k.line);
                            self.fits(&got, &Type::Text, k.line, "why a run is stopped");
                        }
                        if let Some(n) = name {
                            bind(scopes, n, Some(Type::Bool), None);
                        }
                    }
                    KeepOp::Move(m) => {
                        if let crate::ast::Moved::Item { queue, item } = &m.of {
                            if let Some(q) = self.f.queue(queue) {
                                self.item_fits(q, item, scopes, k.line, &k.label());
                            }
                        }
                        let whole = m.to.as_ref().and_then(|t| t.role(&self.f.roles));
                        match (&m.to, whole) {
                            (Some(crate::ast::MoveTo::One(e)), None) => {
                                let got = self.expr(e, scopes, &mut vec![], k.line);
                                self.fits(&got, &Type::Text, k.line, "whom it is passed on to");
                            }
                            (_, Some((role, people))) => {
                                for p in people {
                                    self.asked_of(role, p, scopes, k.line);
                                }
                            }
                            _ => {}
                        }
                        if let Some(r) = &m.reason {
                            let got = self.expr(r, scopes, &mut vec![], k.line);
                            self.fits(&got, &Type::Text, k.line, "why it is moved");
                        }
                        if let Some(n) = &m.bind {
                            bind(scopes, n, Some(Type::Bool), None);
                        }
                    }
                    KeepOp::StopEvery {
                        reason, bind: name, ..
                    } => {
                        if let Some(r) = reason {
                            let got = self.expr(r, scopes, &mut vec![], k.line);
                            self.fits(&got, &Type::Text, k.line, "why the runs are stopped");
                        }
                        if let Some(n) = name {
                            bind(scopes, n, Some(Type::Int), None);
                        }
                    }
                    KeepOp::Tell {
                        workflow,
                        which,
                        text,
                        bind: name,
                    } => {
                        self.which_run(workflow, which, scopes, k.line);
                        let got = self.expr(text, scopes, &mut vec![], k.line);
                        self.fits(&got, &Type::Text, k.line, "what is told");
                        if let Some(n) = name {
                            bind(scopes, n, Some(Type::Bool), None);
                        }
                    }
                    KeepOp::Count { bind: name, .. } => {
                        bind(
                            scopes,
                            name,
                            Some(Type::Named(crate::ast::FIGURES.into())),
                            None,
                        );
                    }
                    KeepOp::Propose { because, .. } => {
                        let got = self.expr(because, scopes, &mut vec![], k.line);
                        self.fits(&got, &Type::Text, k.line, "what a proposal says");
                    }
                    KeepOp::Recall { read, bind: name } => {
                        let ty = self.recalled(read, scopes, "recall ");
                        // Of a subject nobody has written of, there is none.
                        let ty = match read.similar.is_none() && self.f.memory(&read.name).is_some()
                        {
                            true => ty.map(|t| Type::Optional(Box::new(t))),
                            false => ty,
                        };
                        bind(scopes, name, ty, None);
                    }
                    KeepOp::Remember { write } => {
                        let ty = crate::memory::read_type(self.f, &write.name);
                        scopes.push(HashMap::from([(write.name.clone(), ty)]));
                        self.written(write, scopes, "remember ");
                        scopes.pop();
                    }
                    KeepOp::Forget { name, key, src } => {
                        self.subject(key, &format!("forget {name}({src})"), scopes, k.line);
                    }
                    KeepOp::Look {
                        queue,
                        key,
                        bind: name,
                    } => {
                        self.queue_key(queue, key, scopes, k.line);
                        bind(
                            scopes,
                            name,
                            Some(Type::Named(crate::ast::ITEM_STATUS.into())),
                            None,
                        );
                    }
                    KeepOp::Take {
                        queue,
                        bind: name,
                        fit,
                        limit,
                    } => {
                        if let Some(Width::Of(e, _)) = limit {
                            let got = self.expr(e, scopes, &mut vec![], k.line);
                            let what = format!("`limit`, how many items of `{queue}` are taken,");
                            self.fits(&got, &Type::Int, k.line, &what);
                        }
                        if let Some(q) = self.f.queue(queue) {
                            if let Some(f) = fit {
                                let item = Some(Type::Named(q.item_type()));
                                scopes.push(HashMap::from([(f.name.clone(), item)]));
                                let got = self.expr(&f.cond, scopes, &mut vec![], k.line);
                                scopes.pop();
                                let what = format!("`{queue}.ready where {}`", f.src);
                                self.fits(&got, &Type::Bool, k.line, &what);
                            }
                            bind(
                                scopes,
                                name,
                                Some(Type::List(Box::new(Type::Named(q.item_type())))),
                                None,
                            );
                        }
                    }
                }
            }
            Step::Post(po) => {
                let got = self.expr(&po.value, scopes, &mut vec![], po.line);
                if let Some(m) = self.f.metric(&po.metric) {
                    self.usual_in(&po.value, &m.ty, po.line);
                    self.fits(
                        &got,
                        &m.ty,
                        po.line,
                        &format!("what is posted to `{}`", po.metric),
                    );
                }
            }
            Step::Parallel(list, _) => {
                let mut produced: Vec<(String, Ty)> = vec![];
                for step in list {
                    let mut alone = scopes.clone();
                    self.steps(std::slice::from_ref(step), &mut alone, out, wf);
                    for (name, ty) in alone.last().unwrap() {
                        if !scopes.last().unwrap().contains_key(name) {
                            produced.push((name.clone(), ty.clone()));
                        }
                    }
                }
                scopes.last_mut().unwrap().extend(produced);
            }
            Step::Branches(b) => {
                let maybe = |ty: &Ty| -> Ty {
                    ty.clone().map(|t| match t {
                        Type::Optional(_) => t,
                        t => Type::Optional(Box::new(t)),
                    })
                };
                let mut made: Vec<Vec<(String, Ty)>> = vec![];
                for one in &b.list {
                    let how_many = match &one.after {
                        After::Items { when: true, .. } => None,
                        After::Items { n, .. } => Some((n, "how many items `once` waits for")),
                        After::Some { n, .. } => Some((n, "how many branches `after` waits for")),
                        _ => None,
                    };
                    if let Some((n, what)) = how_many {
                        let got = self.expr(n, scopes, &mut vec![], one.line);
                        self.fits(&got, &Type::Int, one.line, what);
                    }
                    // What a branch it is after may not have made, for it may
                    // not have been played, is there or `none`.
                    let mut alone = scopes.clone();
                    for (j, sure) in &one.sees {
                        for (name, ty) in &made[*j] {
                            let ty = if *sure { ty.clone() } else { maybe(ty) };
                            alone.last_mut().unwrap().insert(name.clone(), ty);
                        }
                    }
                    if let After::Items {
                        name: Some(name), ..
                    } = &one.after
                    {
                        let all = made.last().into_iter().flatten();
                        let of = crate::ast::counted_loop(&b.list[0].steps);
                        let of = of.and_then(|(f, _)| f.bind.as_ref());
                        let ty = all.clone().find(|(n, _)| Some(n) == of);
                        // The loop may be stopped, and is none then; what
                        // came in by then is there.
                        let ty = ty.and_then(|(_, t)| t.clone()).map(|t| match t {
                            Type::Optional(t) => *t,
                            t => t,
                        });
                        alone.last_mut().unwrap().insert(name.clone(), ty);
                    }
                    if let After::Items {
                        n, src, when: true, ..
                    } = &one.after
                    {
                        let cond = self.expr(n, &alone, &mut vec![], one.line);
                        self.boolean(&cond, one.line, &format!("`once {src}`"));
                    }
                    if let Some((c, src)) = &one.cond {
                        let cond = self.expr(c, &alone, &mut vec![], one.line);
                        self.boolean(&cond, one.line, &format!("`if {src}`"));
                        // `if note != none`: in there, `note` is there.
                        let known = self.known(c, true, &alone, &[]);
                        alone.last_mut().unwrap().extend(known);
                    }
                    let given: Vec<String> = alone.last().unwrap().keys().cloned().collect();
                    self.steps(&one.steps, &mut alone, out, wf);
                    let own = alone.last().unwrap().iter();
                    made.push(
                        own.filter(|(n, _)| !given.contains(n))
                            .map(|(n, t)| (n.clone(), t.clone()))
                            .collect(),
                    );
                }
                for (one, own) in b.list.iter().zip(made) {
                    let own = own.into_iter().map(|(n, t)| match one.maybe {
                        true => {
                            let t = maybe(&t);
                            (n, t)
                        }
                        false => (n, t),
                    });
                    scopes.last_mut().unwrap().extend(own);
                }
            }
            Step::Ensure(en, line, _, _) => {
                self.ensure(en, scopes, *line);
                // `ensure note != none`: the run does not go past it
                // otherwise, so past it `note` is there.
                if let Ensure::Expr(e, _, _) = en {
                    let known = self.known(e, true, scopes, &[]);
                    if let Some(here) = scopes.last_mut() {
                        here.extend(known);
                    }
                }
            }
            Step::Return(e, line) => {
                let got = self.expr(e, scopes, &mut vec![], *line);
                self.member(e, &Some(out.clone()), *line);
                self.fits(&got, out, *line, &format!("what `{wf}` returns"));
            }
            Step::Yield(e, line) => {
                let got = self.expr(e, scopes, &mut vec![], *line);
                if let Some(why) = self.mixed_in(e, scopes, &[]) {
                    if let Some(m) = self.yield_mix.last_mut() {
                        m.get_or_insert(why);
                    }
                }
                if let Some(open) = self.yields.last_mut() {
                    open.push(got);
                }
            }
            Step::Break(_) | Step::Continue(_) | Step::Stop(_) | Step::Noted(_) => {}
        }
    }

    /// `essay = stages { draft(notes: Text = "") { ... } ... }`.
    fn stages(&mut self, g: &'a Stages, scopes: &mut Scopes, out: &Type, wf: &str) {
        if let Some((most, src)) = &g.most {
            let got = self.expr(most, scopes, &mut vec![], g.line);
            self.fits(&got, &Type::Int, g.line, &format!("`at most {src}`"));
        }
        if let Some(from) = &g.from {
            self.goes_with(
                g,
                from,
                &g.args,
                scopes,
                g.line,
                &format!("stages from {from}"),
            );
        }
        self.yields.push(vec![]);
        self.yield_mix.push(None);
        self.stands_in.push(g);
        for s in &g.list {
            let mut own = HashMap::from([("round".to_string(), Some(Type::Int))]);
            for p in &s.params {
                if let Some(d) = &p.default {
                    self.member(d, &Some(p.ty.clone()), s.line);
                    let got = self.expr(d, scopes, &mut vec![], s.line);
                    let what = format!("`{}`, an input of stage `{}`,", p.name, s.name);
                    self.fits(&got, &p.ty, s.line, &what);
                }
                own.insert(p.name.clone(), Some(p.ty.clone()));
            }
            scopes.push(own);
            scopes.push(HashMap::new());
            self.steps(&s.steps, scopes, out, wf);
            scopes.pop();
            scopes.pop();
        }
        self.stands_in.pop();
        let types = self.yields.pop().unwrap_or_default();
        let mix = self.yield_mix.pop().flatten();
        let mix = self.alike(&types, g.line, "one of these `stages`", &g.bind, mix);
        if let Some(b) = &g.bind {
            bind(scopes, b, Self::yielded(types), mix);
        }
    }

    /// What a stage is given fits what it takes.
    fn goes_with(
        &mut self,
        g: &'a Stages,
        to: &str,
        args: &'a [(String, Expr)],
        scopes: &mut Scopes,
        line: usize,
        said: &str,
    ) {
        let stage = g.at(to).map(|k| &g.list[k]);
        for (name, e) in args {
            let got = self.expr(e, scopes, &mut vec![], line);
            let p = stage.and_then(|s| s.params.iter().find(|p| &p.name == name));
            if let Some(p) = p {
                self.member(e, &Some(p.ty.clone()), line);
                self.fits(&got, &p.ty, line, &format!("`{name}`, given to `{said}`,"));
            }
        }
    }
}

/// The one name a loop's round hands out, where every round that is played to
/// its end does and none ends the loop before (`break`).
fn handed_at_its_end(steps: &[Step]) -> Option<&str> {
    fn hidden(steps: &[Step]) -> bool {
        steps.iter().any(|s| {
            matches!(s, Step::Yield(..) | Step::Break(_)) || s.blocks().iter().any(|b| hidden(b))
        })
    }
    let mut handed = None;
    for s in steps {
        match s {
            Step::Yield(Expr::Var(name), _) if handed.is_none() => handed = Some(name.as_str()),
            Step::Yield(..) | Step::Break(_) => return None,
            s if s.blocks().iter().any(|b| hidden(b)) => return None,
            _ => {}
        }
    }
    handed
}

/// What `isolated as lost` names: where each was in the list, why it failed
/// and, `with kind`, how; or, `with failure`, all that is known of it.
fn set_aside(with: crate::ast::Lost) -> Type {
    use crate::ast::Lost;
    let failure = || Type::Named(crate::failure::FAILURE.into());
    Type::List(Box::new(Type::Tuple(match with {
        Lost::Why => vec![Type::Int, Type::Text],
        Lost::Kind => vec![Type::Int, Type::Text, Type::Text],
        Lost::Failure => vec![Type::Int, failure()],
    })))
}

/// Two different types that are each one of a few texts.
fn two_kinds(a: &Type, b: &Type) -> bool {
    a != b && choices_of(a).is_some() && choices_of(b).is_some()
}

/// The same, through lists.
fn two_kinds_deep(a: &Type, b: &Type) -> bool {
    let (mut x, mut y) = (a, b);
    while let (Type::List(i), Type::List(j)) = (x, y) {
        (x, y) = (i, j);
    }
    two_kinds(x, y)
}

/// `Kind` as a text, `List<Kind>` as a list of texts: what a fix may give
/// on its way to the choices.
fn as_text(t: &Type) -> Option<Type> {
    match t {
        Type::List(i) => as_text(i).map(|x| Type::List(Box::new(x))),
        t if choices_of(t).is_some() => Some(Type::Text),
        _ => None,
    }
}

/// Binds a name in the innermost scope, with whether it holds two kinds of
/// choice; a rebinding forgets what the name held before.
/// Binds a name in the innermost scope. `mixed` is why it holds two kinds of
/// choice, kept beside it (under a key no program can spell) so the refusal
/// that comes later can still name the two kinds.
/// `attempt`, what the goal of a task and the inputs of a call read of how
/// often they were tried: 1 the first time. A name of the program's own wins.
fn attempt_in(scopes: &Scopes) -> HashMap<String, Ty> {
    let own = scopes.iter().any(|sc| sc.contains_key(ATTEMPT));
    let said = (!own).then(|| (ATTEMPT.to_string(), Some(Type::Int)));
    said.into_iter().collect()
}

/// Whether a type is known all through: `[]` alone is a list of nobody
/// knows what.
fn settled(t: &Ty) -> bool {
    fn whole(t: &Type) -> bool {
        !t.is_hole()
            && match t {
                Type::Optional(t) | Type::List(t) | Type::Map(t) => whole(t),
                Type::Tuple(all) => all.iter().all(whole),
                _ => true,
            }
    }
    t.as_ref().is_some_and(|t| whole(t) && !t.is_nothing())
}

/// How much an editor has been told so far (`READS`).
fn told() -> usize {
    READS.with(|r| r.borrow().as_ref().map_or(0, Vec::len))
}

/// Takes back what an editor was told since.
fn forget(told: usize) {
    READS.with(|r| {
        if let Some(kept) = r.borrow_mut().as_mut() {
            kept.truncate(told);
        }
    });
}

/// A signal by the name it has in a condition on it, and what came with it.
/// The value of what is written out: a number, a text with nothing in it to
/// work out, true or false.
fn spelt(x: &Expr) -> Option<serde_json::Value> {
    match x {
        Expr::Lit(v) => Some(v.clone()),
        Expr::Str(parts) => (parts.iter())
            .map(|p| match p {
                Part::Lit(t) => Some(t.as_str()),
                _ => None,
            })
            .collect::<Option<String>>()
            .map(serde_json::Value::String),
        Expr::Neg(x) => match &**x {
            Expr::Lit(v) => v.as_i64().and_then(i64::checked_neg).map(Into::into),
            _ => None,
        },
        _ => None,
    }
}

fn came(name: &str, ty: Ty) -> HashMap<String, Ty> {
    let with = Some(crate::attributes::ty(true));
    HashMap::from([(name.to_string(), ty), (crate::attributes::key(name), with)])
}

fn bind(scopes: &mut Scopes, name: &str, ty: Ty, mixed: Option<String>) {
    let item = ITEM.with(|i| i.get());
    if item > 0 {
        READS.with(|r| {
            if let Some(kept) = r.borrow_mut().as_mut() {
                kept.push(Read {
                    line: item,
                    name: name.to_string(),
                    of: ty.as_ref().filter(|t| !t.is_hole()).map(type_name),
                    what: Told::Name,
                    ty: ty.clone().filter(|t| !t.is_hole()),
                });
            }
        });
    }
    let scope = scopes.last_mut().unwrap();
    scope.insert(name.to_string(), ty);
    if let Some(why) = mixed {
        scope.insert(mixed_key(name), Some(Type::Named(why)));
    } else {
        scope.remove(&mixed_key(name));
    }
    scope.remove(&texts_key(name));
    scope.remove(&known_key(name));
}

/// Whether a value of this type can say which run is meant: written the same
/// each time, whoever gives it.
fn names_one(f: &File, t: &Type, depth: usize) -> bool {
    if depth > 6 {
        return false;
    }
    match t {
        Type::Text | Type::Int | Type::Url | Type::Bool => true,
        Type::Tuple(all) => all.iter().all(|t| names_one(f, t, depth + 1)),
        Type::Named(n) => f.type_decl(n).is_some_and(|d| {
            !d.choices.is_empty()
                || (!d.fields.is_empty()
                    && d.fields.iter().all(|(_, t)| names_one(f, t, depth + 1)))
        }),
        _ => false,
    }
}

/// The type of what says which run of a workflow is meant.
/// What a run is given from outside (`use context`), with the types it has.
fn context_of(f: &File) -> HashMap<String, Ty> {
    let one = |c: &String| (c.clone(), f.context_type(c).cloned());
    f.context.iter().map(one).collect()
}

fn subject_type(f: &File, workflow: &str, of_runs: &HashMap<String, Type>) -> Option<Type> {
    match &f.workflow(workflow)?.body.one_per {
        Some(_) => of_runs.get(workflow).cloned(),
        None => Some(Type::Text),
    }
}

fn until_of(op: &crate::ast::KeepOp) -> Option<&crate::ast::Until> {
    match op {
        crate::ast::KeepOp::Put { until, .. } => until.as_ref(),
        _ => None,
    }
}

/// Of `wait until x < 85`.
const UNTIL_WHAT: &str = "this is true or false: until it holds, a wait says how long it waits at the most, `wait until ready timeout 3d -> held` (`wait until day` waits for a date or a moment)";
