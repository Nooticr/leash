//! `Map<Text, T>`: values of one type, each under a text of its own, as
//! Python's `dict` and Rust's `HashMap` hold them.
//!
//! A map is held as a JSON object, keys in the order they came (serde_json
//! keeps that order), so that a run, its journal and what it hands out are
//! the same every time. Its keys are texts, as JSON's are: a map goes out
//! of the program and comes back in as an object, with nothing lost.
//!
//! A record is held as an object too. What tells them apart is the type,
//! which the run does not have: the methods of a map that take nothing
//! (`m.keys`, `m.len`) are read like fields, and a map may have a key
//! `"keys"`. So once the types say a value is a map, each of those is
//! written again as a call of its own (`m.keys` becomes a call of
//! [`MARK`]`keys`), which no record field can be. The methods that are
//! given something (`m.get("a")`) need no such thing: a record has no
//! method of the language that takes a value.

use serde_json::{Map, Value};

/// What a map's methods that take nothing are written as once the types
/// say the value is a map: a name no program can write.
pub const MARK: &str = "map:";

/// The methods of a map, with what each gives and says: for the types, the
/// hints of a name that is not there, and completion.
pub const METHODS: [(&str, &str, &str); 12] = [
    ("get", "T?", "the value under a key, or none when the key is not there: `prices.get(\"nord\") ?? 0`"),
    ("has", "Bool", "whether a key is there"),
    ("keys", "List<Text>", "its keys, in the order they came"),
    ("values", "List<T>", "its values, in the order of their keys"),
    ("entries", "List<(Text, T)>", "each key with its value, in order: `for (k, v) in m.entries`, or `for (k, v) in m`"),
    ("len", "Int", "how many keys it has"),
    ("is_empty", "Bool", "it has no key"),
    ("with", "Map<Text, T>", "a new map with a value under a key: in place of the one there, or last when the key is new"),
    ("without", "Map<Text, T>", "a new map without a key (the same map when it is not there)"),
    ("merge", "Map<Text, T>", "a new map with the keys of another: its values in place of these where both have a key, its new keys last"),
    ("map_values", "Map<Text, U>", "a new map with each value turned into another: `m.map_values(v => v * 2)`"),
    ("filter", "Map<Text, T>", "a new map with the keys a condition keeps, given each key and its value: `m.filter((k, v) => v > 0)`"),
];

/// The methods of a map that take nothing: read as fields are, and so
/// written again once the types know the value is a map.
pub const BARE: [&str; 5] = ["keys", "values", "entries", "len", "is_empty"];

/// What other languages call what a map has.
pub const ALIASES: [(&str, &str); 14] = [
    ("contains", "has"),
    ("contains_key", "has"),
    ("has_key", "has"),
    ("includes", "has"),
    ("items", "entries"),
    ("insert", "with"),
    ("set", "with"),
    ("put", "with"),
    ("remove", "without"),
    ("delete", "without"),
    ("update", "merge"),
    ("extend", "merge"),
    ("map", "map_values"),
    ("size", "len"),
];

/// Whether a map has a method of this name.
pub fn has_method(name: &str) -> bool {
    METHODS.iter().any(|(n, _, _)| *n == name)
}

/// " (did you mean `has`?)", or the methods a map has.
pub fn hint(name: &str) -> String {
    let lower = name.to_lowercase();
    if let Some((_, real)) = ALIASES.iter().find(|(a, _)| *a == lower) {
        return format!(": a map has `.{real}`");
    }
    let near = crate::check::near(name, METHODS.iter().map(|(n, _, _)| *n));
    if !near.is_empty() {
        return near;
    }
    format!(
        ": a map has {}",
        METHODS
            .iter()
            .map(|(n, _, _)| *n)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn key(v: &Value, method: &str) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        other => Err(format!(
            "`.{method}`: the keys of a map are texts, not {}",
            crate::expr::short(other, 40)
        )),
    }
}

/// Each key with its value, as pairs.
pub fn entries(m: &Map<String, Value>) -> Vec<Value> {
    m.iter()
        .map(|(k, v)| Value::Array(vec![Value::String(k.clone()), v.clone()]))
        .collect()
}

/// A method of a map that is given values (or none), on its values: None
/// when a map has none of that name.
pub fn call(name: &str, m: &Map<String, Value>, args: &[Value]) -> Option<Result<Value, String>> {
    let takes = match name {
        "keys" | "values" | "entries" | "len" | "is_empty" => 0,
        "get" | "has" | "without" | "merge" => 1,
        "with" => 2,
        _ => return None,
    };
    if args.len() != takes {
        return Some(Err(format!(
            "`.{name}` of a map takes {takes} value(s), got {}",
            args.len()
        )));
    }
    Some((|| {
        Ok(match name {
            "keys" => Value::Array(m.keys().map(|k| Value::String(k.clone())).collect()),
            "values" => Value::Array(m.values().cloned().collect()),
            "entries" => Value::Array(entries(m)),
            "len" => Value::from(m.len()),
            "is_empty" => Value::Bool(m.is_empty()),
            "get" => m.get(&key(&args[0], name)?).cloned().unwrap_or(Value::Null),
            "has" => Value::Bool(m.contains_key(&key(&args[0], name)?)),
            "with" => {
                let mut out = m.clone();
                out.insert(key(&args[0], name)?, args[1].clone());
                Value::Object(out)
            }
            "without" => {
                let mut out = m.clone();
                out.shift_remove(&key(&args[0], name)?);
                Value::Object(out)
            }
            _ => {
                let Value::Object(other) = &args[0] else {
                    return Err(format!(
                        "`.merge` takes another map, not {}",
                        crate::expr::short(&args[0], 40)
                    ));
                };
                let mut out = m.clone();
                for (k, v) in other {
                    out.insert(k.clone(), v.clone());
                }
                Value::Object(out)
            }
        })
    })())
}

/// A list of pairs made a map, keys in the order they first come: a key
/// that comes again takes the later value, in the place of the first, as
/// Python's `dict` does.
pub fn from_pairs(items: &[Value]) -> Result<Value, String> {
    let mut out = Map::new();
    for it in items {
        match it {
            Value::Array(pair) if pair.len() == 2 => {
                out.insert(key(&pair[0], "to_map")?, pair[1].clone());
            }
            other => {
                return Err(format!(
                    "`.to_map` makes a map of (key, value) pairs, and was given {}",
                    crate::expr::short(other, 40)
                ))
            }
        }
    }
    Ok(Value::Object(out))
}
