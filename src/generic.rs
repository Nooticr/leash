//! Types that take types, methods and traits: what is settled before the
//! program is checked, and what is put in place once its types are known.
//!
//! By the time a program runs, none of it is left as such. `Page<Lead>` is
//! a type of its own, with a `Lead` wherever `Page` wrote `T`. A method is
//! an `fn` whose first input is `self`, and `lead.label()` is a call of
//! the one its type has. An `fn` that asks something of a type it takes
//! (`fn show<T: Describe>`) is written out once for each type it is used
//! with. The engine plays plain values and plain `fn`s.

use crate::ast::*;
use std::collections::{BTreeMap, HashSet};

/// The methods the language has on its own values: a program's method
/// does not take one of these names.
pub const OWN_METHODS: [&str; 18] = [
    "pieces",
    "section",
    "all",
    "any",
    "at",
    "contains",
    "starts_with",
    "ends_with",
    "count",
    "first_words",
    "join",
    "map",
    "filter",
    "or",
    "replace",
    "split",
    "take",
    "skip",
];

/// The language's methods that take `x => ...` and that came later: a
/// program may still have a method of the name, called with values.
pub const LAMBDA_METHODS: [&str; 13] = [
    "find",
    "position",
    "sum_by",
    "max_by",
    "min_by",
    "sort_by",
    "flat_map",
    "filter_map",
    "group_by",
    "take_while",
    "skip_while",
    "unique_by",
    "partition",
];

/// Whether a method of this name is the language's own, on some value: a
/// program's method takes none of these names, whatever its type, so that
/// `x.name` and `x.name()` are always the same method.
pub fn language_method(name: &str) -> bool {
    OWN_METHODS.contains(&name)
        || LAMBDA_METHODS.contains(&name)
        || crate::members::FIELDS.contains(&name)
        || crate::members::reserved(name)
        || name == "zip"
}

/// How many types one program may make from those that take types: more
/// is a type that makes a larger one of itself without end.
const MOST_TYPES: usize = 2000;

/// How deep types are given to types in one written type: deeper is a
/// type that is given a larger one of itself each time.
const DEEPEST: usize = 24;

/// How many types deep this one is: `Page<List<Lead>>` is two.
fn nest(t: &Type, applied: &Applied) -> usize {
    match t {
        Type::List(x) | Type::Map(x) | Type::Optional(x) => 1 + nest(x, applied),
        Type::Tuple(parts) => 1 + parts.iter().map(|p| nest(p, applied)).max().unwrap_or(0),
        Type::Named(n) => match applied.get(n) {
            Some((_, args)) => 1 + args.iter().map(|a| nest(a, applied)).max().unwrap_or(0),
            None => 0,
        },
        _ => 0,
    }
}

fn names(t: &Type) -> String {
    crate::expr::type_name(t)
}

/// The declared type given these types: `Page<Lead>`, with a `Lead`
/// wherever `Page` wrote `T`.
pub fn made(base: &TypeDecl, name: &str, args: &[Type], applied: &mut Applied) -> TypeDecl {
    let given: Vec<(String, Type)> = base
        .params
        .iter()
        .cloned()
        .zip(args.iter().cloned())
        .collect();
    TypeDecl {
        held: Held {
            defaults: base.held.defaults.clone(),
            usual: base.held.usual.clone(),
            ..Held::default()
        },
        guards: vec![],
        from: None,
        name: name.to_string(),
        params: vec![],
        origin: Some((base.name.clone(), args.to_vec())),
        fields: base
            .fields
            .iter()
            .map(|(f, t)| (f.clone(), t.with(&given, applied)))
            .collect(),
        docs: base.docs.clone(),
        untrusted: base.untrusted.clone(),
        labels: base.labels.clone(),
        choices: vec![],
        variants: base
            .variants
            .iter()
            .map(|v| Variant {
                name: v.name.clone(),
                fields: v
                    .fields
                    .iter()
                    .map(|(f, t)| (f.clone(), t.with(&given, applied)))
                    .collect(),
                line: v.line,
            })
            .collect(),
        line: base.line,
    }
}

/// Before anything is checked: every type written with the types it is
/// given becomes a type of its own, every `impl` is held to its trait and
/// given the methods the trait writes out for it.
pub fn prepare(file: &mut File) -> Vec<String> {
    let mut errs = vec![];
    // A file prepared before (the analyzer reads a program more than
    // once) starts again from what was written.
    file.types.retain(|t| t.origin.is_none());
    for t in &file.types {
        if let Some(p) = t
            .params
            .iter()
            .find(|p| file.types.iter().any(|x| &x.name == *p))
        {
            errs.push(format!(
                "line {}: `{}` takes a type under the name `{p}`, which is a type of the program: give it another name",
                t.line, t.name
            ));
        }
    }
    let taken = |g: &[TypeParam], line: usize, what: String, errs: &mut Vec<String>| {
        for p in g {
            if file.types.iter().any(|x| x.name == p.name)
                || file.traits.iter().any(|x| x.name == p.name)
            {
                errs.push(format!(
                    "line {line}: {what} takes a type under the name `{}`, which the program declares: give it another name",
                    p.name
                ));
            }
        }
    };
    for d in file.fns.iter().filter(|d| d.method.is_none()) {
        taken(&d.generics, d.line, format!("fn `{}`", d.name), &mut errs);
    }
    for i in &file.impls {
        taken(
            &i.generics,
            i.line,
            format!("`impl` of `{}`", i.of),
            &mut errs,
        );
    }
    // Types of their own, until no new one is asked for.
    let mut done: HashSet<String> = HashSet::new();
    let mut last = (0, String::new());
    let mut endless = false;
    loop {
        let todo: Vec<(String, (String, Vec<Type>))> = file
            .applied
            .iter()
            .filter(|(name, _)| !done.contains(*name))
            .map(|(n, a)| (n.clone(), a.clone()))
            .collect();
        if todo.is_empty() {
            break;
        }
        for (name, (base, args)) in todo {
            done.insert(name.clone());
            if args.iter().any(|a| nest(a, &file.applied) > DEEPEST) {
                endless = true;
                last = (
                    file.types
                        .iter()
                        .find(|t| t.name == base)
                        .map(|t| t.line)
                        .unwrap_or(0),
                    base,
                );
                break;
            }
            let Some(decl) = file
                .types
                .iter()
                .find(|t| t.name == base && t.origin.is_none())
            else {
                continue;
            };
            if decl.params.len() != args.len() {
                continue;
            }
            let decl = decl.clone();
            let inst = made(&decl, &name, &args, &mut file.applied);
            last = (decl.line, decl.name.clone());
            file.types.push(inst);
        }
        if endless || file.types.len() > MOST_TYPES {
            errs.push(format!(
                "line {}: `{}` is given a larger one of itself, without end (`{1}<List<T>>` inside `{1}<T>`): no value of it could be written out",
                last.0, last.1
            ));
            break;
        }
    }
    methods(file, &mut errs);
    errs
}

/// What is wrong with the methods, traits and `impl`s as declared, and
/// the methods a trait writes out, given to each type that does not.
fn methods(file: &mut File, errs: &mut Vec<String>) {
    let mut seen = HashSet::new();
    for t in &file.traits {
        if !seen.insert(t.name.clone()) {
            errs.push(format!(
                "line {}: trait `{}` is declared twice",
                t.line, t.name
            ));
        }
        if file.types.iter().any(|x| x.name == t.name) {
            errs.push(format!(
                "line {}: `{}` is a type already: a trait has a name of its own",
                t.line, t.name
            ));
        }
        for m in &t.methods {
            if language_method(&m.name) {
                errs.push(format!(
                    "line {}: `.{}(...)` is the language's own: give the method another name",
                    m.line, m.name
                ));
            }
            if !m.generics.is_empty() {
                errs.push(format!(
                    "line {}: a method said by a trait takes no type of its own (`{}`)",
                    m.line, m.name
                ));
            }
        }
    }
    // A type has one method of a name in each member's `impl`s: another
    // member's go by names of their own (`scoped_name`), and which one a
    // call reaches is said by `File::scoping`.
    let mut written: BTreeMap<(String, String, Option<String>), usize> = BTreeMap::new();
    let mut extra: Vec<FnDecl> = vec![];
    let mut defaults: Vec<(String, String, String, Option<String>)> = vec![];
    for i in &file.impls {
        let declared = file
            .types
            .iter()
            .any(|t| t.name == i.of && t.origin.is_none());
        let own = matches!(
            i.of.as_str(),
            "Text"
                | "Int"
                | "Bool"
                | "Url"
                | "Number"
                | "Money"
                | "Duration"
                | "Json"
                | "Audio"
                | "Image"
                | "Video"
                | "Document"
                | "Model3D"
                | "File"
        );
        if !declared && !own {
            errs.push(format!("line {}: type `{}` is not declared", i.line, i.of));
            continue;
        }
        if let Some(t) = file.types.iter().find(|t| t.name == i.of) {
            if t.params.len() != i.generics.len() {
                errs.push(format!(
                    "line {}: `{}` takes {} type(s): `impl<{}> {}<{1}> {{ ... }}`",
                    i.line,
                    i.of,
                    t.params.len(),
                    t.params.join(", "),
                    i.of
                ));
                continue;
            }
        }
        for m in &i.methods {
            let of_money = i.of == "Money" && !declared && crate::members::of_money(m);
            let of_time = i.of == "Duration" && !declared && crate::members::of_time(m);
            if language_method(m) || of_money || of_time {
                errs.push(format!(
                    "line {}: `.{m}(...)` is the language's own: give the method another name",
                    i.line
                ));
            }
            if let Some(first) = written.insert((i.of.clone(), m.clone(), i.from.clone()), i.line) {
                errs.push(format!(
                    "line {}: `{}` already has a method `{m}` (line {})",
                    i.line,
                    i.of,
                    first % crate::FILE_SPAN
                ));
            }
        }
        let Some(by) = &i.by_trait else { continue };
        let Some(t) = file.traits.iter().find(|t| &t.name == by) else {
            errs.push(format!("line {}: trait `{by}` is not declared", i.line));
            continue;
        };
        if file
            .impls
            .iter()
            .filter(|x| x.of == i.of && x.by_trait.as_ref() == Some(by) && x.from == i.from)
            .count()
            > 1
        {
            errs.push(format!(
                "line {}: `{}` answers to `{by}` twice",
                i.line, i.of
            ));
        }
        for m in &i.methods {
            if !t.methods.iter().any(|x| &x.name == m) {
                errs.push(format!(
                    "line {}: trait `{by}` has no method `{m}` (it has: {}): a method of `{of}` alone goes in `impl {of} {{ ... }}`",
                    i.line,
                    t.methods.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", "),
                    of = i.of
                ));
            }
        }
        let me = [("Self".to_string(), i.target.clone())];
        for said in &t.methods {
            let mut wanted = said.clone();
            for p in &mut wanted.params {
                p.ty = p.ty.with(&me, &mut file.applied);
            }
            wanted.out = wanted.out.with(&me, &mut file.applied);
            let full = scoped_name(&i.of, &said.name, i.from.as_deref());
            match file.fns.iter().find(|x| x.name == full) {
                Some(has) if i.methods.contains(&said.name) => {
                    let shape = |d: &FnDecl| {
                        let ins: Vec<String> = d
                            .params
                            .iter()
                            .map(|p| format!("{}: {}", p.name, names(&p.ty)))
                            .collect();
                        format!("({}) -> {}", ins.join(", "), names(&d.out))
                    };
                    if shape(has) != shape(&wanted) {
                        errs.push(format!(
                            "line {}: `{m}` of `{}` is `fn {m}{}`, and trait `{by}` says `fn {m}{}`",
                            has.line,
                            i.of,
                            shape(has),
                            shape(&wanted),
                            m = said.name
                        ));
                    }
                }
                _ if t.required.contains(&said.name) => errs.push(format!(
                    "line {}: `impl {by} for {}` leaves out `{}`: trait `{by}` only says it, so each type writes its own",
                    i.line, i.of, said.name
                )),
                // The trait would write out one the type already has: the
                // type's own would be lost without a word.
                Some(has) => errs.push(format!(
                    "line {}: `{of}` has a method `{m}` of its own (line {}), and `impl {by} for {of}` leaves `{m}` to trait `{by}`, which writes out another: a type has one method of a name, so rename one of them, or write `{m}` inside `impl {by} for {of}`",
                    i.line,
                    has.line % crate::FILE_SPAN,
                    of = i.of,
                    m = said.name
                )),
                // Across members, the same: the type comes with a method of
                // this name from the member that declares it, which any code
                // reaches, and the trait would write out another.
                None if inherent_with_type(file, &i.of, &said.name, &full).is_some() => {
                    let who = inherent_with_type(file, &i.of, &said.name, &full).unwrap_or_default();
                    errs.push(format!(
                        "line {}: `{of}` comes with a method `{m}` from {who}, and `impl {by} for {of}` leaves `{m}` to trait `{by}`, which writes out another: a type has one method of a name, so write `{m}` inside `impl {by} for {of}`, or give one of them another name",
                        i.line,
                        of = i.of,
                        m = said.name
                    ));
                }
                // Two traits that each write out a method of this name, both
                // left to them by this type.
                None if extra.iter().any(|x| x.name == full) => {
                    let other = extra
                        .iter()
                        .find(|x| x.name == full)
                        .and_then(|x| x.method.as_ref())
                        .and_then(|m| m.by_trait.clone())
                        .unwrap_or_default();
                    errs.push(format!(
                        "line {}: `{of}` answers to `{other}` and to `{by}`, and leaves `{m}` to both, which each write out one: a type has one method of a name, so write `{m}` in one of the `impl`s",
                        i.line,
                        of = i.of,
                        m = said.name
                    ));
                }
                // The trait wrote it out: this type gets that one.
                _ => {
                    defaults.push((full.clone(), by.clone(), i.of.clone(), i.from.clone()));
                    wanted.name = full;
                    wanted.generics = i.generics.clone();
                    wanted.method = Some(Method {
                        of: i.of.clone(),
                        name: said.name.clone(),
                        by_trait: Some(by.clone()),
                    });
                    extra.push(wanted);
                }
            }
        }
    }
    for g in file
        .fns
        .iter()
        .flat_map(|d| d.generics.iter().map(move |g| (d, g)))
    {
        for b in &g.1.bounds {
            if !file.traits.iter().any(|t| &t.name == b) {
                errs.push(format!(
                    "line {}: trait `{b}` is not declared (`{}: {b}`)",
                    g.0.line, g.1.name
                ));
            }
        }
    }
    file.fns.retain(|d| !extra.iter().any(|x| x.name == d.name));
    file.fns.extend(extra);
    // A method a trait writes out is the code of the member that declares
    // the trait, and calls the methods of the `impl` it is put in.
    if !file.scoping.is_empty() {
        for (name, by, of, from) in defaults {
            if let Some(o) = file.scoping.traits.get(&by).cloned() {
                file.scoping.origin.insert(name.clone(), o);
            }
            file.scoping.defaults.insert(name, (by, of, from));
        }
    }
}

/// The member whose method `of.m` of its own (not a trait's) comes with
/// the type, when that is not `full`: `` `a` ``, or `this program`.
fn inherent_with_type(file: &File, of: &str, m: &str, full: &str) -> Option<String> {
    let Some(Reach::Fn(n)) = file.scoping.common.get(&method_name(of, m)) else {
        return None;
    };
    if n == full {
        return None;
    }
    file.fns
        .iter()
        .find(|d| &d.name == n)
        .filter(|d| d.method.as_ref().is_some_and(|x| x.by_trait.is_none()))?;
    Some(match n.split_once('@') {
        Some((_, w)) => format!("`{w}`"),
        None => "this program".to_string(),
    })
}

/// Every expression of the program, those inside it first.
pub fn each_expr(file: &mut File, f: &mut dyn FnMut(&mut Expr)) {
    fn go(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
        for (inner, _) in e.inner_mut() {
            go(inner, f);
        }
        f(e);
    }
    fn body(b: &mut Body, f: &mut dyn FnMut(&mut Expr)) {
        for e in b.exprs_mut() {
            go(e, f);
        }
        steps(&mut b.steps, f);
    }
    fn steps(all: &mut [Step], f: &mut dyn FnMut(&mut Expr)) {
        for s in all {
            for e in s.exprs_mut() {
                go(e, f);
            }
            if let Step::Workflow(w) = s {
                body(&mut w.body, f);
            }
            for b in s.blocks_mut() {
                steps(b, f);
            }
        }
    }
    for t in &mut file.tests {
        t.plays_mut(&mut |t| {
            for (_, value) in &mut t.args {
                go(value, f);
            }
            for s in &mut t.steps {
                if let TestStep::Tool(_, _, Some(e))
                | TestStep::Task(_, _, Some(e))
                | TestStep::Answer(_, _, _, Some(e), _) = s
                {
                    go(e, f);
                }
                match s {
                    TestStep::Given(_, e) | TestStep::Answer(_, _, Some(e), ..) => go(e, f),
                    TestStep::Fork(fork) => fork.set.iter_mut().for_each(|(_, e)| go(e, f)),
                    TestStep::Tool(_, says, _) => {
                        for s in says {
                            go(s.expr_mut(), f);
                        }
                    }
                    TestStep::Sends(_, says, _) => {
                        says.iter_mut().flatten().for_each(|e| go(e, f));
                    }
                    TestStep::GivenKept(_, k, e) => {
                        go(k, f);
                        go(e, f);
                    }
                    TestStep::GivenRun(g) => {
                        go(&mut g.which, f);
                        for e in g.shows.iter_mut().chain(&mut g.returns).chain(&mut g.why) {
                            go(e, f);
                        }
                    }
                    TestStep::Task(_, attempts, _) => {
                        for a in attempts {
                            for (_, args) in &mut a.calls {
                                for (_, e) in args {
                                    go(e, f);
                                }
                            }
                            for e in a.values_mut() {
                                go(e, f);
                            }
                        }
                    }
                    TestStep::GivenDb(d) => go(&mut d.text, f),
                    TestStep::Expect(Expectation::Expr(e, _), _)
                    | TestStep::Expect(Expectation::Rows { are: e, .. }, _)
                    | TestStep::Expect(Expectation::Snapshot { of: e, .. }, _) => go(e, f),
                    TestStep::Expect(other, _) => {
                        for (_, e) in other.seen_mut().iter_mut().flat_map(|c| &mut c.args) {
                            go(e, f);
                        }
                    }
                    _ => {}
                }
            }
        });
    }
    for a in &mut file.agents {
        for d in a.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            go(d, f);
        }
        if let Some((acts, _)) = &mut a.on_fail {
            let mut all = vec![];
            actions_mut(acts, &mut all);
            for e in all {
                go(e, f);
            }
        }
    }
    for r in &mut file.rules {
        go(&mut r.body, f);
    }
    for s in file.events.iter_mut().flat_map(|d| &mut d.sends) {
        for e in s.to.iter_mut().chain(s.headers.iter_mut().map(|(_, e)| e)) {
            go(e, f);
        }
    }
    for l in file.webhooks.iter_mut().flat_map(|h| &mut h.lines) {
        for e in l.said.iter_mut().flat_map(|s| s.exprs_mut()) {
            go(e, f);
        }
        if let Some((cond, _)) = &mut l.cond {
            go(cond, f);
        }
        go(&mut l.value, f);
    }
    for d in &mut file.fns {
        fn_exprs(d, f);
    }
    for w in &mut file.workflows {
        for d in w.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            go(d, f);
        }
        for s in &mut w.body.schedules {
            for (_, value) in &mut s.inputs {
                go(value, f);
            }
        }
        body(&mut w.body, f);
    }
}

/// The expressions `each_expr` leaves out, since no method of the program is
/// called in them: those of the policy, of the team's targets, of what a note
/// is before it is written, of an agent's own words, of evals.
fn each_other(file: &mut File, f: &mut dyn FnMut(&mut Expr)) {
    let mut all: Vec<&mut Expr> = vec![];
    let gates = file.policy_gates.iter_mut().chain(
        file.agent_policies
            .iter_mut()
            .flat_map(|p| p.gates.iter_mut().map(|(gate, _)| gate)),
    );
    all.extend(gates.filter_map(|h| match h {
        Hook::Gate(_, e, _) => Some(e),
        _ => None,
    }));
    for r in &mut file.autonomy_rules {
        let arms = r.arms.iter_mut().filter_map(|a| a.when.as_mut());
        let bounds = r.bounds.iter_mut().filter_map(|b| b.when.as_mut());
        all.extend(arms.chain(bounds).map(|w| &mut w.0));
    }
    if let Some(team) = &mut file.team {
        all.extend(team.targets.iter_mut().map(|t| &mut t.0));
    }
    for set in &mut file.shared_notes {
        all.extend(set.notes.iter_mut().map(|n| &mut n.default));
    }
    for a in &mut file.agents {
        let own = a.system_parts.iter_mut().flatten();
        let house = a.house.persona.iter_mut().flat_map(|p| p.parts.iter_mut());
        all.extend(own.chain(house).filter_map(|p| match p {
            Part::Expr(e) => Some(e),
            Part::Lit(_) => None,
        }));
    }
    for w in &mut file.workflows {
        all.extend(w.body.notes.iter_mut().map(|n| &mut n.default));
        all.extend(w.body.schedules.iter_mut().filter_map(|s| s.cond.as_mut()));
    }
    for ev in &mut file.evals {
        all.extend(ev.args.iter_mut().map(|(_, e)| e));
        all.extend(ev.answers.iter_mut().filter_map(|(_, _, e)| e.as_mut()));
        match &mut ev.cases {
            EvalCases::List(e) => all.push(e),
            EvalCases::Run(m) => all.extend(m.args.iter_mut().map(|(_, e)| e)),
            EvalCases::File(_) => {}
        }
        let given = ev.measures.iter_mut().flat_map(|m| &mut m.args);
        all.extend(given.map(|(_, e)| e));
        for s in &mut ev.scores {
            all.push(&mut s.cond);
            all.extend(&mut s.because);
        }
    }
    fn go(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
        for (inner, _) in e.inner_mut() {
            go(inner, f);
        }
        f(e);
    }
    for e in all {
        go(e, f);
    }
}

/// Every expression of one `fn`, those inside it first.
pub fn fn_exprs(d: &mut FnDecl, f: &mut dyn FnMut(&mut Expr)) {
    fn go(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
        for (inner, _) in e.inner_mut() {
            go(inner, f);
        }
        f(e);
    }
    for x in d.params.iter_mut().filter_map(|p| p.default.as_mut()) {
        go(x, f);
    }
    for (_, e) in &mut d.body.lets {
        go(e, f);
    }
    go(&mut d.body.value, f);
}

/// Whether an `fn` is written out again for each type it is used with:
/// it asks something of a type it takes.
pub fn asks(d: &FnDecl) -> bool {
    d.generics.iter().any(|g| !g.bounds.is_empty())
}

/// One call put in the form the types pass settles: a method called on a
/// value (`lead.label()`), or an `fn` that is written out for each type.
/// `next` numbers it.
pub fn mark(e: &mut Expr, file: &File, next: &mut usize) {
    match e {
        Expr::Call(_, m, args)
            if !OWN_METHODS.contains(&m.as_str())
                && !(LAMBDA_METHODS.contains(&m.as_str())
                    && matches!(args.as_slice(), [Arg::Lambda(..)]))
                && (!file.methods(m).is_empty()
                    || file
                        .traits
                        .iter()
                        .any(|t| t.methods.iter().any(|x| &x.name == m))) =>
        {
            // Refused by the checker, which knows the line.
            if args.iter().any(|a| matches!(a, Arg::Lambda(..))) {
                return;
            }
            let Expr::Call(of, m, args) = std::mem::replace(e, Expr::Lit(serde_json::Value::Null))
            else {
                unreachable!("matched just above")
            };
            let mut all = vec![*of];
            all.extend(args.into_iter().map(|a| match a {
                Arg::Expr(x) | Arg::Lambda(_, x) => x,
            }));
            *next += 1;
            *e = Expr::Agent(AgentRef {
                name: format!(".{m}#{next}"),
                args: all,
                names: vec![],
                handed: false,
                path: vec![],
                line: 0,
            });
        }
        Expr::Rule(name, args) if file.func(name).is_some_and(asks) => {
            *next += 1;
            *e = Expr::Agent(AgentRef {
                name: format!("{name}#{next}"),
                args: std::mem::take(args),
                names: vec![],
                handed: false,
                path: vec![],
                line: 0,
            });
        }
        Expr::Agent(r) if site(&r.name).is_none() && file.func(&r.name).is_some_and(asks) => {
            *next += 1;
            r.name = format!("{}#{next}", r.name);
        }
        _ => {}
    }
}

/// Once the names are checked and before the types are: every call the
/// types decide is numbered. Gives the next number.
pub fn number(file: &mut File) -> usize {
    let mut next = 0;
    let shown = file.clone();
    each_expr(file, &mut |e| mark(e, &shown, &mut next));
    next
}

/// A numbered call as it was written, for an `fn` nothing will ever call
/// as it stands (it is written out again for each type).
fn unmark(e: &mut Expr) {
    let Expr::Agent(r) = e else { return };
    let Some((called, _)) = site(&r.name) else {
        return;
    };
    let called = called.to_string();
    match called.strip_prefix('.') {
        Some(m) => {
            let mut args = std::mem::take(&mut r.args).into_iter();
            let of = args.next().unwrap_or(Expr::Lit(serde_json::Value::Null));
            *e = Expr::Call(Box::new(of), m.to_string(), args.map(Arg::Expr).collect());
        }
        None => r.name = called,
    }
}

/// What the types pass settled: for each numbered call, the `fn` it is a
/// call of, and the `fn`s written out for the types they are used with.
#[derive(Default, Debug)]
pub struct Settled {
    pub calls: BTreeMap<usize, String>,
    pub fns: Vec<Box<FnDecl>>,
    /// Where a method of a map that takes nothing is read (`m.keys`,
    /// `m.len()`), by the place of the expression: each is written again
    /// as a call no record field can be (`crate::maps::MARK`).
    pub maps: HashSet<usize>,
    /// The same for what is asked of a `Json` (`crate::json::MARK`).
    pub json: HashSet<usize>,
    /// Where a division, or the mean of a list, is one of `Number`s, by the
    /// place of the expression: 3 is held as a whole number is, and only its
    /// type says that a half of it is 1.5.
    pub numbers: HashSet<usize>,
    /// Where an operator stands between two durations, by the place of the
    /// expression: they are held as texts, and only their type says so.
    pub spans: HashSet<usize>,
    /// The defaults a record written with no type (`{ name: "x" }`) is given
    /// by the type it is written for, by the place of the expression.
    pub fills: std::collections::HashMap<usize, Vec<(String, serde_json::Value)>>,
    /// For each task (`name@line`), the names its `reads:` lists whose
    /// values are files (`Image`, `Audio`, `Video`, `Document`, `Model3D`,
    /// `File`) or hold some, and the type of each: what its model is shown.
    pub files_read: std::collections::HashMap<String, Vec<(String, Type)>>,
    /// The type of what each `let` of a workflow gives (`name@line`).
    pub lets: std::collections::HashMap<String, Type>,
    /// The agents that a step names outright (`agent: writer`, `by: senior`),
    /// and those an expression makes a value of, to be chosen among.
    pub agents_named: HashSet<String>,
    pub agents_held: HashSet<String>,
}

/// Puts in place what the types pass settled. After it, a method call is
/// a call of an `fn`, and nothing is left numbered.
///
/// What the types pass saw and this does not reach would be worked out as if
/// it had no type, and a division cut to a whole number: such a program is
/// refused.
pub fn settle(file: &mut File, mut settled: Settled) -> Vec<String> {
    file.files_read = std::mem::take(&mut settled.files_read);
    file.lets = std::mem::take(&mut settled.lets);
    let held = std::mem::take(&mut settled.agents_held);
    file.agents_chosen = held
        .into_iter()
        .filter(|a| !settled.agents_named.contains(a))
        .collect();
    let maps = std::mem::take(&mut settled.maps);
    let numbers = std::mem::take(&mut settled.numbers);
    let json = std::mem::take(&mut settled.json);
    let spans = std::mem::take(&mut settled.spans);
    let fills = std::mem::take(&mut settled.fills);
    let mut reached: HashSet<usize> = HashSet::new();
    let place = |e: &mut Expr| {
        reached.insert(e as *const Expr as usize);
        if let (Some(more), Expr::Struct(_, items)) =
            (fills.get(&(e as *const Expr as usize)), &mut *e)
        {
            let more = more.iter();
            let more = more.map(|(f, v)| StructItem::Field(f.clone(), Expr::Lit(v.clone())));
            // What another record brings stands before them.
            match items.iter().any(|i| matches!(i, StructItem::Spread(_))) {
                true => drop(items.splice(0..0, more)),
                false => items.extend(more),
            }
        }
        if maps.contains(&(e as *const Expr as usize)) {
            // A program's method of the same name was numbered: as written.
            unmark(e);
            let taken = std::mem::replace(e, Expr::Lit(serde_json::Value::Null));
            *e = match taken {
                Expr::Field(of, name) | Expr::Call(of, name, _) => {
                    Expr::Call(of, format!("{}{name}", crate::maps::MARK), vec![])
                }
                other => other,
            };
            return;
        }
        if json.contains(&(e as *const Expr as usize)) {
            unmark(e);
            match e {
                Expr::Call(_, name, _) => *name = format!("{}{name}", crate::json::MARK),
                Expr::Field(of, name) => {
                    let of = std::mem::replace(of, Box::new(Expr::Lit(serde_json::Value::Null)));
                    *e = Expr::Call(of, format!("{}{name}", crate::json::MARK), vec![]);
                }
                _ => {}
            }
            return;
        }
        if spans.contains(&(e as *const Expr as usize)) {
            unmark(e);
            match e {
                Expr::Binary(_, op, _) => *op = crate::span::marked(op),
                Expr::Call(_, name, _) => *name = format!("{}{name}", crate::span::MARK),
                Expr::Field(of, name) => {
                    let of = std::mem::replace(of, Box::new(Expr::Lit(serde_json::Value::Null)));
                    *e = Expr::Call(of, format!("{}{name}", crate::span::MARK), vec![]);
                }
                _ => {}
            }
            return;
        }
        if numbers.contains(&(e as *const Expr as usize)) {
            unmark(e);
            if let Expr::Binary(_, op, _) = e {
                *op = crate::expr::as_numbers(op);
            }
            if let Expr::Field(of, name) | Expr::Call(of, name, _) = e {
                let of = std::mem::replace(of, Box::new(Expr::Lit(serde_json::Value::Null)));
                *e = Expr::Call(of, crate::members::of_numbers(name).into(), vec![]);
            }
            return;
        }
        if let Expr::Agent(r) = e {
            if let Some(target) = site(&r.name).and_then(|(_, n)| settled.calls.get(&n)) {
                r.name = target.clone();
                return;
            }
        }
        unmark(e);
    };
    let mut place = place;
    for d in &mut settled.fns {
        fn_exprs(d, &mut place);
    }
    each_expr(file, &mut place);
    each_other(file, &mut place);
    let all = [&maps, &numbers, &json, &spans];
    let all = all.into_iter().flatten().chain(fills.keys());
    let left = all.filter(|n| !reached.contains(n));
    let left = left.count();
    file.fns.extend(settled.fns.into_iter().map(|d| *d));
    match left {
        0 => vec![],
        n => vec![format!(
            "{n} of its values stand where Leash does not work out their type: this is a fault of Leash's own, and the program is not run rather than worked out wrongly"
        )],
    }
}
