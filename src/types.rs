//! The types of expressions, worked out before anything runs. A field that
//! does not exist, a number compared with a text, a result of the wrong
//! shape: each would otherwise be found by a run, at the cost of an agent's
//! attempt, or not found at all. Where a type cannot be known (a context
//! value, the answer of a tool), nothing is claimed and the run decides.

use crate::ast::*;
use crate::expr::type_name;
use std::collections::HashMap;

/// A type, or "not known before the run".
type Ty = Option<Type>;
type Scopes = Vec<HashMap<String, Ty>>;

struct Typer<'a> {
    f: &'a File,
    errs: Vec<String>,
    /// What the `yield`s of each open block hand out.
    yields: Vec<Vec<Ty>>,
    /// Beside each open `yields`: whether anything yielded there holds two
    /// kinds of choice, so the name the block binds carries the mark.
    yield_mix: Vec<Option<String>>,
    /// The expression typed last, when it is a text written out (or a list
    /// of them): the one thing that can stand where one of a few texts is
    /// wanted without being of that type.
    lit: Option<Vec<String>>,
    /// Lists and `+`s (by address) that hold two kinds of choice: texts
    /// wherever texts will do, refused where one kind is wanted. A name
    /// bound to one is marked in its own scope (`mixed_key`), so that it
    /// goes with the name: shadowed, rebound or out of scope, it is gone.
    mixed: HashMap<usize, String>,
}

/// The key, beside a name in its scope, that says the name holds two kinds
/// of choice. No name can be written with a NUL in it.
fn mixed_key(name: &str) -> String {
    format!("\u{0}mixed:{name}")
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

fn written(e: &Expr) -> Option<Vec<String>> {
    match e {
        Expr::List(items) if !items.is_empty() => items.iter().map(spelled).collect(),
        other => spelled(other).map(|s| vec![s]),
    }
}

thread_local! {
    /// The types of the program that are one of a few texts. `compatible`
    /// and `plain` are asked from everywhere and are not handed the program.
    static CHOICES: std::cell::RefCell<HashMap<String, Vec<String>>> = Default::default();
}

fn choices_of(t: &Type) -> Option<Vec<String>> {
    match t {
        Type::Named(n) => CHOICES.with(|c| c.borrow().get(n).cloned()),
        _ => None,
    }
}

pub fn check(f: &File) -> Vec<String> {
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
        yields: vec![],
        yield_mix: vec![],
        lit: None,
        mixed: HashMap::new(),
    };
    for (h, line) in f.policy_gates.iter().zip(&f.policy_gate_lines) {
        if let Hook::Gate(_, cond, src) = h {
            let mut globals: HashMap<String, Ty> =
                f.context.iter().map(|c| (c.clone(), None)).collect();
            globals.extend(f.texts.iter().map(|x| (x.name.clone(), Some(Type::Text))));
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
    for r in &f.rules {
        let scopes: Scopes = vec![r
            .params
            .iter()
            .map(|p| (p.name.clone(), Some(p.ty.clone())))
            .collect()];
        let got = t.expr(&r.body, &scopes, &mut vec![], r.line);
        t.boolean(&got, r.line, &format!("the rule `{}`", r.name));
    }
    // An agent reads what it is given and the imported texts, nothing else.
    for a in &f.agents {
        let mut scope: HashMap<String, Ty> = f
            .texts
            .iter()
            .map(|x| (x.name.clone(), Some(Type::Text)))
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
    for w in &f.workflows {
        let mut globals: HashMap<String, Ty> =
            f.context.iter().map(|c| (c.clone(), None)).collect();
        globals.extend(f.texts.iter().map(|x| (x.name.clone(), Some(Type::Text))));
        globals.insert("today".into(), Some(Type::Text));
        globals.insert("started".into(), Some(Type::Text));
        globals.extend(f.team.iter().flat_map(|t| {
            t.metrics
                .iter()
                .map(|m| (m.name.clone(), Some(m.ty.clone())))
        }));
        let mut scopes: Scopes = vec![globals, HashMap::new()];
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
        for p in &w.params {
            if let Some(d) = &p.default {
                t.member(d, &Some(p.ty.clone()), w.line);
                let got = t.expr(d, &scopes, &mut vec![], w.line);
                t.fits(&got, &p.ty, w.line, &format!("the default of `{}`", p.name));
            }
            bind(&mut scopes, &p.name, Some(p.ty.clone()), None);
        }
        t.workflow(w, &mut scopes);
    }
    t.errs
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

/// Can a value of this type stand where that one is expected?
fn compatible(a: &Type, b: &Type) -> bool {
    match (plain(a), plain(b)) {
        // An address is a text, and a text may turn out to be an address.
        (Type::Text | Type::Url, Type::Text | Type::Url) => true,
        (Type::List(x), Type::List(y)) => compatible(x, y),
        (x, y) => x == y,
    }
}

fn article(t: &Type) -> String {
    let n = type_name(t);
    if n.starts_with(['A', 'I', 'U']) {
        format!("an {n}")
    } else {
        format!("a {n}")
    }
}

impl Typer<'_> {
    fn err(&mut self, line: usize, msg: String) {
        let e = format!("line {line}: {msg}");
        if !self.errs.contains(&e) {
            self.errs.push(e);
        }
    }

    fn fits(&mut self, got: &Ty, want: &Type, line: usize, what: &str) {
        if let Some(g) = got {
            // Where one of a few texts is wanted (or a list of them), only
            // that very type fits, or a text written out that is one of its
            // choices. Any other text could be anything.
            let (mut inner_g, mut inner_w) = (g, want);
            while let (Type::List(a), Type::List(b)) = (inner_g, inner_w) {
                (inner_g, inner_w) = (a, b);
            }
            if let Some(choices) = choices_of(inner_w) {
                if inner_g == inner_w {
                    return;
                }
                let name = type_name(inner_w);
                match (&self.lit, choices_of(inner_g)) {
                    (_, Some(_)) => self.err(
                        line,
                        format!(
                            "{what} is {}, where {} is expected: they are two different types",
                            article(inner_g),
                            article(inner_w)
                        ),
                    ),
                    (Some(texts), None) if matches!(plain(inner_g), Type::Text | Type::Url) => {
                        if let Some(bad) = texts.iter().find(|t| !choices.contains(t)) {
                            self.err(
                                line,
                                format!(
                                    "{bad:?} is not a {name}: it is one of {}",
                                    crate::expr::one_of(&choices)
                                ),
                            );
                        }
                    }
                    (None, None) if matches!(plain(inner_g), Type::Text | Type::Url) => self.err(
                        line,
                        format!(
                            "{what} is a text, where {} is expected: a {name} is one of {}, and a text could be anything",
                            article(inner_w),
                            crate::expr::one_of(&choices)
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
            if !compatible(g, want) {
                self.err(
                    line,
                    format!(
                        "{what} is {}, where {} is expected",
                        article(g),
                        article(want)
                    ),
                );
            }
        }
    }

    /// Whether an expression holds two kinds of choice: a list or `+` seen to,
    /// a name bound to one, or a list or `+` with one of those in it.
    fn mixed_in(&self, e: &Expr, scopes: &Scopes, locals: &[(String, Ty)]) -> Option<String> {
        if let Some(why) = self.mixed.get(&(e as *const Expr as usize)) {
            return Some(why.clone());
        }
        match e {
            // A lambda's own parameter hides any name of the scopes.
            Expr::Var(n) if locals.iter().any(|(l, _)| l == n) => None,
            Expr::Var(n) => {
                // The scope that binds the name says whether it is mixed.
                let scope = scopes.iter().rev().find(|s| s.contains_key(n))?;
                match scope.get(&mixed_key(n)) {
                    Some(Some(Type::Named(why))) => Some(why.clone()),
                    Some(_) => Some(format!("`{n}` holds two kinds of choice")),
                    None => None,
                }
            }
            Expr::Binary(l, "+", r) => self
                .mixed_in(l, scopes, locals)
                .or_else(|| self.mixed_in(r, scopes, locals)),
            Expr::List(items) => items.iter().find_map(|i| self.mixed_in(i, scopes, locals)),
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
        let mut base = want;
        while let Type::List(i) = base {
            base = i;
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
            Expr::Binary(l, "+", r) => {
                self.written_in(l, want, scopes, locals, line);
                self.written_in(r, want, scopes, locals, line);
            }
            _ => {}
        }
    }

    /// A text written out where one of a few texts is expected must be one
    /// of them.
    fn member(&mut self, e: &Expr, want: &Ty, line: usize) {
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
        if let Some(choices) = choices_of(t) {
            if !choices.contains(s) {
                self.err(
                    line,
                    format!(
                        "{s:?} is not a {}: it is one of {}",
                        type_name(t),
                        crate::expr::one_of(&choices)
                    ),
                );
            }
        }
    }

    fn boolean(&mut self, got: &Ty, line: usize, what: &str) {
        if let Some(g) = got {
            if *plain(g) != Type::Bool {
                self.err(
                    line,
                    format!("{what} is {}: it must be true or false", article(g)),
                );
            }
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
                self.expr(e, scopes, &mut vec![], line);
            }
        }
    }

    fn field(&mut self, of: &Ty, name: &str, line: usize) -> Ty {
        let Some(t) = of else { return None };
        if let Type::Named(n) = t {
            if let Some(decl) = self.f.type_decl(n).filter(|d| d.choices.is_empty()) {
                if let Some((_, ty)) = decl.fields.iter().find(|(f, _)| f == name) {
                    return Some(ty.clone());
                }
                if name != "exists" {
                    let known: Vec<&str> = decl.fields.iter().map(|(f, _)| f.as_str()).collect();
                    self.err(
                        line,
                        format!("{n} has no field `{name}` (it has: {})", known.join(", ")),
                    );
                    return None;
                }
            }
        }
        match (name, plain(t)) {
            ("exists", _) => Some(Type::Bool),
            ("len", Type::List(_) | Type::Text | Type::Url) => Some(Type::Int),
            ("words", Type::Text | Type::Url) => Some(Type::Int),
            ("lower" | "upper" | "trim", Type::Text | Type::Url) => Some(Type::Text),
            ("lines", Type::Text | Type::Url) => Some(Type::List(Box::new(Type::Text))),
            ("int", Type::Text | Type::Int) => Some(Type::Int),
            ("reverse" | "unique" | "sort", Type::List(_)) => Some(t.clone()),
            ("first" | "last", Type::List(inner)) => Some((**inner).clone()),
            ("sum", Type::List(inner)) if **inner == Type::Int => Some(Type::Int),
            ("host", Type::Url | Type::Text) => Some(Type::Text),
            (_, Type::Named(_)) => None,
            _ => {
                self.err(line, format!("{} has no `.{name}`", article(t)));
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
        let t = self.typed(e, scopes, locals, line);
        // Said last, so that it speaks of this expression and not of one
        // inside it.
        self.lit = written(e);
        t
    }

    fn typed(
        &mut self,
        e: &Expr,
        scopes: &Scopes,
        locals: &mut Vec<(String, Ty)>,
        line: usize,
    ) -> Ty {
        match e {
            Expr::Lit(v) => match v {
                serde_json::Value::Bool(_) => Some(Type::Bool),
                serde_json::Value::Number(_) => Some(Type::Int),
                serde_json::Value::String(_) => Some(Type::Text),
                _ => None,
            },
            Expr::Str(parts) => {
                for p in parts {
                    if let Part::Expr(x) = p {
                        self.expr(x, scopes, locals, line);
                    }
                }
                Some(Type::Text)
            }
            Expr::Var(n) => Self::lookup(scopes, locals, n),
            Expr::Field(o, name) => {
                let of = self.expr(o, scopes, locals, line);
                self.field(&of, name, line)
            }
            Expr::Not(x) => {
                let t = self.expr(x, scopes, locals, line);
                self.boolean(&t, line, "what follows `!`");
                Some(Type::Bool)
            }
            Expr::Neg(x) => {
                let t = self.expr(x, scopes, locals, line);
                self.fits(&t, &Type::Int, line, "what follows `-`");
                Some(Type::Int)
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
                // A list of one known kind; anything else is left to the run.
                match types.first().cloned().flatten() {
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
            Expr::Rule(name, args) if crate::expr::BUILT_IN.contains(&name.as_str()) => {
                for a in args {
                    let got = self.expr(a, scopes, locals, line);
                    self.fits(
                        &got,
                        &Type::Int,
                        line,
                        &format!("a number given to `{name}`"),
                    );
                }
                if name == "range" {
                    Some(Type::List(Box::new(Type::Int)))
                } else {
                    Some(Type::Int)
                }
            }
            Expr::Rule(name, args) => {
                let rule = self.f.rule(name);
                for (i, a) in args.iter().enumerate() {
                    let got = self.expr(a, scopes, locals, line);
                    if let Some(p) = rule.and_then(|r| r.params.get(i)) {
                        self.fits(
                            &got,
                            &p.ty,
                            line,
                            &format!("`{}`, given to the rule `{name}`,", p.name),
                        );
                    }
                }
                Some(Type::Bool)
            }
            Expr::Struct(name, items) => {
                let decl = self.f.type_decl(name);
                let mut given: Vec<String> = vec![];
                let mut open = false;
                for it in items {
                    match it {
                        StructItem::Spread(x) => match self.expr(x, scopes, locals, line) {
                            Some(Type::Named(n)) => match self.f.type_decl(&n) {
                                Some(src) => {
                                    // What a spread brings must fit where it
                                    // lands, unless a field written out
                                    // replaces it.
                                    for (fname, got) in &src.fields {
                                        let replaced = items.iter().any(
                                            |i| matches!(i, StructItem::Field(f, _) if f == fname),
                                        );
                                        let want = decl.and_then(|d| {
                                            d.fields.iter().find(|(f, _)| f == fname)
                                        });
                                        if let (false, Some((_, want))) = (replaced, want) {
                                            self.lit = None;
                                            self.fits(
                                                &Some(got.clone()),
                                                want,
                                                line,
                                                &format!(
                                                    "`{fname}` of {name}, brought by `...{n}`,"
                                                ),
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
                            given.push(fname.clone());
                            if let Some(d) = decl {
                                match d.fields.iter().find(|(f, _)| f == fname) {
                                    Some((_, want)) => {
                                        self.member(x, &Some(want.clone()), line);
                                        self.fits(&got, want, line, &format!("`{fname}` of {name}"))
                                    }
                                    None => {
                                        let known: Vec<&str> =
                                            d.fields.iter().map(|(f, _)| f.as_str()).collect();
                                        self.err(
                                            line,
                                            format!(
                                                "{name} has no field `{fname}` (it has: {})",
                                                known.join(", ")
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                let d = decl?;
                if !open {
                    let missing: Vec<&str> = d
                        .fields
                        .iter()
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
            Expr::Binary(l, op, r) => {
                let (a, b) = (
                    self.expr(l, scopes, locals, line),
                    self.expr(r, scopes, locals, line),
                );
                match *op {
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
                        if a == Some(Type::Agent) || b == Some(Type::Agent) {
                            self.err(
                                line,
                                format!("`{op}` compares an agent: compare its name, as in `\"{{checker}}\" {op} \"senior\"`"),
                            );
                        } else if let (Some(x), Some(y)) = (&a, &b) {
                            if !compatible(x, y) {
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
                    ">" | "<" | ">=" | "<=" => {
                        self.fits(&a, &Type::Int, line, &format!("the left of `{op}`"));
                        self.fits(&b, &Type::Int, line, &format!("the right of `{op}`"));
                        Some(Type::Bool)
                    }
                    "+" => match (&a, &b) {
                        (Some(Type::Int), Some(Type::Int)) => Some(Type::Int),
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
                            if x == y {
                                a.clone()
                            } else {
                                Some(Type::List(Box::new(plain(x).clone())))
                            }
                        }
                        (Some(Type::Text | Type::Url), _) | (_, Some(Type::Text | Type::Url)) => {
                            Some(Type::Text)
                        }
                        (Some(x), Some(y)) => {
                            self.err(
                                line,
                                format!("`+` cannot add {} and {}", article(x), article(y)),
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
            Expr::Call(o, method, args) => {
                // One of a few texts has a text's methods; `.or` gives back
                // one of the few when what stands in for it is one.
                let whole = self.expr(o, scopes, locals, line);
                if let (Some(t), "or", [Arg::Expr(x)]) = (&whole, method.as_str(), args.as_slice())
                {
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
                            (Some(Type::Text | Type::Url), _) => self.fits(
                                &needle,
                                &Type::Text,
                                line,
                                &format!("what `.{method}` looks for"),
                            ),
                            (Some(Type::List(inner)), "contains") => {
                                let inner = (**inner).clone();
                                self.fits(&needle, &inner, line, "what `.contains` looks for");
                            }
                            (Some(other), _) => self
                                .err(line, format!("{} has no `.{method}(...)`", article(other))),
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
                        if let Some(other) =
                            of.as_ref().filter(|t| !matches!(t, Type::Text | Type::Url))
                        {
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
                        if let Some(other) =
                            of.as_ref().filter(|t| !matches!(t, Type::Text | Type::Url))
                        {
                            self.err(
                                line,
                                format!(
                                    "`.replace` works on a text, and this is {}",
                                    article(other)
                                ),
                            );
                        }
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
                        self.fits(&n, &Type::Int, line, "the number given to `.at`");
                        return match of {
                            Some(Type::List(inner)) => Some(*inner),
                            Some(other) => {
                                self.err(
                                    line,
                                    format!(
                                        "`.at` takes from a list, and this is {}",
                                        article(&other)
                                    ),
                                );
                                None
                            }
                            None => None,
                        };
                    }
                    _ => {
                        for a in args {
                            if let Arg::Expr(x) = a {
                                self.expr(x, scopes, locals, line);
                            }
                        }
                    }
                }
                Some(Type::Bool)
            }
        }
    }

    /// The words a hook says to people, held to the types like any other text.
    fn actions(&mut self, acts: &[Action], scopes: &Scopes, line: usize) {
        for a in acts {
            if let Action::Notify(_, msg) | Action::Ask(_, msg, _) = a {
                self.parts(msg, scopes, line);
            }
            if let Action::Escalate(r) = a {
                self.agent_ref(r, scopes);
            }
        }
    }

    fn ensure(&mut self, en: &Ensure, scopes: &Scopes, line: usize) {
        match en {
            Ensure::Expr(e, src, _) => {
                let t = self.expr(e, scopes, &mut vec![], line);
                self.boolean(&t, line, &format!("`ensure {src}`"));
            }
            Ensure::Judge(parts, _) => self.parts(parts, scopes, line),
        }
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

    fn workflow(&mut self, w: &Workflow, scopes: &mut Scopes) {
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
                Hook::OnError(acts) | Hook::OnFinalize(acts) | Hook::OnFail(acts, _) => {
                    self.actions(acts, scopes, w.line)
                }
            }
        }
        self.steps(&w.body.steps, scopes, &w.out_type, &w.name);
        // A workflow that hands out a named value hands out one of its type.
        if let Some(name) = &w.out_name {
            if !w.body.steps.iter().any(|s| matches!(s, Step::Return(..))) {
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
        let first = types.first().cloned().flatten()?;
        let agree = types
            .iter()
            .all(|t| t.as_ref().is_some_and(|x| compatible(x, &first)));
        // One of a few texts in one branch and any text in another: the
        // value is a text, not one of the few.
        let same = types.iter().all(|t| t.as_ref() == Some(&first));
        agree.then(|| if same { first } else { plain(&first).clone() })
    }

    fn steps(&mut self, steps: &[Step], scopes: &mut Scopes, out: &Type, wf: &str) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    if let Some(by) = &t.by {
                        self.agent_ref(by, scopes);
                    }
                    self.parts(&t.goal, scopes, t.line);
                    if let Some(sys) = &t.system {
                        self.parts(sys, scopes, t.line);
                    }
                    if let Some(acts) = &t.on_fail {
                        self.actions(acts, scopes, t.line);
                    }
                    if let Some((example, src)) = &t.example {
                        let got = self.expr(example, scopes, &mut vec![], t.line);
                        self.fits(&got, &t.out_type, t.line, &format!("`example: {src}`"));
                    }
                    scopes.push(HashMap::from([(
                        t.out_name.clone(),
                        Some(t.out_type.clone()),
                    )]));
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
                    self.workflow(w, scopes);
                    scopes.pop();
                    if let Some(n) = &w.out_name {
                        bind(scopes, n, Some(w.out_type.clone()), None);
                    }
                }
                Step::Run(r) => {
                    let target = self.f.workflow(&r.target);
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
                    if let Some(e) = &a.show {
                        self.expr(e, scopes, &mut vec![], a.line);
                    }
                    if let Some((_, acts)) = &a.timeout {
                        self.actions(acts, scopes, a.line);
                    }
                    bind(scopes, &a.out_name, Some(a.out_type.clone()), None);
                }
                Step::For(f) => {
                    let item = match self.expr(&f.iter, scopes, &mut vec![], f.line) {
                        Some(Type::List(inner)) => Some(*inner),
                        Some(other) => {
                            self.err(
                                f.line,
                                format!(
                                    "`for {} in ...` goes through a list, and this is {}",
                                    f.var,
                                    article(&other)
                                ),
                            );
                            None
                        }
                        None => None,
                    };
                    let over_mix = self.mixed_in(&f.iter, scopes, &[]);
                    scopes.push(HashMap::new());
                    bind(scopes, &f.var, item, over_mix);
                    self.yields.push(vec![]);
                    self.yield_mix.push(None);
                    self.steps(&f.steps, scopes, out, wf);
                    scopes.pop();
                    let made = Self::yielded(self.yields.pop().unwrap_or_default())
                        .map(|t| Type::List(Box::new(t)));
                    let yielded_mix = self.yield_mix.pop().flatten();
                    if let Some(b) = &f.bind {
                        bind(scopes, b, made, yielded_mix);
                    }
                }
                Step::If(i) => {
                    let cond = self.expr(&i.cond, scopes, &mut vec![], i.line);
                    self.boolean(&cond, i.line, &format!("`if {}`", i.src));
                    self.yields.push(vec![]);
                    self.yield_mix.push(None);
                    for branch in [&i.then, &i.els] {
                        scopes.push(HashMap::new());
                        self.steps(branch, scopes, out, wf);
                        scopes.pop();
                    }
                    let types = self.yields.pop().unwrap_or_default();
                    let mut mixed_bind = self.yield_mix.pop().flatten();
                    // Both branches must hand out the same kind of thing.
                    let known: Vec<&Type> = types.iter().flatten().collect();
                    if let Some(first) = known.first() {
                        if let Some(other) = known.iter().find(|t| two_kinds_deep(t, first)) {
                            let name = i.bind.as_deref().unwrap_or("this `if`");
                            mixed_bind = Some(format!(
                                "one branch of `{name}` yields {}, another {}",
                                article(first),
                                article(other)
                            ));
                        } else if let Some(other) = known.iter().find(|t| !compatible(t, first)) {
                            self.err(
                                i.line,
                                format!(
                                    "one branch of this `if` yields {}, another {}",
                                    article(first),
                                    article(other)
                                ),
                            );
                        }
                    }
                    if let Some(b) = &i.bind {
                        bind(scopes, b, Self::yielded(types), mixed_bind);
                    }
                }
                Step::Repeat(r) => {
                    scopes.push(HashMap::from([("round".to_string(), Some(Type::Int))]));
                    self.yields.push(vec![]);
                    self.yield_mix.push(None);
                    self.steps(&r.steps, scopes, out, wf);
                    let cond = self.expr(&r.until, scopes, &mut vec![], r.line);
                    self.boolean(&cond, r.line, &format!("`until {}`", r.src));
                    scopes.pop();
                    let made = Self::yielded(self.yields.pop().unwrap_or_default());
                    let yielded_mix = self.yield_mix.pop().flatten();
                    if let Some(b) = &r.bind {
                        bind(scopes, b, made, yielded_mix);
                    }
                }
                Step::Seq(list) => self.steps(list, scopes, out, wf),
                Step::Let(name, e, line, ty) => {
                    let got = self.expr(e, scopes, &mut vec![], *line);
                    if let Some(t) = ty {
                        // `[k, "zzz"]`, `ks + ["zzz"]`: what is written out
                        // in it is held now, whatever stands beside it.
                        self.written_in(e, t, scopes, &[], *line);
                    }
                    let two = if ty.is_none() {
                        self.mixed_in(e, scopes, &[])
                    } else {
                        None
                    };
                    let got = match ty {
                        // Held to its type when the run gets there. For one
                        // of a few texts this is the way in from any text:
                        // written out, it is checked now; worked out, then.
                        Some(t) => {
                            if let Some(g) = &got {
                                // Through lists: `List<Kind>` from a list.
                                let (mut ig, mut it) = (g, t);
                                while let (Type::List(x), Type::List(y)) = (ig, it) {
                                    (ig, it) = (x, y);
                                }
                                let to_few = choices_of(it).is_some();
                                // Written out, or one of a few already: held
                                // now, like anywhere else.
                                if to_few && (self.lit.is_some() || choices_of(ig).is_some()) {
                                    self.fits(&got, t, *line, &format!("`{name}`"));
                                }
                                let via_text =
                                    to_few && matches!(plain(ig), Type::Text | Type::Url);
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
                            Some(t.clone())
                        }
                        None => got,
                    };
                    bind(scopes, name, got, two);
                }
                Step::Say(say) => self.parts(&say.text, scopes, say.line),
                Step::Wait(_) => {}
                Step::Fail(text, line) => self.parts(text, scopes, *line),
                Step::Call(c) => {
                    // An api's tool says what it takes: held to it here,
                    // not on the wire.
                    let declared = self.f.contract(&c.tool);
                    // What the step says it gets is what the tool says it
                    // answers: two words for it could not both be held.
                    if let Some(out) = declared.and_then(|t| t.output.as_ref()) {
                        if out != &c.out_type {
                            self.err(
                                c.line,
                                format!(
                                    "`call {}` is read as {}, but the tool's contract says it answers {}",
                                    c.tool,
                                    crate::expr::type_name(&c.out_type),
                                    crate::expr::type_name(out)
                                ),
                            );
                        }
                    }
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
                    bind(scopes, &c.out_name, Some(c.out_type.clone()), None);
                }
                Step::Emit(e) => {
                    let got = self.expr(&e.value, scopes, &mut vec![], e.line);
                    if let Some(sig) = self.f.signal(&e.signal) {
                        self.member(&e.value, &Some(sig.ty.clone()), e.line);
                        self.fits(
                            &got,
                            &sig.ty,
                            e.line,
                            &format!("what `emit {}` sends", e.signal),
                        );
                    }
                }
                Step::Post(po) => {
                    let got = self.expr(&po.value, scopes, &mut vec![], po.line);
                    if let Some(m) = self.f.metric(&po.metric) {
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
                Step::Ensure(en, line, _, _) => self.ensure(en, scopes, *line),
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
            }
        }
    }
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
fn bind(scopes: &mut Scopes, name: &str, ty: Ty, mixed: Option<String>) {
    let scope = scopes.last_mut().unwrap();
    scope.insert(name.to_string(), ty);
    if let Some(why) = mixed {
        scope.insert(mixed_key(name), Some(Type::Named(why)));
    } else {
        scope.remove(&mixed_key(name));
    }
}
