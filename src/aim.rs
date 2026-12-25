//! What the tasks of a `repeat` are told of the condition it waits for.
//!
//! Whoever makes the work is told: an agent cannot aim at what it was never
//! shown. Whoever judges it is told nothing, or its verdict would be the one
//! that ends the loop. And one whose own word ends it (`until step.done`) is
//! told that it does, not that it must.

use crate::ast::{Expr, File, Part, Repeat, Step, StructItem, Type};
use crate::expr;
use serde_json::Value;
use std::collections::HashMap;

/// What the condition reads of a task's result.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// A yes or a no, one of a few words, whether something is there: what
    /// the agent says of the work.
    Said,
    /// A number: a score, or a figure of the work itself.
    Count,
    /// A list: of problems, or of what was asked for.
    Listed,
    /// The whole of a record, looked at by an `fn` or a rule.
    Whole,
    /// The words of the work.
    Words,
}

/// A part of a condition, by the task it comes from.
type Leaf = (String, Kind);

pub struct Aim {
    /// The names the condition reads that a judge's word makes.
    pub measures: Vec<String>,
    /// The results of the tasks that judge.
    pub judges: Vec<String>,
    /// The tasks told what the loop waits for and not that they must bring it
    /// about: those whose own word ends it, and those that come after others.
    pub plainly: Vec<String>,
}

struct Trace<'f> {
    file: &'f File,
    /// What each name of the round is made of.
    from: HashMap<String, Vec<Leaf>>,
    types: HashMap<String, Type>,
    /// The tasks that read what another task of the round made.
    after: Vec<String>,
}

pub fn of(file: &File, r: &Repeat) -> Aim {
    let mut t = Trace {
        file,
        from: HashMap::new(),
        types: HashMap::new(),
        after: vec![],
    };
    t.steps(&r.steps);
    let mut aims = vec![];
    expr::reads(&r.until, &mut vec![], &mut aims);
    let leaves = t.leaves(&r.until);
    let judges: Vec<String> = t
        .after
        .iter()
        .filter(|n| leaves.iter().any(|(of, k)| of == *n && *k != Kind::Words))
        .cloned()
        .collect();
    let measures = aims
        .into_iter()
        .filter(|a| {
            let made = t.from.get(a);
            made.is_some_and(|l| l.iter().any(|(of, _)| judges.contains(of)))
        })
        .collect();
    let mut plainly = t.after.clone();
    plainly.extend(
        leaves
            .iter()
            .filter(|(_, k)| *k == Kind::Said)
            .map(|(of, _)| of.clone()),
    );
    plainly.retain(|n| !judges.contains(n));
    Aim {
        measures,
        judges,
        plainly,
    }
}

impl Trace<'_> {
    fn steps(&mut self, steps: &[Step]) {
        for s in steps {
            match s {
                Step::Task(t) => {
                    let mut read = t.reads.clone();
                    read.extend(t.kept.reads.iter().map(|k| k.name.clone()));
                    expr::parts_read(&t.goal, &mut vec![], &mut read);
                    if let Some(parts) = &t.system {
                        expr::parts_read(parts, &mut vec![], &mut read);
                    }
                    let others = |n: &String| self.from.get(n).is_some_and(|l| !l.is_empty());
                    let after = read.iter().any(others);
                    let name = t.out_name.clone();
                    if after {
                        self.after.push(name.clone());
                    }
                    let made = vec![(name.clone(), Kind::Words)];
                    // What it remembers is read by the tasks after it.
                    for k in &t.kept.remembers {
                        self.from
                            .entry(k.name.clone())
                            .or_default()
                            .extend(made.clone());
                    }
                    self.types.insert(name.clone(), t.out_type.clone());
                    self.from.insert(name, made);
                }
                Step::Let(name, e, ..) => {
                    let l = self.leaves(e);
                    self.from.insert(name.clone(), l);
                }
                other => {
                    let mut out = vec![];
                    for b in other.blocks() {
                        self.steps(b);
                        self.yielded(b, &mut out);
                    }
                    let bind = match other {
                        Step::For(x) => &x.bind,
                        Step::If(x) => {
                            out.extend(self.leaves(&x.cond));
                            &x.bind
                        }
                        Step::Repeat(x) => &x.bind,
                        Step::Race(x) => &x.bind,
                        Step::Listen(x) => &x.bind,
                        Step::Stages(x) => &x.bind,
                        Step::Hold(x) => &x.bind,
                        _ => &None,
                    };
                    if let Some(name) = bind {
                        self.from.insert(name.clone(), out);
                    }
                }
            }
        }
    }

    /// What a block hands on is made of.
    fn yielded(&self, steps: &[Step], out: &mut Vec<Leaf>) {
        for s in steps {
            match s {
                Step::Yield(e, _) => out.extend(self.leaves(e)),
                Step::For(_) | Step::Repeat(_) | Step::Listen(_) | Step::Stages(_) => {}
                other => other
                    .blocks()
                    .into_iter()
                    .for_each(|b| self.yielded(b, out)),
            }
        }
    }

    /// The results of tasks an expression is worked out from.
    fn leaves(&self, e: &Expr) -> Vec<Leaf> {
        let mut out = vec![];
        self.walk(e, &mut vec![], &mut out);
        out
    }

    fn walk(&self, e: &Expr, bound: &mut Vec<String>, out: &mut Vec<Leaf>) {
        if let Some((name, path)) = place(e) {
            if bound.contains(&name) {
                return;
            }
            match self.types.get(&name) {
                Some(ty) => out.push((name, self.kind(ty, &path))),
                None => out.extend(self.from.get(&name).cloned().unwrap_or_default()),
            }
            return;
        }
        match e {
            // `feedback == none`: whether something is there.
            Expr::Binary(l, "==" | "!=", r) if none(l) || none(r) => {
                let from = out.len();
                self.walk(if none(l) { r } else { l }, bound, out);
                for leaf in &mut out[from..] {
                    leaf.1 = Kind::Said;
                }
            }
            Expr::Binary(l, _, r) => {
                self.walk(l, bound, out);
                self.walk(r, bound, out);
            }
            Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => self.walk(o, bound, out),
            Expr::Call(o, _, args) => {
                self.walk(o, bound, out);
                for a in args {
                    match a {
                        crate::ast::Arg::Expr(x) => self.walk(x, bound, out),
                        crate::ast::Arg::Lambda(p, body) => {
                            bound.push(p.clone());
                            self.walk(body, bound, out);
                            bound.pop();
                        }
                    }
                }
            }
            Expr::Str(parts) => {
                for p in parts {
                    if let Part::Expr(x) = p {
                        self.walk(x, bound, out);
                    }
                }
            }
            Expr::If(..) | Expr::Match(..) => {
                for (x, names) in e.inner() {
                    let before = bound.len();
                    bound.extend(names);
                    self.walk(x, bound, out);
                    bound.truncate(before);
                }
            }
            Expr::Struct(_, items) => {
                for i in items {
                    match i {
                        StructItem::Spread(x) | StructItem::Field(_, x) => self.walk(x, bound, out),
                    }
                }
            }
            Expr::List(all) | Expr::Tuple(all) => all.iter().for_each(|x| self.walk(x, bound, out)),
            // What the round before left is no work of this one.
            Expr::Rule(name, _) if name == expr::PREVIOUS || name == expr::WORK => {}
            Expr::Rule(_, args) => args.iter().for_each(|x| self.walk(x, bound, out)),
            Expr::Check(_, args) => args.iter().for_each(|(_, x)| self.walk(x, bound, out)),
            Expr::Agent(r) => r.args.iter().for_each(|x| self.walk(x, bound, out)),
            Expr::Lit(_) | Expr::Var(_) => {}
        }
    }

    fn kind(&self, ty: &Type, path: &[String]) -> Kind {
        let ty = match ty {
            Type::Optional(t) => t,
            t => t,
        };
        if let (Type::Named(n), Some((field, rest))) = (ty, path.split_first()) {
            let of = self.file.type_decl(n);
            if let Some((_, t)) = of.and_then(|d| d.fields.iter().find(|(f, _)| f == field)) {
                return self.kind(t, rest);
            }
        }
        match ty {
            Type::Bool => Kind::Said,
            Type::Named(n) => match self.file.type_decl(n) {
                Some(d) if !d.choices.is_empty() || !d.variants.is_empty() => Kind::Said,
                _ => Kind::Whole,
            },
            Type::Int | Type::Number | Type::Money | Type::Duration => Kind::Count,
            Type::List(_) => Kind::Listed,
            _ => Kind::Words,
        }
    }
}

/// `verdict.report.ok`: a name, and what is read of it.
fn place(e: &Expr) -> Option<(String, Vec<String>)> {
    match e {
        Expr::Var(n) => Some((n.clone(), vec![])),
        Expr::Field(o, f) => {
            let (n, mut path) = place(o)?;
            path.push(f.clone());
            Some((n, path))
        }
        _ => None,
    }
}

fn none(e: &Expr) -> bool {
    matches!(e, Expr::Lit(Value::Null))
}
