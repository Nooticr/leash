//! Expressions are pure: comparisons, a few list and text properties, and
//! `check tool(...)`, the one form that reaches the host. Anything heavier
//! belongs in a tool, which keeps every `ensure` cheap to evaluate and replay.

use crate::ast::*;
use crate::host::Host;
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
        other => other.to_string(),
    }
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
            if name != "exists" && crate::members::call(name, &Value::Null, &[]).is_none() {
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
            } else if out.iter().all(|x| x.is_string()) {
                out.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
            }
            Value::Array(out)
        }
        // The sum of an empty list is 0; one too large to hold stops the
        // run, as `+` does.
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
fn lambda_member(method: &str, keyed: Vec<(Val, Val)>) -> Result<Val, String> {
    use std::cmp::Ordering;
    match method {
        "find" | "position" => Ok(Val::Null),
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
                    (Val::Num(_), Val::Num(_)) => {
                        Ok(a.as_i64().unwrap_or(0).cmp(&b.as_i64().unwrap_or(0)))
                    }
                    (Val::Text(x), Val::Text(y)) => Ok(x.cmp(y)),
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

fn number(v: &Val) -> Result<f64, String> {
    v.as_f64().ok_or_else(|| format!("{v} is not a number"))
}

/// `30s`, `10m`, `48h`, `2d` in milliseconds.
pub fn duration_ms(d: &str) -> Option<i64> {
    let digits = d.trim_end_matches(|c: char| c.is_alphabetic());
    let n: i64 = digits.parse().ok()?;
    let unit = match &d[digits.len()..] {
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    n.checked_mul(unit)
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
        Expr::Rule(name, _) if name == PREVIOUS => {}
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
            let args = serde_json::json!({ key: given[0].clone() });
            crate::files::call(tool, &args, file.root.as_deref(), false)
                .unwrap_or_else(|| Err(format!("no file tool `{tool}`")))
                .map_err(|e| format!("`{name}`: {e}"))?
        }
        None if matches!(name, "from_csv" | "from_json") => from_text(name, &given, file)?,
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
            let chosen = matches!(ty, Type::Named(n)
                if file.type_decl(n).is_some_and(|d| !d.choices.is_empty()));
            if let (true, Some(v)) = (chosen, m.get(field)) {
                crate::shared::conform(v, ty, file)
                    .map_err(|why| format!("{name}.{field}: {why}"))?;
            }
        }
    }
    // A spread may carry fields the type does not have: keep the type's.
    Ok(match file.type_decl(name) {
        Some(decl) => Val::object(
            decl.fields
                .iter()
                .filter_map(|(f, _)| m.get(f).map(|v| (f.clone(), v.clone())))
                .collect(),
        ),
        None => Val::object(m),
    })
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
    Ok(match op {
        // Two values that do not exist are not "equal": a misspelt
        // field on both sides must not make a check pass.
        "==" | "!=" if a.is_null() || b.is_null() => {
            return Err(
                "one side of the comparison has no value (a field that does not exist?)".into(),
            )
        }
        "==" => Val::Bool(crate::shared::same(&a, &b, around.env.file)),
        "!=" => Val::Bool(!crate::shared::same(&a, &b, around.env.file)),
        "+" => match (&a, &b) {
            (Val::Num(_), Val::Num(_)) => counted(op, &a, &b)?,
            // Two lists put end to end.
            (Val::List(x), Val::List(y)) => Val::List(x.and(y)),
            (Val::Text(_), _) | (_, Val::Text(_)) => {
                let (x, y) = (a.text()?, b.text()?);
                Val::from([x, y].concat())
            }
            _ => counted(op, &a, &b)?,
        },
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
            let (x, y) = (
                number(&a).map_err(|m| format!("cannot compare: {m}"))?,
                number(&b).map_err(|m| format!("cannot compare: {m}"))?,
            );
            Val::Bool(match op {
                ">=" => x >= y,
                "<=" => x <= y,
                ">" => x > y,
                _ => x < y,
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
    let (x, y) = (number(a)?, number(b)?);
    Ok(Val::from(match op {
        "+" => x + y,
        "-" => x - y,
        _ => x * y,
    }))
}

/// `-x`.
pub(crate) fn negated(v: Val) -> Result<Val, String> {
    Ok(match v.as_i64() {
        Some(i) => Val::from(-i),
        None => Val::from(-number(&v)?),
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
/// sequences of smaller values (a method called on a value, a `check`, an
/// agent, a rule). Whatever they hold is worked out by `eval` again.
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
            let args = Value::Object(obj);
            // The engine's own call is held to the tool's contract like an
            // agent's: what it takes, and what it answers.
            let contract = file.contract(&full);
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
                        "`check {tool}`: what it answered is not a {}: {why}",
                        type_name(ty)
                    )
                })?,
                None => answer,
            })
        }
        Expr::Call(o, method, args) => {
            let recv = work_out(o, around, locals, host)?;
            // `m.keys`, once the types said `m` is a map.
            if let Some(bare) = method.strip_prefix(crate::maps::MARK) {
                return match &recv {
                    Val::Object(m) => of_map(bare, m, &[])
                        .unwrap_or_else(|| Err(format!("a map has no `.{bare}`"))),
                    Val::Null => Err(format!("`.{bare}` is asked of none")),
                    other => Err(format!(
                        "`.{bare}` is asked of a map, and this is {}",
                        brief(other)
                    )),
                };
            }
            match (method.as_str(), args.as_slice()) {
                // A map with a value turned into another, or with only the
                // keys a condition keeps (given each key with its value).
                ("map_values" | "filter", [Arg::Lambda(p, body)])
                    if matches!(recv, Val::Object(_)) =>
                {
                    let Val::Object(m) = &recv else {
                        unreachable!("an object")
                    };
                    let mut out = Fields::new();
                    for (k, v) in m.fields() {
                        let given = if method == "filter" {
                            Val::from(vec![Val::from(k.as_str()), v.clone()])
                        } else {
                            v.clone()
                        };
                        locals.push((p.clone(), given));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        if method == "filter" {
                            if boolean(r?, "the condition")? {
                                out.insert(k.clone(), v.clone());
                            }
                        } else {
                            out.insert(k.clone(), r?);
                        }
                    }
                    Val::object(out)
                }
                // A list made a map: of its pairs, or each item under the
                // key it gives.
                ("to_map", []) => match recv.out()? {
                    Value::Array(items) => Val::from(crate::maps::from_pairs(&items)?),
                    other => {
                        return Err(format!(
                            "`.to_map` is asked of a list, and this is {}",
                            short(&other, 40)
                        ))
                    }
                },
                ("to_map", [Arg::Lambda(p, body)]) => {
                    let Val::List(items) = &recv else {
                        return Err("`.to_map` needs a list".into());
                    };
                    let mut out = Fields::new();
                    for it in items.iter() {
                        locals.push((p.clone(), it.clone()));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        match r? {
                            Val::Text(k) => {
                                out.insert(k.to_string(), it.clone());
                            }
                            other => {
                                return Err(format!(
                                    "`.to_map` takes a text for each item's key, and was given {}",
                                    brief(&other)
                                ))
                            }
                        }
                    }
                    Val::object(out)
                }
                ("all" | "any", [Arg::Lambda(p, body)]) => {
                    let Val::List(items) = &recv else {
                        return Err(format!("`.{method}` needs a list"));
                    };
                    let all = method == "all";
                    let mut result = all;
                    for it in items.iter() {
                        locals.push((p.clone(), it.clone()));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        if boolean(r?, "the condition")? != all {
                            result = !all;
                            break;
                        }
                    }
                    Val::Bool(result)
                }
                ("contains" | "starts_with" | "ends_with", [Arg::Expr(x)]) => {
                    let needle = work_out(x, around, locals, host)?;
                    Val::Bool(match (&recv, method.as_str()) {
                        (Val::List(a), "contains") => {
                            a.iter().any(|x| crate::shared::same(x, &needle, file))
                        }
                        (Val::Text(s), "contains") => s.contains(&*needle.text()?),
                        (Val::Text(s), "starts_with") => s.starts_with(&*needle.text()?),
                        (Val::Text(s), "ends_with") => s.ends_with(&*needle.text()?),
                        _ => false,
                    })
                }
                // A list made from another: each item turned into something,
                // or only the items a condition keeps.
                ("map" | "filter", [Arg::Lambda(p, body)]) => {
                    let Val::List(items) = &recv else {
                        return Err(format!("`.{method}` needs a list"));
                    };
                    let mut out = vec![];
                    for it in items.iter() {
                        locals.push((p.clone(), it.clone()));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        if method == "map" {
                            out.push(r?);
                        } else if boolean(r?, "the condition")? {
                            out.push(it.clone());
                        }
                    }
                    Val::from(out)
                }
                // As Rust's iterators have them: the first item a condition
                // keeps, or where it stands; a sum, the largest, the
                // smallest or an order by what each item gives.
                (
                    "find" | "position" | "sum_by" | "max_by" | "min_by" | "sort_by",
                    [Arg::Lambda(p, body)],
                ) => {
                    let Val::List(items) = &recv else {
                        return Err(format!("`.{method}` needs a list"));
                    };
                    let mut keyed = vec![];
                    for it in items.iter() {
                        locals.push((p.clone(), it.clone()));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        let k = r?;
                        if matches!(method.as_str(), "find" | "position") {
                            if boolean(k, "the condition")? {
                                return Ok(if method == "find" {
                                    it.clone()
                                } else {
                                    Val::from(keyed.len() as i64 + 1)
                                });
                            }
                            keyed.push((Val::Null, it.clone()));
                            continue;
                        }
                        keyed.push((k, it.clone()));
                    }
                    lambda_member(method, keyed)?
                }
                (
                    "flat_map" | "filter_map" | "group_by" | "take_while" | "skip_while"
                    | "unique_by" | "partition",
                    [Arg::Lambda(p, body)],
                ) => {
                    let Val::List(items) = &recv else {
                        return Err(format!("`.{method}` needs a list"));
                    };
                    let mut out: Vec<Val> = vec![];
                    let mut rest: Vec<Val> = vec![];
                    let mut groups: Vec<(Val, Vec<Val>)> = vec![];
                    let mut seen: Vec<Val> = vec![];
                    let mut skipping = true;
                    for it in items.iter() {
                        if method == "skip_while" && !skipping {
                            out.push(it.clone());
                            continue;
                        }
                        locals.push((p.clone(), it.clone()));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        let r = r?;
                        match method.as_str() {
                            "flat_map" => match r {
                                Val::List(more) => out.extend(more.iter().cloned()),
                                other => {
                                    return Err(format!(
                                        "`.flat_map` makes lists, and was given {other}"
                                    ))
                                }
                            },
                            "filter_map" => {
                                if !r.is_null() {
                                    out.push(r);
                                }
                            }
                            "group_by" => {
                                match groups
                                    .iter_mut()
                                    .find(|(k, _)| crate::shared::same(k, &r, file))
                                {
                                    Some((_, g)) => g.push(it.clone()),
                                    None => groups.push((r, vec![it.clone()])),
                                }
                            }
                            "take_while" => {
                                if !boolean(r, "the condition")? {
                                    break;
                                }
                                out.push(it.clone());
                            }
                            "skip_while" => {
                                if !boolean(r, "the condition")? {
                                    skipping = false;
                                    out.push(it.clone());
                                }
                            }
                            "unique_by" => {
                                if !seen.iter().any(|k| crate::shared::same(k, &r, file)) {
                                    seen.push(r);
                                    out.push(it.clone());
                                }
                            }
                            _ => {
                                if boolean(r, "the condition")? {
                                    out.push(it.clone());
                                } else {
                                    rest.push(it.clone());
                                }
                            }
                        }
                    }
                    match method.as_str() {
                        "group_by" => Val::List(
                            groups
                                .into_iter()
                                .map(|(k, g)| Val::from(vec![k, Val::from(g)]))
                                .collect(),
                        ),
                        "partition" => Val::from(vec![Val::from(out), Val::from(rest)]),
                        _ => Val::from(out),
                    }
                }
                // Two lists side by side, as far as the shorter goes.
                ("zip", [Arg::Expr(x)]) => {
                    let other = work_out(x, around, locals, host)?;
                    match (&recv, &other) {
                        (Val::List(a), Val::List(b)) => Val::List(
                            a.iter()
                                .zip(b.iter())
                                .map(|(x, y)| Val::from(vec![x.clone(), y.clone()]))
                                .collect(),
                        ),
                        _ => return Err("`.zip` puts two lists side by side".into()),
                    }
                }
                ("count", [Arg::Lambda(p, body)]) => {
                    let Val::List(items) = &recv else {
                        return Err("`.count` needs a list".into());
                    };
                    let mut n = 0i64;
                    for it in items.iter() {
                        locals.push((p.clone(), it.clone()));
                        let r = work_out(body, around, locals, host);
                        locals.pop();
                        if boolean(r?, "the condition")? {
                            n += 1;
                        }
                    }
                    Val::from(n)
                }
                // The value, or this one when it is not there, as `.exists`
                // says: none, the empty text, the empty list.
                ("or", [Arg::Expr(x)]) => {
                    let missing = match &recv {
                        Val::Null => true,
                        Val::Text(s) => s.is_empty(),
                        Val::List(a) => a.is_empty(),
                        _ => false,
                    };
                    if missing {
                        work_out(x, around, locals, host)?
                    } else {
                        recv
                    }
                }
                ("split", [Arg::Expr(x)]) => {
                    let sep = work_out(x, around, locals, host)?;
                    let sep = sep.text()?;
                    match &recv {
                        Val::Text(s) if sep.is_empty() => {
                            Val::List(s.chars().map(|c| Val::from(c.to_string())).collect())
                        }
                        Val::Text(s) => Val::List(s.split(&*sep).map(Val::from).collect()),
                        _ => return Err("`.split` needs a text".into()),
                    }
                }
                ("replace", [Arg::Expr(x), Arg::Expr(y)]) => {
                    let from = work_out(x, around, locals, host)?;
                    let from = from.text()?;
                    let to = work_out(y, around, locals, host)?;
                    let to = to.text()?;
                    match &recv {
                        Val::Text(s) if !from.is_empty() => Val::from(s.replace(&*from, &to)),
                        Val::Text(_) => recv,
                        _ => return Err("`.replace` needs a text".into()),
                    }
                }
                // A long text in pieces of at most so many words, cut
                // between paragraphs where it can be.
                ("pieces", [Arg::Expr(x)]) => {
                    let n = work_out(x, around, locals, host)?.as_i64().unwrap_or(0);
                    if n < 1 {
                        return Err(
                            "`.pieces` takes how many words a piece may hold: at least 1".into(),
                        );
                    }
                    match &recv {
                        Val::Text(s) => {
                            Val::List(pieces(s, n as usize).into_iter().map(Val::from).collect())
                        }
                        _ => return Err("`.pieces` needs a text".into()),
                    }
                }
                // What stands under a heading, up to the next one of its
                // rank or above: "" when the text has no such heading.
                ("section", [Arg::Expr(x)]) => {
                    let title = work_out(x, around, locals, host)?;
                    match (&recv, title.as_str()) {
                        (Val::Text(s), Some(title)) => Val::from(section(s, title)),
                        _ => {
                            return Err("`.section` needs a text, and the title of a heading".into())
                        }
                    }
                }
                // A text cut to its first words, as they were written.
                ("first_words", [Arg::Expr(x)]) => {
                    let n = work_out(x, around, locals, host)?
                        .as_i64()
                        .unwrap_or(0)
                        .max(0) as usize;
                    match &recv {
                        Val::Text(s) => {
                            Val::from(s.split_whitespace().take(n).collect::<Vec<_>>().join(" "))
                        }
                        _ => return Err("`.first_words` needs a text".into()),
                    }
                }
                ("take" | "skip", [Arg::Expr(x)]) => {
                    let n = work_out(x, around, locals, host)?
                        .as_i64()
                        .unwrap_or(0)
                        .max(0) as usize;
                    match &recv {
                        Val::List(items) if method == "take" => Val::List(items.part(0, n)),
                        Val::List(items) => Val::List(items.part(n, usize::MAX)),
                        _ => return Err(format!("`.{method}` needs a list")),
                    }
                }
                ("join", [Arg::Expr(x)]) => {
                    let sep = work_out(x, around, locals, host)?;
                    let sep = sep.text()?;
                    match &recv {
                        Val::List(items) => {
                            let texts: Vec<_> =
                                items.iter().map(Val::text).collect::<Result<_, _>>()?;
                            Val::from(texts.join(&*sep))
                        }
                        _ => return Err("`.join` needs a list".into()),
                    }
                }
                // The n-th of a list, the first being 1.
                ("at", [Arg::Expr(x)]) => {
                    let n = work_out(x, around, locals, host)?;
                    match (&recv, n.as_i64()) {
                        (Val::List(items), i) => {
                            let place = i.and_then(|i| usize::try_from(i).ok()?.checked_sub(1));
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
                        _ => return Err("`.at` needs a list".into()),
                    }
                }
                _ => {
                    let mut given = vec![];
                    for a in args {
                        match a {
                            Arg::Expr(x) => given.push(work_out(x, around, locals, host)?),
                            Arg::Lambda(..) => {
                                return Err(format!("`.{method}` takes no `x => ...`"))
                            }
                        }
                    }
                    // `m.get("a")`: a record has no method of the language
                    // that is given a value, so an object asked one is a map.
                    if let (Val::Object(m), false) = (&recv, given.is_empty()) {
                        if let Some(r) = of_map(method, m, &given) {
                            return r;
                        }
                    }
                    // A list that is asked how it ends, or cut, is not gone
                    // through.
                    if let Val::List(items) = &recv {
                        match (method.as_str(), given.as_slice()) {
                            ("is_empty", []) => return Ok(Val::Bool(items.is_empty())),
                            ("slice", [from, n]) => {
                                if let (Some(from @ 1..), Some(n)) = (from.as_i64(), n.as_i64()) {
                                    let most = n.max(0) as usize;
                                    return Ok(Val::List(items.part(from as usize - 1, most)));
                                }
                            }
                            _ => {}
                        }
                        if given.is_empty() && crate::members::FIELDS.contains(&method.as_str()) {
                            return field(&recv, method);
                        }
                    }
                    let given: Vec<Value> = given
                        .into_iter()
                        .map(Val::into_value)
                        .collect::<Result<_, _>>()?;
                    match crate::members::call(method, &recv.out()?, &given) {
                        Some(r) => Val::from(r?),
                        // `x.len()` is `x.len`.
                        None if given.is_empty()
                            && crate::members::FIELDS.contains(&method.as_str()) =>
                        {
                            field(&recv, method)?
                        }
                        None => return Err(format!("unknown method `.{method}`")),
                    }
                }
            }
        }
        // What the stack plays itself.
        other => return work_out(other, around, locals, host),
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
fn brief(v: &Val) -> String {
    v.out().map_or_else(|why| why, |v| short(&v, 40))
}

/// Does a value have the declared type? This is what makes an output "typed":
/// the runtime checks it before any `ensure` reads it.
/// One CSV cell as a value of a field's type; None when the type is not
/// one a cell can give. (Asked by the types pass with an empty cell, to know
/// whether the type is one of them.)
pub fn from_cell(_: &Type, cell: &str, ty: &Type, f: &File) -> Option<Result<Value, String>> {
    let c = cell.trim();
    Some(match ty {
        Type::Optional(inner) if c.is_empty() => {
            from_cell(&Type::Text, "", inner, f)?.ok()?;
            Ok(Value::Null)
        }
        Type::Optional(inner) => return from_cell(&Type::Text, c, inner, f),
        Type::Text | Type::Url => Ok(Value::String(cell.to_string())),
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

/// `T.from_csv(text)` and `T.from_json(text)`.
fn from_text(how: &str, given: &[Value], f: &File) -> Result<Value, String> {
    let t = given[0].as_str().unwrap_or("");
    let text = given.get(1).and_then(Value::as_str).unwrap_or("");
    let ty = Type::Named(t.to_string());
    let decl = f
        .type_decl(t)
        .ok_or_else(|| format!("type `{t}` is not declared"))?;
    if how == "from_json" {
        let v: Value = serde_json::from_str(text)
            .map_err(|e| format!("`{t}.from_json`: the text is not JSON: {e}"))?;
        conform(&v, &ty, f).map_err(|e| format!("`{t}.from_json`: {e}"))?;
        return Ok(v);
    }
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
            let v = from_cell(&Type::Text, cell, fty, f)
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
    let ok = match t {
        Type::Text => v.is_string(),
        Type::Int => v.is_i64() || v.is_u64(),
        Type::Bool | Type::Approval => v.is_boolean(),
        Type::Agent => return agent_given(v, f).map(|_| ()),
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
                return Err(format!("expected a list, got {}", short(v, 40)));
            };
            for (i, it) in items.iter().enumerate() {
                conform(it, inner, f).map_err(|m| format!("item {i}: {m}"))?;
            }
            true
        }
        Type::Optional(inner) => {
            return if v.is_null() {
                Ok(())
            } else {
                conform(v, inner, f)
            }
        }
        Type::Map(inner) => {
            let Value::Object(m) = v else {
                return Err(format!(
                    "expected a map (an object of keys and values), got {}",
                    short(v, 40)
                ));
            };
            for (k, x) in m {
                conform(x, inner, f).map_err(|e| format!("key {k:?}: {e}"))?;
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
                conform(it, ty, f).map_err(|m| format!("part {i}: {m}"))?;
            }
            true
        }
        Type::Named(name) => {
            let Some(decl) = f.type_decl(name) else {
                return Ok(());
            };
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
                        Some(x) => conform(x, ty, f)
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
                return Err(format!("expected a {name}, got {}", short(v, 40)));
            };
            for (field, ty) in &decl.fields {
                match m.get(field) {
                    Some(x) => conform(x, ty, f).map_err(|e| format!("{name}.{field}: {e}"))?,
                    None if matches!(ty, Type::Optional(_)) => {}
                    None => return Err(format!("{name} has no `{field}`")),
                }
            }
            true
        }
    };
    if ok {
        Ok(())
    } else {
        Err(format!("expected {}, got {}", type_name(t), short(v, 40)))
    }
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
        (Type::Text, Value::String(s)) => out.push((at.clone(), s.clone())),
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
    for (name, ty) in &t.inputs {
        props.insert(name.clone(), schema(ty, f));
    }
    let names: Vec<&String> = t
        .inputs
        .iter()
        .map(|(n, _)| n)
        .filter(|n| !t.optional.contains(n))
        .collect();
    serde_json::json!({"type": "object", "properties": props, "required": names, "additionalProperties": false})
}

/// The arguments of a call, held to the tool's contract: all of them, each
/// of its type, and nothing else.
pub fn conform_args(args: &Value, t: &crate::ast::ApiTool, f: &File) -> Result<(), String> {
    let takes = || {
        let all: Vec<String> = t
            .inputs
            .iter()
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
    for g in &t.guards {
        let Some(rule) = f.rule(&g.rule) else {
            continue;
        };
        let locals: Vec<(String, Value)> = t
            .inputs
            .iter()
            .map(|(n, _)| (n.clone(), given.get(n).cloned().unwrap_or(Value::Null)))
            .collect();
        let none = HashMap::new();
        let env = Env {
            file: f,
            globals: &none,
            scopes: &[],
            agents: &[],
        };
        let held = match eval(&rule.body, &env, &locals, &mut crate::host::NoHost) {
            Ok(Value::Bool(b)) => b,
            Ok(_) => false,
            Err(e) => {
                return Some(format!(
                    "{} (`require {}` could not be checked: {e})",
                    g.says, g.src
                ))
            }
        };
        if !held {
            let shown: Vec<String> = t
                .inputs
                .iter()
                .map(|(n, _)| format!("{n}: {}", short(given.get(n).unwrap_or(&Value::Null), 60)))
                .collect();
            return Some(format!(
                "{} (`require {}` does not hold for {})",
                g.says,
                g.src,
                shown.join(", ")
            ));
        }
    }
    None
}

/// What the agent is told of a tool: its description, and what a call to it
/// must satisfy.
pub fn described(t: &crate::ast::ApiTool) -> String {
    if t.guards.is_empty() {
        return t.describe.clone();
    }
    let held: Vec<&str> = t.guards.iter().map(|g| g.says.as_str()).collect();
    format!(
        "{} A call is refused unless: {}.",
        t.describe.trim_end(),
        held.join("; ")
    )
}

/// A tool's answer, read as the type its contract gives it. A tool answers
/// in text: held to another type, the text is read as the value it spells.
pub fn conform_answer(answer: &Value, ty: &Type, f: &File) -> Result<Value, String> {
    // One of a few texts is a text: `2` from a tool is the choice "2".
    let chosen =
        matches!(ty, Type::Named(n) if f.type_decl(n).is_some_and(|d| !d.choices.is_empty()));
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
        (_, Value::String(t)) => serde_json::from_str(t).unwrap_or_else(|_| answer.clone()),
        _ => answer.clone(),
    };
    conform(&value, ty, f)?;
    Ok(only_declared(value, ty, f))
}

/// A value of a declared type, with nothing on it the type does not name. A
/// tool's answer may carry more than its contract says: what the contract
/// does not name is not passed on.
fn only_declared(v: Value, ty: &Type, f: &File) -> Value {
    match (ty, v) {
        (Type::List(inner), Value::Array(items)) => Value::Array(
            items
                .into_iter()
                .map(|x| only_declared(x, inner, f))
                .collect(),
        ),
        (Type::Optional(inner), v) if !v.is_null() => only_declared(v, inner, f),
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
    for (input, value) in &given {
        match decl.params.iter().find(|p| &p.name == input) {
            Some(p) => {
                conform(value, &p.ty, f).map_err(|m| format!("agent `{name}`, `{input}`: {m}"))?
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
                    d.fields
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
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, p)| y.get(k).is_some_and(|q| same(p, q, f)))
        }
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
        json!({"type": "string", "enum": ready, "description": "The name of one of these agents"})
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
            "description": format!("The agent `{}`, and what it is given", a.name),
            "properties": {
                "agent": {"type": "string", "enum": [a.name]},
                "given": {"type": "object", "properties": props, "required": required},
            },
            "required": ["agent", "given"],
        }));
    }
    json!({"anyOf": ways})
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

fn schema_with(t: &Type, f: &File, full: bool) -> Value {
    schema_in(t, f, full, &mut vec![])
}

/// `inside` are the declared types this one is being described within: a
/// type that holds itself is written out twice, then only named. What is
/// handed in is held to the whole type whatever its depth.
fn schema_in(t: &Type, f: &File, full: bool, inside: &mut Vec<String>) -> Value {
    use serde_json::json;
    if let Type::Named(name) = t {
        if inside.iter().filter(|n| *n == name).count() >= 2 {
            return json!({"description": format!("another {name}, of the same form")});
        }
        inside.push(name.clone());
        let out = schema_named(t, f, full, inside);
        inside.pop();
        return out;
    }
    schema_named(t, f, full, inside)
}

fn schema_named(t: &Type, f: &File, full: bool, inside: &mut Vec<String>) -> Value {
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
                            if let (Some(d), Some(o)) = (said(&format!("{}.{n}", x.name)), s.as_object_mut()) {
                                o.insert("description".into(), json!(d));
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
                            if let (Some((_, d)), Some(o)) = (said, s.as_object_mut()) {
                                o.insert("description".into(), json!(d));
                            }
                            (n.clone(), s)
                        })
                        .collect();
                    let required: Vec<&String> = decl
                        .fields
                        .iter()
                        .filter(|(_, ty)| !matches!(ty, Type::Optional(_)))
                        .map(|(n, _)| n)
                        .collect();
                    json!({"type": "object", "properties": props, "required": required})
                }
                None => json!({"type": "object"}),
            }
        }
    }
}

pub fn type_name(t: &Type) -> String {
    match t {
        Type::Text => "Text".into(),
        Type::Int => "Int".into(),
        Type::Bool => "Bool".into(),
        Type::Url => "Url".into(),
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
fn named(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(n) => Some(n.clone()),
        Expr::Field(o, f) => Some(format!("{}.{f}", named(o)?)),
        _ => None,
    }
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
                    if let Some(name) = named(side) {
                        if !out.iter().any(|(n, _)| *n == name) {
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
