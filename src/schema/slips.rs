//! What a schema says in no way that JSON Schema knows: a type there is not,
//! a bound that is a text, a word of a draft nobody writes any more. A value
//! would be held to nothing by it, and nobody would hear of it.

use serde_json::Value;
use std::collections::HashSet;

/// The types there are.
const TYPES: [&str; 7] = [
    "null", "boolean", "object", "array", "string", "number", "integer",
];

/// What other languages call them.
const CALLED: [(&str, &str); 14] = [
    ("str", "string"),
    ("text", "string"),
    ("date", "string"),
    ("datetime", "string"),
    ("uuid", "string"),
    ("int", "integer"),
    ("long", "integer"),
    ("float", "number"),
    ("double", "number"),
    ("decimal", "number"),
    ("bool", "boolean"),
    ("list", "array"),
    ("dict", "object"),
    ("map", "object"),
];

#[derive(Default)]
pub struct Slips {
    /// A schema with one of these is none.
    pub wrong: Vec<String>,
    /// One with these holds a value to less than it seems to.
    pub empty: Vec<String>,
}

/// What a keyword takes.
enum Takes {
    Number,
    NumberOrYes,
    Count,
    Yes,
    Text,
    List,
    Texts,
    Schema,
    SchemaOrYes,
    SchemaOrList,
    Schemas,
    ByName,
}

fn takes(k: &str) -> Option<Takes> {
    Some(match k {
        "multipleOf" | "minimum" | "maximum" => Takes::Number,
        "exclusiveMinimum" | "exclusiveMaximum" => Takes::NumberOrYes,
        "minLength" | "maxLength" | "minItems" | "maxItems" | "minContains" | "maxContains"
        | "minProperties" | "maxProperties" => Takes::Count,
        "uniqueItems" => Takes::Yes,
        "pattern" | "format" => Takes::Text,
        "enum" => Takes::List,
        "required" => Takes::Texts,
        "not" | "if" | "then" | "else" | "contains" | "propertyNames" => Takes::Schema,
        "additionalProperties"
        | "additionalItems"
        | "unevaluatedProperties"
        | "unevaluatedItems" => Takes::SchemaOrYes,
        "items" => Takes::SchemaOrList,
        "allOf" | "anyOf" | "oneOf" | "prefixItems" => Takes::Schemas,
        "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas" => {
            Takes::ByName
        }
        _ => return None,
    })
}

impl Takes {
    fn said(&self) -> &'static str {
        match self {
            Takes::Number => "a number",
            Takes::NumberOrYes => "a number",
            Takes::Count => "a whole number, 0 or more",
            Takes::Yes => "true or false",
            Takes::Text => "a text",
            Takes::List => "a list of values",
            Takes::Texts => "a list of the names of fields",
            Takes::Schema | Takes::SchemaOrYes => "a schema",
            Takes::SchemaOrList => "a schema",
            Takes::Schemas => "a list of schemas",
            Takes::ByName => "a schema for each name",
        }
    }

    fn are(&self, v: &Value) -> bool {
        let schema = |v: &Value| v.is_object() || v.is_boolean();
        let all = |of: &dyn Fn(&Value) -> bool| v.as_array().is_some_and(|l| l.iter().all(of));
        match self {
            Takes::Number => v.is_number(),
            Takes::NumberOrYes => v.is_number() || v.is_boolean(),
            Takes::Count => super::count(v).is_some(),
            Takes::Yes => v.is_boolean(),
            Takes::Text => v.is_string(),
            Takes::List => v.is_array(),
            Takes::Texts => all(&|x| x.is_string()),
            Takes::Schema | Takes::SchemaOrYes => schema(v),
            Takes::SchemaOrList => schema(v) || all(&schema),
            Takes::Schemas => all(&schema),
            Takes::ByName => v.as_object().is_some_and(|m| m.values().all(schema)),
        }
    }
}

/// Of the schema at `at` of these documents, and of all it leads to.
pub fn of(doc: &Value, at: &str) -> Slips {
    let mut out = Slips::default();
    let mut met = HashSet::new();
    let mut left: Vec<(&Value, String)> = vec![];
    // A document of a service has words of its own (`type: file`).
    let of_service = |at: &str| {
        let key = at
            .strip_prefix("#/files/")
            .and_then(|k| k.split('/').next())
            .unwrap_or("");
        let d = &doc["files"][key];
        ["openapi", "swagger", "asyncapi"]
            .iter()
            .any(|k| !d[*k].is_null())
    };
    let service = of_service(at);
    if let Some(v) = super::place(doc, at) {
        if let Some(d) = v["$schema"].as_str() {
            draft(d, &mut out);
        }
        left.push((v, String::new()));
    }
    while let Some((v, name)) = left.pop() {
        let Some(all) = v.as_object() else {
            continue;
        };
        if let Some(r) = all.get("$ref").and_then(Value::as_str) {
            if met.insert(r.to_string()) {
                let its = r.rsplit('/').next().unwrap_or("").to_string();
                left.extend(super::place(doc, r).map(|v| (v, its)));
            }
        }
        let of = match name.is_empty() {
            true => String::new(),
            false => format!(" of `{name}`"),
        };
        let kinds = match all.get("type") {
            None => vec![],
            Some(Value::Array(l)) => l.iter().collect(),
            Some(v) => vec![v],
        };
        for k in kinds {
            let is = k.as_str().unwrap_or("");
            if TYPES.contains(&is) {
                continue;
            }
            if service || is == "any" {
                let why = format!("the type{of} is {k}, which JSON Schema does not have: any value is taken there");
                out.empty.push(why);
                continue;
            }
            let called = CALLED.iter().find(|(c, _)| is.eq_ignore_ascii_case(c));
            let near = match called {
                Some((_, t)) => format!(" (write {t:?})"),
                None => crate::check::near(&is.to_lowercase(), TYPES.into_iter()),
            };
            out.wrong.push(format!(
                "the type{of} is {k}, and there is no such type{near}: there are {}",
                TYPES.map(|t| format!("{t:?}")).join(", ")
            ));
        }
        // A default is a note to who reads the schema: nothing fills it in,
        // unless the program says so.
        if let (false, Some(fields)) = (service, all.get("properties").and_then(Value::as_object)) {
            let must = all.get("required").and_then(Value::as_array);
            let must = |f: &str| must.is_some_and(|l| l.iter().any(|x| x == f));
            for (f, x) in fields.iter().filter(|(f, _)| !must(f)) {
                let Some(d) = x.get("default").filter(|d| !d.is_null()) else {
                    continue;
                };
                out.empty.push(format!(
                    "`{f}` has the default {}, which nobody fills in: left out, it is `none`, and the program says what then holds (`x.{f} ?? ...`), or takes them from the schema (`type ... from \"...\" with defaults`)",
                    crate::expr::short(d, 40)
                ));
            }
        }
        for (k, x) in all {
            let Some(want) = takes(k) else { continue };
            if !want.are(x) {
                let said = match x {
                    Value::String(_) => format!("the text {:?}", crate::expr::short(x, 60)),
                    x => crate::expr::short(x, 60),
                };
                let how = match (k.as_str(), x) {
                    ("required", Value::Bool(_)) => ": `true` is of its draft 3, and since draft 4 what holds the field has a list, `\"required\": [\"name\"]`",
                    _ => "",
                };
                out.empty.push(format!(
                    "`{k}`{of} is {said}, which holds nothing: it takes {}{how}",
                    want.said()
                ));
            }
            match (want, x) {
                (Takes::ByName, Value::Object(m)) => {
                    left.extend(m.iter().map(|(n, v)| (v, n.clone())))
                }
                (Takes::Schemas | Takes::SchemaOrList, Value::Array(l)) => {
                    left.extend(l.iter().map(|v| (v, name.clone())))
                }
                (Takes::Schema | Takes::SchemaOrYes | Takes::SchemaOrList, Value::Object(_)) => {
                    left.push((x, name.clone()))
                }
                _ => {}
            }
        }
    }
    out.wrong.sort();
    out.wrong.dedup();
    out.empty.sort();
    out.empty.dedup();
    out
}

/// The rules a schema says it is written by.
fn draft(d: &str, out: &mut Slips) {
    let known = [
        "json-schema.org/schema",
        "json-schema.org/draft-04/",
        "json-schema.org/draft-06/",
        "json-schema.org/draft-07/",
        "json-schema.org/draft/2019-09/",
        "json-schema.org/draft/2020-12/",
        "spec.openapis.org/",
    ];
    if !known.iter().any(|k| d.contains(k)) {
        out.empty.push(format!(
            "its `$schema` is {d:?}, whose rules are not known here: it is read by those of 2020-12"
        ));
    }
}
