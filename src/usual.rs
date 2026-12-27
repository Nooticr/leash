//! What a field is where nothing says it: `gift: Bool = false`.
//!
//! The value is written out in the type, and worked out once, when the
//! program is read. A value of the type has it from the moment it comes to
//! be: a record the program makes, an input, what a model or a tool answers,
//! a signal, what a memory or a queue kept from before the field was there.
//! So nothing that reads the field asks whether it was said.

use crate::ast::{Expr, File, Part, StructItem, Type};
use crate::expr::{conform, plain_value, type_name, whole};
use serde_json::Value;
use std::collections::HashMap;

/// How many values a default may hold with all the defaults of what it holds,
/// and through how many types it may go.
const MOST: usize = 10_000;
const DEEP: usize = 100;

/// The defaults of each type, worked out and held to their fields' types.
/// Answers what is wrong with them.
pub fn settle(file: &mut File) -> Vec<String> {
    let mut errs = vec![];
    if file.types.iter().all(|t| t.held.defaults.is_empty()) {
        return errs;
    }
    let mut all: Vec<Vec<(String, Value)>> = vec![];
    for t in &file.types {
        let mut its = vec![];
        // (What is wrong with those of `Page` is not said again of a
        // `Page<Lead>`.)
        let from = errs.len();
        for (field, e) in &t.held.defaults {
            let ty = t.fields.iter().find(|(f, _)| f == field).map(|(_, t)| t);
            let said = |why: String| {
                format!(
                    "line {}: the default of `{}.{field}`: {why}",
                    t.line, t.name
                )
            };
            if ty.is_some_and(|ty| *file.solid(ty) == Type::Secret) {
                errs.push(said(
                    "a key or a token is given to a run, and is never written in a program".into(),
                ));
                crate::about::note_default(&errs[errs.len() - 1], field);
                continue;
            }
            if let Some(what) = not_written_out(e, file) {
                errs.push(said(format!(
                    "{what} is worked out where a record is made. A default is the same for every record, and written out: `false`, `0`, `\"new\"`, `[]`"
                )));
                crate::about::note_default(&errs[errs.len() - 1], field);
                continue;
            }
            match plain_value(e, file) {
                Ok(v) => its.push((field.clone(), v)),
                Err(why) => {
                    errs.push(said(why));
                    crate::about::note_default(&errs[errs.len() - 1], field);
                }
            }
        }
        if t.origin.is_some() {
            errs.truncate(from);
        }
        all.push(its);
    }
    let mut each = vec![];
    for (t, its) in file.types.iter_mut().zip(all) {
        each.extend(its.iter().map(|(f, _)| (t.name.clone(), f.clone())));
        t.held.usual = its;
    }
    // What a default holds has the defaults of its own type.
    let mut all = Completing {
        file: &mut *file,
        met: HashMap::new(),
        errs,
    };
    for (name, field) in each {
        all.complete(&name, &field, 0);
    }
    let (met, mut errs) = (all.met, all.errs);
    for t in &file.types {
        // A type that takes types is held to with those it is given.
        if !t.params.is_empty() {
            continue;
        }
        for (field, v) in &t.held.usual {
            let Some((_, ty)) = t.fields.iter().find(|(f, _)| f == field) else {
                continue;
            };
            // What is wrong with one is not said again of each that holds it.
            if met.get(&(t.name.clone(), field.clone())) == Some(&Some(false)) {
                continue;
            }
            if let Err(why) = conform(v, ty, file) {
                errs.push(format!(
                    "line {}: the default of `{}.{field}`, which is {}: {why}",
                    t.line,
                    t.name,
                    crate::expr::a_type(ty)
                ));
                crate::about::note_default(&errs[errs.len() - 1], field);
            }
        }
    }
    errs
}

/// The defaults on their way to being complete.
struct Completing<'a> {
    file: &'a mut File,
    /// By type and field, whether the default is right as far as it goes, and
    /// so are those that it holds; `None` while they are completed.
    met: HashMap<(String, String), Option<bool>>,
    errs: Vec<String>,
}

impl Completing<'_> {
    /// The default is no default: what is wrong with it.
    fn wrong(&mut self, i: usize, field: &str, why: &str) -> bool {
        let t = &mut self.file.types[i];
        t.held.usual.retain(|(f, _)| f != field);
        let said = format!("line {}: the default of `{}.{field}` {why}", t.line, t.name);
        crate::about::note_default(&said, field);
        self.errs.push(said);
        false
    }

    /// What a default holds is given the defaults of its own types: each is
    /// complete before one that holds it. Whether it is right so far.
    fn complete(&mut self, name: &str, field: &str, deep: usize) -> bool {
        let Some(i) = self.file.types.iter().position(|t| t.name == name) else {
            return true;
        };
        let t = &self.file.types[i];
        let (Some(raw), Some((_, ty))) = (
            t.held.usually(field).cloned(),
            t.fields.iter().find(|(f, _)| f == field).cloned(),
        ) else {
            // One that has none, or whose own was wrong.
            return !t.held.defaults.iter().any(|(f, _)| f == field);
        };
        let at = (name.to_string(), field.to_string());
        match self.met.get(&at) {
            Some(Some(right)) => return *right,
            Some(None) => {
                return self.wrong(i, field, "holds another of its own kind, with its default, and so without end: `none`, or an empty list, ends it");
            }
            None if deep > DEEP => {
                return self.wrong(i, field, "goes through more than 100 types that each have the next as a default: write out what it holds");
            }
            None => self.met.insert(at.clone(), None),
        };
        let mut asks = vec![];
        asked_of(&raw, &ty, self.file, &mut asks);
        let mut right = true;
        for (name, field) in asks {
            right &= self.complete(&name, &field, deep + 1);
        }
        let now = whole(raw, &ty, self.file);
        if how_many(&now) > MOST {
            right = self.wrong(
                i,
                field,
                "holds more than 10,000 values, with the defaults of what it holds",
            );
        }
        // (It is gone where it was found to have no end.)
        let its = &mut self.file.types[i].held.usual;
        match its.iter_mut().find(|(f, _)| f == field) {
            Some((_, v)) => *v = now,
            None => right = false,
        }
        self.met.insert(at, Some(right));
        right
    }
}

/// The defaults that `whole` gives to what a value holds: of which type, and
/// of which field.
fn asked_of(v: &Value, ty: &Type, f: &File, out: &mut Vec<(String, String)>) {
    match (f.under(ty), v) {
        (Type::Optional(inner), v) => asked_of(v, inner, f, out),
        (Type::List(inner), Value::Array(all)) => {
            all.iter().for_each(|x| asked_of(x, inner, f, out));
        }
        (Type::Map(inner), Value::Object(m)) => {
            m.values().for_each(|x| asked_of(x, inner, f, out));
        }
        (Type::Tuple(parts), Value::Array(all)) => {
            for (x, t) in all.iter().zip(parts) {
                asked_of(x, t, f, out);
            }
        }
        (Type::Named(name), Value::Object(m)) => {
            let Some(d) = f.type_decl(name) else { return };
            let shape = f.variant_of(d, v).filter(|_| !d.variants.is_empty());
            for (field, t) in shape.map_or(&d.fields, |s| &s.fields) {
                match m.get(field) {
                    Some(x) if !x.is_null() => asked_of(x, t, f, out),
                    _ => out.push((name.clone(), field.clone())),
                }
            }
        }
        _ => {}
    }
}

fn how_many(v: &Value) -> usize {
    match v {
        Value::Array(all) => 1 + all.iter().map(how_many).sum::<usize>(),
        Value::Object(m) => 1 + m.values().map(how_many).sum::<usize>(),
        _ => 1,
    }
}

/// What in a default is not written out, and so has no place in one.
fn not_written_out(e: &Expr, f: &File) -> Option<String> {
    let none_of = |all: &[Expr]| all.iter().find_map(|e| not_written_out(e, f));
    match e {
        Expr::Lit(_) => None,
        Expr::Str(parts) => parts
            .iter()
            .any(|p| !matches!(p, Part::Lit(_)))
            .then(|| "a text with a value in it".to_string()),
        Expr::Neg(x) if matches!(**x, Expr::Lit(_)) => None,
        Expr::List(all) | Expr::Tuple(all) => none_of(all),
        Expr::Struct(_, items) => items.iter().find_map(|i| match i {
            StructItem::Field(_, x) => not_written_out(x, f),
            StructItem::Spread(_) => Some("another record, spread into it,".to_string()),
        }),
        Expr::Var(n) if n == "none" || f.variant(n).is_some() => None,
        Expr::Rule(n, all) if f.variant(n).is_some() => none_of(all),
        // `Map { "nord": 3 }`, as the parser has it.
        Expr::Call(of, n, none) if n == "to_map" && none.is_empty() => not_written_out(of, f),
        Expr::Var(n) => Some(format!("`{n}`")),
        Expr::Rule(n, _) | Expr::Call(_, n, _) => Some(format!("`{n}(...)`")),
        _ => Some("it".to_string()),
    }
}

/// `= false`, as a field's default is shown: the value as JSON has it, and a
/// long one cut.
pub fn shown(v: &Value) -> String {
    crate::expr::short(v, 60)
}

/// A field's type with its default: `Bool = false`.
pub fn typed(ty: &Type, field: &str, held: &crate::ast::Held) -> String {
    match held.usually(field) {
        Some(v) if v.is_string() => format!("{} = {v}", type_name(ty)),
        Some(v) => format!("{} = {}", type_name(ty), shown(v)),
        None => type_name(ty),
    }
}
