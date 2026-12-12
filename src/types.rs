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
    /// What `one_type` just saw of two kinds of choice, for the `if` or the
    /// `match` it was asked by.
    one_mix: Option<String>,
    /// The still values a question was asked of, each with the names it
    /// reads: what is carried along when one of those names is asked about.
    asked: std::collections::BTreeMap<String, Vec<String>>,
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
        // Every branch a text written out: the value is one of them.
        Expr::If(_, a, b) => {
            let mut all = written(&a.value)?;
            all.extend(written(&b.value)?);
            Some(all)
        }
        Expr::Match(_, arms, None) => {
            let mut all = vec![];
            for arm in arms {
                all.extend(written(&arm.body.value)?);
            }
            Some(all)
        }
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
        one_mix: None,
        asked: Default::default(),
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
    // An `fn` gives a value of the type it says, from inputs of the types
    // it says.
    for d in &f.fns {
        let mut scope: HashMap<String, Ty> = HashMap::new();
        for p in &d.params {
            if let Some(x) = &p.default {
                t.member(x, &Some(p.ty.clone()), d.line);
                let got = t.expr(x, &vec![scope.clone()], &mut vec![], d.line);
                t.fits(
                    &got,
                    &p.ty,
                    d.line,
                    &format!("the default of `{}`, an input of fn `{}`,", p.name, d.name),
                );
            }
            scope.insert(p.name.clone(), Some(p.ty.clone()));
        }
        let scopes: Scopes = vec![scope];
        let got = t.block(&d.body, &scopes, &mut vec![], d.line);
        t.lit = written(&d.body.value);
        t.member(&d.body.value, &Some(d.out.clone()), d.line);
        t.fits(&got, &d.out, d.line, &format!("what fn `{}` gives", d.name));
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
        // `none` stands for any optional, and a value where it may be none.
        (Type::Optional(x), Type::Optional(y)) => {
            a.is_nothing() || b.is_nothing() || compatible(x, y)
        }
        (x, Type::Optional(y)) => compatible(x, y),
        (x, y) => x == y,
    }
}

/// The shapes of an enum, when the type is one.
fn shapes_of<'f>(t: &Type, f: &'f File) -> Option<&'f TypeDecl> {
    match t {
        Type::Named(n) => f.type_decl(n).filter(|d| !d.variants.is_empty()),
        _ => None,
    }
}

fn article(t: &Type) -> String {
    if t.is_nothing() {
        return "none".into();
    }
    let n = type_name(t);
    if n.starts_with(['A', 'E', 'I', 'O', 'U']) {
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
            Expr::Binary(l, "+", r) => self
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
        let t = t.solid();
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

    /// The names a condition shows not to be none, when it holds (`when`)
    /// or when it does not: `note != none`, `a != none && b != none`,
    /// `!(note == none)`. Each with the type it then has. A field of a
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
                let mut all = vec![(key.clone(), Some(*inner))];
                if matches!(asked.as_ref(), Expr::Var(_)) {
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
    /// `return` or a `fail`, or on an `if` whose two branches do.
    fn leaves(steps: &[Step]) -> bool {
        match steps.last() {
            Some(Step::Return(..)) | Some(Step::Fail(..)) => true,
            Some(Step::If(i)) => Self::leaves(&i.then) && Self::leaves(&i.els),
            _ => false,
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
        if let Type::Optional(_) = t {
            if name == "exists" {
                return Some(Type::Bool);
            }
            self.err(
                line,
                format!(
                    "`.{name}` is read of {}, which may be none: read it with `?.{name}`, say what stands for none with `??`, or `match` it",
                    article(t)
                ),
            );
            return None;
        }
        if let Some(decl) = shapes_of(t, self.f) {
            return match name {
                "exists" => Some(Type::Bool),
                // Which shape it is, by name.
                "is" => Some(Type::Text),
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
        // `leads.at(1).note`, `pick(x)`, after `... != none` was asked of
        // it: what it is has been worked out, and said, where it was asked.
        if matches!(e, Expr::Call(..) | Expr::Rule(..) | Expr::Agent(_)) {
            if let Some((names, key)) = self.path(e) {
                if let Some(t) = Self::settled(scopes, locals, &names, &key) {
                    return t;
                }
            }
        }
        match e {
            Expr::Lit(v) => match v {
                serde_json::Value::Bool(_) => Some(Type::Bool),
                serde_json::Value::Number(_) => Some(Type::Int),
                serde_json::Value::String(_) => Some(Type::Text),
                serde_json::Value::Null => Some(Type::nothing()),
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
            Expr::Var(n) => {
                let bound = locals.iter().any(|(l, _)| l == n)
                    || scopes.iter().any(|sc| sc.contains_key(n));
                match self.f.variant(n) {
                    _ if !bound && n == "none" => Some(Type::nothing()),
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
                let t = self.one_type(vec![a, b], line, "the two branches of the `if`");
                self.mark_mixed(e);
                t
            }
            Expr::Match(of, arms, ruled) => {
                let t = self.matched(of, arms, *ruled, scopes, locals, line);
                self.mark_mixed(e);
                t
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
                if let Some((names, key)) = self.path(e) {
                    if let Some(t) = Self::settled(scopes, locals, &names, &key) {
                        return t;
                    }
                }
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
                    // What may be none may be left out.
                    let missing: Vec<&str> = d
                        .fields
                        .iter()
                        .filter(|(_, ty)| !matches!(ty, Type::Optional(_)))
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
                let none_written = |x: &Expr| match x {
                    Expr::Lit(serde_json::Value::Null) => true,
                    Expr::Var(n) => {
                        n == "none"
                            && !locals.iter().any(|(l, _)| l == n)
                            && !scopes.iter().any(|sc| sc.contains_key(n))
                    }
                    _ => false,
                };
                match *op {
                    "??" => match &a {
                        Some(t) if t.is_nothing() => b,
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
                            self.err(
                                    line,
                                    format!(
                                        "the left of `??` is {}, which is never none: `??` has nothing to stand in for",
                                        article(t)
                                    ),
                                );
                            a.clone()
                        }
                        None => b,
                    },
                    "==" | "!=" if none_written(l) || none_written(r) => {
                        let other = if none_written(l) { &b } else { &a };
                        if let Some(t) = other {
                            if !matches!(t, Type::Optional(_)) {
                                self.err(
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
                        // Two agents are the same when they are the same
                        // agent, given the same things.
                        if let (Some(x), Some(y)) = (&a, &b) {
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
            let two = self.mixed_in(e, scopes, locals);
            locals.push((name.clone(), t));
            if let Some(why) = two {
                locals.push((mixed_key(name), Some(Type::Named(why))));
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
        if let Some(other) = solid
            .iter()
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
        let one = if same { first } else { plain(&first).clone() };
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
        let (params, out, what) = match (self.f.func(name), self.f.variant(name)) {
            (Some(d), _) => (d.params.clone(), d.out.clone(), format!("`{name}`")),
            (None, Some((decl, shape))) => (
                shape.params(),
                Type::Named(decl.name.clone()),
                format!("`{}`", shape.tag()),
            ),
            (None, None) => return None,
        };
        let pairs = paired(&params, args, names);
        for a in args {
            let got = self.expr(a, scopes, locals, line);
            if let Some((p, _)) = pairs.iter().find(|(_, x)| std::ptr::eq(*x, a)) {
                self.member(a, &Some(p.ty.clone()), line);
                self.fits(
                    &got,
                    &p.ty,
                    line,
                    &format!("`{}`, given to {what},", p.name),
                );
            }
        }
        Some(out)
    }

    /// What a pattern must be shown, and the names it gives, each with its
    /// type.
    fn pattern(&mut self, p: &Pattern, of: &Ty, line: usize, binds: &mut Vec<(String, Ty)>) {
        match p {
            Pattern::Wild => {}
            Pattern::Bind(n) => binds.push((n.clone(), of.clone())),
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
                            self.err(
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
                                        "{s:?} is not a {}: it is one of {}",
                                        type_name(solid),
                                        crate::expr::one_of(&choices)
                                    ),
                                );
                            }
                        } else if !matches!(plain(solid), Type::Text | Type::Url) {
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
                        if *solid != Type::Int {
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
                if let Some(t) = of {
                    if *t.solid() != Type::Named(decl.name.clone()) {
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
                    self.pattern(sub, &field.map(|(_, t)| t.clone()), line, binds);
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
        let skip = ruled.unwrap_or(0);
        // `lead?.company`, written by the parser as a `match` on the lead.
        let chained = matches!(arms, [_, Arm { pats, .. }]
            if matches!(pats.as_slice(), [Pattern::Bind(n)] if n == crate::parser::MAYBE));
        if chained {
            if let Some(t) = whole.as_ref().filter(|t| !matches!(t, Type::Optional(_))) {
                self.err(
                    line,
                    format!(
                        "`?.` is asked of {}, which is never none: a plain `.` reads it",
                        article(t)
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
        for (i, arm) in arms.iter().enumerate() {
            let at = if arm.line > 0 { arm.line } else { line };
            let said = i >= skip;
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
                self.pattern(p, &left, at, &mut names);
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
                        Pattern::Variant(..) => {}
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
                    } else if let Some(decl) = shapes_of(solid, self.f) {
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
                    } else if !t.is_nothing() {
                        missing.push(format!("every other {}", type_name(solid)));
                    }
                }
            }
            if !missing.is_empty() {
                let about = match &whole {
                    Some(t) => format!(" on {}", article(t)),
                    None => String::new(),
                };
                self.err(
                    line,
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
        self.one_type(gives, line, "the arms of the `match`")
    }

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
                Hook::OnError(acts)
                | Hook::OnCancel(acts)
                | Hook::OnFinalize(acts)
                | Hook::OnFail(acts, _) => self.actions(acts, scopes, w.line),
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
                    let mut mixed_bind = self.yield_mix.pop().flatten();
                    // Both branches must hand out the same kind of thing.
                    let known: Vec<&Type> = types.iter().flatten().collect();
                    if let Some(first) = known.first() {
                        // An `if` the engine wrote for a `match` is
                        // spoken of as what was written.
                        let what = if matches!(i.cond, Expr::Match(_, _, Some(_))) {
                            "one arm of this `match`"
                        } else {
                            "one branch of this `if`"
                        };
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
                                    "{what} yields {}, another {}",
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
