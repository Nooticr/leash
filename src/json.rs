//! `Json`: any JSON value, for what a program does not write a type for: the
//! answer of a service it reads two things of, a document it sends on.
//!
//! It is held as it is outside the program. Any value of the program may
//! stand where one is wanted, and what one holds is asked of it by its path
//! (`page.at("results.1.title")?.text`), each answer being there or none.
//! `T.from_json(page)` makes it a value of a type.
//!
//! Since a run does not have the types, what is asked of a `Json` is written
//! again, once the types say that it is one, as a call of its own
//! ([`MARK`]`text`), as is done for a map.

use crate::ast::Type;
use serde_json::{Map, Value};

pub const MARK: &str = "json:";

/// What may be asked of a `Json`, what it gives, and what that is.
pub const METHODS: [(&str, &str, &str); 14] = [
    ("at", "Json?", "what stands at a path of keys and places (from 1), dot between, or none: `page.at(\"results.1.title\")`"),
    ("get", "Json?", "what stands under one key, whatever it is made of (`page.get(\"a.b\")`), or none"),
    ("text", "Text?", "the text it is, or none when it is something else"),
    ("int", "Int?", "the whole number it is, or none"),
    ("number", "Number?", "the number it is, or none"),
    ("bool", "Bool?", "the yes or no it is, or none"),
    ("items", "List<Json>", "what it lists, or nothing when it is no list"),
    ("keys", "List<Text>", "its keys, in the order they came, or nothing when it is no object"),
    ("len", "Int", "how many items or keys it has"),
    ("kind", "Text", "which it is: \"object\", \"list\", \"text\", \"number\", \"bool\", or \"none\" (a `null` in a list)"),
    ("with", "Json", "a new one with a value at a path, in place of what was there: `page.with(\"title\", \"Q3\")`"),
    ("without", "Json", "a new one without what stands at a path: `page.without(\"meta.id\")`"),
    ("jq", "Json?", "the value a jq program gives of it, or none: `order.jq(r\".lines | map(.qty) | add\")`"),
    ("jq_all", "List<Json>", "every value a jq program gives of it, in a list: `order.jq_all(r\".lines[].sku\")`"),
];

/// What to say of a jq program written as an ordinary text that holds values.
pub fn raw(method: &str) -> String {
    format!("`.{method}(...)`: in an ordinary text `{{...}}` holds a value of the program. A jq program is a raw text, `r\"...\"`, and what comes with the run is given by its name: `.{method}(r\"map(select(.qty > $least))\", least: 3)`")
}

/// Those that play a jq program, asked of any value that may stand where a
/// `Json` is wanted.
pub const JQ: [&str; 2] = ["jq", "jq_all"];

/// Those that are given nothing, and may be read as fields are.
pub const BARE: [&str; 8] = [
    "text", "int", "number", "bool", "items", "keys", "len", "kind",
];

/// Steps down one key, or one place of a list, counted from 1.
fn step<'v>(v: &'v Value, key: &str) -> Option<&'v Value> {
    match v {
        Value::Object(m) => m.get(key),
        Value::Array(a) => a.get(key.parse::<usize>().ok()?.checked_sub(1)?),
        _ => None,
    }
}

/// What stands at a path (`results.1.title`), if anything does.
pub fn at<'v>(v: &'v Value, path: &str) -> Option<&'v Value> {
    let mut keys = path.split('.').filter(|k| !k.is_empty());
    keys.try_fold(v, step).filter(|v| !v.is_null())
}

fn put(v: Value, path: &[&str], new: Value) -> Result<Value, String> {
    let Some((key, rest)) = path.split_first() else {
        return Ok(new);
    };
    match v {
        Value::Null => {
            let mut m = Map::new();
            m.insert(key.to_string(), put(Value::Null, rest, new)?);
            Ok(Value::Object(m))
        }
        Value::Object(mut m) => {
            let old = m.get_mut(*key).map(Value::take).unwrap_or(Value::Null);
            m.insert(key.to_string(), put(old, rest, new)?);
            Ok(Value::Object(m))
        }
        Value::Array(mut a) => {
            let i = key
                .parse::<usize>()
                .ok()
                .filter(|i| (1..=a.len() + 1).contains(i));
            let Some(i) = i else {
                return Err(format!(
                    "a list of {} has no place `{key}` to put it (they are counted from 1, and the next is {})",
                    a.len(),
                    a.len() + 1
                ));
            };
            if i > a.len() {
                a.push(Value::Null);
            }
            let old = a[i - 1].take();
            a[i - 1] = put(old, rest, new)?;
            Ok(Value::Array(a))
        }
        other => Err(format!(
            "there is {} where `{key}` would go",
            crate::expr::short(&other, 40)
        )),
    }
}

fn cut(v: &mut Value, path: &[&str]) {
    let Some((key, rest)) = path.split_first() else {
        return;
    };
    let place = key.parse::<usize>().ok().and_then(|i| i.checked_sub(1));
    match (v, place) {
        (Value::Object(m), _) if rest.is_empty() => {
            m.shift_remove(*key);
        }
        (Value::Object(m), _) => {
            if let Some(v) = m.get_mut(*key) {
                cut(v, rest);
            }
        }
        (Value::Array(a), Some(i)) if i < a.len() => match rest.is_empty() {
            true => {
                a.remove(i);
            }
            false => cut(&mut a[i], rest),
        },
        _ => {}
    }
}

/// One of the [`METHODS`], on its values.
pub fn call(name: &str, v: &Value, args: &[Value]) -> Result<Value, String> {
    let given = |i: usize| -> Result<&str, String> {
        let said = args.get(i).and_then(Value::as_str);
        said.ok_or_else(|| format!("`.{name}` takes a text"))
    };
    let when = |is: bool| if is { v.clone() } else { Value::Null };
    Ok(match name {
        "at" => at(v, given(0)?).cloned().unwrap_or(Value::Null),
        "get" => v.get(given(0)?).cloned().unwrap_or(Value::Null),
        "text" => when(v.is_string()),
        // (`2.0` is a whole number: that is how many write one in JSON.)
        "int" => match crate::expr::whole_number(v) {
            Some(n) => n,
            None => when(v.is_i64() || v.is_u64()),
        },
        "number" => match v.is_number() {
            true => crate::number::Num::read(v)?.value(),
            false => Value::Null,
        },
        "bool" => when(v.is_boolean()),
        "items" => match v {
            Value::Array(_) => v.clone(),
            _ => Value::Array(vec![]),
        },
        "keys" => match v {
            Value::Object(m) => m.keys().cloned().map(Value::String).collect(),
            _ => Value::Array(vec![]),
        },
        "len" => Value::from(match v {
            Value::Object(m) => m.len(),
            Value::Array(a) => a.len(),
            _ => 0,
        }),
        "kind" => Value::from(match v {
            Value::Object(_) => "object",
            Value::Array(_) => "list",
            Value::String(_) => "text",
            Value::Number(_) => "number",
            Value::Bool(_) => "bool",
            Value::Null => "none",
        }),
        "with" => {
            let path: Vec<&str> = given(0)?.split('.').filter(|k| !k.is_empty()).collect();
            let new = args.get(1).cloned().unwrap_or(Value::Null);
            put(v.clone(), &path, new)
                .map_err(|why| format!("`.with(\"{}\", …)`: {why}", path.join(".")))?
        }
        "without" => {
            let path: Vec<&str> = given(0)?.split('.').filter(|k| !k.is_empty()).collect();
            let mut out = v.clone();
            cut(&mut out, &path);
            out
        }
        _ => return Err(format!("a `Json` has no `.{name}`")),
    })
}

/// What to say when a `Json` is asked something it has not.
pub fn hint(name: &str) -> String {
    // What a list is asked.
    let list = crate::members::LAMBDA_AND_MAP.contains(&name);
    if list
        || matches!(
            name,
            "map" | "filter" | "any" | "all" | "first" | "last" | "count"
        )
    {
        return format!(": `.items` is what it lists, `.items.{name}…`");
    }
    let near = crate::check::near(name, METHODS.iter().map(|(n, _, _)| *n));
    match near.is_empty() {
        true => format!(": what it holds there is read with `.at(\"{name}\")`"),
        false => near,
    }
}

/// Whether a value of this type is a `Json`, or holds one with no name
/// between them.
pub fn within(t: &Type) -> bool {
    match t {
        Type::Json => true,
        Type::List(i) | Type::Map(i) | Type::Optional(i) => within(i),
        Type::Tuple(parts) => parts.iter().any(within),
        _ => false,
    }
}

/// Whether a value of this type may stand where a `Json` is wanted: it is
/// written outside the program as it is held, and it is there.
pub fn takes(t: &Type) -> bool {
    match t.solid() {
        Type::Agent | Type::Approval => false,
        Type::List(i) | Type::Map(i) => takes(i),
        Type::Tuple(parts) => parts.iter().all(takes),
        _ => true,
    }
}
