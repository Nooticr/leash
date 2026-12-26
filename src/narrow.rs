//! What a task offers its agent only sometimes: a tool under a condition
//! (`tools: [refund when verified]`), and the forms of its result the agent
//! may not hand in this time (`without: [Handoff when rounds_left == 0]`).

use crate::ast::{File, Type};
use serde_json::Value;

/// The type a result's forms are those of: itself, or what it is a list of,
/// or may be.
fn inner<'a>(t: &'a Type, f: &'a File) -> &'a Type {
    match f.under(t) {
        Type::List(i) | Type::Optional(i) => inner(i, f),
        t => t,
    }
}

/// The forms a value of this type has: the shapes of an `enum`, or the few
/// texts of a choice. `None` for a type that has no such forms.
pub fn forms(t: &Type, f: &File) -> Option<Vec<String>> {
    let Type::Named(name) = inner(t, f) else {
        return None;
    };
    let d = f.type_decl(name)?;
    if !d.choices.is_empty() {
        return Some(d.choices.clone());
    }
    let shapes: Vec<String> = d.variants.iter().map(|v| v.tag().to_string()).collect();
    (!shapes.is_empty()).then_some(shapes)
}

/// The schema the model is held to, without the forms left out.
pub fn prune(schema: &mut Value, t: &Type, left_out: &[String]) {
    if left_out.is_empty() {
        return;
    }
    match t {
        Type::List(i) => prune(&mut schema["items"], i, left_out),
        // `anyOf: [the type, null]`
        Type::Optional(i) => prune(&mut schema["anyOf"][0], i, left_out),
        _ => {
            let out = |n: &Value| n.as_str().is_some_and(|n| left_out.iter().any(|l| l == n));
            if let Some(shapes) = schema.get_mut("anyOf").and_then(Value::as_array_mut) {
                shapes.retain(|s| !out(&s["properties"]["is"]["enum"][0]));
            }
            if let Some(choices) = schema.get_mut("enum").and_then(Value::as_array_mut) {
                choices.retain(|c| !out(c));
            }
        }
    }
}

/// The first form of a value that was left out.
pub fn found<'v>(v: &'v Value, left_out: &[String]) -> Option<&'v str> {
    match v {
        Value::Array(all) => all.iter().find_map(|v| found(v, left_out)),
        Value::String(s) => Some(s.as_str()),
        Value::Object(o) => o.get("is").and_then(Value::as_str),
        _ => None,
    }
    .filter(|s| left_out.iter().any(|l| l == s))
}
