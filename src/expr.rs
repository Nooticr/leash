//! Expressions are pure: comparisons, a few list and text properties, and
//! `check tool(...)`, the one form that reaches the host. Anything heavier
//! belongs in a tool, which keeps every `ensure` cheap to evaluate and replay.

use crate::ast::*;
use crate::host::Host;
use crate::money::Money;
use crate::number::Num;
use crate::shared::{Fields, Kept, Val};
use serde_json::{Map, Value};
use std::collections::HashMap;

pub struct Env<'e> {
    pub file: &'e File,
    pub globals: &'e HashMap<String, Value>,
    pub scopes: &'e [HashMap<String, Value>],
    /// The agents the workflows around have named, each as the value it
    /// is with what it was given there, the nearest last: what an agent
    /// named alone in an expression is.
    pub agents: &'e [(String, Value)],
}

impl Env<'_> {
    /// The program and what is known everywhere in it, and nothing of where
    /// this is read: what a call, a rule or a default sees.
    pub(crate) fn alone(&self) -> Env<'_> {
        Env {
            file: self.file,
            globals: self.globals,
            scopes: &[],
            agents: &[],
        }
    }

    fn get(&self, name: &str) -> Option<&Value> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.get(name))
            .or_else(|| self.globals.get(name))
    }
}

pub(crate) type Locals = Vec<(String, Val)>;

/// What one evaluation reads: the names around it, and those of them it has
/// read already, as it has them.
pub(crate) struct Around<'e> {
    pub env: &'e Env<'e>,
    pub kept: &'e Kept,
}

impl Around<'_> {
    pub(crate) fn get(&self, name: &str, locals: &Locals) -> Option<Val> {
        match locals.iter().rev().find(|(n, _)| n == name) {
            Some((_, v)) => Some(v.clone()),
            None => self.env.get(name).map(|v| self.kept.read(v)),
        }
    }

    fn has(&self, name: &str, locals: &Locals) -> bool {
        locals.iter().any(|(n, _)| n == name) || self.env.get(name).is_some()
    }
}

pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "none".into(),
        // An agent reads as its name.
        Value::Object(m)
            if m.len() == 2
                && m.get("agent").is_some_and(Value::is_string)
                && m.get("given").is_some_and(Value::is_object) =>
        {
            m["agent"].as_str().unwrap_or_default().to_string()
        }
        // An amount of money as a person writes it: 18.50 EUR.
        Value::Object(m) if m.len() == 2 && m.contains_key("money") => match Money::read(v) {
            Ok(amount) => amount.to_string(),
            Err(_) => v.to_string(),
        },
        // Without the `.0` or the exponent JSON writes.
        Value::Number(n) => crate::number::shown(n),
        other => other.to_string(),
    }
}

/// `writer("a note")`, where the agent `writer` takes nothing.
pub(crate) fn an_agent_works(name: &str) -> String {
    format!("agent `{name}` takes no inputs, and is not called as a function is: it works at a task, `task answer -> reply: Text {{ by: {name}  goal: \"...\"  ensure reply.len > 0 else \"it says something\" }}`")
}

/// The value an agent named in an expression makes: named alone, the agent
/// as a workflow around gave it its inputs; else the agent with what it is
/// given here, and its defaults for the rest.
fn agent_made(
    decl: &AgentDecl,
    args: &[Expr],
    names: &[Option<String>],
    around: &Around,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    if args.is_empty() {
        if let Some((_, v)) = around
            .env
            .agents
            .iter()
            .rev()
            .find(|(n, _)| n == &decl.name)
        {
            return Ok(Val::from(v));
        }
    }
    if decl.params.is_empty() && !args.is_empty() {
        return Err(an_agent_works(&decl.name));
    }
    let what = format!("agent `{}`", decl.name);
    let ordered =
        crate::link::in_order(&what, args, names, &decl.params).map_err(|e| e.join("; "))?;
    if ordered.len() > decl.params.len() {
        return Err(format!(
            "agent `{}` takes {} input(s), got {}: it is `{}`",
            decl.name,
            decl.params.len(),
            ordered.len(),
            decl.signature()
        ));
    }
    let mut given = Map::new();
    for (i, p) in decl.params.iter().enumerate() {
        let v = match (ordered.get(i), &p.default) {
            (Some(e), _) => work_out(e, around, locals, host)?,
            (None, Some(d)) => {
                let plain = around.env.alone();
                let plain = Around {
                    env: &plain,
                    kept: around.kept,
                };
                work_out(d, &plain, &mut vec![], host)?
            }
            (None, None) => {
                return Err(format!(
                    "agent `{}` takes `{}` and nothing here gives it: it is `{}`",
                    decl.name,
                    p.name,
                    decl.signature()
                ))
            }
        };
        let v = v.into_value()?;
        conform(&v, &p.ty, around.env.file)
            .map_err(|m| format!("agent `{}`, `{}`: {m}", decl.name, p.name))?;
        given.insert(p.name.clone(), v);
    }
    Ok(Val::from(
        serde_json::json!({"agent": decl.name, "given": given}),
    ))
}

/// A field of a value, or a method of the language asked of it without
/// brackets: `x.len` is `x.len()`, and stops the run where `x.len()` would.
pub(crate) fn field(v: &Val, name: &str) -> Result<Val, String> {
    match v {
        Val::Object(m) => {
            if let Some(x) = m.get(name) {
                return Ok(x.clone());
            }
            // What any value answers (`.to_json`), or nothing at all.
            if name != "exists"
                && crate::members::call(name, &Value::Null, &[]).is_none()
                && money(v).is_none()
            {
                return Ok(Val::Null);
            }
        }
        // What is read of a list without going through it.
        Val::List(items) => {
            // `pair.0`: a part of a tuple, by its place.
            if let Ok(i) = name.parse::<usize>() {
                return Ok(items.get(i).cloned().unwrap_or(Val::Null));
            }
            match name {
                "len" => return Ok(Val::from(items.len())),
                "is_empty" => return Ok(Val::Bool(items.is_empty())),
                "exists" => return Ok(Val::Bool(!items.is_empty())),
                // Of an empty list there is no first and no last: no value,
                // which `.exists` and any comparison will say.
                "first" => return Ok(items.get(0).cloned().unwrap_or(Val::Null)),
                "last" => return Ok(items.last().cloned().unwrap_or(Val::Null)),
                _ => {}
            }
        }
        _ => {}
    }
    field_of(&v.out()?, name).map(Val::from)
}

/// The same, where the value may be an agent: `who.name`, `who.can`.
pub(crate) fn field_in(v: &Val, name: &str, f: &File) -> Result<Val, String> {
    if name == "can" || name == "name" {
        let of = match v {
            Val::Object(m) if m.get(name).is_none() => m.get("agent").cloned(),
            Val::Object(_) | Val::List(_) => None,
            _ => Some(v.clone()),
        };
        let of = of.and_then(|of| of.out().ok());
        if let Some(a) = of.as_ref().and_then(Value::as_str).and_then(|n| f.agent(n)) {
            return Ok(Val::from(match name {
                "can" => Value::from(a.can.clone()),
                _ => Value::from(a.name.clone()),
            }));
        }
    }
    field(v, name)
}

/// The same, of a value read whole.
fn field_of(v: &Value, name: &str) -> Result<Value, String> {
    Ok(match (name, v) {
        ("len", Value::String(s)) => Value::from(s.chars().count()),
        ("words", Value::String(s)) => Value::from(s.split_whitespace().count()),
        ("numbers", Value::String(s)) => {
            Value::Array(numbers_in(s).into_iter().map(Value::String).collect())
        }
        ("lower", Value::String(s)) => Value::String(s.to_lowercase()),
        ("upper", Value::String(s)) => Value::String(s.to_uppercase()),
        ("trim", Value::String(s)) => Value::String(s.trim().to_string()),
        ("lines", Value::String(s)) => {
            Value::Array(s.lines().map(|l| Value::String(l.to_string())).collect())
        }
        // A long text by its parts: what blank lines set apart, and the
        // titles of its headings (`## Risks` is "Risks").
        ("paragraphs", Value::String(s)) => {
            Value::Array(paragraphs(s).into_iter().map(Value::String).collect())
        }
        ("sentences", Value::String(s)) => {
            Value::Array(sentences(s, true).into_iter().map(Value::String).collect())
        }
        ("headings", Value::String(s)) => Value::Array(
            s.lines()
                .filter_map(heading)
                .map(|(_, title)| Value::String(title.to_string()))
                .collect(),
        ),
        // The number a text spells, or no value if it spells none.
        ("int", Value::String(s)) => s
            .trim()
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or(Value::Null),
        ("int", Value::Number(n)) => n.as_i64().map(Value::from).unwrap_or(Value::Null),
        ("reverse", Value::Array(a)) => Value::Array(a.iter().rev().cloned().collect()),
        ("unique", Value::Array(a)) => {
            let mut out: Vec<Value> = vec![];
            for x in a {
                if !out.contains(x) {
                    out.push(x.clone());
                }
            }
            Value::Array(out)
        }
        // Numbers by size, texts by the alphabet; anything else stays as it is.
        ("sort", Value::Array(a)) => {
            let mut out = a.clone();
            if out.iter().all(|x| x.is_i64()) {
                out.sort_by_key(|x| x.as_i64().unwrap_or(0));
            } else if let Some(mut ns) = crate::number::all(&out) {
                ns.sort_by(|x, y| x.order(y));
                out = ns.iter().map(Num::value).collect();
            } else if let Some(amounts) = amounts(&out) {
                out = crate::money::sorted(amounts)?;
            } else if out.iter().all(|x| x.is_string()) {
                out.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
            }
            Value::Array(out)
        }
        // The sum of an empty list is 0; one too large to hold stops the
        // run, as `+` does.
        ("sum", Value::Array(a)) if amounts(a).is_some() => crate::money::sum(a)?,
        ("sum", Value::Array(a)) if a.iter().any(|x| x.is_f64()) => {
            let ns = a.iter().map(Num::read).collect::<Result<Vec<_>, _>>()?;
            crate::number::sum(&ns)
                .map_err(|e| format!("`.sum`: {e}"))?
                .value()
        }
        ("sum", Value::Array(a)) => {
            let mut total = 0i64;
            for x in a {
                match x.as_i64().and_then(|n| total.checked_add(n)) {
                    Some(t) => total = t,
                    None => return Err("`.sum`: the sum is too large for an Int".into()),
                }
            }
            Value::from(total)
        }
        ("exists", Value::Null) => Value::Bool(false),
        ("exists", Value::String(s)) => Value::Bool(!s.is_empty()),
        ("exists", _) => Value::Bool(true),
        ("host", Value::String(s)) => {
            let rest = s.split_once("://").map(|(_, r)| r).unwrap_or(s);
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            // Without the `user@` in front and the `:port` behind.
            let host = authority.rsplit('@').next().unwrap_or("");
            Value::String(host.split(':').next().unwrap_or("").to_string())
        }
        // A list of (key, value) pairs made a map.
        ("to_map", Value::Array(a)) => crate::maps::from_pairs(a)?,
        // `.is_empty`, `.to_cents`, `.abs`: the language's own members.
        _ => match crate::members::call(name, v, &[]) {
            Some(Ok(x)) => x,
            Some(Err(m)) => return Err(m),
            None => Value::Null,
        },
    })
}

/// `.sum_by`, `.max_by`, `.min_by` and `.sort_by`, given what each item
/// gave: numbers to add; numbers, or texts, to compare.
pub(crate) fn by_key(method: &str, keyed: Vec<(Val, Val)>) -> Result<Val, String> {
    use std::cmp::Ordering;
    match method {
        "sum_by" if keyed.first().is_some_and(|(k, _)| money(k).is_some()) => {
            let keys: Vec<Value> = keyed
                .iter()
                .map(|(k, _)| k.out())
                .collect::<Result<_, _>>()?;
            Ok(Val::from(crate::money::sum(&keys)?))
        }
        "sum_by" if keyed.iter().any(|(k, _)| fraction(k)) => {
            let ns = keyed
                .iter()
                .map(|(k, _)| num(k))
                .collect::<Result<Vec<_>, _>>()?;
            crate::number::sum(&ns)
                .map(|n| Val::from(n.value()))
                .map_err(|e| format!("`.sum_by`: {e}"))
        }
        "sum_by" => {
            let mut total = 0i64;
            for (k, _) in &keyed {
                let n = k
                    .as_i64()
                    .ok_or_else(|| format!("`.sum_by` adds numbers, and was given {k}"))?;
                total = total
                    .checked_add(n)
                    .ok_or("`.sum_by`: the sum is too large")?;
            }
            Ok(Val::from(total))
        }
        _ => {
            let order = |a: &Val, b: &Val| -> Result<Ordering, String> {
                match (a, b) {
                    (Val::Num(_), Val::Num(_)) => match (a.as_i64(), b.as_i64()) {
                        (Some(x), Some(y)) => Ok(x.cmp(&y)),
                        _ => Ok(num(a)?.order(&num(b)?)),
                    },
                    (Val::Text(x), Val::Text(y)) => Ok(x.cmp(y)),
                    _ if money(a).is_some() && money(b).is_some() => {
                        let (x, y) = (money(a).unwrap(), money(b).unwrap());
                        x.order(&y)
                    }
                    _ => Err(format!(
                        "`.{method}` compares numbers or texts, and was given {a} and {b}"
                    )),
                }
            };
            if method == "sort_by" {
                let mut err = None;
                let mut keyed = keyed;
                keyed.sort_by(|(a, _), (b, _)| {
                    order(a, b).unwrap_or_else(|e| {
                        err.get_or_insert(e);
                        Ordering::Equal
                    })
                });
                if let Some(e) = err {
                    return Err(e);
                }
                return Ok(Val::List(keyed.into_iter().map(|(_, v)| v).collect()));
            }
            let mut best: Option<(Val, Val)> = None;
            for (k, v) in keyed {
                let better = match &best {
                    None => true,
                    Some((b, _)) => {
                        let o = order(&k, b)?;
                        if method == "max_by" {
                            o == Ordering::Greater
                        } else {
                            o == Ordering::Less
                        }
                    }
                };
                if better {
                    best = Some((k, v));
                }
            }
            Ok(best.map(|(_, v)| v).unwrap_or(Val::Null))
        }
    }
}

pub(crate) fn boolean(v: Val, what: &str) -> Result<bool, String> {
    match v {
        Val::Bool(b) => Ok(b),
        other => Err(format!("{what} is {other}, not true or false")),
    }
}

/// The number a value is, whole or not.
fn num(v: &Val) -> Result<Num, String> {
    match v {
        Val::Num(n) => Num::of(n).ok_or_else(|| format!("{n} is too large a Number")),
        other => Err(format!("{other} is not a number")),
    }
}

/// Whether a value is held as a number that is not whole.
fn fraction(v: &Val) -> bool {
    matches!(v, Val::Num(n) if n.is_f64())
}

/// `30s`, `10m`, `1h30m`, `2d` in milliseconds.
pub fn duration_ms(d: &str) -> Option<i64> {
    match d.ends_with("ms") {
        true => None,
        false => crate::span::own(d),
    }
}

/// The same, down to a thousandth of a second: `200ms`, for a `backoff`.
pub fn fine_ms(d: &str) -> Option<i64> {
    crate::span::own(d)
}

/// Which fields of the record `name` this reads: none where it reads the
/// whole of it somewhere.
pub fn fields_read(e: &Expr, name: &str) -> Option<std::collections::BTreeSet<String>> {
    match e {
        Expr::Var(n) if n == name => None,
        Expr::Field(o, f) if matches!(&**o, Expr::Var(n) if n == name) => Some([f.clone()].into()),
        _ => {
            let mut out = std::collections::BTreeSet::new();
            for (x, _) in e.inner() {
                out.extend(fields_read(x, name)?);
            }
            Some(out)
        }
    }
}

/// The names an expression reads from around it.
pub fn reads(e: &Expr, bound: &mut Vec<String>, out: &mut Vec<String>) {
    match e {
        Expr::Lit(_) => {}
        Expr::Var(n) => {
            if !bound.contains(n) && !out.contains(n) {
                out.push(n.clone());
            }
        }
        Expr::Str(parts) => parts_read(parts, bound, out),
        Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => reads(o, bound, out),
        Expr::Binary(l, _, r) => {
            reads(l, bound, out);
            reads(r, bound, out);
        }
        Expr::List(items) | Expr::Tuple(items) => items.iter().for_each(|x| reads(x, bound, out)),
        Expr::Check(_, args) => args.iter().for_each(|(_, x)| reads(x, bound, out)),
        // What a round or an item before left: no name read where it stands.
        Expr::Rule(name, _) if name == PREVIOUS || name == WORK => {}
        Expr::Rule(_, args) => args.iter().for_each(|x| reads(x, bound, out)),
        Expr::Agent(r) => r.args.iter().for_each(|x| reads(x, bound, out)),
        Expr::Struct(_, items) => {
            for i in items {
                match i {
                    StructItem::Spread(x) | StructItem::Field(_, x) => reads(x, bound, out),
                }
            }
        }
        Expr::Call(o, _, args) => {
            reads(o, bound, out);
            for a in args {
                match a {
                    Arg::Expr(x) => reads(x, bound, out),
                    Arg::Lambda(p, body) => {
                        bound.push(p.clone());
                        reads(body, bound, out);
                        bound.pop();
                    }
                }
            }
        }
        Expr::If(..) | Expr::Match(..) => {
            for (x, names) in e.inner() {
                let before = bound.len();
                bound.extend(names);
                reads(x, bound, out);
                bound.truncate(before);
            }
        }
    }
}

pub fn parts_read(parts: &[Part], bound: &mut Vec<String>, out: &mut Vec<String>) {
    for p in parts {
        if let Part::Expr(x) = p {
            reads(x, bound, out);
        }
    }
}

/// The tools that `check ...` calls in the expression, each time it does.
pub fn checks_in(e: &Expr) -> Vec<&str> {
    let own = match e {
        Expr::Check(tool, _) => Some(tool.as_str()),
        _ => None,
    };
    let within = e.inner().into_iter().flat_map(|(x, _)| checks_in(x));
    own.into_iter().chain(within).collect()
}

/// Does the expression call a tool (`check ...`)?
pub fn has_check(e: &Expr) -> bool {
    match e {
        Expr::Check(..) => true,
        // A rule is a plain condition: the compiler keeps `check` out of it.
        Expr::Rule(_, args) => args.iter().any(has_check),
        Expr::Agent(r) => r.args.iter().any(has_check),
        Expr::Lit(_) | Expr::Var(_) => false,
        Expr::Str(parts) => parts
            .iter()
            .any(|p| matches!(p, Part::Expr(x) if has_check(x))),
        Expr::Field(o, _) | Expr::Not(o) | Expr::Neg(o) => has_check(o),
        Expr::Binary(l, _, r) => has_check(l) || has_check(r),
        Expr::List(items) | Expr::Tuple(items) => items.iter().any(has_check),
        Expr::Struct(_, items) => items.iter().any(|i| match i {
            StructItem::Spread(x) | StructItem::Field(_, x) => has_check(x),
        }),
        Expr::Call(o, _, args) => {
            has_check(o)
                || args.iter().any(|a| match a {
                    Arg::Expr(x) | Arg::Lambda(_, x) => has_check(x),
                })
        }
        Expr::If(..) | Expr::Match(..) => e.inner().iter().any(|(x, _)| has_check(x)),
    }
}

/// Whether a pattern takes a value, and the names it gives its parts.
pub(crate) fn takes(p: &Pattern, v: &Val, f: &File, out: &mut Locals) -> bool {
    match p {
        Pattern::Wild => true,
        Pattern::Bind(n) => {
            out.push((n.clone(), v.clone()));
            true
        }
        Pattern::Lit(x) => crate::shared::same(&Val::from(x), v, f),
        Pattern::Tuple(parts) => match v {
            Val::List(items) if items.len() == parts.len() => parts
                .iter()
                .zip(items.iter())
                .all(|(sub, item)| takes(sub, item, f, out)),
            _ => false,
        },
        Pattern::Variant(name, parts) => {
            let Some((_, shape)) = f.variant(name) else {
                return false;
            };
            if v.get("is").and_then(Val::as_str) != Some(shape.tag()) {
                return false;
            }
            for (i, (by_name, sub)) in parts.iter().enumerate() {
                let field = match by_name {
                    Some(n) => n.as_str(),
                    None => match shape.fields.get(i) {
                        Some((n, _)) => n.as_str(),
                        None => return false,
                    },
                };
                if !takes(sub, v.get(field).unwrap_or(&Val::Null), f, out) {
                    return false;
                }
            }
            true
        }
    }
}

/// The values a call gives, each to the input it is for: in order, then by
/// name, then the default the declaration writes, read from the inputs
/// before it. `values` are the arguments as written, already worked out.
pub(crate) fn bind_values(
    what: &dyn Fn() -> String,
    params: &[Param],
    values: Vec<Val>,
    names: &[Option<String>],
    fields: bool,
    around: &Around,
    host: &mut dyn Host,
) -> Result<Locals, String> {
    // All of them, in order: how most calls are written.
    if values.len() == params.len() && names.iter().all(Option::is_none) {
        let names = params.iter().map(|p| p.name.clone());
        return Ok(names.zip(values).collect());
    }
    let mut in_order = vec![];
    let mut by_name: Vec<(String, Val)> = vec![];
    for (i, v) in values.into_iter().enumerate() {
        match names.get(i).cloned().flatten() {
            Some(n) => by_name.push((n, v)),
            None => in_order.push(v),
        }
    }
    if in_order.len() > params.len() {
        return Err(format!(
            "{} takes {} value(s), got {}",
            what(),
            params.len(),
            in_order.len()
        ));
    }
    if let Some((n, _)) = by_name
        .iter()
        .find(|(n, _)| !params.iter().any(|p| &p.name == n))
    {
        return Err(format!("{} takes no `{n}`", what()));
    }
    let inner = around.env.alone();
    let inner = Around {
        env: &inner,
        kept: around.kept,
    };
    let mut given: Locals = Vec::with_capacity(params.len() + 2);
    for (i, p) in params.iter().enumerate() {
        let v = if let Some(v) = in_order.get(i) {
            v.clone()
        } else if let Some((_, v)) = by_name.iter().find(|(n, _)| n == &p.name) {
            v.clone()
        } else if let Some(d) = &p.default {
            work_out(d, &inner, &mut given, host)?
        } else if fields && matches!(p.ty, Type::Optional(_)) {
            // What a shape may carry and does not is none.
            Val::Null
        } else {
            return Err(format!("{} is not given `{}`", what(), p.name));
        };
        given.push((p.name.clone(), v));
    }
    Ok(given)
}

/// The same, from the arguments as written: each is worked out here, in the
/// values the caller has.
#[allow(clippy::too_many_arguments)]
fn bind_inputs(
    what: &str,
    params: &[Param],
    args: &[Expr],
    names: &[Option<String>],
    fields: bool,
    around: &Around,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Locals, String> {
    let mut values = vec![];
    for a in args {
        values.push(work_out(a, around, locals, host)?);
    }
    bind_values(
        &|| what.to_string(),
        params,
        values,
        names,
        fields,
        around,
        host,
    )
}

/// `Sent(to: "ana", at: 3)`: a value of an `enum`, of that shape.
pub(crate) fn shape_made(
    shape: &Variant,
    args: &[Expr],
    names: &[Option<String>],
    around: &Around,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    let what = format!("`{}`", shape.tag());
    let params = shape.params();
    let given = bind_inputs(&what, &params, args, names, true, around, locals, host)?;
    shape_finish(shape, &params, given, around.env.file)
}

/// The value of a shape, once what it carries is worked out and bound.
pub(crate) fn shape_finish(
    shape: &Variant,
    params: &[Param],
    given: Locals,
    file: &File,
) -> Result<Val, String> {
    let what = format!("`{}`", shape.tag());
    let mut m = Fields::new();
    m.insert("is".into(), Val::from(shape.tag()));
    for (p, (name, v)) in params.iter().zip(given) {
        crate::shared::conform(&v, &p.ty, file)
            .map_err(|why| format!("{what}, `{name}`: {why}"))?;
        if !v.is_null() {
            m.insert(name, v);
        }
    }
    Ok(Val::object(m))
}

/// What a call to one of the language's own functions gives, its arguments
/// worked out: `range`, `min`, `max`, reading a file, a table, a JSON text.
pub(crate) fn built_in(name: &str, given: Vec<Val>, file: &File) -> Result<Val, String> {
    let given: Vec<Value> = given
        .into_iter()
        .map(Val::into_value)
        .collect::<Result<_, _>>()?;
    Ok(Val::from(match crate::math::reads_files(name) {
        // `read("data/policy.md")`: kept to the program's directory,
        // as the engine's file tools are.
        Some(tool) => {
            let key = if tool == "find_files" {
                "pattern"
            } else {
                "path"
            };
            let mut args = serde_json::json!({ key: given[0].clone() });
            if let Some(more) = given.get(1) {
                let key = if name == "sheet" { "sheet" } else { "letters" };
                args[key] = more.clone();
            }
            // Whole, however long: the program reads it, not a model.
            let _whole = crate::amount::Whole::when(true);
            crate::files::call(tool, &args, file.root.as_deref(), false)
                .unwrap_or_else(|| Err(format!("no file tool `{tool}`")))
                .map_err(|e| format!("`{name}`: {e}"))?
        }
        None if matches!(name, "from_csv" | "from_json" | "from_xml") => {
            from_text(name, &given, file)?
        }
        None if matches!(name, "above" | "under") => {
            crate::staff::answers_to(file, name, given[0].as_str().unwrap_or(""))?
        }
        None => crate::math::call(name, &given)?,
    }))
}

/// `Lead { name: n, ..other }`, the values of its items worked out: the
/// record, held to its type's fields.
pub(crate) fn record_made(
    name: &str,
    items: &[StructItem],
    values: Vec<Val>,
    file: &File,
) -> Result<Val, String> {
    let mut m = Fields::new();
    for (it, v) in items.iter().zip(values) {
        match it {
            StructItem::Spread(_) => {
                if let Val::Object(o) = v {
                    m.extend(o.fields().iter().map(|(k, v)| (k.clone(), v.clone())));
                }
            }
            StructItem::Field(f, _) => {
                m.insert(f.clone(), v);
            }
        }
    }
    // A field that is one of a few texts is one of them here too: a
    // record built in the program is held to that like one an agent
    // hands in.
    if let Some(decl) = file.type_decl(name) {
        for (field, ty) in &decl.fields {
            let chosen = matches!(ty.solid(), Type::Named(n)
                if file.type_decl(n).is_some_and(|d| !d.choices.is_empty()))
                || file.narrows(ty);
            if let (true, Some(v)) = (chosen, m.get(field)) {
                crate::shared::conform(v, ty, file)
                    .map_err(|why| format!("{name}.{field}: {why}"))?;
            }
        }
    }
    // A spread may carry fields the type does not have: keep the type's.
    let Some(decl) = file.type_decl(name) else {
        return Ok(Val::object(m));
    };
    let its = |f: &str| match m.get(f) {
        Some(v) => Some(v.clone()),
        None => decl.held.usually(f).map(|v| Val::from(v.clone())),
    };
    let made = Val::object(
        (decl.fields.iter())
            .filter_map(|(f, _)| its(f).map(|v| (f.clone(), v)))
            .collect(),
    );
    // And to what its type says its fields must meet.
    if decl.asks() {
        if let Value::Object(of) = made.out()? {
            if let Some(why) = unmet(decl, &of, file).into_iter().next() {
                return Err(format!("{name}: {why}"));
            }
        }
    }
    Ok(made)
}

/// A text put after another. Apart from `binary`, whose own part is counting.
#[inline(never)]
fn joined(a: &Val, b: &Val) -> Result<Val, String> {
    let (x, y) = (a.text()?, b.text()?);
    crate::shared::room_for(x.len() + y.len())?;
    Ok(Val::from([x, y].concat()))
}

/// `a + b`, `a == b`, `a < b`: two values worked out and put together by an
/// operator that is not `&&`, `||` or `??` (those read their right side
/// only when they must). `l` and `r` are the expressions they came from:
/// `note == none` asks outright whether there is a value.
pub(crate) fn binary(
    op: &str,
    a: Val,
    b: Val,
    l: &Expr,
    r: &Expr,
    around: &Around,
    locals: &Locals,
) -> Result<Val, String> {
    if op.starts_with(crate::span::MARK) {
        return crate::span::worked(op, &a.out()?, &b.out()?).map(Val::from);
    }
    // Asked outright whether there is a value: `note == none`.
    let asks_none = |x: &Expr| match x {
        Expr::Lit(Value::Null) => true,
        Expr::Var(n) => n == "none" && !around.has(n, locals),
        _ => false,
    };
    if (op == "==" || op == "!=") && (asks_none(l) || asks_none(r)) {
        let none = a.is_null() && b.is_null();
        return Ok(Val::Bool(if op == "==" { none } else { !none }));
    }
    if op != "==" && op != "!=" && (matches!(a, Val::Object(_)) || matches!(b, Val::Object(_))) {
        if let Some(made) = of_money(op, &a, &b) {
            return made;
        }
    }
    Ok(match op {
        // Two values that do not exist are not "equal": a misspelt
        // field on both sides must not make a check pass.
        "==" | "!=" if a.is_null() || b.is_null() => {
            return Err(
                "one side of the comparison has no value (a field that does not exist? one that is none? `x.f == none` asks for that, and `(x.f ?? \"\")` says what stands for it)"
                    .into(),
            )
        }
        "==" => Val::Bool(crate::shared::same(&a, &b, around.env.file)),
        "!=" => Val::Bool(!crate::shared::same(&a, &b, around.env.file)),
        // `[first, ...others]`.
        "++" => match (&a, &b) {
            (Val::List(x), Val::List(y)) => Val::List(x.and(y)),
            _ => return Err(format!("`...` takes a list, not {b}")),
        },
        "+" => match (&a, &b) {
            (Val::Num(_), Val::Num(_)) => counted(op, &a, &b)?,
            // Two lists put end to end.
            (Val::List(x), Val::List(y)) => Val::List(x.and(y)),
            (Val::Text(_), _) | (_, Val::Text(_)) => joined(&a, &b)?,
            _ => counted(op, &a, &b)?,
        },
        // One of them a `Number`, as the types say (`DIVIDED`) or as it is
        // held: `7.0 / 2` is 3.5.
        "/." | "%." => divided(op, &a, &b)?,
        "/" | "%" if fraction(&a) || fraction(&b) => divided(op, &a, &b)?,
        // Whole numbers: `7 / 2` is 3, and `7 % 2` is what is left, 1.
        "/" | "%" => {
            let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) else {
                return Err(format!("`{op}` takes whole numbers, not {a} and {b}"));
            };
            if y == 0 {
                return Err(format!("{x} {op} 0: nothing can be divided by zero"));
            }
            Val::from(
                if op == "/" {
                    x.checked_div(y)
                } else {
                    x.checked_rem(y)
                }
                .ok_or_else(|| format!("{x} {op} {y} is too large a number"))?,
            )
        }
        "-" | "*" => counted(op, &a, &b)?,
        _ => {
            let order = match (a.as_i64(), b.as_i64()) {
                (Some(x), Some(y)) => x.cmp(&y),
                _ => {
                    let read = |v: &Val| num(v).map_err(|m| format!("cannot compare: {m}"));
                    read(&a)?.order(&read(&b)?)
                }
            };
            Val::Bool(match op {
                ">=" => order.is_ge(),
                "<=" => order.is_le(),
                ">" => order.is_gt(),
                _ => order.is_lt(),
            })
        }
    })
}

/// `a + b`, `a - b`, `a * b`, of two numbers.
fn counted(op: &str, a: &Val, b: &Val) -> Result<Val, String> {
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return match op {
            "+" => x.checked_add(y),
            "-" => x.checked_sub(y),
            _ => x.checked_mul(y),
        }
        .map(Val::from)
        .ok_or_else(|| format!("{x} {op} {y} is too large a number"));
    }
    let (x, y) = (num(a)?, num(b)?);
    match op {
        "+" => x.plus(&y),
        "-" => x.minus(&y),
        _ => x.times(&y),
    }
    .map(|n| Val::from(n.value()))
    .map_err(|e| format!("{x} {op} {y}: {e}"))
}

/// `a / b` and `a % b` where one of them is a `Number`: worked out in
/// decimal, never cut to a whole number.
fn divided(op: &str, a: &Val, b: &Val) -> Result<Val, String> {
    let (x, y) = (num(a)?, num(b)?);
    let made = if op.starts_with('/') {
        x.over(&y)
    } else {
        x.left_by(&y)
    };
    made.map(|n| Val::from(n.value()))
}

/// A division as it is written once the types have said that one side is a
/// `Number`: 3 is held as a whole number is, and `3 / 2` would be 1.
pub(crate) fn as_numbers(op: &'static str) -> &'static str {
    match op {
        "/" => "/.",
        "%" => "%.",
        other => other,
    }
}

/// The amount of money a value is, if it is one.
pub(crate) fn money(v: &Val) -> Option<Money> {
    let Val::Object(o) = v else { return None };
    if o.len() != 2 || o.get("money").is_none() {
        return None;
    }
    Money::read(&v.out().ok()?).ok()
}

/// The amounts a list holds, when it holds nothing else and is not empty.
fn amounts(items: &[Value]) -> Option<Vec<Money>> {
    if !items.first()?.is_object() {
        return None;
    }
    items.iter().map(|x| Money::read(x).ok()).collect()
}

/// An operator with an amount of money on one side: None where neither is
/// one, and the operator means what it means for any other value.
fn of_money(op: &str, a: &Val, b: &Val) -> Option<Result<Val, String>> {
    use std::cmp::Ordering::*;
    let made = |m: Result<Money, String>| m.map(|m| Val::from(m.value()));
    Some(match (op, money(a), money(b)) {
        (_, None, None) => return None,
        ("+", Some(x), Some(y)) => made(x.plus(&y)),
        ("-", Some(x), Some(y)) => made(x.minus(&y)),
        (">" | "<" | ">=" | "<=", Some(x), Some(y)) => x.order(&y).map(|o| {
            Val::Bool(match op {
                ">" => o == Greater,
                "<" => o == Less,
                ">=" => o != Less,
                _ => o != Greater,
            })
        }),
        ("*", Some(m), None) if b.as_i64().is_some() => made(m.by(b.as_i64().unwrap_or(0))),
        ("*", None, Some(m)) if a.as_i64().is_some() => made(m.by(a.as_i64().unwrap_or(0))),
        // At a rate: to the nearest of the currency's smallest unit.
        ("*", Some(m), None) if fraction(b) => made(num(b).and_then(|n| m.at(&n, &m.currency))),
        ("*", None, Some(m)) if fraction(a) => made(num(a).and_then(|n| m.at(&n, &m.currency))),
        // Written into a text beside it, as anything else is.
        ("+", ..) if matches!(a, Val::Text(_)) || matches!(b, Val::Text(_)) => return None,
        _ => Err(format!(
            "`{op}` of {} and {}: an amount of money goes with another amount in its currency",
            a.text().unwrap_or_default(),
            b.text().unwrap_or_default()
        )),
    })
}

/// `-x`.
pub(crate) fn negated(v: Val) -> Result<Val, String> {
    if let Some(m) = money(&v) {
        return Ok(Val::from(m.by(-1)?.value()));
    }
    // The types let no other text come here.
    if let Val::Text(t) = &v {
        let ms = crate::span::read(t).ok_or_else(|| crate::span::wrong(t))?;
        return Ok(Val::from(crate::span::shown(-ms)));
    }
    Ok(match v.as_i64() {
        Some(i) => Val::from(i.checked_neg().ok_or("the number is too large")?),
        None => Val::from(num(&v)?.negated().value()),
    })
}

/// The value of an expression. It is played by an explicit stack of its
/// own (`stackless`), not by the engine's: an `fn` that calls itself a
/// hundred thousand times deep is a hundred thousand entries on a list,
/// and the engine's stack does not grow with it.
pub fn eval(
    e: &Expr,
    env: &Env,
    locals: &[(String, Value)],
    host: &mut dyn Host,
) -> Result<Value, String> {
    // A value written as it is, and a name, are read where they stand.
    match e {
        Expr::Lit(v) => return Ok(v.clone()),
        Expr::Var(n) if locals.is_empty() => {
            if let Some(v) = env.get(n) {
                return Ok(v.clone());
            }
        }
        _ => {}
    }
    let kept = Kept::default();
    let around = Around { env, kept: &kept };
    let mut given: Locals = locals
        .iter()
        .map(|(n, v)| (n.clone(), Val::from(v)))
        .collect();
    work_out(e, &around, &mut given, host)?.into_value()
}

/// The same, inside an evaluation: the value as it is shared there.
fn work_out(
    e: &Expr,
    around: &Around,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    crate::stackless::run(e, around, locals, host)
}

/// What the stack plays by calling back here: the forms that are not
/// sequences of smaller values (a `check`, an agent, a rule). Whatever they
/// hold is worked out by `eval` again.
pub(crate) fn eval_native(
    e: &Expr,
    around: &Around,
    locals: &mut Locals,
    host: &mut dyn Host,
) -> Result<Val, String> {
    let file = around.env.file;
    Ok(match e {
        Expr::Rule(name, args) if name == PREVIOUS => match args.as_slice() {
            [Expr::Var(n)] => around.get(&previous_key(n), locals).unwrap_or(Val::Null),
            _ => return Err("`previous` takes one name".into()),
        },
        Expr::Rule(name, args) if name == WORK => match args.as_slice() {
            // A task that never began did nothing.
            [Expr::Var(n)] => around
                .get(&work_key(n), locals)
                .unwrap_or_else(|| Val::from(crate::work::read(&[]))),
            _ => return Err("`work` takes the name of one task".into()),
        },
        Expr::Agent(r) => {
            let decl = file
                .agent(&r.name)
                .ok_or_else(|| format!("no agent `{}`", r.name))?;
            agent_made(decl, &r.args, &r.names, around, locals, host)?
        }
        // `senior(company)`: an agent, given its inputs in order. `senior()`
        // is the agent as a workflow around gave it its inputs, or else
        // with the defaults it declares.
        Expr::Rule(name, args) if file.rule(name).is_none() && file.agent(name).is_some() => {
            let decl = file.agent(name).expect("just found");
            agent_made(decl, args, &[], around, locals, host)?
        }
        Expr::Rule(name, args) => {
            let rule = file.rule(name).ok_or_else(|| format!("no rule `{name}`"))?;
            // A rule sees what it is given and nothing else.
            let mut given: Locals = vec![];
            for (p, a) in rule.params.iter().zip(args) {
                given.push((p.name.clone(), work_out(a, around, locals, host)?));
            }
            let inner = around.env.alone();
            let inner = Around {
                env: &inner,
                kept: around.kept,
            };
            Val::Bool(boolean(
                work_out(&rule.body, &inner, &mut given, host)?,
                &format!("the rule `{name}`"),
            )?)
        }
        Expr::Check(tool, args) => {
            let mut obj = Map::new();
            for (name, a) in args {
                obj.insert(
                    name.clone(),
                    work_out(a, around, locals, host)?.into_value()?,
                );
            }
            let full = file.full_tool(tool).unwrap_or_else(|| tool.clone());
            // The engine's own call is held to the tool's contract like an
            // agent's: what it takes, and what it answers.
            let contract = file.contract(&full);
            if let Some(c) = contract {
                with_defaults(&mut obj, c, file);
            }
            let args = Value::Object(obj);
            if let Some(c) = contract {
                conform_args(&args, c, file)
                    .map_err(|why| format!("`check {tool}` was not made: {why}"))?;
            }
            // The host here is the run's guard: it holds the call to the
            // gates, puts it on record, and answers for the engine's own tools.
            let answer = host.tool(&full, &args)?;
            Val::from(match contract.and_then(|c| c.output.as_ref()) {
                Some(ty) => conform_answer(&answer, ty, file).map_err(|why| {
                    format!(
                        "`check {tool}`: what it answered is not {}: {why}",
                        a_type(ty)
                    )
                })?,
                None => answer,
            })
        }
        // What the stack plays itself.
        other => return work_out(other, around, locals, host),
    })
}

/// Whether `.or(x)` gives its `x`: what it is asked of is not there, as
/// `.exists` says it (none, the empty text, the empty list).
pub(crate) fn missing(v: &Val) -> bool {
    match v {
        Val::Null => true,
        Val::Text(s) => s.is_empty(),
        Val::List(a) => a.is_empty(),
        _ => false,
    }
}

/// `order.jq(r"map(select(.qty > $least))", least: 3)`: the program, then the
/// names and what each holds.
fn play_jq(asked: &str, of: &Val, given: &[Val]) -> Result<Val, String> {
    let text = given.first().and_then(Val::as_str).unwrap_or_default();
    let mut named = vec![];
    if let Some(Val::List(all)) = given.get(1) {
        for pair in all.iter() {
            if let Val::List(pair) = pair {
                let name = pair.get(0).and_then(Val::as_str).unwrap_or_default();
                let value = pair.get(1).cloned().unwrap_or(Val::Null);
                named.push((name.to_string(), value));
            }
        }
    }
    match asked {
        "jq" => crate::jq::one(text, of, &named),
        _ => crate::jq::all(text, of, &named),
    }
}

/// What a method of the language gives, asked of a value and given others.
/// Those that are given `x => …` are in `each`, and `.or` in the stack,
/// which works out its value only where it is needed.
pub(crate) fn method(recv: Val, name: &str, given: Vec<Val>, file: &File) -> Result<Val, String> {
    match name {
        crate::span::WRITTEN => return Ok(recv),
        crate::span::MS => return Ok(Val::from(crate::span::ms(&recv.out()?)?.max(0))),
        _ => {}
    }
    // `waits.sum`, once the types said it is a list of durations.
    if let (Some(name), Val::List(_)) = (name.strip_prefix(crate::span::MARK), &recv) {
        let args = given.iter().map(Val::out).collect::<Result<Vec<_>, _>>()?;
        return crate::span::of_list(name, &recv.out()?, &args).map(Val::from);
    }
    // `m.keys`, once the types said `m` is a map.
    // (A `null` that stands in a list from outside is a `Json` too, whose
    // kind is "none" and which holds nothing.)
    if let Some(asked) = name.strip_prefix(crate::json::MARK) {
        if crate::json::JQ.contains(&asked) {
            return play_jq(asked, &recv, &given);
        }
        let args = given.iter().map(Val::out).collect::<Result<Vec<_>, _>>()?;
        return crate::json::call(asked, &recv.out()?, &args).map(Val::from);
    }
    if let Some(bare) = name.strip_prefix(crate::maps::MARK) {
        return match &recv {
            Val::Object(m) => {
                of_map(bare, m, &[]).unwrap_or_else(|| Err(format!("a map has no `.{bare}`")))
            }
            Val::Null => Err(format!("`.{bare}` is asked of none")),
            other => Err(format!(
                "`.{bare}` is asked of a map, and this is {}",
                brief(other)
            )),
        };
    }
    Ok(match (name, given.as_slice()) {
        // A list made a map, of its pairs.
        ("to_map", []) => match recv.out()? {
            Value::Array(items) => Val::from(crate::maps::from_pairs(&items)?),
            other => {
                return Err(format!(
                    "`.to_map` is asked of a list, and this is {}",
                    short(&other, 40)
                ))
            }
        },
        ("contains" | "starts_with" | "ends_with", [needle]) => Val::Bool(match (&recv, name) {
            (Val::List(a), "contains") => a.iter().any(|x| crate::shared::same(x, needle, file)),
            (Val::Text(s), "contains") => s.contains(&*needle.text()?),
            (Val::Text(s), "starts_with") => s.starts_with(&*needle.text()?),
            (Val::Text(s), "ends_with") => s.ends_with(&*needle.text()?),
            _ => false,
        }),
        // Two lists side by side, as far as the shorter goes.
        ("zip", [other]) => match (&recv, other) {
            (Val::List(a), Val::List(b)) => Val::List(
                a.iter()
                    .zip(b.iter())
                    .map(|(x, y)| Val::from(vec![x.clone(), y.clone()]))
                    .collect(),
            ),
            _ => return Err("`.zip` puts two lists side by side".into()),
        },
        ("split", [sep]) => {
            let sep = sep.text()?;
            match &recv {
                Val::Text(s) if sep.is_empty() => {
                    Val::List(s.chars().map(|c| Val::from(c.to_string())).collect())
                }
                Val::Text(s) => Val::List(s.split(&*sep).map(Val::from).collect()),
                _ => return Err("`.split` needs a text".into()),
            }
        }
        ("replace", [from, to]) => {
            let (from, to) = (from.text()?, to.text()?);
            match &recv {
                Val::Text(s) if !from.is_empty() => {
                    if to.len() > from.len() {
                        let more = s.matches(&*from).count().saturating_mul(to.len());
                        crate::shared::room_for(more.saturating_add(s.len()))?;
                    }
                    Val::from(s.replace(&*from, &to))
                }
                Val::Text(_) => recv,
                _ => return Err("`.replace` needs a text".into()),
            }
        }
        // A long text in pieces of at most so many words, cut between
        // paragraphs where it can be.
        ("pieces", [n, again @ ..]) if again.len() < 2 => {
            let n = n.as_i64().unwrap_or(0);
            if n < 1 {
                return Err("`.pieces` takes how many words a piece may hold: at least 1".into());
            }
            let again = again.first().map_or(0, |a| a.as_i64().unwrap_or(-1));
            if again < 0 || again >= n {
                return Err(format!(
                    "`.pieces({n}, {again})`: the words said again from the piece before are fewer than the {n} a piece may hold, and not below 0"
                ));
            }
            let (n, again) = (n as usize, again as usize);
            match &recv {
                Val::Text(s) => {
                    let cut = pieces(s, n - again);
                    Val::List(said_again(cut, again).into_iter().map(Val::from).collect())
                }
                _ => return Err("`.pieces` needs a text".into()),
            }
        }
        // What stands under a heading, up to the next one of its rank or
        // above: "" when the text has no such heading.
        ("section", [title]) => match (&recv, title.as_str()) {
            (Val::Text(s), Some(title)) => Val::from(section(s, title)),
            _ => return Err("`.section` needs a text, and the title of a heading".into()),
        },
        // A text cut to its first words, as they were written.
        ("first_words", [n]) => {
            let n = n.as_i64().unwrap_or(0).max(0) as usize;
            match &recv {
                Val::Text(s) => {
                    Val::from(s.split_whitespace().take(n).collect::<Vec<_>>().join(" "))
                }
                _ => return Err("`.first_words` needs a text".into()),
            }
        }
        ("take" | "skip", [n]) => {
            let n = n.as_i64().unwrap_or(0).max(0) as usize;
            match &recv {
                Val::List(items) if name == "take" => Val::List(items.part(0, n)),
                Val::List(items) => Val::List(items.part(n, usize::MAX)),
                _ => return Err(format!("`.{name}` needs a list")),
            }
        }
        ("join", [sep]) => {
            let sep = sep.text()?;
            match &recv {
                Val::List(items) => {
                    let glue = items.len().saturating_mul(sep.len());
                    let all = usize::try_from(recv.room()).unwrap_or(usize::MAX);
                    crate::shared::room_for(all.saturating_add(glue))?;
                    let texts: Vec<_> = items.iter().map(Val::text).collect::<Result<_, _>>()?;
                    Val::from(texts.join(&*sep))
                }
                _ => return Err("`.join` needs a list".into()),
            }
        }
        // The n-th of a list, the first being 1.
        ("at", [n]) => {
            let Val::List(items) = &recv else {
                return Err("`.at` needs a list".into());
            };
            let place = n
                .as_i64()
                .and_then(|i| usize::try_from(i).ok()?.checked_sub(1));
            match place.and_then(|i| items.get(i)) {
                Some(v) => v.clone(),
                None => {
                    return Err(format!(
                        "`.at({n})`: the list has {} item(s), numbered from 1",
                        items.len()
                    ))
                }
            }
        }
        _ => {
            // `m.get("a")`: a record has no method of the language that is
            // given a value, so an object asked one is a map.
            if let (Val::Object(m), false) = (&recv, given.is_empty()) {
                if let Some(r) = of_map(name, m, &given) {
                    return r;
                }
            }
            // A list that is asked how it ends, or cut, is not gone through.
            if let Val::List(items) = &recv {
                match (name, given.as_slice()) {
                    ("is_empty", []) => return Ok(Val::Bool(items.is_empty())),
                    ("slice", [from, n]) => {
                        if let (Some(from @ 1..), Some(n)) = (from.as_i64(), n.as_i64()) {
                            let most = n.max(0) as usize;
                            return Ok(Val::List(items.part(from as usize - 1, most)));
                        }
                    }
                    ("take_last", [n]) => {
                        if let Some(n) = n.as_i64() {
                            let most = (n.max(0) as usize).min(items.len());
                            return Ok(Val::List(items.part(items.len() - most, most)));
                        }
                    }
                    _ => {}
                }
                if given.is_empty() && crate::members::FIELDS.contains(&name) {
                    return field(&recv, name);
                }
            }
            let given: Vec<Value> = given
                .into_iter()
                .map(Val::into_value)
                .collect::<Result<_, _>>()?;
            match crate::members::call(name, &recv.out()?, &given) {
                Some(r) => Val::from(r?),
                // `x.len()` is `x.len`.
                None if given.is_empty() && crate::members::FIELDS.contains(&name) => {
                    field(&recv, name)?
                }
                None => return Err(format!("unknown method `.{name}`")),
            }
        }
    })
}

/// A method of a map: `get` and `has` read one key, the rest go through it.
/// None when a map has none of that name.
fn of_map(name: &str, m: &crate::shared::Object, given: &[Val]) -> Option<Result<Val, String>> {
    match (name, given) {
        ("get", [Val::Text(k)]) => return Some(Ok(m.get(k).cloned().unwrap_or(Val::Null))),
        ("has", [Val::Text(k)]) => return Some(Ok(Val::Bool(m.get(k).is_some()))),
        ("len", []) => return Some(Ok(Val::from(m.len()))),
        ("is_empty", []) => return Some(Ok(Val::Bool(m.len() == 0))),
        ("keys", []) => {
            let keys = m.fields().keys().map(|k| Val::from(k.as_str()));
            return Some(Ok(Val::List(keys.collect())));
        }
        ("values", []) => return Some(Ok(Val::List(m.fields().values().cloned().collect()))),
        ("with", [Val::Text(k), v]) => {
            let mut out = m.fields().clone();
            out.insert(k.to_string(), v.clone());
            return Some(Ok(Val::object(out)));
        }
        _ => {}
    }
    if !crate::maps::has_method(name) {
        return None;
    }
    // The others, and what is said of a value that is not what they take.
    let whole = || -> Result<_, String> {
        let mut entries = Map::new();
        for (k, v) in m.fields() {
            entries.insert(k.clone(), v.out()?);
        }
        let given = given.iter().map(Val::out).collect::<Result<Vec<_>, _>>()?;
        Ok((entries, given))
    };
    match whole() {
        Ok((entries, given)) => crate::maps::call(name, &entries, &given).map(|r| r.map(Val::from)),
        Err(why) => Some(Err(why)),
    }
}

/// The beginning of a value, for what an error says.
pub(crate) fn brief(v: &Val) -> String {
    v.out().map_or_else(|why| why, |v| short(&v, 40))
}

/// Does a value have the declared type? This is what makes an output "typed":
/// the runtime checks it before any `ensure` reads it.
/// One CSV cell as a value of a field's type; None when the type is not
/// one a cell can give. (Asked by the types pass with an empty cell, to know
/// whether the type is one of them.)
pub fn from_cell(_: &Type, cell: &str, ty: &Type, f: &File) -> Option<Result<Value, String>> {
    let c = cell.trim();
    Some(match f.under(ty) {
        Type::Optional(inner) if c.is_empty() => {
            from_cell(&Type::Text, "", inner, f)?.ok()?;
            Ok(Value::Null)
        }
        Type::Optional(inner) => return from_cell(&Type::Text, c, inner, f),
        Type::Text | Type::Url => Ok(Value::String(cell.to_string())),
        Type::Duration => {
            let it = Value::from(c);
            crate::span::ms(&it).map(|_| it)
        }
        Type::Money => Money::parse(c).map(|m| m.value()),
        Type::Number => Num::parse(c)
            .map(|n| n.value())
            .ok_or_else(|| format!("`{c}` is not a number")),
        Type::Int => c
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| format!("`{c}` is not a whole number")),
        Type::Bool => match c.to_lowercase().as_str() {
            "true" | "yes" | "y" | "1" | "oui" | "ja" => Ok(Value::Bool(true)),
            "false" | "no" | "n" | "0" | "non" | "nein" | "" => Ok(Value::Bool(false)),
            _ => Err(format!("`{c}` is not a yes or a no")),
        },
        // One of a few texts: held to them by `conform`.
        Type::Named(n) if f.type_decl(n).is_some_and(|d| !d.choices.is_empty()) => {
            Ok(Value::String(c.to_string()))
        }
        _ => return None,
    })
}

/// The type a list is of, where a value is read as `List<T>`.
pub(crate) fn listed(t: &str) -> Option<&str> {
    t.strip_prefix("List<")?.strip_suffix('>')
}

/// `T.from_csv(text)`, `T.from_json(text)` and `T.from_xml(text)`.
fn from_text(how: &str, given: &[Value], f: &File) -> Result<Value, String> {
    read_text(how, given, f).map_err(|m| crate::failure::coded(crate::failure::WRONG_TYPE, m))
}

fn read_text(how: &str, given: &[Value], f: &File) -> Result<Value, String> {
    let t = given[0].as_str().unwrap_or("");
    let text = given.get(1).and_then(Value::as_str).unwrap_or("");
    if t == "Json" && how == "from_xml" && f.type_decl(t).is_none() {
        return crate::xml::values::of_type(text, &Type::Json, f)
            .map_err(|e| format!("`Json.from_xml`: {e}"));
    }
    // A text that writes a document of any shape.
    if t == "Json" && how == "from_json" && f.type_decl(t).is_none() {
        let v = serde_json::from_str(text)
            .map_err(|e| format!("`Json.from_json`: the text is not JSON: {e}"))?;
        if matches!(v, Value::Null) {
            return Err("`Json.from_json`: the text says `null`, which is none".into());
        }
        return Ok(v);
    }
    let of = listed(t);
    let ty = Type::Named(of.unwrap_or(t).to_string());
    let decl = f
        .type_decl(of.unwrap_or(t))
        .ok_or_else(|| format!("type `{t}` is not declared"))?;
    let ty = match of {
        Some(_) => Type::List(Box::new(ty)),
        None => ty,
    };
    if how == "from_xml" {
        return crate::xml::values::of_type(text, &ty, f)
            .map_err(|e| format!("`{t}.from_xml`: {e}"));
    }
    if how == "from_json" {
        let v: Value = match given.get(1) {
            // A `Json` is read already.
            Some(v) if !v.is_string() => v.clone(),
            _ => serde_json::from_str(text)
                .map_err(|e| format!("`{t}.from_json`: the text is not JSON: {e}"))?,
        };
        let v = whole(v, &ty, f);
        conform(&v, &ty, f).map_err(|e| format!("`{t}.from_json`: {e}"))?;
        return Ok(v);
    }
    let (sep, _) = crate::math::csv_parts(text);
    let rows = crate::math::csv(text);
    let Some((header, body)) = rows.split_first() else {
        return Ok(Value::Array(vec![]));
    };
    let key = |h: &str| h.trim().to_lowercase().replace([' ', '-'], "_");
    let columns: Vec<String> = header.iter().map(|h| key(h)).collect();
    let mut out = vec![];
    for (n, row) in body.iter().enumerate() {
        let mut obj = Map::new();
        for (field, fty) in &decl.fields {
            let at = columns.iter().position(|c| *c == key(field));
            // No such column, or a cell with nothing in it where a text with
            // nothing in it would be no value: what the field is by itself.
            let blank = |i: usize| row.get(i).is_none_or(|c| c.trim().is_empty());
            let says = at.is_some_and(|i| *f.solid(fty) == Type::Text || !blank(i));
            if let (false, Some(usual)) = (says, decl.held.usually(field)) {
                obj.insert(field.clone(), usual.clone());
                continue;
            }
            let cell = match at {
                Some(i) => row.get(i).map(String::as_str).unwrap_or(""),
                None if matches!(fty, Type::Optional(_)) => "",
                None => {
                    return Err(format!(
                        "`{t}.from_csv`: no column `{field}` (the columns are {})",
                        header.join(", ")
                    ))
                }
            };
            // `12,50`, where the comma is in the numbers and not between them.
            let of = match fty {
                Type::Optional(t) => t,
                t => t,
            };
            let point =
                sep == ';' && *f.under(of) == Type::Number && cell.matches(',').count() == 1;
            let told = if point {
                cell.replace(',', ".")
            } else {
                cell.to_string()
            };
            let v = from_cell(&Type::Text, &told, fty, f)
                .unwrap_or_else(|| Err(format!("a column gives no {}", type_name(fty))))
                .map_err(|e| format!("`{t}.from_csv`, row {}, `{field}`: {e}", n + 1))?;
            obj.insert(field.clone(), v);
        }
        let v = Value::Object(obj);
        conform(&v, &ty, f).map_err(|e| format!("`{t}.from_csv`, row {}: {e}", n + 1))?;
        out.push(v);
    }
    Ok(Value::Array(out))
}

pub fn conform(v: &Value, t: &Type, f: &File) -> Result<(), String> {
    held_to(v, t, f).map_err(|m| crate::failure::coded(crate::failure::WRONG_TYPE, m))
}

fn held_to(v: &Value, t: &Type, f: &File) -> Result<(), String> {
    let ok = match t {
        Type::Text => v.is_string(),
        Type::Int => v.is_i64() || v.is_u64(),
        Type::Bool | Type::Approval => v.is_boolean(),
        Type::Agent => return agent_given(v, f).map(|_| ()),
        Type::Money => return Money::read(v).map(|_| ()),
        Type::Duration if v.is_string() => return crate::span::ms(v).map(|_| ()),
        Type::Duration if v.is_number() => {
            return Err(format!(
                "{v} has no unit: a duration is written `{v}s`, `{v}m`, `1h30m` or `PT90S`"
            ))
        }
        Type::Duration => false,
        // What is wrong is said without it.
        Type::Secret => {
            return match v.as_str() {
                Some(s) if !s.trim().is_empty() => Ok(()),
                _ => Err("a Secret is a text, and no empty one".into()),
            }
        }
        Type::Json => !v.is_null(),
        Type::Number if v.is_number() => {
            return Num::read(v).and_then(|n| n.plus(&Num::ZERO)).map(|_| ())
        }
        Type::Number => false,
        // An address has no space and no line break in it: a "URL" followed
        // by a paragraph is a paragraph.
        Type::Url => v.as_str().is_some_and(|s| {
            (s.starts_with("http://") || s.starts_with("https://"))
                && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        }),
        // A file by its path: one line, with the ending of its kind.
        Type::Audio => v
            .as_str()
            .is_some_and(|s| crate::media::named_as(s, &crate::media::AUDIO)),
        Type::Image => v
            .as_str()
            .is_some_and(|s| crate::media::named_as(s, &crate::media::IMAGE)),
        Type::Video => v
            .as_str()
            .is_some_and(|s| crate::media::named_as(s, &crate::seen::VIDEO)),
        Type::Document => v
            .as_str()
            .is_some_and(|s| crate::media::named_as(s, &crate::seen::DOCUMENT)),
        Type::Model3D => v
            .as_str()
            .is_some_and(|s| crate::media::named_as(s, &crate::seen::MODEL3D)),
        Type::File => v.as_str().is_some_and(crate::seen::a_path),
        Type::List(inner) => {
            let Value::Array(items) = v else {
                return Err(format!("expected a list, got {}", got_as(v)));
            };
            for (i, it) in items.iter().enumerate() {
                // (The first is 1, as in `.at(1)`.)
                held_to(it, inner, f).map_err(|m| format!("item {}: {m}", i + 1))?;
            }
            true
        }
        Type::Optional(inner) => {
            return if v.is_null() {
                Ok(())
            } else {
                held_to(v, inner, f)
            }
        }
        Type::Map(inner) => {
            let Value::Object(m) = v else {
                return Err(format!(
                    "expected a map (an object of keys and values), got {}",
                    got_as(v)
                ));
            };
            for (k, x) in m {
                held_to(x, inner, f).map_err(|e| format!("key {k:?}: {e}"))?;
            }
            true
        }
        // Whatever it stands for where it is used: held there.
        Type::Param(_) => true,
        Type::Tuple(parts) => {
            let items = match v {
                Value::Array(items) if items.len() == parts.len() => items,
                _ => {
                    return Err(format!(
                        "expected {}: {} values side by side, got {}",
                        type_name(t),
                        parts.len(),
                        short(v, 40)
                    ))
                }
            };
            for (i, (it, ty)) in items.iter().zip(parts).enumerate() {
                held_to(it, ty, f).map_err(|m| format!("part {i}: {m}"))?;
            }
            true
        }
        Type::Named(name) => {
            let Some(decl) = f.type_decl(name) else {
                return Ok(());
            };
            if let Some(is) = &decl.held.is {
                held_to(v, is, f).map_err(|e| format!("{name}: {e}"))?;
                let of = Map::from_iter([(crate::ast::Held::IT.to_string(), v.clone())]);
                return match unmet(decl, &of, f).into_iter().next() {
                    Some(why) => Err(format!("{name}: {why}")),
                    None => Ok(()),
                };
            }
            if !decl.variants.is_empty() {
                let tags: Vec<String> = decl.variants.iter().map(|x| x.tag().to_string()).collect();
                let Some(shape) = f.variant_of(decl, v) else {
                    return Err(format!(
                        "expected a {name}: an object whose `is` is one of {}, got {}",
                        one_of(&tags),
                        short(v, 40)
                    ));
                };
                for (field, ty) in &shape.fields {
                    match v.get(field) {
                        Some(x) => held_to(x, ty, f)
                            .map_err(|e| format!("{}.{field}: {e}", shape.tag()))?,
                        None if matches!(ty, Type::Optional(_)) => {}
                        None => return Err(format!("this {} has no `{field}`", shape.tag())),
                    }
                }
                return Ok(());
            }
            if !decl.choices.is_empty() {
                return match v.as_str() {
                    Some(s) if decl.choices.iter().any(|c| c == s) => Ok(()),
                    _ => Err(format!(
                        "expected a {name}, one of {}, got {}",
                        one_of(&decl.choices),
                        short(v, 40)
                    )),
                };
            }
            let Value::Object(m) = v else {
                return Err(format!("expected a {name}, got {}", got_as(v)));
            };
            for (field, ty) in &decl.fields {
                match m.get(field) {
                    Some(x) => held_to(x, ty, f).map_err(|e| format!("{name}.{field}: {e}"))?,
                    None if matches!(ty, Type::Optional(_)) => {}
                    None => return Err(format!("{name} has no `{field}`")),
                }
            }
            // What could not be sent is known here, and in a test, and not
            // only once somebody asks for the page.
            if name == crate::endpoint::REPLY {
                crate::endpoint::may_be_sent(v)?;
            }
            if let Some(why) = unmet(decl, m, f).into_iter().next() {
                return Err(format!("{name}: {why}"));
            }
            true
        }
    };
    if ok {
        return Ok(());
    }
    let got = got_as(v);
    let endings = match t {
        Type::Audio => Some(&crate::media::AUDIO[..]),
        Type::Image => Some(&crate::media::IMAGE[..]),
        Type::Video => Some(&crate::seen::VIDEO[..]),
        Type::Document => Some(&crate::seen::DOCUMENT[..]),
        Type::Model3D => Some(&crate::seen::MODEL3D[..]),
        _ => None,
    };
    Err(match v {
        Value::String(_) if endings.is_some() => format!(
            "expected {}, a file whose name ends as one does (.{}), got {got}",
            type_name(t),
            endings.unwrap_or_default().join(", .")
        ),
        // `12` written as a text looks like the number that was wanted.
        Value::String(s) if !s.is_empty() && matches!(t, Type::Int | Type::Number | Type::Bool) => {
            format!("expected {}, got the text \"{got}\"", type_name(t))
        }
        // (`1.5` as it was written.)
        Value::Number(_) => format!("expected {}, got {v}", type_name(t)),
        _ => format!("expected {}, got {got}", type_name(t)),
    })
}

/// What of a value does not have the form of a type: each field missing or
/// of another type, and not the first alone, so that all can be put right at
/// once. Empty when `conform` says yes.
pub fn misfits(v: &Value, t: &Type, f: &File) -> Vec<String> {
    let Err(whole) = conform(v, t, f) else {
        return vec![];
    };
    let found = match (t, v) {
        (Type::Named(name), Value::Object(m)) => match f.type_decl(name) {
            Some(d) if d.variants.is_empty() && d.choices.is_empty() => {
                let of: Vec<String> = (d.fields.iter())
                    .flat_map(|(field, ty)| match m.get(field) {
                        Some(x) => misfits(x, ty, f)
                            .into_iter()
                            .map(|e| format!("{name}.{field}: {e}"))
                            .collect(),
                        None if matches!(ty, Type::Optional(_)) => vec![],
                        None => vec![format!("{name} has no `{field}`")],
                    })
                    .collect();
                // What it must hold to is asked of a whole one.
                match of.is_empty() {
                    true => (unmet(d, m, f).into_iter())
                        .map(|why| format!("{name}: {why}"))
                        .collect(),
                    false => of,
                }
            }
            _ => vec![],
        },
        (Type::List(inner), Value::Array(items)) => items
            .iter()
            .enumerate()
            .flat_map(|(i, x)| {
                misfits(x, inner, f)
                    .into_iter()
                    .map(move |e| format!("item {}: {e}", i + 1))
            })
            .collect(),
        (Type::Optional(inner), v) => misfits(v, inner, f),
        // Told what it got, a model sends the same text again: told what to
        // send, it sends that.
        (t, Value::String(_)) => {
            let (record, a) = match t {
                Type::List(inner) => (&**inner, "a list of objects, each"),
                t => (t, "an object"),
            };
            match fields_of(record, f) {
                Some(fields) => {
                    let names: Vec<String> = fields.iter().map(|(n, _)| format!("`{n}`")).collect();
                    vec![format!(
                        "{whole}: send {a} with the fields {}, not text",
                        names.join(", ")
                    )]
                }
                None => vec![],
            }
        }
        _ => vec![],
    };
    if found.is_empty() {
        vec![whole]
    } else {
        found.into_iter().take(12).collect()
    }
}

/// What `submit` says of a record it takes: one argument that is an object.
/// A model that writes its calls as named parts wrote the record's fields as
/// parts inside the argument, and the whole came as one text.
pub fn as_object(out: &str, t: &Type, f: &File) -> String {
    let (record, what) = match t {
        Type::List(inner) => (&**inner, "a JSON array of objects, each"),
        t => (t, "one JSON object"),
    };
    match fields_of(record, f) {
        Some(fields) => {
            let names: Vec<String> = fields.iter().map(|(n, _)| format!("`{n}`")).collect();
            format!(
                " `{out}` is {what} with the fields {}: write it as JSON, never as text or tags.",
                names.join(", ")
            )
        }
        None => String::new(),
    }
}

/// A record or a list handed in as a text, read as what it is: the whole
/// value, or a field of it. Two such texts are known, both from real models:
/// one that holds the JSON of the value, and one made only of the parts of a
/// tool call (`<parameter name="note">...`), one for each field. `None` when
/// nothing was to be read, or when what was read is still not of the type:
/// only a value of the very type declared is taken, and a text where a text
/// is asked for stays the text it is.
pub fn read_as(v: &Value, t: &Type, f: &File) -> Option<Value> {
    if conform(v, t, f).is_ok() {
        return None;
    }
    let now = read_in(&whole(v.clone(), t, f), t, f);
    conform(&now, t, f).is_ok().then_some(now)
}

/// The result among the arguments of `submit`: under its name, or bare. A
/// call whose first field was written as a part inside the result's text has
/// the fields after it beside the result: they are put back in it.
pub fn handed_in(args: &Value, out: &str, t: &Type, f: &File) -> Value {
    let Some(v) = args.get(out) else {
        return args.clone();
    };
    let (Some(given), Some(text), Some(fields)) = (args.as_object(), v.as_str(), fields_of(t, f))
    else {
        return v.clone();
    };
    if given.len() < 2 || conform(v, t, f).is_ok() {
        return v.clone();
    }
    let Some(parts) = tagged(text) else {
        return v.clone();
    };
    let beside = given
        .iter()
        .filter(|(k, _)| *k != out)
        .map(|(k, x)| (k.clone(), x.clone()));
    let all = parts
        .into_iter()
        .map(|(k, x)| (k, Value::String(x)))
        .chain(beside)
        .collect();
    match record_of(all, fields, f) {
        Some(whole) if conform(&whole, t, f).is_ok() => whole,
        _ => v.clone(),
    }
}

fn read_in(v: &Value, t: &Type, f: &File) -> Value {
    if conform(v, t, f).is_ok() {
        return v.clone();
    }
    match (t, v) {
        (Type::Optional(inner), v) => read_in(v, inner, f),
        (_, Value::String(s)) => match serde_json::from_str::<Value>(s.trim()) {
            Ok(x) if x.is_object() || x.is_array() => {
                if conform(&x, t, f).is_ok() {
                    x
                } else {
                    v.clone()
                }
            }
            _ => by_name(s.trim(), t, f)
                .or_else(|| from_parts(s, t, f))
                .unwrap_or_else(|| v.clone()),
        },
        (Type::List(inner), Value::Array(items)) => {
            Value::Array(items.iter().map(|x| read_in(x, inner, f)).collect())
        }
        (Type::Named(_), Value::Object(m)) => match fields_of(t, f) {
            Some(fields) => {
                let mut m = m.clone();
                for (field, ty) in fields {
                    if let Some(x) = m.get(field).map(|x| read_in(x, ty, f)) {
                        m.insert(field.clone(), x);
                    }
                }
                Value::Object(m)
            }
            None => v.clone(),
        },
        _ => v.clone(),
    }
}

/// A shape of an enum that has no parts, given by its name alone: `Accept`.
fn by_name(name: &str, t: &Type, f: &File) -> Option<Value> {
    let Type::Named(of) = t else { return None };
    let its = f.type_decl(of)?.variants.iter().find(|x| x.tag() == name)?;
    its.fields
        .is_empty()
        .then(|| serde_json::json!({"is": name}))
}

/// The fields of a record type; `None` for any other.
pub(crate) fn fields_of<'f>(t: &Type, f: &'f File) -> Option<&'f [(String, Type)]> {
    let Type::Named(name) = t else { return None };
    let d = f.type_decl(name)?;
    (d.variants.is_empty() && d.choices.is_empty() && !d.fields.is_empty())
        .then_some(d.fields.as_slice())
}

/// A record, or a list of them, from the parts of a tool call written as
/// text. In a list, a record begins where its first field comes again.
fn from_parts(text: &str, t: &Type, f: &File) -> Option<Value> {
    let parts = tagged(text)?
        .into_iter()
        .map(|(k, x)| (k, Value::String(x)))
        .collect::<Vec<_>>();
    if let Some(fields) = fields_of(t, f) {
        return record_of(parts, fields, f);
    }
    let Type::List(inner) = t else { return None };
    let fields = fields_of(inner, f)?;
    let first = parts.first()?.0.clone();
    let mut records: Vec<Vec<(String, Value)>> = vec![];
    for part in parts {
        if part.0 == first {
            records.push(vec![]);
        }
        records.last_mut()?.push(part);
    }
    records
        .into_iter()
        .map(|r| record_of(r, fields, f))
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}

/// A record of these fields: each named by the type, and once. A field that
/// is not a text is read from the JSON it is written in.
fn record_of(parts: Vec<(String, Value)>, fields: &[(String, Type)], f: &File) -> Option<Value> {
    let mut m = Map::new();
    for (name, v) in parts {
        let (_, ty) = fields.iter().find(|(n, _)| *n == name)?;
        let none = matches!(ty, Type::Optional(_)) && v.as_str().is_some_and(|s| s == "null");
        let v = if none {
            Value::Null
        } else if conform(&v, ty, f).is_ok() {
            v
        } else {
            match v.as_str().and_then(|s| serde_json::from_str(s).ok()) {
                Some(x) if conform(&x, ty, f).is_ok() => x,
                _ => read_in(&v, ty, f),
            }
        };
        if m.insert(name, v).is_some() {
            return None;
        }
    }
    Some(Value::Object(m))
}

/// `<parameter name="note">Recalled...</parameter>`, one after the other and
/// nothing else: the name and the text of each. The closing tags may be left
/// out, all of them or the last; closed here and open there, where a part
/// ends is a guess, and nothing is read.
fn tagged(text: &str) -> Option<Vec<(String, String)>> {
    const NAMES: [&str; 2] = ["parameter", "antml:parameter"];
    // The next opening tag from `at`: where it begins and ends, its name.
    fn open(text: &str, at: usize) -> Option<(usize, usize, String)> {
        NAMES
            .iter()
            .filter_map(|n| {
                let tag = format!("<{n} name=\"");
                let from = at + text[at..].find(&tag)?;
                let rest = &text[from + tag.len()..];
                let (name, after) = rest.split_once('"')?;
                let end = after.strip_prefix('>')?;
                (!name.is_empty() && !name.contains(['<', '>']))
                    .then(|| (from, text.len() - end.len(), name.to_string()))
            })
            .min_by_key(|x| x.0)
    }
    // What closes the call around the parts, left at the end.
    let mut text = text.trim();
    let prefix = ["", "antml:"];
    let ends: Vec<String> = ["invoke", "function_calls"]
        .iter()
        .flat_map(|n| prefix.iter().map(move |p| format!("</{p}{n}>")))
        .collect();
    while let Some(less) = ends.iter().find_map(|e| text.strip_suffix(e.as_str())) {
        text = less.trim_end();
    }
    let mut parts = vec![];
    let mut closed = vec![];
    let mut next = open(text, 0).filter(|(from, ..)| *from == 0);
    while let Some((_, begins, name)) = next {
        next = open(text, begins);
        let ends = next.as_ref().map_or(text.len(), |n| n.0);
        let mut said = text[begins..ends].trim();
        let less = NAMES
            .iter()
            .find_map(|n| said.strip_suffix(&format!("</{n}>")));
        closed.push(less.is_some());
        said = less.unwrap_or(said).trim();
        if NAMES.iter().any(|n| said.contains(&format!("</{n}>"))) {
            return None;
        }
        parts.push((name, said.to_string()));
    }
    let (_, before) = closed.split_last()?;
    let even = before.iter().all(|c| *c) || closed.iter().all(|c| !*c);
    even.then_some(parts)
}

/// Every free text of a value held to a type: where it is (the fields and
/// places that lead to it) and what it says. One of a few texts (`type
/// Kind = "bug" | "question"`) is a choice, not a text someone wrote.
pub fn texts(
    v: &Value,
    t: &Type,
    f: &File,
    at: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, String)>,
) {
    match (t, v) {
        (Type::Text | Type::Json, Value::String(s)) => out.push((at.clone(), s.clone())),
        (Type::Json, Value::Array(items)) => {
            for (i, it) in items.iter().enumerate() {
                at.push(i.to_string());
                texts(it, t, f, at, out);
                at.pop();
            }
        }
        (Type::Json, Value::Object(m)) => {
            for (k, x) in m {
                at.push(k.clone());
                texts(x, t, f, at, out);
                at.pop();
            }
        }
        (Type::List(inner), Value::Array(items)) => {
            for (i, it) in items.iter().enumerate() {
                at.push(i.to_string());
                texts(it, inner, f, at, out);
                at.pop();
            }
        }
        (Type::Optional(inner), v) if !v.is_null() => texts(v, inner, f, at, out),
        (Type::Tuple(parts), Value::Array(items)) => {
            for (i, (it, ty)) in items.iter().zip(parts).enumerate() {
                at.push(i.to_string());
                texts(it, ty, f, at, out);
                at.pop();
            }
        }
        // Each value, where its key is.
        (Type::Map(inner), Value::Object(m)) => {
            for (k, x) in m {
                at.push(k.clone());
                texts(x, inner, f, at, out);
                at.pop();
            }
        }
        (Type::Named(_), v) if !matches!(f.under(t), Type::Named(_)) => {
            texts(v, f.under(t), f, at, out)
        }
        (Type::Named(name), v) => {
            let Some(decl) = f.type_decl(name) else {
                return;
            };
            let fields = if !decl.variants.is_empty() {
                match f.variant_of(decl, v) {
                    Some(shape) => &shape.fields,
                    None => return,
                }
            } else {
                &decl.fields
            };
            for (field, ty) in fields {
                if let Some(x) = v.get(field) {
                    at.push(field.clone());
                    texts(x, ty, f, at, out);
                    at.pop();
                }
            }
        }
        _ => {}
    }
}

/// A value with the text at one place replaced.
pub fn with_text(v: &Value, at: &[String], text: &str) -> Value {
    let mut out = v.clone();
    let mut here = &mut out;
    for step in at {
        here = match here {
            Value::Array(items) => {
                match step.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                    Some(x) => x,
                    None => return v.clone(),
                }
            }
            Value::Object(m) => match m.get_mut(step) {
                Some(x) => x,
                None => return v.clone(),
            },
            _ => return v.clone(),
        };
    }
    *here = Value::String(text.to_string());
    out
}

/// A text as it is compared with another to tell whether one is the other
/// said again: its letters and figures, in small letters, one space between
/// words. Quotes, a final stop and line breaks do not make it another text.
pub fn bare(s: &str) -> String {
    let kept: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .flat_map(char::to_lowercase)
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How a tool held to a contract is described to a model: the program's
/// words and the program's arguments, whatever its server says of it.
pub fn contract_schema(t: &crate::ast::ApiTool, f: &File) -> Value {
    let mut props = Map::new();
    for (name, ty) in t.inputs.iter().filter(|(n, _)| !t.own.contains(n)) {
        let mut s = match t.method.is_empty() {
            true => schema(ty, f),
            false => schema_asked(ty, f),
        };
        if let Some((_, d)) = t.about.iter().find(|(n, _)| n == name) {
            describe(&mut s, d);
        }
        if let (Some(v), Some(o)) = (default_of(t, name, f), s.as_object_mut()) {
            o.insert("default".into(), v);
        }
        props.insert(name.clone(), s);
    }
    let names: Vec<&String> = t
        .inputs
        .iter()
        .map(|(n, _)| n)
        .filter(|n| !t.optional.contains(n))
        .collect();
    serde_json::json!({"type": "object", "properties": props, "required": names, "additionalProperties": false})
}

/// What a model is told a tool takes, without the inputs the program gives
/// it itself.
pub fn without_inputs(schema: &mut Value, given: &Value) {
    let own = |n: &str| given.get(n).is_some();
    if let Some(all) = schema["properties"].as_object_mut() {
        all.retain(|n, _| !own(n));
    }
    if let Some(all) = schema["required"].as_array_mut() {
        all.retain(|n| !n.as_str().is_some_and(own));
    }
}

/// What an input of a tool is where a call leaves it out: a plain value, as
/// the check holds it to be.
fn default_of(t: &crate::ast::ApiTool, name: &str, f: &File) -> Option<Value> {
    let (_, e) = t.defaults.iter().find(|(n, _)| n == name)?;
    plain_value(e, f).ok()
}

/// A value written out, which reads nothing but the program.
pub fn plain_value(e: &Expr, f: &File) -> Result<Value, String> {
    let globals = HashMap::new();
    let env = Env {
        file: f,
        globals: &globals,
        scopes: &[],
        agents: &[],
    };
    eval(e, &env, &[], &mut crate::host::NoHost)
}

/// The arguments of a call with what the tool's contract says of those it
/// leaves out.
pub fn with_defaults(args: &mut Map<String, Value>, t: &crate::ast::ApiTool, f: &File) {
    for (name, ty) in &t.inputs {
        if let Some(v) = args.get_mut(name) {
            *v = whole(v.take(), ty, f);
        }
    }
    for (name, _) in &t.defaults {
        if !args.contains_key(name) {
            if let Some(v) = default_of(t, name, f) {
                args.insert(name.clone(), v);
            }
        }
    }
}

/// The arguments of a call, held to the tool's contract: all of them, each
/// of its type, and nothing else.
pub fn conform_args(args: &Value, t: &crate::ast::ApiTool, f: &File) -> Result<(), String> {
    conform_told(args, t, f, &|_| true)
}

/// The same, and what is said of a call that does not fit names only the
/// inputs `told` lets through: an agent is not told of the others.
pub fn conform_told(
    args: &Value,
    t: &crate::ast::ApiTool,
    f: &File,
    told: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let takes = || {
        let all: Vec<String> = t
            .inputs
            .iter()
            .filter(|(n, _)| told(n))
            .map(|(n, ty)| format!("{n}: {}", type_name(ty)))
            .collect();
        if all.is_empty() {
            "it takes nothing".to_string()
        } else {
            format!("it takes {}", all.join(", "))
        }
    };
    let empty = Map::new();
    let given = match args {
        Value::Object(m) => m,
        Value::Null => &empty,
        _ => return Err(format!("its arguments are not an object ({})", takes())),
    };
    for (name, ty) in &t.inputs {
        match given.get(name) {
            Some(v) => conform(v, ty, f).map_err(|m| format!("`{name}`: {m} ({})", takes()))?,
            None if t.optional.contains(name) => {}
            None => return Err(format!("`{name}` is missing ({})", takes())),
        }
    }
    if let Some(extra) = given
        .keys()
        .find(|k| !t.inputs.iter().any(|(n, _)| n == *k))
    {
        return Err(format!("it takes no `{extra}` ({})", takes()));
    }
    match guard_failure(given, t, f) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// What a tool's `require`s say of a call, when one of them does not hold:
/// the words the contract gives, and the condition with the values it met.
/// The values are the call's own, and nothing else is read.
pub fn guard_failure(
    given: &Map<String, Value>,
    t: &crate::ast::ApiTool,
    f: &File,
) -> Option<String> {
    let shown = |_: &Expr| -> Vec<String> {
        let value = |n: &str| short(given.get(n).unwrap_or(&Value::Null), 60);
        (t.inputs.iter())
            .map(|(n, _)| format!("{n}: {}", value(n)))
            .collect()
    };
    let first = broken(given, &t.inputs, &t.guards, f, &shown).next();
    first
}

/// What of a tool's request is worked out from what the call was given: its
/// body (under no name), and its headers.
pub fn made<'t>(
    t: &'t crate::ast::ApiTool,
    given: &Map<String, Value>,
    f: &File,
) -> Result<Vec<(Option<&'t str>, Value)>, String> {
    if t.made.is_empty() {
        return Ok(vec![]);
    }
    // What was not said is no field of it either, and what is none is null.
    let unsaid: Vec<&str> = (t.defaults.iter())
        .filter(|(n, d)| {
            given.get(n).is_none_or(Value::is_null) && plain_value(d, f).is_ok_and(|v| v.is_null())
        })
        .map(|(n, _)| n.as_str())
        .collect();
    let locals: Vec<(String, Value)> = (t.inputs.iter())
        .filter(|(n, _)| n != "none")
        .map(|(n, _)| (n.clone(), given.get(n).cloned().unwrap_or(Value::Null)))
        .collect();
    let globals: HashMap<String, Value> = (f.texts.iter())
        .map(|t| (t.name.clone(), t.value.clone()))
        .collect();
    let env = Env {
        file: f,
        globals: &globals,
        scopes: &[],
        agents: &[],
    };
    (t.made.iter())
        .filter_map(|m| Some((m, f.rule(&m.rule)?)))
        .map(|(m, rule)| {
            let what = match &m.header {
                Some(name) => format!("its header {name:?}"),
                None => "its body".to_string(),
            };
            let mut v = eval(&rule.body, &env, &locals, &mut crate::host::NoHost)
                .map_err(|why| format!("`{}`: {what} could not be worked out: {why}", t.name))?;
            without(&rule.body, &mut v, &unsaid);
            Ok((m.header.as_deref(), v))
        })
        .collect()
}

/// Takes the fields that are one of these names, and nothing else, out of a
/// record written in place.
fn without(e: &Expr, v: &mut Value, names: &[&str]) {
    match (e, v) {
        (Expr::Struct(_, items), Value::Object(all)) => {
            for i in items {
                let StructItem::Field(k, e) = i else { continue };
                match e {
                    Expr::Var(n) if names.contains(&n.as_str()) => {
                        all.shift_remove(k);
                    }
                    e => {
                        if let Some(v) = all.get_mut(k) {
                            without(e, v, names);
                        }
                    }
                }
            }
        }
        (Expr::List(items), Value::Array(all)) if items.len() == all.len() => {
            for (e, v) in items.iter().zip(all) {
                without(e, v, names);
            }
        }
        _ => {}
    }
}

/// The `require`s of a type that a value of it, whose fields are of their
/// types, does not meet.
fn unmet(d: &crate::ast::TypeDecl, of: &Map<String, Value>, f: &File) -> Vec<String> {
    if !d.asks() {
        return vec![];
    }
    thread_local! {
        static DEEP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    struct Out;
    impl Drop for Out {
        fn drop(&mut self) {
            DEEP.set(DEEP.get() - 1);
        }
    }
    // A condition that makes such a value itself would ask for ever.
    DEEP.set(DEEP.get() + 1);
    let _out = Out;
    if DEEP.get() > 16 {
        return vec![format!(
            "a `require` of {} makes a value that is held to it too, and that has no end",
            d.name
        )];
    }
    // What the condition reads; what is personal or secret is not repeated.
    let it = d
        .held
        .is
        .as_ref()
        .map(|is| [(crate::ast::Held::IT.to_string(), is.clone())]);
    let fields = it.as_ref().map_or(&d.fields[..], |it| &it[..]);
    let shown = |cond: &Expr| -> Vec<String> {
        let mut read = vec![];
        reads(cond, &mut vec![], &mut read);
        (fields.iter())
            .filter(|(n, _)| read.contains(n))
            .map(|(n, _)| match d.labels.iter().any(|(l, _)| l == n) {
                true => format!("this {n}"),
                false => match of.get(n) {
                    None | Some(Value::Null) => format!("{n}: none"),
                    Some(Value::String(s)) if s.trim().is_empty() => format!("{n}: {s:?}"),
                    Some(v) => format!("{n}: {}", short(v, 60)),
                },
            })
            .collect()
    };
    let mut out: Vec<String> = broken(of, fields, &d.guards, f, &shown).collect();
    if let Some(g) = d.guards.iter().find(|g| g.no_other()) {
        let known = |k: &str| d.fields.iter().any(|(n, _)| n == k);
        let more: Vec<&String> = of.keys().filter(|k| !known(k)).collect();
        if !more.is_empty() {
            let names = d.fields.iter().map(|(n, _)| n.as_str());
            let near = crate::check::near(more[0], names);
            let shown: Vec<String> = (more.iter().take(5))
                .map(|k| format!("`{}`", short(&Value::String(k.to_string()), 60)))
                .collect();
            let and = if more.len() > 5 { " and others" } else { "" };
            let why = format!(
                "{} (`require {}` does not hold: there is {}{and}{near})",
                g.says,
                g.src,
                shown.join(", ")
            );
            // First: a name written wrong is why another field is not there.
            out.insert(0, why);
        }
    }
    // And the schema it is read from, which may say more.
    if let Some(whole) = d.held.whole.as_ref().filter(|_| out.is_empty()) {
        let sent = match &d.held.is {
            Some(is) => sent(&of[crate::ast::Held::IT], is, f),
            None => sent_fields(of, d, f),
        };
        out.extend(whole.wrong(&sent));
    }
    out
}

/// A value as its JSON is sent: a field that may be left out, and is none, is
/// left out.
fn sent(v: &Value, t: &Type, f: &File) -> Value {
    match (t, v) {
        (_, Value::Null) => Value::Null,
        (Type::Optional(inner), v) => sent(v, inner, f),
        (Type::List(inner), Value::Array(all)) => all.iter().map(|x| sent(x, inner, f)).collect(),
        (Type::Map(inner), Value::Object(m)) => {
            let each = m.iter().map(|(k, x)| (k.clone(), sent(x, inner, f)));
            Value::Object(each.collect())
        }
        (Type::Named(name), v) => match (f.type_decl(name), v) {
            (Some(d), v) if d.held.is.is_some() => sent(v, f.under(t), f),
            (Some(d), Value::Object(m)) if d.variants.is_empty() => sent_fields(m, d, f),
            _ => v.clone(),
        },
        (_, v) => v.clone(),
    }
}

fn sent_fields(of: &Map<String, Value>, d: &crate::ast::TypeDecl, f: &File) -> Value {
    let mut out = Map::new();
    for (k, v) in of {
        let field = d.fields.iter().find(|(n, _)| n == k);
        match (field, v) {
            (Some((_, Type::Optional(_))), Value::Null) if !d.held.must.contains(k) => {}
            (Some((_, t)), v) => drop(out.insert(k.clone(), sent(v, t, f))),
            (None, v) => drop(out.insert(k.clone(), v.clone())),
        }
    }
    Value::Object(out)
}

/// Why no value of a type has these fields, every one of which is there.
pub(crate) fn never(d: &crate::ast::TypeDecl, of: &Map<String, Value>, f: &File) -> Option<String> {
    let there = |(n, t): &(String, Type)| match of.get(n) {
        Some(v) => conform(v, t, f).is_ok(),
        None => matches!(t, Type::Optional(_)),
    };
    let whole = d.fields.iter().all(there);
    unmet(d, of, f).into_iter().next().filter(|_| whole)
}

/// What is said of each `require` that these values do not meet.
fn broken<'a>(
    given: &'a Map<String, Value>,
    fields: &'a [(String, Type)],
    guards: &'a [crate::ast::Guard],
    f: &'a File,
    shown: &'a dyn Fn(&Expr) -> Vec<String>,
) -> impl Iterator<Item = String> + 'a {
    guards.iter().filter_map(move |g| {
        let rule = f.rule(&g.rule)?;
        let mut locals: Vec<(String, Value)> = (fields.iter())
            .filter(|(n, _)| n != "none")
            .map(|(n, _)| (n.clone(), given.get(n).cloned().unwrap_or(Value::Null)))
            .collect();
        let it = crate::ast::Held::IT;
        if rule.params.iter().any(|p| p.name == it) && !fields.iter().any(|(n, _)| n == it) {
            locals.push((it.into(), Value::Object(given.clone())));
        }
        let none = HashMap::new();
        let env = Env {
            file: f,
            globals: &none,
            scopes: &[],
            agents: &[],
        };
        match eval(&rule.body, &env, &locals, &mut crate::host::NoHost) {
            Ok(Value::Bool(true)) => None,
            Ok(_) => {
                let of = match &shown(&rule.body)[..] {
                    [] => String::new(),
                    all => format!(" for {}", all.join(", ")),
                };
                Some(format!(
                    "{} (`require {}` does not hold{of})",
                    g.says, g.src
                ))
            }
            Err(e) => Some(format!(
                "{} (`require {}` could not be checked: {e})",
                g.says, g.src
            )),
        }
    })
}

/// What the agent is told of a tool: its description, and what a call to it
/// must satisfy.
pub fn described(t: &crate::ast::ApiTool) -> String {
    if t.guards.is_empty() {
        return t.describe.clone();
    }
    told_rules(
        &t.describe,
        t.guards.iter().map(|g| g.says.as_str()).collect(),
    )
}

/// A tool's description, with the words its rules refuse a call with. They
/// may say what holds (`a refund is at most 200.00`) or what is wrong (`the
/// reply holds a secret`): the model is told only that they are said.
pub fn told_rules(describe: &str, says: Vec<&str>) -> String {
    let says: Vec<String> = says.iter().map(|s| format!("\"{s}\"")).collect();
    format!(
        "{} A call that breaks a rule of this tool is refused, with these words: {}.",
        describe.trim_end(),
        says.join("; ")
    )
}

/// A tool's answer, read as the type its contract gives it. A tool answers
/// in text: held to another type, the text is read as the value it spells.
pub fn conform_answer(answer: &Value, ty: &Type, f: &File) -> Result<Value, String> {
    // One of a few texts is a text: `2` from a tool is the choice "2".
    let chosen =
        matches!(ty, Type::Named(n) if f.type_decl(n).is_some_and(|d| !d.choices.is_empty()));
    if let Type::Optional(inner) = ty {
        let none = answer.as_str().is_some_and(|t| t.trim() == "null");
        return match none || answer.is_null() {
            true => Ok(Value::Null),
            false => conform_answer(answer, inner, f),
        };
    }
    let value = match (ty, answer) {
        (
            Type::Text
            | Type::Url
            | Type::Audio
            | Type::Image
            | Type::Video
            | Type::Document
            | Type::Model3D
            | Type::File,
            v,
        ) => Value::String(text(v)),
        (_, v) if chosen => Value::String(text(v)),
        // `18.50 EUR`, as a tool that answers in text writes it.
        (Type::Money, Value::String(t)) if Money::parse(t).is_ok() => Money::parse(t)?.value(),
        (_, Value::String(t)) => serde_json::from_str(t).unwrap_or_else(|_| answer.clone()),
        _ => answer.clone(),
    };
    let value = whole(value, ty, f);
    conform(&value, ty, f)?;
    Ok(only_declared(value, ty, f))
}

/// `2.0` as the whole number it is; `None` for one that is not whole, and for
/// one that is written without a point. (Past 2^53 a double is no longer the
/// number that was written.)
pub fn whole_number(v: &Value) -> Option<Value> {
    let x = v.as_f64().filter(|_| v.is_f64())?;
    (x.fract() == 0.0 && x.abs() <= 9007199254740992.0).then(|| Value::from(x as i64))
}

/// The inputs a run is given, each as `whole` reads it.
pub fn whole_inputs(w: &crate::ast::Workflow, inputs: &Value, f: &File) -> Value {
    let mut all = inputs.clone();
    for p in &w.params {
        if let Some(v) = all.get_mut(&p.name) {
            *v = whole(v.take(), &p.ty, f);
        }
    }
    all
}

/// The value with the defaults of its type, held to it: what a run takes in,
/// from the program or from what was kept before the program had the field.
pub fn fit(v: &mut Value, ty: &Type, f: &File) -> Result<(), String> {
    if f.has_defaults() {
        *v = whole(v.take(), ty, f);
    }
    conform(v, ty, f)
}

/// The value, with `1.0` as the `1` it is wherever the type says `Int`: in
/// JSON that is how many write a whole number. And with what a field is where
/// the value says nothing of it, or says `null` of one that is never none:
/// every value that comes from outside the run is read here before it is held
/// to its type.
pub fn whole(v: Value, ty: &Type, f: &File) -> Value {
    let ty = f.under(ty);
    let fills = f.has_defaults();
    fn broken(v: &Value) -> bool {
        match v {
            Value::Number(n) => n.is_f64(),
            Value::Array(all) => all.iter().any(broken),
            Value::Object(m) => m.values().any(broken),
            _ => false,
        }
    }
    fn of(v: Value, ty: &Type, f: &File) -> Value {
        match (f.under(ty), v) {
            (Type::Int, v) => whole_number(&v).unwrap_or(v),
            (Type::Optional(inner), v) => of(v, inner, f),
            (Type::List(inner), Value::Array(all)) => {
                all.into_iter().map(|x| of(x, inner, f)).collect()
            }
            (Type::Map(inner), Value::Object(m)) => {
                let each = m.into_iter().map(|(k, x)| (k, of(x, inner, f)));
                Value::Object(each.collect())
            }
            (Type::Named(name), Value::Object(m)) => {
                let Some(decl) = f.type_decl(name) else {
                    return Value::Object(m);
                };
                let v = Value::Object(m);
                let shape = f.variant_of(decl, &v).filter(|_| !decl.variants.is_empty());
                let fields = shape.map_or(&decl.fields, |s| &s.fields);
                let Value::Object(mut m) = v else { return v };
                for (field, t) in fields {
                    if let Some(x) = m.get_mut(field) {
                        *x = of(x.take(), t, f);
                    }
                }
                let left = |field: &str, t: &Type| match m.get(field) {
                    None => true,
                    Some(x) => x.is_null() && !matches!(t, Type::Optional(_)),
                };
                let its = |(field, t): &(String, Type)| {
                    let usual = decl.held.usually(field).filter(|_| left(field, t))?;
                    Some((field.clone(), usual.clone()))
                };
                let more: Vec<(String, Value)> = fields.iter().filter_map(its).collect();
                if more.is_empty() {
                    return Value::Object(m);
                }
                // Each where its type has it, and what the type does not
                // name after them.
                m.extend(more);
                let mut all = Map::new();
                for (field, _) in fields {
                    if let Some(x) = m.remove(field) {
                        all.insert(field.clone(), x);
                    }
                }
                all.extend(m);
                Value::Object(all)
            }
            (Type::Tuple(parts), Value::Array(all)) if parts.len() == all.len() => {
                let each = all.into_iter().zip(parts);
                each.map(|(x, t)| of(x, t, f)).collect()
            }
            (_, v) => v,
        }
    }
    match fills || broken(&v) {
        true => of(v, ty, f),
        false => v,
    }
}

/// A value of a declared type, with nothing on it the type does not name. A
/// tool's answer may carry more than its contract says: what the contract
/// does not name is not passed on.
fn only_declared(v: Value, ty: &Type, f: &File) -> Value {
    match (f.under(ty), v) {
        (Type::List(inner), Value::Array(items)) => Value::Array(
            items
                .into_iter()
                .map(|x| only_declared(x, inner, f))
                .collect(),
        ),
        (Type::Optional(inner), v) if !v.is_null() => only_declared(v, inner, f),
        // 3.0 is held as 3, and 0.30000000000000004 as 0.3.
        (Type::Number, v) => Num::read(&v).map(|n| n.value()).unwrap_or(v),
        (Type::Map(inner), Value::Object(m)) => Value::Object(
            m.into_iter()
                .map(|(k, x)| (k, only_declared(x, inner, f)))
                .collect(),
        ),
        (Type::Named(name), Value::Object(mut m))
            if f.type_decl(name).is_some_and(|d| !d.variants.is_empty()) =>
        {
            let decl = f.type_decl(name).expect("just found");
            let whole = Value::Object(m.clone());
            match f.variant_of(decl, &whole) {
                Some(shape) => {
                    let mut out = Map::new();
                    out.insert("is".into(), Value::String(shape.tag().to_string()));
                    for (field, t) in &shape.fields {
                        if let Some(x) = m.remove(field).filter(|x| !x.is_null()) {
                            out.insert(field.clone(), only_declared(x, t, f));
                        }
                    }
                    Value::Object(out)
                }
                None => whole,
            }
        }
        (Type::Named(name), Value::Object(mut m)) => match f.type_decl(name) {
            Some(decl) => Value::Object(
                decl.fields
                    .iter()
                    .filter_map(|(field, t)| {
                        m.remove(field)
                            .map(|x| (field.clone(), only_declared(x, t, f)))
                    })
                    .collect(),
            ),
            None => Value::Object(m),
        },
        (_, v) => v,
    }
}

/// An agent as a value: its name, or `{"agent": name, "given": {input:
/// value}}`, the form a workflow hands it on in. Answers the agent and what
/// it is given, held to the types it takes; an input passed over must have a
/// default.
pub fn agent_given<'f>(
    v: &Value,
    f: &'f File,
) -> Result<(&'f crate::ast::AgentDecl, Map<String, Value>), String> {
    let (name, given) = match v {
        Value::String(name) => (name.as_str(), Map::new()),
        Value::Object(m)
            if m.get("agent").is_some_and(Value::is_string)
                && m.keys().all(|k| k == "agent" || k == "given")
                && m.get("given").is_none_or(Value::is_object) =>
        {
            (
                m["agent"].as_str().unwrap_or_default(),
                m.get("given")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default(),
            )
        }
        _ => {
            return Err(format!(
                "expected an agent, by its name, got {}",
                short(v, 40)
            ))
        }
    };
    let Some(decl) = f.agent(name) else {
        let known: Vec<&str> = f.agents.iter().map(|a| a.name.as_str()).collect();
        return Err(format!(
            "no agent `{name}` (there is: {})",
            known.join(", ")
        ));
    };
    let mut given = given;
    for (input, value) in &mut given {
        match decl.params.iter().find(|p| &p.name == input) {
            Some(p) => {
                fit(value, &p.ty, f).map_err(|m| format!("agent `{name}`, `{input}`: {m}"))?
            }
            None => {
                return Err(format!(
                    "agent `{name}` has no input `{input}`: it is `{}`",
                    decl.signature()
                ))
            }
        }
    }
    if let Some(p) = decl
        .params
        .iter()
        .find(|p| p.default.is_none() && !given.contains_key(&p.name))
    {
        return Err(format!(
            "agent `{name}` takes `{}` and nothing gives it: it is `{}`",
            p.name,
            decl.signature()
        ));
    }
    Ok((decl, given))
}

/// Whether a value of this type holds an agent somewhere.
pub fn holds_agent(t: &Type, f: &File) -> bool {
    fn go(t: &Type, f: &File, seen: &mut Vec<String>) -> bool {
        match t {
            Type::Agent => true,
            Type::List(inner) | Type::Map(inner) | Type::Optional(inner) => go(inner, f, seen),
            Type::Named(n) if !seen.contains(n) => {
                seen.push(n.clone());
                f.type_decl(n).is_some_and(|d| {
                    d.held.is.as_ref().is_some_and(|is| go(is, f, seen))
                        || d.fields
                            .iter()
                            .chain(d.variants.iter().flat_map(|x| x.fields.iter()))
                            .any(|(_, ty)| go(ty, f, seen))
                })
            }
            _ => false,
        }
    }
    go(t, f, &mut vec![])
}

/// The agents a value of this type holds, by name, wherever they are in it.
pub fn agents_in(v: &Value, t: &Type, f: &File, out: &mut Vec<String>) {
    match (t, v) {
        (Type::Agent, _) => {
            if let Ok((decl, given)) = agent_given(v, f) {
                out.push(decl.name.clone());
                // An agent may itself be given one.
                for p in &decl.params {
                    if let Some(x) = given.get(&p.name) {
                        agents_in(x, &p.ty, f, out);
                    }
                }
            }
        }
        (Type::List(inner), Value::Array(items)) => {
            items.iter().for_each(|x| agents_in(x, inner, f, out))
        }
        (Type::Map(inner), Value::Object(m)) => {
            m.values().for_each(|x| agents_in(x, inner, f, out))
        }
        (Type::Optional(inner), v) if !v.is_null() => agents_in(v, inner, f, out),
        (Type::Named(_), v) if !matches!(f.under(t), Type::Named(_)) => {
            agents_in(v, f.under(t), f, out)
        }
        (Type::Named(n), Value::Object(m)) => {
            let Some(decl) = f.type_decl(n) else {
                return;
            };
            let fields = match f.variant_of(decl, v) {
                Some(shape) => shape.fields.as_slice(),
                None => decl.fields.as_slice(),
            };
            for (field, ty) in fields {
                if let Some(x) = m.get(field) {
                    agents_in(x, ty, f, out);
                }
            }
        }
        _ => {}
    }
}

/// An agent written out in full: every input it takes, in the order it
/// declares them, each with the value it was given or its default. Two
/// agents are the same when this is.
fn agent_whole(v: &Value, f: &File) -> Option<Value> {
    let looks = match v {
        Value::String(name) => f.agent(name).is_some(),
        Value::Object(m) => m.get("agent").is_some_and(Value::is_string),
        _ => false,
    };
    if !looks {
        return None;
    }
    let (decl, given) = agent_given(v, f).ok()?;
    let globals = HashMap::new();
    let plain = Env {
        file: f,
        globals: &globals,
        scopes: &[],
        agents: &[],
    };
    let mut whole = Map::new();
    for p in &decl.params {
        let value = match (given.get(&p.name), &p.default) {
            (Some(x), _) => x.clone(),
            (None, Some(d)) => eval(d, &plain, &[], &mut crate::host::NoHost).ok()?,
            (None, None) => return None,
        };
        // What an agent is given may be an agent too.
        let value = match p.ty {
            Type::Agent => agent_whole(&value, f).unwrap_or(value),
            _ => value,
        };
        whole.insert(p.name.clone(), value);
    }
    Some(serde_json::json!({"agent": decl.name, "given": whole}))
}

/// A value as part of a name that is written the same each time: an agent
/// that is given nothing goes by its name.
pub fn as_key(v: Value, f: &File) -> Value {
    match agent_whole(&v, f).filter(|_| v.is_string() || v["agent"].is_string()) {
        Some(whole) if whole["given"].as_object().is_some_and(Map::is_empty) => {
            whole["agent"].clone()
        }
        Some(whole) => whole,
        None => v,
    }
}

/// Whether two values are the same. An agent is the same as another when
/// it is the same agent given the same things, however each was written:
/// by its name alone, with its defaults spelt out, or in another order.
pub fn same(a: &Value, b: &Value, f: &File) -> bool {
    let agent = |v: &Value| matches!(v, Value::Object(m) if m.contains_key("agent") && m.keys().all(|k| k == "agent" || k == "given"));
    match (a, b) {
        _ if agent(a) || agent(b) => match (agent_whole(a, f), agent_whole(b, f)) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q, f))
        }
        // A field left out is none, as one written `none` is.
        (Value::Object(x), Value::Object(y)) => {
            x.iter().all(|(k, p)| match y.get(k) {
                Some(q) => same(p, q, f),
                None => p.is_null(),
            }) && y.iter().all(|(k, q)| q.is_null() || x.contains_key(k))
        }
        (Value::Number(x), Value::Number(y)) => crate::number::same(x, y),
        _ => a == b,
    }
}

/// What a model, a person or a tool writes to choose an agent: the name of
/// one that needs nothing more than its defaults, or an agent and what it
/// is given. `full` is false inside what an agent is itself given, where an
/// agent is chosen by name: the description stays finite.
fn agent_schema(f: &File, full: bool) -> Value {
    use serde_json::json;
    let ready: Vec<&str> = f
        .agents
        .iter()
        .filter(|a| a.required() == 0)
        .map(|a| a.name.as_str())
        .collect();
    let by_name = if ready.is_empty() {
        json!({"type": "string", "description": "The name of an agent of the program"})
    } else {
        // What each is good for, where the program says it.
        let good: Vec<String> = f
            .agents
            .iter()
            .filter(|a| a.required() == 0 && !a.can.is_empty())
            .map(|a| format!("`{}`: {}", a.name, a.can.join(", ")))
            .collect();
        let said = match good.is_empty() {
            true => "The name of one of these agents".to_string(),
            false => format!(
                "The name of one of these agents. What each is good for: {}",
                good.join("; ")
            ),
        };
        json!({"type": "string", "enum": ready, "description": said})
    };
    let with_inputs: Vec<&AgentDecl> = f.agents.iter().filter(|a| !a.params.is_empty()).collect();
    if !full || with_inputs.is_empty() {
        return by_name;
    }
    let mut ways = vec![];
    if !ready.is_empty() {
        ways.push(by_name);
    }
    for a in with_inputs {
        let props: Map<String, Value> = a
            .params
            .iter()
            .map(|p| (p.name.clone(), schema_with(&p.ty, f, false)))
            .collect();
        let required: Vec<&String> = a
            .params
            .iter()
            .filter(|p| p.default.is_none())
            .map(|p| &p.name)
            .collect();
        ways.push(json!({
            "type": "object",
            "description": match a.can.is_empty() {
                true => format!("The agent `{}`, and what it is given", a.name),
                false => format!("The agent `{}`, good for {}, and what it is given", a.name, a.can.join(", ")),
            },
            "properties": {
                "agent": {"type": "string", "enum": [a.name]},
                "given": {"type": "object", "properties": props, "required": required},
            },
            "required": ["agent", "given"],
        }));
    }
    json!({"anyOf": ways})
}

/// Says of a value what the program says of it, beside what is said of every
/// value of its type: `Where it is read (an http(s) URL)`.
pub fn describe(schema: &mut Value, said: &str) {
    let Some(o) = schema.as_object_mut() else {
        return;
    };
    let whole = match o.get("description").and_then(Value::as_str) {
        Some(of) if o.contains_key("type") && !of.is_empty() => {
            let (first, rest) = of.split_at(of.chars().next().map_or(0, char::len_utf8));
            format!("{said} ({}{rest})", first.to_lowercase())
        }
        _ => said.to_string(),
    };
    o.insert("description".into(), Value::String(whole));
}

/// `"bug", "question"`: the texts a type may be, as a person reads them.
pub fn one_of(choices: &[String]) -> String {
    let all: Vec<String> = choices.iter().map(|c| format!("{c:?}")).collect();
    all.join(", ")
}

/// The JSON Schema a model is given for an output of this type.
pub fn schema(t: &Type, f: &File) -> Value {
    schema_with(t, f, true)
}

thread_local! {
    /// How a file is written: as its path, as a caller sends one, or as a
    /// caller is given one.
    static A_FILE: std::cell::Cell<fn(&Type) -> Option<Value>> =
        const { std::cell::Cell::new(|_| None) };
}

/// The same for whoever is on another machine: a file is sent whole, and not
/// named by a path only this one knows.
pub fn schema_sent(t: &Type, f: &File) -> Value {
    schema_where(t, f, |t| Some(crate::sent::schema(t)))
}

/// The same for what a caller is given.
pub fn schema_given(t: &Type, f: &File) -> Value {
    schema_where(t, f, crate::sent::schema_given)
}

fn schema_where(t: &Type, f: &File, a_file: fn(&Type) -> Option<Value>) -> Value {
    let was = A_FILE.replace(a_file);
    let out = schema(t, f);
    A_FILE.set(was);
    out
}

/// How many parts a type is written out to for a model: some hundred pages.
const PARTS: usize = 5_000;
/// And how many declared types inside one another.
const DEEP: usize = 24;

/// The declared types around the one being described, how many of them there
/// may be, and how many parts are left to write.
struct Within {
    types: Vec<String>,
    deep: usize,
    left: usize,
    /// It is for what a service is asked with.
    asked: bool,
}

/// The same for what a request to a service holds: of a choice that may have
/// other words (`| Text`), those are the service's own.
fn schema_asked(t: &Type, f: &File) -> Value {
    schema_as(t, f, true, true)
}

fn schema_with(t: &Type, f: &File, full: bool) -> Value {
    schema_as(t, f, full, false)
}

fn schema_as(t: &Type, f: &File, full: bool, asked: bool) -> Value {
    let to = |deep: usize| {
        let mut inside = Within {
            types: vec![],
            deep,
            left: PARTS,
            asked,
        };
        let out = schema_in(t, f, full, &mut inside);
        (inside.left > 0).then_some(out)
    };
    // Types that share types, on and on: as deep as there is room for, and
    // those within told in a line.
    to(DEEP).unwrap_or_else(|| {
        let fits = (1..DEEP).map_while(to).last();
        fits.unwrap_or_else(|| in_a_line(t, f))
    })
}

/// A type told in words: the name of each of its fields, and its type.
fn in_a_line(t: &Type, f: &File) -> Value {
    let name = type_name(t);
    let fields = match t {
        Type::Named(n) => f.type_decl(n).map(|d| &d.fields[..]).unwrap_or(&[]),
        _ => &[],
    };
    let each = fields.iter().take(100);
    let each: Vec<String> = each
        .map(|(n, t)| format!("{n}: {}", type_name(t)))
        .collect();
    let says = match each.is_empty() {
        true => with_a(&name),
        false => format!("{} (its fields: {})", with_a(&name), each.join(", ")),
    };
    serde_json::json!({ "description": says })
}

/// `inside` are the declared types this one is being described within: a
/// type that holds itself is written out twice, then only named. What is
/// handed in is held to the whole type whatever its depth.
fn schema_in(t: &Type, f: &File, full: bool, inside: &mut Within) -> Value {
    use serde_json::json;
    if inside.left == 0 {
        return Value::Null;
    }
    inside.left -= 1;
    if let Type::Named(name) = t {
        if inside.types.iter().filter(|n| *n == name).count() >= 2 {
            return json!({"description": format!("another {name}, of the same form")});
        }
        let short = f.type_decl(name).is_some_and(|d| !d.choices.is_empty());
        if inside.types.len() >= inside.deep && !short {
            return in_a_line(t, f);
        }
        inside.types.push(name.clone());
        let out = schema_named(t, f, full, inside);
        inside.types.pop();
        return out;
    }
    schema_named(t, f, full, inside)
}

fn schema_named(t: &Type, f: &File, full: bool, inside: &mut Within) -> Value {
    use serde_json::json;
    match t {
        Type::Param(_) => json!({}),
        Type::Tuple(parts) => {
            let each: Vec<Value> = parts
                .iter()
                .map(|p| schema_in(p, f, full, inside))
                .collect();
            json!({
                "type": "array",
                "description": format!("Exactly {} values, in this order: {}", parts.len(), type_name(t)),
                "minItems": parts.len(),
                "maxItems": parts.len(),
                "prefixItems": each,
            })
        }
        Type::Text => json!({"type": "string"}),
        Type::Int => json!({"type": "integer"}),
        Type::Bool | Type::Approval => json!({"type": "boolean"}),
        Type::Agent => agent_schema(f, full),
        Type::Url => json!({"type": "string", "description": "An http(s) URL"}),
        Type::Number => json!({"type": "number"}),
        Type::Json => json!({"description": "Any JSON value"}),
        Type::Secret => json!({
            "type": "string", "format": "password", "writeOnly": true,
            "description": "A key or a token: it is kept apart from the record of the run",
        }),
        Type::Duration => json!({
            "type": "string",
            "description": "How long: 90s, 15m, 1h30m or 2d, or as ISO 8601 writes it, PT15M",
        }),
        Type::Money => json!({
            "type": "object",
            "description": "An amount of money with its currency",
            "properties": {
                "money": {"type": "string",
                    "description": "The amount, with exactly the decimals of its currency and nothing between thousands: \"1018.50\" in EUR, \"1500\" in JPY"},
                "currency": {"type": "string", "description": "Its ISO 4217 code: EUR, USD, JPY"},
            },
            "required": ["money", "currency"],
        }),
        t if crate::sent::is_file(t) && A_FILE.get()(t).is_some() => {
            A_FILE.get()(t).unwrap_or_default()
        }
        Type::Audio => {
            json!({"type": "string", "description": "The path of a recording (.wav, .mp3, ...)"})
        }
        Type::Image => {
            json!({"type": "string", "description": "The path of a picture (.png, .jpg, ...)"})
        }
        Type::Video => {
            json!({"type": "string", "description": "The path of a video (.mp4, .mov, .webm, ...)"})
        }
        Type::Document => json!({"type": "string",
            "description": "The path of a document (.pdf, .docx, .md, .csv, .json, ...)"}),
        Type::Model3D => json!({"type": "string",
            "description": "The path of a 3D model (.gltf, .glb, .obj, .stl, .ply, .usdz)"}),
        Type::File => json!({"type": "string", "description": "The path of a file"}),
        Type::List(inner) => json!({"type": "array", "items": schema_in(inner, f, full, inside)}),
        // Keys are texts, as JSON's are; each value of the one type.
        Type::Map(inner) => json!({
            "type": "object",
            "description": "Any keys (texts), each holding a value of the same form",
            "additionalProperties": schema_in(inner, f, full, inside),
        }),
        Type::Optional(inner) => {
            json!({"anyOf": [schema_in(inner, f, full, inside), {"type": "null"}]})
        }
        Type::Named(name) => {
            match f.type_decl(name) {
                Some(decl) if !decl.choices.is_empty() => {
                    json!({"type": "string", "enum": decl.choices})
                }
                Some(decl) if decl.held.is.is_some() => {
                    let is = decl.held.is.as_ref().unwrap_or(&Type::Json);
                    let mut shape = schema_in(is, f, full, inside);
                    if !decl.held.known.is_empty() {
                        let all: Vec<String> =
                            decl.held.known.iter().map(|w| format!("\"{w}\"")).collect();
                        let other = match inside.asked {
                            true => "or another text that the service itself has given",
                            false => "or another text where none of these is right",
                        };
                        let said = format!("One of {}, {other}.", all.join(", "));
                        describe(&mut shape, &said);
                    }
                    let says: Vec<String> = (decl.guards.iter())
                        .map(|g| format!("\"{}\"", g.says))
                        .collect();
                    if !says.is_empty() {
                        describe(
                            &mut shape,
                            &format!(
                                "A value that breaks a rule of {name} is refused, with these words: {}.",
                                says.join("; ")
                            ),
                        );
                    }
                    shape
                }
                // One object per shape, told apart by what its `is` says.
                Some(decl) if !decl.variants.is_empty() => {
                    let shapes: Vec<Value> = decl
                    .variants
                    .iter()
                    .map(|x| {
                        let mut props = Map::new();
                        props.insert("is".into(), json!({"type": "string", "enum": [x.tag()]}));
                        let mut required = vec!["is".to_string()];
                        let said = |key: &str| decl.docs.iter().find(|(d, _)| d == key).map(|(_, s)| s.clone());
                        for (n, ty) in &x.fields {
                            let mut s = schema_in(ty, f, full, inside);
                            if let Some(d) = said(&format!("{}.{n}", x.name)) {
                                describe(&mut s, &d);
                            }
                            props.insert(n.clone(), s);
                            if !matches!(ty, Type::Optional(_)) {
                                required.push(n.clone());
                            }
                        }
                        let mut shape = json!({"type": "object", "properties": props, "required": required});
                        if let Some(d) = said(&x.name) {
                            shape["description"] = json!(d);
                        }
                        shape
                    })
                    .collect();
                    json!({"anyOf": shapes})
                }
                Some(decl) => {
                    let props: Map<String, Value> = decl
                        .fields
                        .iter()
                        .map(|(n, ty)| {
                            let mut s = schema_in(ty, f, full, inside);
                            let said = decl.docs.iter().find(|(d, _)| d == n);
                            if let Some((_, d)) = said {
                                describe(&mut s, d);
                            }
                            let usual = decl.held.usually(n).filter(|v| !v.is_null());
                            if let (Some(v), Some(o)) = (usual, s.as_object_mut()) {
                                o.insert("default".into(), v.clone());
                            }
                            (n.clone(), s)
                        })
                        .collect();
                    let required: Vec<&String> = decl
                        .fields
                        .iter()
                        .filter(|(n, ty)| !decl.may_leave(n, ty))
                        .map(|(n, _)| n)
                        .collect();
                    let mut shape =
                        json!({"type": "object", "properties": props, "required": required});
                    // What it must hold to, in the words a value that does
                    // not is refused with.
                    if decl.guards.iter().any(|g| g.no_other()) {
                        shape["additionalProperties"] = json!(false);
                    }
                    let mut asked = decl.guards.iter().filter(|g| !g.no_other()).peekable();
                    if asked.peek().is_some() {
                        let says: Vec<String> = asked.map(|g| format!("\"{}\"", g.says)).collect();
                        shape["description"] = json!(format!(
                            "A value that breaks a rule of {name} is refused, with these words: {}.",
                            says.join("; ")
                        ));
                    }
                    shape
                }
                None => json!({"type": "object"}),
            }
        }
    }
}

/// A type as it is told of a value that is none: `a Text`, `an Item`.
pub fn a_type(t: &Type) -> String {
    with_a(&type_name(t))
}

/// A name with `a` or `an` before it.
pub fn with_a(name: &str) -> String {
    // As it is said: `a Url`, `a User`, `a European`, `an Urgent`.
    let you = ["Url", "Us", "Uni", "Ut", "Eu"];
    let vowel =
        name.starts_with(['A', 'E', 'I', 'O', 'U']) && !you.iter().any(|y| name.starts_with(y));
    format!("{} {name}", if vowel { "an" } else { "a" })
}

pub fn type_name(t: &Type) -> String {
    match t {
        Type::Text => "Text".into(),
        Type::Int => "Int".into(),
        Type::Bool => "Bool".into(),
        Type::Url => "Url".into(),
        Type::Number => "Number".into(),
        Type::Money => "Money".into(),
        Type::Duration => "Duration".into(),
        Type::Secret => "Secret".into(),
        Type::Json => "Json".into(),
        Type::Audio => "Audio".into(),
        Type::Image => "Image".into(),
        Type::Video => "Video".into(),
        Type::Document => "Document".into(),
        Type::Model3D => "Model3D".into(),
        Type::File => "File".into(),
        Type::Approval => "Approval".into(),
        Type::Agent => "Agent".into(),
        Type::List(i) => format!("List<{}>", type_name(i)),
        Type::Map(i) => format!("Map<Text, {}>", type_name(i)),
        Type::Optional(i) if t.is_nothing() => {
            let _ = i;
            "none".into()
        }
        Type::Optional(i) => format!("{}?", type_name(i)),
        Type::Named(n) if n.is_empty() => "_".into(),
        Type::Named(n) => n.clone(),
        Type::Param(n) => n.clone(),
        Type::Tuple(parts) => format!(
            "({})",
            parts.iter().map(type_name).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// What came where something else was expected.
fn got_as(v: &Value) -> String {
    match v {
        Value::String(s) if s.is_empty() => "an empty text".into(),
        v => short(v, 40),
    }
}

pub fn short(v: &Value, max: usize) -> String {
    let s = text(v);
    if s.chars().count() <= max {
        s
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// A name or a path of fields, written as in the source: what a refusal can
/// name when it says what a value was. Anything else has no short name.
pub(crate) fn named(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(n) => Some(n.clone()),
        Expr::Field(o, f) => Some(format!("{}.{f}", named(o)?)),
        _ => None,
    }
}

/// `result.name ?? "nobody"`, with its brackets: a value and what stands in
/// for it.
fn named_or(e: &Expr) -> Option<String> {
    let Expr::Binary(l, "??", r) = e else {
        return None;
    };
    let other = match &**r {
        Expr::Lit(v) => v.to_string(),
        Expr::Str(parts) => match parts.as_slice() {
            [] => "\"\"".into(),
            [Part::Lit(t)] => format!("{t:?}"),
            _ => return None,
        },
        r => named(r)?,
    };
    Some(format!("({} ?? {other})", named(l)?))
}

/// `result.at(1)`, `words.count("a")`: what is asked of a value by its name,
/// with what is asked written out.
fn asked_of(e: &Expr) -> Option<String> {
    let Expr::Call(of, method, args) = e else {
        return None;
    };
    let said: Option<Vec<String>> = args
        .iter()
        .map(|a| match a {
            Arg::Expr(Expr::Lit(v)) => Some(v.to_string()),
            Arg::Expr(Expr::Str(parts)) => match parts.as_slice() {
                [] => Some("\"\"".into()),
                [Part::Lit(t)] => Some(format!("{t:?}")),
                _ => None,
            },
            Arg::Expr(x) => named(x),
            _ => None,
        })
        .collect();
    Some(format!("{}.{method}({})", named(of)?, said?.join(", ")))
}

/// The sides of the comparisons in a condition that did not hold: the ones
/// that are measured, not written. `words <= 4` alone does not tell a model
/// that cannot count that it wrote five.
pub fn measurable(e: &Expr, out: &mut Vec<(String, Expr)>) {
    // `text.contains(tag)`: what it was looked for is worth saying.
    if let Expr::Call(_, _, args) = e {
        for arg in args {
            if let Arg::Expr(x) = arg {
                if let Some(name) = named(x) {
                    if !out.iter().any(|(n, _)| *n == name) {
                        out.push((name, x.clone()));
                    }
                }
            }
        }
    }
    if let Expr::Binary(l, op, r) = e {
        match *op {
            "&&" | "||" => {
                measurable(l, out);
                measurable(r, out);
            }
            "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                for side in [l, r] {
                    let name = named(side).or_else(|| named_or(side));
                    if let Some(name) = name.or_else(|| asked_of(side)) {
                        if name != "none" && !out.iter().any(|(n, _)| *n == name) {
                            out.push((name, (**side).clone()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether a condition matches text against text, where a capital letter or
/// a full stop is enough to fail.
pub fn matches_text(e: &Expr) -> bool {
    match e {
        Expr::Call(_, m, _) => matches!(m.as_str(), "contains" | "starts_with" | "ends_with"),
        Expr::Binary(l, op, r) if matches!(*op, "&&" | "||") => matches_text(l) || matches_text(r),
        Expr::Not(o) => matches_text(o),
        _ => false,
    }
}

/// The functions the language has of its own: `range(1, 5)`, `min(a, b)`,
/// `max(a, b)`. A `rule` cannot take one of these names.
pub const BUILT_IN: [&str; 3] = ["range", "min", "max"];

/// A function of the language (`abs`, `scaled`, `add_days`...): see `math`.
/// `previous(note)`: what `note` was at the end of the round before (in a
/// `repeat`) or of the item before (in a `for`); none the first time.
pub const PREVIOUS: &str = "previous";

/// `work(triage)`: what the agent of a task did; see `work.rs`. A program
/// that has a function of that name has its own (the parser tells).
pub const WORK: &str = "work of";

/// The name the engine keeps `work(task)` under, once the step it is in has
/// ended.
pub fn work_key(task: &str) -> String {
    format!("\u{0}work:{task}")
}

/// The steps an expression reads the record of, `work(first).who`: tasks,
/// questions and calls, and a `run` that may be skipped.
pub fn work_read(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Rule(name, args) if name == WORK => {
            out.extend(args.iter().filter_map(|a| match a {
                Expr::Var(of) => Some(of.clone()),
                _ => None,
            }));
        }
        Expr::Var(n) => {
            let of_run = n.strip_prefix('_').and_then(|n| n.strip_suffix("_lost"));
            out.extend(of_run.map(String::from));
        }
        _ => e.inner().iter().for_each(|(x, _)| work_read(x, out)),
    }
}

/// The name the engine keeps the value of `previous(name)` under, where
/// the round or item that reads it stands.
pub fn previous_key(name: &str) -> String {
    format!("\u{0}previous:{name}")
}

pub fn is_built_in(name: &str) -> bool {
    crate::math::function(name).is_some()
}

/// The rules a condition asks, through its `&&`, `||` and `!`: what must be
/// spelled out to whoever is held to it, a name alone saying nothing.
pub fn rules_asked(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Rule(name, _) => {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        Expr::Binary(l, op, r) if matches!(*op, "&&" | "||") => {
            rules_asked(l, out);
            rules_asked(r, out);
        }
        Expr::Not(o) => rules_asked(o, out),
        Expr::Call(o, _, args) => {
            rules_asked(o, out);
            for a in args {
                let (Arg::Lambda(_, x) | Arg::Expr(x)) = a;
                rules_asked(x, out);
            }
        }
        _ => {}
    }
}

/// The texts with a value written into them (`"{what.errors} errors"`) that a
/// condition holds, each as it is written. Shown as written, such a text
/// tells an agent nothing, or worse: found with a real model, which copied
/// the braces into its answer.
pub fn templates(e: &Expr, out: &mut Vec<(String, Expr)>) {
    match e {
        Expr::Str(parts) if parts.iter().any(|p| matches!(p, Part::Expr(_))) => {
            let mut text = String::new();
            for p in parts {
                match p {
                    Part::Lit(t) => text.push_str(t),
                    Part::Expr(x) => match named(x) {
                        Some(n) => text.push_str(&format!("{{{n}}}")),
                        // Not a plain name: no short way to show it.
                        None => return,
                    },
                }
            }
            if !out.iter().any(|(t, _)| *t == text) {
                out.push((text, e.clone()));
            }
        }
        Expr::Binary(l, _, r) => {
            templates(l, out);
            templates(r, out);
        }
        Expr::Not(o) | Expr::Neg(o) | Expr::Field(o, _) => templates(o, out),
        Expr::Call(o, _, args) => {
            templates(o, out);
            for a in args {
                let (Arg::Lambda(_, x) | Arg::Expr(x)) = a;
                templates(x, out);
            }
        }
        Expr::Rule(_, args) | Expr::List(args) => args.iter().for_each(|a| templates(a, out)),
        Expr::Check(_, args) => args.iter().for_each(|(_, a)| templates(a, out)),
        _ => {}
    }
}

/// On one line: whatever breaks a line in a text (`\n`, `\r`, and the two
/// separators JSON leaves as they are) is a space.
pub fn one_line(text: &str) -> String {
    text.replace(['\n', '\r', '\u{2028}', '\u{2029}', '\u{85}'], " ")
}

/// What begins each line of a quoted text: none stands at the start of a line
/// among what is said around it.
const QUOTED: &str = "\n    | ";

/// A text of several lines, quoted within a reason: the lines of what a tool
/// said. The middle of a long one is left out, its end being what says most
/// (`3 failed`).
pub fn quoted(text: &str) -> String {
    const FIRST: usize = 3_000;
    const LAST: usize = 9_000;
    let text = text.trim_end();
    let size = text.chars().count();
    let text = match size > FIRST + LAST + 100 {
        true => {
            let first: String = text.chars().take(FIRST).collect();
            let last: String = text.chars().skip(size - LAST).collect();
            let out = size - FIRST - LAST;
            format!("{first}\n[... {out} characters left out ...]\n{last}")
        }
        false => text.to_string(),
    };
    match text.contains('\n') {
        true => text.lines().map(|l| format!("{QUOTED}{l}")).collect(),
        false => text,
    }
}

/// A reason on one line, but for what it quotes (`quoted`).
pub fn reason_lines(why: &str) -> String {
    let parts: Vec<String> = why.split(QUOTED).map(one_line).collect();
    parts.join(QUOTED)
}

/// What blank lines set apart in a text, each without the space around it.
pub fn paragraphs(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut held: Vec<&str> = vec![];
    for line in s.lines().chain([""]) {
        if line.trim().is_empty() {
            if !held.is_empty() {
                out.push(held.join("\n").trim().to_string());
                held.clear();
            }
        } else {
            held.push(line);
        }
    }
    out
}

/// A text's sentences, each with the mark it ends with, and a line's end
/// ends one: `Dr. Smith`, `3.5` and `e.g. this` are not cut. Of a text that
/// goes on (`whole` false), those that have surely ended.
pub fn sentences(text: &str, whole: bool) -> Vec<String> {
    // Before a name, and before a number.
    const SHORT: [&str; 20] = [
        "mr", "mrs", "ms", "dr", "prof", "st", "mme", "mlle", "vs", "e.g", "i.e", "z.b", "d.h",
        "approx", "ca", "cf", "hr", "fr", "mt", "gen",
    ];
    const NUMBERED: [&str; 9] = ["no", "nr", "fig", "art", "vol", "p", "pp", "ch", "sec"];
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut from, mut i): (Vec<String>, usize, usize) = (vec![], 0, 0);
    let mut end = |from: &mut usize, to: usize| {
        let s: String = chars[*from..to].iter().collect();
        if !s.trim().is_empty() {
            out.push(s.trim().to_string());
        }
        *from = to;
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            end(&mut from, i + 1);
            i += 1;
            continue;
        }
        let wide = matches!(c, '。' | '！' | '？');
        if !wide && !matches!(c, '.' | '!' | '?' | '…') {
            i += 1;
            continue;
        }
        let closes = |c: &char| ".!?…。！？\"'”’»)]」".contains(*c);
        let after = i + chars[i..].iter().take_while(|c| closes(c)).count();
        // What is not there yet may still say that it goes on.
        let Some(next) = chars.get(after) else { break };
        if wide {
            end(&mut from, after);
            i = after;
            continue;
        }
        if !next.is_whitespace() {
            i = after;
            continue;
        }
        let gap = chars[after..].iter().take_while(|c| c.is_whitespace());
        let line_ends = gap.clone().any(|c| *c == '\n');
        let Some(next) = chars.get(after + gap.count()) else {
            match line_ends {
                true => {
                    i = after;
                    continue;
                }
                false => break,
            }
        };
        let start = chars[from..i].iter().rposition(|c| c.is_whitespace());
        let word: String = chars[start.map_or(from, |s| from + s + 1)..i]
            .iter()
            .collect();
        let word = word.trim_start_matches(['(', '"', '“', '[']).to_lowercase();
        let alone = after == i + 1 && c == '.';
        let goes_on = alone
            && (SHORT.contains(&word.as_str())
                || (NUMBERED.contains(&word.as_str()) && next.is_ascii_digit())
                // An initial, and the number of an item at its line's start.
                || (word.chars().count() == 1 && word != "i" && word.chars().all(char::is_alphabetic))
                || (start.is_none_or(|s| chars[from..from + s].iter().all(|c| c.is_whitespace()))
                    && !word.is_empty()
                    && word.chars().all(|c| c.is_ascii_digit())));
        if !line_ends && (goes_on || next.is_lowercase()) {
            i = after;
            continue;
        }
        end(&mut from, after);
        i = after;
    }
    if whole {
        end(&mut from, chars.len());
    }
    out
}

/// A line that is a heading, as Markdown writes one: its rank and its
/// title (`## Risks` is 2 and "Risks").
pub fn heading(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start();
    let rank = t.chars().take_while(|c| *c == '#').count();
    let rest = &t[rank..];
    if !(1..=6).contains(&rank) || !rest.starts_with([' ', '\t']) {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    (!title.is_empty()).then_some((rank, title))
}

/// What stands under the heading of this title, whatever its rank and its
/// capitals, up to the next heading of that rank or above.
pub fn section(s: &str, title: &str) -> String {
    let wanted = title.trim().trim_start_matches('#').trim().to_lowercase();
    let mut under: Option<usize> = None;
    let mut held: Vec<&str> = vec![];
    for line in s.lines() {
        match (heading(line), under) {
            (Some((rank, _)), Some(of)) if rank <= of => break,
            (Some((rank, t)), None) => {
                if t.to_lowercase() == wanted {
                    under = Some(rank);
                }
            }
            (_, Some(_)) => held.push(line),
            _ => {}
        }
    }
    held.join("\n").trim().to_string()
}

/// A text in pieces of at most `most` words. Paragraphs are kept whole and
/// put together while they fit; one that is too long alone is cut between
/// its lines, and a line that is too long alone between its words.
pub fn pieces(s: &str, most: usize) -> Vec<String> {
    let count = |t: &str| t.split_whitespace().count();
    // The smallest parts that each fit, with what joins one to the next.
    let mut parts: Vec<(String, &str)> = vec![];
    for para in paragraphs(s) {
        if count(&para) <= most {
            parts.push((para, "\n\n"));
            continue;
        }
        let lines: Vec<&str> = para.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let last = i + 1 == lines.len();
            if count(line) <= most {
                parts.push((line.to_string(), if last { "\n\n" } else { "\n" }));
                continue;
            }
            let words: Vec<&str> = line.split_whitespace().collect();
            let chunks: Vec<&[&str]> = words.chunks(most).collect();
            for (k, chunk) in chunks.iter().enumerate() {
                let end = k + 1 == chunks.len();
                parts.push((
                    chunk.join(" "),
                    if end && last {
                        "\n\n"
                    } else if end {
                        "\n"
                    } else {
                        " "
                    },
                ));
            }
        }
    }
    let mut out: Vec<String> = vec![];
    let (mut held, mut size, mut glue) = (String::new(), 0usize, "");
    for (part, after) in parts {
        let n = count(&part);
        if size > 0 && size + n > most {
            out.push(std::mem::take(&mut held));
            size = 0;
        }
        if size > 0 {
            held.push_str(glue);
        }
        held.push_str(&part);
        size += n;
        glue = after;
    }
    if !held.is_empty() {
        out.push(held);
    }
    out
}

/// The pieces of a text, each begun with the last so many words of the one
/// before, so that what is said across a cut stands whole in one of them.
fn said_again(cut: Vec<String>, words: usize) -> Vec<String> {
    if words == 0 {
        return cut;
    }
    // Where the last so many words of a piece begin.
    let tail = |s: &str| {
        let mut starts: Vec<usize> = vec![];
        let mut within = false;
        for (i, c) in s.char_indices() {
            if !c.is_whitespace() && !within {
                starts.push(i);
            }
            within = !c.is_whitespace();
        }
        starts
            .get(starts.len().saturating_sub(words))
            .copied()
            .unwrap_or(0)
    };
    let mut out: Vec<String> = cut.first().cloned().into_iter().collect();
    for two in cut.windows(2) {
        out.push(format!("{} {}", &two[0][tail(&two[0])..], two[1]));
    }
    out
}

/// The numbers a text holds, as written, each with its thousands commas
/// taken out: "EUR 21,280.00 on 2027-02-09" holds "21280.00", "2027",
/// "02" and "09". A sign, a currency or a unit glued to a number is not
/// part of it, so "€11.80" holds "11.80".
pub fn numbers_in(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut n = String::new();
        while i < c.len() {
            if c[i].is_ascii_digit() {
                n.push(c[i]);
                i += 1;
            } else if (c[i] == ',' || c[i] == '.') && i + 1 < c.len() && c[i + 1].is_ascii_digit() {
                if c[i] == '.' {
                    n.push('.');
                }
                i += 1;
            } else {
                break;
            }
        }
        out.push(as_value(&n));
    }
    out
}

/// A number as its value, so that one number written two ways reads the
/// same: no zero ahead of the whole part, none after the decimal part
/// (`024` is `24`, `24200.00` and `24200.0` are `24200`, `10.640` is `10.64`).
fn as_value(n: &str) -> String {
    let (whole, part) = match n.split_once('.') {
        Some((w, p)) => (w, p.trim_end_matches('0')),
        None => (n, ""),
    };
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    if part.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{part}")
    }
}
