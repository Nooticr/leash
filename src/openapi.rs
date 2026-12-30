//! `leash tools add <program> <document> --from openapi`: what a service's
//! own OpenAPI document says of it, written as an `api` of the program.
//!
//! The document (OpenAPI 3.0 or 3.1, or Swagger 2.0; JSON or YAML) is read
//! once, and what comes out is source: a file of the program with the `api`,
//! its tools and the types they take and give, for a person to read, trim and
//! keep. Nothing is read from the service when a program runs.

use crate::ast::Type;
use crate::real::Real as _;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use crate::proto::document::RPC;

mod between;
pub mod called;
pub mod held;

/// So many tools are written without being chosen: more than an agent is
/// offered well, or a person reads.
const MOST: usize = 60;

/// How many records an import has at the most where it is of a few requests:
/// one of some services reaches hundreds, each in another, that no program
/// reads. More requests have more.
const RECORDS: usize = 100;
/// The largest document read.
const LARGEST: usize = 64 * 1024 * 1024;

/// What was written of a document.
#[derive(Debug, Clone, Default)]
pub struct Written {
    pub set: String,
    /// The file of the program: `<set>.leash`.
    pub text: String,
    /// The tools, in the order they are written.
    pub tools: Vec<String>,
    /// The `api`s beside it, and their addresses: of requests that the
    /// document has at a server of their own.
    pub others: Vec<(String, String)>,
    /// What the document has and the file does not, and why.
    pub left_out: Vec<String>,
    /// The variables that hold what the service is given to let it in.
    pub keys: Vec<String>,
}

/// The document, from an address or a file, as one value.
pub fn read(from: &str) -> Result<Value, String> {
    let text = if from.starts_with("http://") || from.starts_with("https://") {
        let answer = crate::net::on_its_way(ureq::AgentBuilder::new(), from)
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("leash/", env!("CARGO_PKG_VERSION"), " (tools add)"))
            .build()
            .get(from)
            .set(
                "accept",
                "application/json, application/yaml, text/yaml, */*",
            )
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(..) => format!("{e}"),
                e => format!("{e}{}", crate::net::way(from)),
            })?;
        let mut raw = vec![];
        use std::io::Read;
        (answer.into_reader().take(LARGEST as u64 + 1))
            .read_to_end(&mut raw)
            .map_err(|e| format!("{from}: {e}"))?;
        String::from_utf8(raw).map_err(|_| format!("{from}: not a text in UTF-8"))?
    } else {
        std::fs::read_to_string(from).map_err(|e| format!("{from}: {e}"))?
    };
    if text.len() > LARGEST {
        return Err(format!("{from}: more than 64 MB"));
    }
    parse(&text).map_err(|why| format!("{from}: {why}"))
}

/// Why a text that was read is no schema: often it is a page that asks to sign
/// in, or a schema of another kind.
pub(crate) fn no_object(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let head: String = text.chars().take(2_000).collect::<String>().to_lowercase();
    if head.starts_with("<!doctype html") || head.starts_with("<html") {
        return "this is a web page, and no schema".into();
    }
    match text.starts_with('<') {
        true => "this is XML: an XML Schema is not read here. Write its fields as a type of the program, or give a JSON Schema of them".into(),
        false => "a schema is an object, and this is none".into(),
    }
}

/// What is written in JSON or in YAML.
pub(crate) fn value_of(text: &str) -> Result<Value, String> {
    let text = text.trim_start_matches('\u{feff}');
    match text.trim_start().starts_with('{') {
        true => serde_json::from_str(text).map_err(|e| format!("not JSON: {e}")),
        false => {
            let all = yaml_rust2::YamlLoader::load_from_str(text)
                .map_err(|e| format!("neither JSON nor YAML: {e}"))?;
            Ok(all.first().map(|y| of_yaml(y, 0)).unwrap_or(Value::Null))
        }
    }
}

/// An OpenAPI document, in JSON or in YAML.
pub fn parse(text: &str) -> Result<Value, String> {
    let doc = value_of(text)?;
    let version = |k: &str| match &doc[k] {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    match (version("openapi"), version("swagger")) {
        (Some(v), _) if v.starts_with("3.") => Ok(doc),
        (_, Some(v)) if v.starts_with('2') => Ok(of_two(&doc)),
        (Some(v), _) | (_, Some(v)) => {
            Err(format!("OpenAPI {v}: 3.0, 3.1 and Swagger 2.0 are read"))
        }
        _ if doc["asyncapi"].is_string() => Err(
            "an AsyncAPI document says what goes through a broker, not what is asked of a service"
                .into(),
        ),
        _ if text.trim_start().starts_with('<') => {
            let kind = match no_object(text).contains("web page") {
                true => "a web page",
                false => "XML",
            };
            Err(format!("no OpenAPI document: this is {kind}"))
        }
        _ => Err("no OpenAPI document: it says neither `openapi` nor `swagger`".into()),
    }
}

fn of_yaml(y: &yaml_rust2::Yaml, deep: usize) -> Value {
    use yaml_rust2::Yaml;
    if deep > 200 {
        return Value::Null;
    }
    match y {
        Yaml::String(s) => json!(s),
        Yaml::Integer(n) => json!(n),
        Yaml::Real(s) => s
            .parse::<f64>()
            .ok()
            .and_then(|n| serde_json::Number::from_f64(n).map(Value::Number))
            .unwrap_or_else(|| json!(s)),
        Yaml::Boolean(b) => json!(b),
        Yaml::Array(all) => all.iter().map(|y| of_yaml(y, deep + 1)).collect(),
        Yaml::Hash(all) => {
            let key = |k: &Yaml| match of_yaml(k, deep + 1) {
                Value::String(s) => s,
                other => other.to_string(),
            };
            (all.iter().map(|(k, v)| (key(k), of_yaml(v, deep + 1))))
                .collect::<Map<_, _>>()
                .into()
        }
        _ => Value::Null,
    }
}

/// A Swagger 2.0 document as OpenAPI 3 says the same things.
fn of_two(doc: &Value) -> Value {
    // Its shapes are kept in another place.
    fn moved(v: &mut Value) {
        match v {
            Value::Object(all) => {
                if let Some(Value::String(r)) = all.get_mut("$ref") {
                    if let Some(name) = r.strip_prefix("#/definitions/") {
                        *r = format!("#/components/schemas/{name}");
                    }
                }
                all.values_mut().for_each(moved);
            }
            Value::Array(all) => all.iter_mut().for_each(moved),
            _ => {}
        }
    }
    let mut doc = doc.clone();
    moved(&mut doc);
    let host = doc["host"].as_str().unwrap_or("");
    let scheme = {
        let all: Vec<&str> = (doc["schemes"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
        match all.contains(&"https") || all.is_empty() {
            true => "https",
            false => all[0],
        }
    };
    let base = doc["basePath"].as_str().unwrap_or("");
    let url = match host {
        "" => base.to_string(),
        _ => format!("{scheme}://{host}{base}"),
    };
    let kinds = |v: &Value| -> Vec<String> {
        (v.as_array().into_iter().flatten())
            .filter_map(|k| k.as_str().map(str::to_string))
            .collect()
    };
    let (takes, gives) = (kinds(&doc["consumes"]), kinds(&doc["produces"]));
    let shape_of = |p: &Value| -> Value {
        let mut s = Map::new();
        for k in [
            "type", "format", "items", "enum", "default", "maximum", "minimum",
        ] {
            if let Some(v) = p.get(k) {
                s.insert(k.into(), v.clone());
            }
        }
        if s.get("type") == Some(&json!("file")) {
            s.insert("type".into(), json!("string"));
            s.insert("format".into(), json!("binary"));
        }
        s.into()
    };
    let whole = doc.clone();
    let found = |p: &Value| -> Value {
        match p["$ref"]
            .as_str()
            .and_then(|r| r.strip_prefix("#/parameters/"))
        {
            Some(n) => whole["parameters"][n].clone(),
            None => p.clone(),
        }
    };
    let answer = |r: &Value, gives: &[String]| -> Value {
        let r = match r["$ref"]
            .as_str()
            .and_then(|r| r.strip_prefix("#/responses/"))
        {
            Some(n) => whole["responses"][n].clone(),
            None => r.clone(),
        };
        let mut out = json!({"description": r["description"]});
        if r["schema"].is_object() {
            let mut all = Map::new();
            // `type: file`: the answer is the file, of whichever kind.
            let file = follow(&whole, &r["schema"]).is_some_and(|(v, _)| v["type"] == "file");
            let gives: Vec<String> = match file {
                false => gives.to_vec(),
                true => {
                    let all = gives.iter().filter(|k| !is_json(k));
                    let all: Vec<String> = all.cloned().collect();
                    match all.is_empty() {
                        true => vec!["application/octet-stream".into()],
                        false => all,
                    }
                }
            };
            // One that is JSON under a name of its own is asked for by it.
            let of_json: Vec<String> = gives.iter().filter(|k| is_json(k)).cloned().collect();
            let plain = |k: &String| k.starts_with("application/json");
            let kinds = match gives.is_empty() || of_json.iter().any(plain) {
                true => vec!["application/json".to_string()],
                false if !of_json.is_empty() => of_json,
                false => gives.to_vec(),
            };
            for k in kinds {
                all.insert(k, json!({"schema": r["schema"]}));
            }
            out["content"] = all.into();
        }
        out
    };
    let mut paths = Map::new();
    for (path, item) in doc["paths"].as_object().into_iter().flatten() {
        let shared: Vec<Value> = (item["parameters"].as_array().into_iter().flatten())
            .map(&found)
            .collect();
        let mut out = Map::new();
        for (method, op) in item.as_object().into_iter().flatten() {
            if !op.is_object() {
                continue;
            }
            let own: Vec<Value> = (op["parameters"].as_array().into_iter().flatten())
                .map(&found)
                .collect();
            let same = |a: &Value, b: &Value| a["name"] == b["name"] && a["in"] == b["in"];
            let all = (shared.iter())
                .filter(|s| !own.iter().any(|o| same(o, s)))
                .chain(&own);
            let (mut params, mut form, mut must) = (vec![], Map::new(), vec![]);
            let mut op = op.clone();
            let takes = match op["consumes"].is_array() {
                true => kinds(&op["consumes"]),
                false => takes.clone(),
            };
            let gives = match op["produces"].is_array() {
                true => kinds(&op["produces"]),
                false => gives.clone(),
            };
            for p in all {
                match p["in"].as_str() {
                    Some("body") => {
                        let kind = (takes.iter().find(|k| is_json(k)))
                            .or(takes.first())
                            .cloned()
                            .unwrap_or("application/json".into());
                        op["requestBody"] = json!({"required": p["required"], "description": p["description"],
                            "content": {kind: {"schema": p["schema"]}}});
                    }
                    Some("formData") => {
                        let name = p["name"].as_str().unwrap_or("").to_string();
                        let mut shape = shape_of(p);
                        shape["description"] = p["description"].clone();
                        if p["required"] == json!(true) {
                            must.push(json!(name));
                        }
                        form.insert(name, shape);
                    }
                    _ => {
                        let mut q = p.clone();
                        q["schema"] = shape_of(p);
                        q["explode"] = json!(p["collectionFormat"] == json!("multi"));
                        params.push(q);
                    }
                }
            }
            if !form.is_empty() {
                let parts = takes.iter().any(|k| k.starts_with("multipart/"))
                    || form.values().any(|s| s["format"] == json!("binary"));
                let kind = match parts {
                    true => "multipart/form-data",
                    false => "application/x-www-form-urlencoded",
                };
                op["requestBody"] = json!({"required": !must.is_empty(), "content": {kind: {"schema":
                    {"type": "object", "properties": form, "required": must}}}});
            }
            op["parameters"] = params.into();
            if let Some(all) = op["responses"].as_object_mut() {
                for r in all.values_mut() {
                    *r = answer(r, &gives);
                }
            }
            out.insert(method.clone(), op);
        }
        paths.insert(path.clone(), out.into());
    }
    let mut ways = Map::new();
    for (name, s) in (doc["securityDefinitions"].as_object().into_iter()).flatten() {
        let way = match s["type"].as_str() {
            Some("basic") => json!({"type": "http", "scheme": "basic"}),
            Some("oauth2") => {
                let flow = match s["flow"].as_str() {
                    Some("application") => "clientCredentials",
                    Some("accessCode") => "authorizationCode",
                    Some(other) => other,
                    None => "implicit",
                };
                json!({"type": "oauth2", "flows": {flow: {"tokenUrl": s["tokenUrl"], "scopes": s["scopes"]}}})
            }
            _ => s.clone(),
        };
        ways.insert(name.clone(), way);
    }
    json!({
        "openapi": "3.0.3", "info": doc["info"], "servers": [{"url": url}],
        "security": doc["security"], "tags": doc["tags"], "paths": paths,
        "components": {"schemas": doc["definitions"], "securitySchemes": ways},
    })
}

fn is_json(kind: &str) -> bool {
    let kind = kind.split(';').next().unwrap_or("").trim();
    kind.eq_ignore_ascii_case("application/json")
        || kind.to_ascii_lowercase().ends_with("+json")
        || kind == "*/*"
}

/// What a `$ref` of the document names, and the name it gives there. None:
/// it is in another document.
fn follow<'a>(doc: &'a Value, mut v: &'a Value) -> Option<(&'a Value, Option<&'a str>)> {
    let mut name = None;
    for _ in 0..32 {
        let Some(r) = v.get("$ref").and_then(Value::as_str) else {
            return Some((v, name));
        };
        let way = r.strip_prefix('#')?;
        name = way.rsplit('/').next();
        let mut at = doc;
        for part in way.split('/').skip(1) {
            let part = percent(part).replace("~1", "/").replace("~0", "~");
            at = match at {
                Value::Array(all) => all.get(part.parse::<usize>().ok()?)?,
                _ => at.get(&part)?,
            };
        }
        v = at;
    }
    None
}

fn percent(s: &str) -> String {
    let mut out = vec![];
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let code = (raw[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match code {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(raw[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `findPetsByStatus`, `find-pets.byStatus` as `find_pets_by_status`.
fn snake(s: &str) -> String {
    let all: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, c) in all.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| all[i]);
        let begins = c.is_ascii_uppercase()
            && before.is_some_and(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || (b.is_ascii_uppercase()
                        && all.get(i + 1).is_some_and(char::is_ascii_lowercase))
            });
        if begins {
            out.push('_');
        }
        out.push(*c);
    }
    crate::tools_add::program_name(&out)
}

/// `pet-status`, `pet_status` as `PetStatus`.
fn camel(s: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in s.chars() {
        match c.is_ascii_alphanumeric() {
            true if up => out.push(c.to_ascii_uppercase()),
            true => out.push(c),
            false => {}
        }
        up = !c.is_ascii_alphanumeric();
    }
    match out.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => out,
        _ => format!("T{out}"),
    }
}

fn is_a_name(s: &str) -> bool {
    !s.is_empty()
        && (s.chars()).all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s != "_"
}

/// One line of plain words, with no `{...}` in it.
fn words(s: &str, most: usize) -> String {
    let mut plain = String::new();
    let mut tag = false;
    // Some documents describe themselves in HTML.
    for (i, c) in s.char_indices() {
        match c {
            '<' if s[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
                && s[i..].contains('>') =>
            {
                tag = true;
                plain.push(' ');
            }
            '>' if tag => tag = false,
            _ if tag => {}
            '{' => plain.push('('),
            '}' => plain.push(')'),
            c if c.is_control() => plain.push(' '),
            c => plain.push(c),
        }
    }
    let all: Vec<&str> = plain.split_whitespace().collect();
    let line = all.join(" ");
    if line.chars().count() <= most {
        return line;
    }
    // Whole sentences where one ends in time, whole words where none does.
    let cut: String = line.chars().take(most).collect();
    match cut.rfind(". ").filter(|i| *i > most / 3) {
        Some(i) => cut[..=i].to_string(),
        None => format!("{}…", cut.rsplit_once(' ').map_or(&*cut, |(a, _)| a)),
    }
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// A field's name as it is written: in quotes where it is no name of the
/// language's.
fn field_named(k: &str) -> String {
    match between::is_a_field(k) {
        true => k.to_string(),
        false => format!("\"{}\"", held::in_quotes(k)),
    }
}

/// One tool, as it is written.
struct Tool {
    name: String,
    lines: String,
}

/// An input as it is written.
struct Input {
    name: String,
    ty: String,
    /// ` as query "x"`, or nothing.
    sent: String,
    may_miss: bool,
    says: String,
}

/// How many parts of a document are read, one met again by a reference
/// counted again.
const READ_AT_MOST: usize = 300_000;

struct Writer<'a> {
    doc: &'a Value,
    set: String,
    /// The names of types that are taken: the language's, the program's, and
    /// those written already.
    names: HashSet<String>,
    /// The type a named shape of the document became.
    named: HashMap<String, String>,
    /// The types of few words that have a name, by their words.
    choices: HashMap<String, String>,
    /// The fields of what is sent that the document says nothing about, by
    /// their type: where that type is answered too, one may be `null`.
    untold: HashSet<(String, String)>,
    /// Whether a field is met that takes an empty text beside its own type.
    cleared: bool,
    types: BTreeMap<usize, String>,
    next: usize,
    /// Whether what is written now is sent to the service: a field that only
    /// the service fills in is not among it. In what it answers, one that is
    /// only ever sent is not.
    sending: bool,
    door: &'a Door,
    left_out: Vec<String>,
    /// Every field is written, whichever way it goes: for a program that is
    /// held to the document (`called`).
    all: bool,
    /// For `type Pet from "pet.json"`: what the schema says of a value beside
    /// its shape is written too, as `require`s, and every field is, whichever
    /// way it goes.
    held: bool,
    /// The type of the program that is being written: a shape under it with a
    /// name of the document's own is named after both, `PetTag`.
    under: String,
    /// How many parts of its schema have been asked of the record that is
    /// written.
    met: std::cell::Cell<usize>,
    /// How many have been read in all.
    read: std::cell::Cell<usize>,
    /// The name the next type has, as the program gives it.
    exact: Option<String>,
    /// The named shapes whose type is being worked out, none of them a record
    /// yet; and the records without a name that are being written, each with
    /// the way it goes and its type. A shape may hold itself through either.
    within: Vec<String>,
    unnamed: Vec<(Value, bool, String)>,
    /// How many shapes stand in each other here with no record between them.
    bare: usize,
    /// What the query of the request that is written has by now, and how deep
    /// a field of it stands in others.
    queries: HashSet<String>,
    asking: usize,
    /// What a schema says that a type cannot hold a value to, by where.
    looser: Vec<String>,
    /// The fields that must be there and may be `null`, by their type.
    musts: Vec<(String, String)>,
    /// Whether what a schema says a property is by itself is what the field is
    /// (`with defaults`), and those that were found.
    fills: bool,
    usual: Vec<(String, String, Value)>,
}

impl<'a> Writer<'a> {
    /// A name no type has yet, as near `wanted` as there is.
    fn a_name(&mut self, wanted: &str) -> String {
        if let Some(name) = self.exact.take() {
            return name;
        }
        let wanted = camel(wanted);
        let mut tries = vec![wanted.clone()];
        if !self.held {
            tries.push(format!("{}{wanted}", camel(&self.set)));
        }
        tries.extend((2..).take(10_000).map(|n| format!("{wanted}{n}")));
        let name = (tries.into_iter())
            .find(|n| !self.names.contains(n))
            .unwrap_or(wanted);
        self.names.insert(name.clone());
        name
    }

    /// Whether more has been read of the document than any that is meant to
    /// be read holds: what is made of it then is not to be used.
    fn enough(&self) -> bool {
        self.read.set(self.read.get() + 1);
        self.read.get() > READ_AT_MOST
    }

    /// The shape with what `allOf` brings together in one.
    fn joined(&self, shape: &Value, deep: usize) -> Value {
        let deep = if self.enough() { 12 } else { deep };
        let mut out = match self.held {
            true => shape.clone(),
            false => without_rules(shape).into_owned(),
        };
        let Some(parts) = shape["allOf"].as_array().filter(|_| deep < 12) else {
            return out;
        };
        let (mut fields, mut must) = (Map::new(), vec![]);
        let mut take = |v: &Value| {
            for (k, v) in v["properties"].as_object().into_iter().flatten() {
                fields.insert(k.clone(), v.clone());
            }
            must.extend(v["required"].as_array().into_iter().flatten().cloned());
        };
        for p in parts {
            if let Some((v, _)) = follow(self.doc, p) {
                let whole = self.joined(v, deep + 1);
                take(&whole);
                for (k, v) in whole.as_object().into_iter().flatten() {
                    if out.get(k).is_none() {
                        out[k] = v.clone();
                    }
                }
            }
        }
        take(shape);
        if let Some(all) = out.as_object_mut() {
            all.remove("allOf");
            if !fields.is_empty() {
                all.insert("properties".into(), fields.into());
                all.insert("required".into(), must.into());
            }
        }
        out
    }

    /// The type a shape is, and whether it may be null. `near` names a type
    /// that has no name in the document.
    fn ty(&mut self, shape: &Value, near: &str) -> (String, bool) {
        let Some((v, named)) = follow(self.doc, shape) else {
            return ("Json".into(), false);
        };
        let Some(name) = named else {
            return self.shape(v, near, None);
        };
        // One type both ways, but where a field goes one way only.
        let two = !self.held && self.goes_one_way(v, &mut HashSet::new());
        let sent = if two && self.sending { " sent" } else { "" };
        let whole = format!("{}{sent}", shape["$ref"].as_str().unwrap_or(name));
        if let Some(known) = self.named.get(&whole) {
            let null = known.ends_with('?');
            return (known.trim_end_matches('?').to_string(), null);
        }
        let near = match self.held {
            true => format!("{} {name}", self.under),
            false => format!("{name}{}", if sent.is_empty() { "" } else { " input" }),
        };
        // A list of itself, which no type of the language is.
        if self.within.contains(&whole) {
            return ("Json".into(), !self.held && !self.sending);
        }
        self.within.push(whole.clone());
        let (ty, null) = self.shape(v, &near, Some(&whole));
        self.within.pop();
        // (Any JSON is another type in an answer, where `null` is one too.)
        if self.held || bare(&ty) != "Json" {
            let mark = if null { "?" } else { "" };
            self.named.insert(whole, format!("{ty}{mark}"));
        }
        (ty, null)
    }

    /// Whether a shape has a field, however deep, that is only read or only
    /// sent.
    fn goes_one_way(&self, v: &Value, seen: &mut HashSet<String>) -> bool {
        if let Some(r) = v.get("$ref").and_then(Value::as_str) {
            let new = seen.insert(r.to_string());
            return new && follow(self.doc, v).is_some_and(|(v, _)| self.goes_one_way(v, seen));
        }
        match v {
            Value::Object(all) => {
                all.get("readOnly") == Some(&json!(true))
                    || all.get("writeOnly") == Some(&json!(true))
                    || (!self.all && all.get("enum") == Some(&json!([""])))
                    || (all.iter())
                        .filter(|(k, _)| !matches!(k.as_str(), "example" | "examples" | "default"))
                        .any(|(_, v)| self.goes_one_way(v, seen))
            }
            Value::Array(all) => all.iter().any(|v| self.goes_one_way(v, seen)),
            _ => false,
        }
    }

    /// Whether a field is of the way that is written now.
    fn goes(&self, v: &Value) -> bool {
        if self.held || self.all {
            return true;
        }
        let own = follow(self.doc, v).map_or(v, |(v, _)| v);
        let not = if self.sending {
            "readOnly"
        } else {
            "writeOnly"
        };
        v[not] != json!(true) && own[not] != json!(true)
    }

    /// Whether what is sent may leave a field out though the service always
    /// has it: it is the service that fills it in.
    fn not_needed(&self, v: &Value) -> bool {
        let own = follow(self.doc, v).map_or(v, |(v, _)| v);
        self.all && self.sending && [v, own].iter().any(|v| v["readOnly"] == json!(true))
    }

    fn shape(&mut self, shape: &Value, near: &str, whole: Option<&str>) -> (String, bool) {
        // (No document that means something has so many.)
        if self.bare > 60 {
            return ("Json".into(), !self.held && !self.sending);
        }
        self.bare += 1;
        let of = self.shaped(shape, near, whole);
        self.bare -= 1;
        of
    }

    fn shaped(&mut self, shape: &Value, near: &str, whole: Option<&str>) -> (String, bool) {
        let json = |null: bool| ("Json".to_string(), null);
        let mut null = shape["nullable"] == json!(true);
        // A record of several forms is one, with the fields of them all.
        if self.held && self.merged(shape, 0).is_some() {
            let forms = ["anyOf", "oneOf"]
                .iter()
                .filter_map(|k| shape[*k].as_array());
            null |= forms.flatten().any(|v| v["type"] == json!("null"));
            null |= (shape["type"].as_array()).is_some_and(|t| t.contains(&json!("null")));
            return (self.record(shape, near, whole), null);
        }
        if self.held {
            // What stands beside the one shape it is made of holds too.
            if let Some(all) = self.beside(shape) {
                return (self.record(&all, near, whole), null || self.null_or(shape));
            }
        }
        let less = match self.held {
            true => std::borrow::Cow::Borrowed(shape),
            false => without_rules(shape),
        };
        let shape = less.as_ref();
        // One shape under another name, or with a word more on it.
        for k in ["allOf", "oneOf", "anyOf"] {
            let Some(all) = shape[k].as_array() else {
                continue;
            };
            let is_null = |v: &&Value| match self.held {
                true => v["type"] == json!("null"),
                false => only_null(v),
            };
            null |= k != "allOf" && all.iter().any(|v| is_null(&v));
            let mut real: Vec<&Value> = all.iter().filter(|v| !is_null(v)).collect();
            // What a form clears a field with: `""`, or a value of its type.
            if k != "allOf" && self.sending && !self.all && !self.held {
                let is_empty = |v: &&Value| v["enum"] == json!([""]) || v["const"] == json!("");
                if real.iter().filter(|v| !is_empty(v)).count() == 1 && real.len() > 1 {
                    real.retain(|v| !is_empty(v));
                    self.cleared = true;
                }
            }
            let shapes: Vec<&&Value> = (real.iter())
                .filter(|v| {
                    k != "allOf"
                        || v.as_object().is_some_and(|o| {
                            o.keys().any(|k| {
                                !matches!(
                                    k.as_str(),
                                    "description"
                                        | "title"
                                        | "example"
                                        | "examples"
                                        | "default"
                                        | "nullable"
                                        | "readOnly"
                                        | "writeOnly"
                                        | "deprecated"
                                        | "externalDocs"
                                        | "xml"
                                ) && !k.starts_with("x-")
                            })
                        })
                })
                .collect();
            if shapes.len() == 1 && !shape["properties"].is_object() {
                let (ty, n) = self.ty(shapes[0], near);
                return (ty, null || n);
            }
            // A text or a number, and in another part how long or large.
            if k == "allOf" && shapes.len() > 1 && !self.held {
                let whole = self.joined(shape, 0);
                let one = ["string", "integer", "number", "boolean", "array"];
                let plain = whole["type"].as_str().is_some_and(|t| one.contains(&t));
                if plain && !whole["properties"].is_object() && whole["allOf"].is_null() {
                    let (ty, n) = self.shape(&whole, near, None);
                    return (ty, null || n);
                }
            }
            if k != "allOf" {
                // Several shapes: one type if they are of one, else any JSON.
                let plain: HashSet<&str> = (real.iter())
                    .filter_map(|v| follow(self.doc, v))
                    .map(|(v, _)| v["type"].as_str().unwrap_or("?"))
                    .collect();
                return match plain.into_iter().collect::<Vec<_>>()[..] {
                    ["string"] => ("Text".into(), null),
                    ["integer"] => ("Int".into(), null),
                    ["number"] => ("Number".into(), null),
                    ["boolean"] => ("Bool".into(), null),
                    _ => json(null),
                };
            }
        }
        // Of what nobody says what it is, `null` is one too: an answer that
        // holds it is as good as any.
        let any = !self.held && !self.sending;
        let mut kinds: Vec<&str> = match &shape["type"] {
            Value::String(t) => vec![t],
            Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        null |= kinds.contains(&"null");
        kinds.retain(|k| *k != "null");
        if let Some(all) = shape["enum"].as_array() {
            null |= all.iter().any(Value::is_null);
            let texts: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
            let numbers = all.iter().any(|v| v.is_number() || v.is_boolean());
            if !numbers && !texts.is_empty() {
                return (self.choice(&texts, near), null);
            }
        }
        null |= shape.get("const").is_some_and(Value::is_null);
        if let Some(only) = shape["const"].as_str() {
            return (self.choice(&[only], near), null);
        }
        if kinds.is_empty() {
            // Nothing but the values: they say what they are.
            let all = (shape["enum"].as_array().into_iter().flatten()).chain(shape.get("const"));
            let all: Vec<&Value> = all.filter(|v| !v.is_null()).collect();
            let of = |is: fn(&Value) -> bool| !all.is_empty() && all.iter().all(|v| is(v));
            if of(|v| v.is_i64()) {
                kinds.push("integer");
            } else if of(Value::is_number) {
                kinds.push("number");
            } else if of(Value::is_boolean) {
                kinds.push("boolean");
            }
            let has = |k: &str| shape.get(k).is_some_and(|v| !v.is_null());
            if has("properties") || has("allOf") {
                kinds.push("object");
            } else if has("items") {
                kinds.push("array");
            } else if kinds.is_empty() && !self.held && all.is_empty() {
                // The form it is written in tells it too.
                kinds.extend(kind_of_form(shape));
            }
        }
        let ty = match kinds[..] {
            ["string"] => match shape["format"].as_str() {
                Some("binary") => "File".into(),
                _ => "Text".into(),
            },
            ["integer"] => "Int".into(),
            ["number"] => "Number".into(),
            ["integer", "number"] | ["number", "integer"] => "Number".into(),
            ["boolean"] => "Bool".into(),
            ["array"] => {
                // The name that is given is the list's, not what is in it.
                self.exact = None;
                let (one, may) = match &shape["items"] {
                    v if v.is_object() => self.ty(v, &one_of(near)),
                    _ => json(any),
                };
                format!("List<{one}{}>", if may { "?" } else { "" })
            }
            ["object"] => return (self.record(shape, near, whole), null),
            [] if shape["enum"].is_null() && shape["not"].is_null() => return json(null || any),
            _ => return json(null),
        };
        (ty, null)
    }

    /// `type Status = "open" | "closed"`, once for the same words.
    fn choice(&mut self, all: &[&str], near: &str) -> String {
        let mut seen = HashSet::new();
        // Words the language cannot say as one of a few.
        if (all.iter()).any(|w| w.trim().is_empty() || w.contains('{')) || all.len() > 200 {
            return "Text".into();
        }
        let all: Vec<String> = (all.iter().filter(|w| seen.insert(**w)))
            .map(|w| quoted(w))
            .collect();
        let words = all.join(" | ");
        if let Some(name) = self.choices.get(&words).filter(|_| self.exact.is_none()) {
            return name.clone();
        }
        let name = self.a_name(near);
        let line = match words.len() + name.len() > 100 {
            true => format!("type {name} =\n  {}\n", all.join("\n  | ")),
            false => format!("type {name} = {words}\n"),
        };
        self.types.insert(self.next, line);
        self.next += 1;
        self.choices.insert(words, name.clone());
        name
    }

    /// A record, written where it is first needed.
    fn record(&mut self, given: &Value, near: &str, whole: Option<&str>) -> String {
        let (bare, open) = (std::mem::take(&mut self.bare), self.unnamed.len());
        let name = self.recorded(given, near, whole);
        self.bare = bare;
        self.unnamed.truncate(open);
        name
    }

    fn recorded(&mut self, given: &Value, near: &str, whole: Option<&str>) -> String {
        let named = crate::names::may_be_quoted;
        let forms = self.held.then(|| self.merged(given, 0)).flatten();
        let mut shape = forms.unwrap_or_else(|| self.joined(given, 0));
        if self.held && shape["properties"].is_object() {
            // One that must be there, of which nothing else is said.
            let must = required(&shape);
            let bare = must
                .into_iter()
                .filter(|k| shape["properties"].get(k).is_none());
            let mut bare: Vec<String> = bare.filter(|k| named(k)).map(String::from).collect();
            bare.sort();
            for k in bare {
                shape["properties"][k] = json!({});
            }
        }
        let fields = (shape["properties"].as_object()).filter(|f| !f.is_empty());
        let Some(fields) = fields else {
            return match &shape["additionalProperties"] {
                v if v.as_object().is_some_and(|v| !v.is_empty()) => {
                    self.exact = None;
                    let (of, may) = self.ty(v, &one_of(near));
                    format!("Map<Text, {of}{}>", if may { "?" } else { "" })
                }
                _ => "Json".into(),
            };
        };
        let must = required(&shape);
        // A field the program cannot name: where it must be there, the whole
        // is left as the JSON it is.
        let here: Vec<(&String, &Value)> = fields.iter().filter(|(_, v)| self.goes(v)).collect();
        let odd: Vec<&String> = (here.iter())
            .map(|(k, _)| *k)
            .filter(|k| !named(k))
            .collect();
        if odd.iter().any(|k| must.contains(k.as_str())) || odd.len() == here.len() {
            return "Json".into();
        }
        // One that a field of its own makes again, of the same parts.
        let again = (self.unnamed.iter())
            .find(|(v, sent, _)| whole.is_none() && *sent == self.sending && v == given);
        if let Some((_, _, name)) = again {
            return name.clone();
        }
        let name = self.a_name(near);
        match whole {
            // A shape may hold itself: its name is known before its fields.
            Some(whole) => drop(self.named.insert(whole.to_string(), name.clone())),
            None => self
                .unnamed
                .push((given.clone(), self.sending, name.clone())),
        }
        let place = self.next;
        self.next += 1;
        self.types.insert(place, String::new());
        let mut out = String::new();
        let mut rules = vec![];
        let mut made = between::Fields::default();
        if let Some(says) = shape["description"].as_str().map(|s| words(s, 200)) {
            if !says.is_empty() {
                out.push_str(&format!("/// {says}\n"));
            }
        }
        out.push_str(&format!("type {name} {{\n"));
        for (k, v) in here.into_iter().filter(|(k, _)| named(k)) {
            let (ty, null) = self.ty(v, &format!("{name} {k}"));
            // The bytes of a file go by themselves: inside a JSON they are a
            // text.
            let ty = match bare(&ty) == "File" && !self.held {
                true => ty.replace("File", "Text"),
                false => ty,
            };
            let own = follow(self.doc, v).map_or(v, |(v, _)| v);
            // (That of a property that must be there is never asked for.)
            let usual = Some(v.get("default").unwrap_or(&own["default"]));
            let usual = usual.filter(|d| self.fills && !d.is_null() && !must.contains(k.as_str()));
            if let Some(d) = usual {
                self.usual.push((name.clone(), k.clone(), d.clone()));
            }
            let there = must.contains(k.as_str()) || usual.is_some();
            // (`@odata.type` and the like are told where they are asked for,
            // whatever the document says.)
            let told_if_asked = !self.held && k.starts_with("@odata.");
            let may_miss = null
                || !there
                || ty == name
                || self.not_needed(v)
                || (told_if_asked && !self.sending);
            if null && must.contains(k.as_str()) {
                self.musts.push((name.clone(), k.clone()));
            }
            if self.sending && !may_miss && (told_if_asked || (ty == "Json" && says_no_type(own))) {
                self.untold.insert((name.clone(), field_named(k)));
            }
            let says = self.shown(self.told(v, own), own, &ty);
            if self.held {
                rules.extend(self.rules(k, own, &ty, may_miss));
                let schema = v.clone();
                let of = between::Made {
                    ty: ty.clone(),
                    may_miss,
                    schema,
                };
                made.of.insert(k.clone(), of);
            }
            if !says.is_empty() {
                out.push_str(&format!("  /// {says}\n"));
            }
            let k = field_named(k);
            out.push_str(&format!(
                "  {k}: {ty}{},\n",
                if may_miss { "?" } else { "" }
            ));
        }
        if !odd.is_empty() {
            let all: Vec<&str> = odd.iter().map(|s| s.as_str()).collect();
            out.push_str(&format!(
                "  // The service also has: {}\n",
                words(&all.join(", "), 300)
            ));
            if self.held {
                let at = format!("the field {}", quoted(all[0]));
                self.looser
                    .push(format!("{at}, which is no name a field has"));
            }
        }
        if self.held {
            made.closed = odd.is_empty() && self.closed(given, 0);
            rules.extend(self.together(given, &name, &made));
            if made.closed || self.closed(given, 0) {
                match odd.is_empty() {
                    true => rules.push("require no other field".into()),
                    false => self.looser.push(format!("that {name} has no other fields")),
                }
            }
        }
        for r in rules {
            out.push_str(&format!("  {r}\n"));
        }
        if self.held {
            self.unsaid(&shape, &name);
        }
        out.push_str("}\n");
        self.types.insert(place, out);
        name
    }

    /// The shape with the form and the limits that what it is made of
    /// (`allOf`) has.
    fn bounded(&self, v: &Value, deep: usize) -> Value {
        const OF: [&str; 13] = [
            "type",
            "format",
            "enum",
            "pattern",
            "minLength",
            "maxLength",
            "minimum",
            "maximum",
            "exclusiveMinimum",
            "exclusiveMaximum",
            "minItems",
            "maxItems",
            "items",
        ];
        let mut out = Map::new();
        let parts = v["allOf"].as_array().into_iter().flatten();
        for p in parts.filter(|_| deep < 4) {
            if let Some((p, _)) = follow(self.doc, p) {
                if let Value::Object(its) = self.bounded(p, deep + 1) {
                    out.extend(its);
                }
            }
        }
        for k in OF {
            if let Some(x) = v.get(k) {
                out.insert(k.into(), x.clone());
            }
        }
        Value::Object(out)
    }

    /// What a document says of a value, with the form and the limits it says
    /// beside.
    fn told(&self, v: &Value, own: &Value) -> String {
        if self.held {
            return said_of(v, own, 160);
        }
        // `allOf: [the shape, { description }]`: what it is here, then what
        // its shape is anywhere.
        let bare = |v: &Value| v["description"].is_null();
        let parts = || own["allOf"].as_array().into_iter().flatten();
        let its = (bare(v) && bare(own)).then(|| {
            let here = parts().find(|p| !bare(p) && p["$ref"].is_null());
            here.or_else(|| {
                (parts().filter_map(|p| follow(self.doc, p)).map(|(p, _)| p)).find(|p| !bare(p))
            })
        });
        let mut says = match its.flatten() {
            Some(p) => {
                let (d, usual) = (&p["description"], v.get("default").or(own.get("default")));
                said_of(
                    &json!({"description": d, "default": usual.or(p.get("default"))}),
                    own,
                    160,
                )
            }
            None => said_of(v, own, 160),
        };
        // `… or null` is of the form that the one beside it is.
        let one = |v: &Value| -> Option<Value> {
            let ways = v["anyOf"].as_array().or(v["oneOf"].as_array());
            let mut real = ways?.iter().filter(|w| !only_null(w));
            let first = real.next().filter(|_| real.next().is_none())?;
            follow(self.doc, first).map(|(v, _)| v.clone())
        };
        let own = one(own).unwrap_or_else(|| own.clone());
        let own = self.bounded(&own, 0);
        let mut more = limits(&own, &says);
        if let Some((item, _)) = follow(self.doc, &own["items"]).filter(|(v, _)| v.is_object()) {
            if let Some(each) = limits(item, &says) {
                let (first, rest) = each.split_at(1);
                let each = match each.starts_with("As ")
                    || each.starts_with("In ")
                    || each.starts_with("A UUID")
                {
                    true => format!("Each {}{rest}", first.to_lowercase()),
                    false => format!("Of each: {}{rest}", first.to_lowercase()),
                };
                more = Some(more.map_or(each.clone(), |m| format!("{m}. {each}")));
            }
        }
        if let Some(more) = more {
            let dot = match says.is_empty() || says.ends_with(['.', '…', '!', '?', ':']) {
                true => "",
                false => ".",
            };
            let gap = if says.is_empty() { "" } else { " " };
            says.push_str(&format!("{dot}{gap}{more}"));
        }
        says
    }

    /// What is said of a value, and its shape where the type is any JSON and
    /// the document knows more: ``Of the shape `string[] | { ids: string[] }` ``.
    fn shown(&self, mut says: String, own: &Value, ty: &str) -> String {
        const MOST: usize = 240;
        if self.held || bare(ty) != "Json" {
            return says;
        }
        let all = (1..=3)
            .rev()
            .map(|deep| self.sketch(own, deep, &mut Sketch::default()));
        let mut last = String::new();
        for s in all {
            last = s;
            if last.chars().count() <= MOST {
                break;
            }
        }
        let bare = last.trim_end_matches("[]");
        if matches!(bare, "any" | "object" | "string") {
            return says;
        }
        if last.chars().count() > MOST {
            let cut: String = last.chars().take(MOST).collect();
            let at = cut.rfind(", ").max(cut.rfind(" | ")).unwrap_or(0);
            last = format!("{} …", &cut[..at]);
        }
        let dot = match says.is_empty() || says.ends_with(['.', '…', '!', '?', ':']) {
            true => "",
            false => ".",
        };
        let gap = if says.is_empty() { "" } else { " " };
        says.push_str(&format!("{dot}{gap}Of the shape `{last}`"));
        says
    }

    /// A shape in one line, as TypeScript writes it, for that is what people
    /// and models read most. One that stands in itself is `any` there.
    fn sketch(&self, v: &Value, deep: usize, at: &mut Sketch) -> String {
        at.steps += 1;
        let Some((v, _)) = follow(self.doc, v).filter(|_| at.steps < 2000) else {
            return "any".into();
        };
        if at.within.contains(&std::ptr::from_ref(v)) {
            return "any".into();
        }
        at.within.push(v);
        let said = self.sketched(v, deep, at);
        at.within.pop();
        said
    }

    fn sketched(&self, v: &Value, deep: usize, at: &mut Sketch) -> String {
        let whole = self.joined(v, 0);
        let word = |v: &Value| match v {
            Value::String(s) => Some(quoted(s)).filter(|s| !s.contains('`') && s.len() <= 40),
            v if v.is_number() || v.is_boolean() => Some(v.to_string()),
            _ => None,
        };
        if let Some(w) = whole.get("const").and_then(word) {
            return w;
        }
        let few = whole["enum"].as_array().filter(|a| a.len() <= 7);
        let few: Option<Vec<String>> = few.and_then(|a| {
            let real = a.iter().filter(|v| !v.is_null());
            real.map(word).collect()
        });
        if let Some(all) = few.filter(|a| !a.is_empty()) {
            return all.join(" | ");
        }
        let ways = [&whole["oneOf"], &whole["anyOf"]]
            .into_iter()
            .find_map(Value::as_array);
        if let Some(ways) = ways {
            let mut all: Vec<String> = vec![];
            for w in ways.iter().filter(|w| !only_null(w)) {
                // It, or something else: something else.
                let of = follow(self.doc, w).map(|(v, _)| std::ptr::from_ref(v));
                if of.is_some() && of.as_ref() == at.within.last() {
                    continue;
                }
                let s = self.sketch(w, deep, at);
                if !all.contains(&s) {
                    all.push(s);
                }
            }
            if all.iter().any(|s| s == "any") || all.is_empty() {
                return "any".into();
            }
            return all.join(" | ");
        }
        let kind = match &whole["type"] {
            Value::Array(all) => all.iter().find(|t| **t != json!("null")),
            t => Some(t),
        };
        let kind = kind.and_then(Value::as_str);
        let kind = kind.or_else(|| {
            let has = |k: &str| whole[k].is_object();
            match (has("properties"), has("items")) {
                (true, _) => Some("object"),
                (_, true) => Some("array"),
                _ => kind_of_form(&whole),
            }
        });
        match kind {
            Some("array") => {
                let of = match whole["items"].is_object() {
                    true => self.sketch(&whole["items"], deep, at),
                    false => "any".into(),
                };
                match either_way(&of) {
                    true => format!("({of})[]"),
                    false => format!("{of}[]"),
                }
            }
            Some("object") => {
                let fields = whole["properties"].as_object().filter(|f| !f.is_empty());
                let Some(fields) = fields.filter(|_| deep > 0) else {
                    let of = &whole["additionalProperties"];
                    let map = whole["properties"].is_null() && deep > 0;
                    return match of.as_object().filter(|o| map && !o.is_empty()) {
                        Some(_) => format!("{{ [name]: {} }}", self.sketch(of, deep - 1, at)),
                        None => "object".into(),
                    };
                };
                let must = required(&whole);
                let mut all: Vec<(bool, String)> = (fields.iter())
                    .filter(|(k, v)| self.goes(v) && !k.contains('`') && !k.is_empty())
                    .map(|(k, v)| {
                        let must = must.contains(k.as_str());
                        let plain = (k.chars()).all(|c| c.is_ascii_alphanumeric() || c == '_');
                        let name = if plain { k.clone() } else { quoted(k) };
                        let may = if must { "" } else { "?" };
                        (
                            !must,
                            format!("{name}{may}: {}", self.sketch(v, deep - 1, at)),
                        )
                    })
                    .collect();
                // What has to be there first, for the end may be cut off.
                all.sort_by_key(|(late, _)| *late);
                let all: Vec<String> = all.into_iter().map(|(_, s)| s).collect();
                match all.is_empty() {
                    true => "object".into(),
                    false => format!("{{ {} }}", all.join(", ")),
                }
            }
            Some(k @ ("string" | "integer" | "number" | "boolean")) => k.into(),
            _ => "any".into(),
        }
    }

    /// Leaves what stands deep inside others as the JSON it is, where there is
    /// too much of it to read: how many records deep the types go then, and
    /// how many are left out.
    fn cut(&mut self, tools: &[(Option<String>, Vec<Tool>)]) -> Option<(usize, usize)> {
        let count: usize = tools.iter().map(|(_, all)| all.len()).sum();
        let most = RECORDS.max(8 * count);
        if self.types.len() <= most {
            return None;
        }
        let f = self.so_far(tools)?;
        fn names<'a>(t: &'a Type, out: &mut Vec<&'a str>) {
            match t {
                Type::List(t) | Type::Map(t) | Type::Optional(t) => names(t, out),
                Type::Named(n) => out.push(n),
                _ => {}
            }
        }
        // Which types are met from here, by how deep they are.
        let walk = |far: usize| {
            let mut met: HashMap<&str, usize> = HashMap::new();
            let mut next: Vec<&str> = vec![];
            for t in f.tools.iter().flat_map(|e| &e.apis) {
                t.inputs.iter().for_each(|(_, t)| names(t, &mut next));
                t.output.iter().for_each(|t| names(t, &mut next));
            }
            for deep in 0.. {
                if next.is_empty() {
                    break;
                }
                for n in std::mem::take(&mut next) {
                    let Some(d) = f.type_decl(n) else { continue };
                    let a_word = !d.choices.is_empty();
                    if met.contains_key(n) || (deep > far && !a_word) {
                        continue;
                    }
                    met.insert(n, if a_word { 0 } else { deep });
                    d.fields.iter().for_each(|(_, t)| names(t, &mut next));
                }
            }
            met
        };
        let all = walk(usize::MAX);
        let words = (all.keys()).filter(|n| f.type_decl(n).is_some_and(|d| !d.choices.is_empty()));
        let words = words.count();
        let within = |far: usize| all.values().filter(|deep| **deep <= far).count() - words;
        let deepest = all.values().max().copied().unwrap_or(0);
        if within(deepest) <= most {
            return None;
        }
        let far = (1..deepest).rev().find(|far| within(*far) <= most);
        let far = far.unwrap_or(1);
        let kept: HashSet<String> = walk(far).into_keys().map(String::from).collect();
        let known: HashSet<String> = f.types.iter().map(|t| t.name.clone()).collect();
        let less = known.len() - kept.len();
        self.types
            .retain(|_, line| its_name(line).is_none_or(|n| kept.contains(&n)));
        let mut json =
            |n: &str| (known.contains(n) && !kept.contains(n)).then(|| "Json".to_string());
        for line in self.types.values_mut() {
            *line = in_place(line, false, &mut json);
        }
        Some((far, less))
    }

    /// What is written so far, read back.
    fn so_far(&self, tools: &[(Option<String>, Vec<Tool>)]) -> Option<crate::ast::File> {
        let mut text = format!("api {} {{\n  url: \"https://service.example\"\n", self.set);
        for t in tools.iter().flat_map(|(_, all)| all) {
            text.push_str(&t.lines);
        }
        text.push_str("}\n");
        for t in self.types.values() {
            text.push_str(t);
        }
        crate::parser::parse_whole(&text, 0, None).ok()
    }

    /// Lets any other text stand where these tools answer one of a few. Gives
    /// whether there is one. What a request alone holds keeps to the words:
    /// of a type that is answered too, it has one of its own.
    fn open(&mut self, tools: &mut [(Option<String>, Vec<Tool>)]) -> bool {
        // Read back, for a shape that is sent and answered is written once.
        let Some(f) = self.so_far(tools) else {
            return false;
        };
        fn reach(f: &crate::ast::File, t: &Type, seen: &mut HashSet<String>) {
            match t {
                Type::List(t) | Type::Map(t) | Type::Optional(t) => reach(f, t, seen),
                Type::Named(n) if seen.insert(n.clone()) => {
                    for (_, t) in f.type_decl(n).into_iter().flat_map(|d| &d.fields) {
                        reach(f, t, seen);
                    }
                }
                _ => {}
            }
        }
        let mut seen = HashSet::new();
        let apis = f.tools.iter().flat_map(|e| &e.apis);
        for t in apis.filter_map(|t| t.output.as_ref()) {
            reach(&f, t, &mut seen);
        }
        let words = f.types.iter().filter(|t| !t.choices.is_empty());
        let named: Vec<String> = (words.map(|t| t.name.clone()))
            .filter(|n| seen.contains(n))
            .collect();
        // Which of them is met in what is only sent, and what it is there.
        let its = its_name;
        let mut met: HashSet<String> = HashSet::new();
        let mut find = |n: &str| {
            if named.iter().any(|x| x == n) {
                met.insert(n.to_string());
            }
            None
        };
        for line in self.types.values() {
            if its(line).is_some_and(|n| !seen.contains(&n)) {
                in_place(line, false, &mut find);
            }
        }
        for t in tools.iter().flat_map(|(_, all)| all) {
            in_place(&t.lines, true, &mut find);
        }
        let sent: HashMap<&String, String> = (named.iter())
            .filter(|n| met.contains(*n))
            .map(|n| (n, self.a_name(&format!("{n} input"))))
            .collect();
        let mut give = |n: &str| sent.get(&n.to_string()).cloned();
        for t in tools.iter_mut().flat_map(|(_, all)| all) {
            t.lines = in_place(&t.lines, true, &mut give);
        }
        for line in self.types.values_mut() {
            let Some(own) = its(line) else { continue };
            let untold = (self.untold.iter()).filter(|(t, _)| *t == own && seen.contains(t));
            for (_, field) in untold {
                let Some(at) = line.find(&format!("\n  {field}: ")) else {
                    continue;
                };
                let end = line[at + 1..].find('\n').map_or(line.len(), |n| at + 1 + n);
                if line[..end].ends_with(',') && !line[..end].ends_with("?,") {
                    line.insert(end - 1, '?');
                }
            }
            if !seen.contains(&own) {
                *line = in_place(line, false, &mut give);
            }
            if !named.contains(&own) {
                continue;
            }
            let held = give(&own).map(|name| line.replacen(&own, &name, 1));
            let apart = line.contains("\n  | ");
            let end = line.trim_end().len();
            line.insert_str(end, if apart { "\n  | Text" } else { " | Text" });
            if let Some(held) = held {
                line.push_str(&format!("\n{held}"));
            }
        }
        !named.is_empty()
    }

    /// The type of one that stands in a path, a query or a header, where a
    /// value is one line of text.
    fn in_a_line(&mut self, shape: &Value, near: &str) -> (String, bool) {
        match self.ty(shape, near) {
            (t, n) if matches!(t.as_str(), "Text" | "Int" | "Bool" | "Number") => (t, n),
            (t, n) if self.choices.values().any(|c| *c == t) => (t, n),
            (_, n) => ("Text".into(), n),
        }
    }
}

/// What a shape in one line is being written of: the shapes it stands in, by
/// where each is in the document, and how much was looked at.
#[derive(Default)]
struct Sketch {
    within: Vec<*const Value>,
    steps: usize,
}

/// Whether a shape in one line says one thing or another, outside its braces.
fn either_way(shape: &str) -> bool {
    let (mut deep, mut quoted) = (0i32, false);
    shape.chars().any(|c| {
        match c {
            '"' => quoted = !quoted,
            '{' | '(' | '[' if !quoted => deep += 1,
            '}' | ')' | ']' if !quoted => deep -= 1,
            _ => {}
        }
        c == '|' && deep == 0 && !quoted
    })
}

/// A type without the lists and maps it stands in.
fn bare(ty: &str) -> &str {
    let mut of = ty;
    while let Some(in_it) = of
        .strip_prefix("List<")
        .or_else(|| of.strip_prefix("Map<Text, "))
    {
        of = in_it;
    }
    of.trim_end_matches(['>', '?'])
}

/// The name of the type that is written there.
fn its_name(line: &str) -> Option<String> {
    let at = line.lines().find_map(|l| l.strip_prefix("type "))?;
    Some(at.split(' ').next().unwrap_or("").to_string())
}

/// The text with another name for each type that `of` gives one, where a type
/// is written: after a `:`, or inside `<…>`. Of a tool, what it takes only.
fn in_place(text: &str, tool: bool, of: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let (mut depth, mut before, mut taken) = (0usize, ' ', false);
    for line in text.split_inclusive('\n') {
        if taken || line.trim_start().starts_with("//") {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        while let Some(c) = rest.chars().next() {
            let long = match c {
                '"' => {
                    let mut far = false;
                    let end = rest.char_indices().skip(1).find(|(_, c)| {
                        let ends = *c == '"' && !far;
                        far = *c == '\\' && !far;
                        ends
                    });
                    end.map_or(rest.len(), |(i, _)| i + 1)
                }
                c if c.is_alphanumeric() || c == '_' => rest
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len()),
                c => c.len_utf8(),
            };
            let (word, after) = rest.split_at(long);
            let a_type = before == ':' || before == '<' || (before == ',' && depth > 0);
            match a_type.then(|| of(word)).flatten() {
                Some(name) => out.push_str(&name),
                None => out.push_str(word),
            }
            match c {
                '<' => depth += 1,
                '>' => depth = depth.saturating_sub(1),
                ')' if tool => {
                    taken = true;
                    out.push_str(after);
                    break;
                }
                _ => {}
            }
            if !c.is_whitespace() {
                before = c;
            }
            rest = after;
        }
    }
    out
}

/// The name of one item of what `near` names.
fn one_of(near: &str) -> String {
    match near.strip_suffix("ies") {
        Some(s) if !s.is_empty() => return format!("{s}y"),
        _ => {}
    }
    match near.strip_suffix('s') {
        Some(s) if s.len() > 2 && !s.ends_with('s') && !s.ends_with("statu") => s.to_string(),
        _ => format!("{near} item"),
    }
}

/// The form a value is written in and the limits it is held to, where nothing
/// said of it tells them: a service refuses a day that is written another
/// way, or a code of four letters where it takes three.
fn limits(v: &Value, says: &str) -> Option<String> {
    let low = says.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| low.contains(w));
    let is = |k: &str| {
        v["type"] == json!(k) || v["type"].as_array().is_some_and(|t| t.contains(&json!(k)))
    };
    let mut out: Vec<String> = vec![];
    // A day written out in its description shows how it is written.
    let digits: Vec<&str> = low.split(|c: char| !c.is_ascii_digit()).collect();
    let shown = (digits.windows(3)).any(|w| w[0].len() == 4 && w[1].len() == 2 && w[2].len() == 2);
    let dated = shown || has(&["8601", "3339", "yyyy", "unix", "epoch"]);
    match v["format"].as_str().unwrap_or("") {
        "date-time" if !dated => out.push("As 2026-03-04T05:06:07Z".into()),
        "date" if !dated => out.push("As 2026-03-04".into()),
        "uuid" if !has(&["uuid", "guid"]) => out.push("A UUID".into()),
        "byte" if !has(&["base64", "base 64", "base-64"]) => out.push("In base64".into()),
        _ => {}
    }
    let told = |n: &str| {
        low.split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
            .any(|w| w.trim_end_matches('.') == n)
    };
    let some = |k: &str| v[k].as_u64();
    if is("string") && v["enum"].is_null() {
        let (min, max) = (some("minLength").filter(|n| *n > 1), some("maxLength"));
        let max = max.filter(|n| *n <= 10_000 && !told(&n.to_string()));
        match (min, max) {
            (Some(a), Some(b)) if a == b => out.push(format!("{a} characters")),
            (Some(a), Some(b)) => out.push(format!("{a} to {b} characters")),
            (None, Some(1)) => out.push("One character".into()),
            (None, Some(b)) => out.push(format!("At most {b} characters")),
            (Some(a), None) if !told(&a.to_string()) => {
                out.push(format!("At least {a} characters"))
            }
            _ => {}
        }
        let like = v["pattern"].as_str().filter(|p| {
            // (One that any words fit tells nothing.)
            p.len() <= 40
                && ![".*", ".+", "\\S", "[^"].iter().any(|any| p.contains(any))
                && !says.contains(p)
                && !p.contains('`')
                && !p.chars().any(char::is_control)
        });
        if let Some(p) = like.filter(|_| out.is_empty() || v["format"].is_null()) {
            out.push(format!("Of the form `{p}`"));
        }
    }
    if is("integer") || is("number") {
        // The ends of what a machine's number holds are no limit.
        let end = |k: &str| {
            let n = v[k].as_f64().filter(|n| n.abs() < 2_147_483_647.0)?;
            Some((n, v[k].to_string()))
        };
        // `exclusiveMinimum: true` beside a `minimum`, or the number itself.
        let of = |k: &str, not: &str| {
            let alone = end(not).map(|(n, s)| (n, s, true));
            let with = end(k).map(|(n, s)| (n, s, v[not] == json!(true)));
            alone.or(with).filter(|(_, s, _)| !told(s))
        };
        let (lo, hi) = (
            of("minimum", "exclusiveMinimum"),
            of("maximum", "exclusiveMaximum"),
        );
        match (lo, hi) {
            (Some((_, a, false)), Some((_, b, false))) => out.push(format!("{a} to {b}")),
            (Some((_, a, x)), Some((_, b, y))) => {
                let (x, y) = (
                    if x { "Above" } else { "At least" },
                    if y { "below" } else { "at most" },
                );
                out.push(format!("{x} {a}, {y} {b}"));
            }
            (Some((_, a, true)), None) => out.push(format!("Above {a}")),
            (Some((n, a, false)), None) if n != 0.0 => out.push(format!("At least {a}")),
            (None, Some((_, b, y))) => {
                out.push(format!("{} {b}", if y { "Below" } else { "At most" }))
            }
            _ => {}
        }
    }
    if is("array") {
        let (min, max) = (some("minItems").filter(|n| *n > 1), some("maxItems"));
        let max = max.filter(|n| *n <= 10_000 && !told(&n.to_string()));
        match (min, max) {
            (Some(a), Some(b)) if a == b => out.push(format!("{a} of them")),
            (Some(a), Some(b)) => out.push(format!("{a} to {b} of them")),
            (None, Some(b)) => out.push(format!("At most {b} of them")),
            (Some(a), None) if !told(&a.to_string()) => out.push(format!("At least {a} of them")),
            _ => {}
        }
    }
    (!out.is_empty()).then(|| out.join(". "))
}

fn required(shape: &Value) -> HashSet<&str> {
    (shape["required"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect()
}

/// What a document says of a value, and what it is when nobody says it.
fn said_of(v: &Value, own: &Value, most: usize) -> String {
    let says = v["description"].as_str().or(own["description"].as_str());
    let mut says = words(says.unwrap_or(""), most);
    let usual = v.get("default").or(own.get("default"));
    if let Some(d) = usual.filter(|d| !d.is_null() && !d.is_object() && !d.is_array()) {
        let d = words(
            d.as_str().map_or(d.to_string(), str::to_string).as_str(),
            40,
        );
        if !d.is_empty() && !says.to_lowercase().contains("default") {
            let dot = if says.is_empty() || says.ends_with(['.', '…']) {
                ""
            } else {
                "."
            };
            let gap = if says.is_empty() { "" } else { " " };
            says.push_str(&format!("{dot}{gap}Default: {d}"));
        }
    }
    says
}

/// What of a document is wanted: an operation by its id, by the name its tool
/// has, by `GET /pets/{id}`, or every one with a tag, or under a path.
fn wanted(only: &[String], op: &Op, hit: &mut HashSet<usize>) -> bool {
    let whole = format!("{} {}", op.method, op.path);
    let mut any = only.is_empty();
    for (i, w) in only.iter().enumerate() {
        let w = w.trim();
        let begun = w.trim_end_matches('*');
        let under = w.starts_with('/')
            && (op.path == w
                || op.path.starts_with(begun) && begun.len() < w.len()
                || op
                    .path
                    .starts_with(&format!("{}/", w.trim_end_matches('/'))));
        let is = w == "all"
            || under
            || w == op.id
            || w == op.name
            || w.eq_ignore_ascii_case(&whole)
            || op.tags.iter().any(|t| t.eq_ignore_ascii_case(w));
        if is {
            hit.insert(i);
            any = true;
        }
    }
    any
}

/// One request the document describes.
struct Op<'a> {
    method: String,
    path: String,
    id: String,
    name: String,
    tags: Vec<String>,
    /// The path it is under, whose parameters it shares.
    item: &'a Value,
    op: &'a Value,
}

impl Op<'_> {
    /// Whether it is sent a body: a `DELETE` where its document says so.
    fn bodied(&self) -> bool {
        match self.method.as_str() {
            "GET" => false,
            "DELETE" => self.op["requestBody"].is_object(),
            _ => true,
        }
    }
}

fn operations(doc: &Value) -> Vec<Op<'_>> {
    let mut all = vec![];
    for (path, item) in doc["paths"].as_object().into_iter().flatten() {
        let item = follow(doc, item).map_or(item, |(v, _)| v);
        const KNOWN: [&str; 6] = ["get", "post", "put", "patch", "delete", RPC];
        // Those of a document of 3.2, by their methods' own names.
        let more = item["additionalOperations"].as_object();
        let more = more.into_iter().flatten().map(|(m, op)| (m.as_str(), op));
        let known = KNOWN.iter().map(|m| (*m, &item[*m]));
        for (method, op) in known.chain([("query", &item["query"])]).chain(more) {
            if !op.is_object() {
                continue;
            }
            let id = op["operationId"].as_str().unwrap_or("").to_string();
            let name = match id.is_empty() {
                false => snake(&id),
                // `GET /pets/{id}/toys`: `get_pets_toys`.
                true => {
                    let plain = path.split('/').filter(|p| !p.contains('{'));
                    let by = match path.ends_with('}') {
                        true => " by id",
                        false => "",
                    };
                    let way = plain.collect::<Vec<_>>().join(" ");
                    snake(&format!("{method} {way}{by}"))
                }
            };
            let tags = (op["tags"].as_array().into_iter().flatten())
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect();
            all.push(Op {
                method: method.to_uppercase(),
                path: path.clone(),
                id,
                name,
                tags,
                item,
                op,
            });
        }
    }
    let mut seen = HashSet::new();
    for o in &mut all {
        let first = o.name.clone();
        let mut n = 2;
        while !seen.insert(o.name.clone()) {
            o.name = format!("{first}_{n}");
            n += 1;
        }
    }
    all
}

/// The name of the set, of the title of the document: `Pet Store API` is
/// `pet_store`.
fn set_name(doc: &Value) -> String {
    let title = doc["info"]["title"].as_str().unwrap_or("");
    let first = title.split(" - ").next().unwrap_or(title);
    let plain = snake(first);
    let small = |w: &&str| {
        !matches!(
            *w,
            "" | "api"
                | "apis"
                | "rest"
                | "the"
                | "openapi"
                | "swagger"
                | "public"
                | "web"
                | "service"
                | "for"
                | "of"
                | "documentation"
                | "docs"
                | "specification"
                | "spec"
        ) && !w
            .trim_start_matches('v')
            .chars()
            .all(|c| c.is_ascii_digit())
    };
    let all: Vec<&str> = plain.split('_').filter(small).take(3).collect();
    match all.is_empty() {
        true => "service".into(),
        false => crate::tools_add::program_name(&all.join("_")),
    }
}

impl Writer<'_> {
    /// One operation as a tool, or why there is none.
    fn tool(&mut self, o: &Op) -> Result<Tool, String> {
        let mut inputs: Vec<Input> = vec![];
        // What stands after a `#` tells one request of a document from another
        // at the same address, and is not sent.
        let mut path = o.path.split('#').next().unwrap_or("").to_string();
        let mut fixed: Vec<(String, String)> = vec![];
        // What it takes beside its body: its own, then those of its path.
        let mut params: Vec<Value> = vec![];
        for from in [&o.op["parameters"], &o.item["parameters"]] {
            for p in from.as_array().into_iter().flatten() {
                let Some((p, _)) = follow(self.doc, p) else {
                    return Err("one of its parameters is in another document".into());
                };
                if !(params.iter()).any(|q| q["name"] == p["name"] && q["in"] == p["in"]) {
                    params.push(p.clone());
                }
            }
        }
        let mut in_path = HashSet::new();
        self.queries = (params.iter())
            .filter(|p| p["in"] == json!("query"))
            .filter_map(|p| p["name"].as_str().map(String::from))
            .collect();
        // `/search?query={query}`, with `query` a parameter of the query: it is
        // sent once.
        if let Some((at, asks)) = path.split_once('?').filter(|_| !self.all) {
            let own = |pair: &&str| match pair.split_once('=') {
                Some((k, v)) => !(v.contains('{') && self.queries.contains(k)),
                None => true,
            };
            let rest: Vec<&str> = asks.split('&').filter(own).collect();
            path = match rest.is_empty() {
                true => at.to_string(),
                false => format!("{at}?{}", rest.join("&")),
            };
        }
        for p in &params {
            let name = p["name"].as_str().unwrap_or("");
            // One of no name, and one for a place that the path has not.
            let nowhere = match p["in"] == json!("path") {
                true => !path.contains(&format!("{{{name}}}")),
                false => name.trim().is_empty(),
            };
            if nowhere && !self.all {
                continue;
            }
            let must = p["required"] == json!(true);
            let shape = &p["schema"];
            let own = follow(self.doc, shape).map_or(shape, |(v, _)| v);
            let says = self.told(p, own);
            let near = format!("{} {name}", o.name);
            // One word is all that it may be, and it has to be there.
            let only = match &own["enum"].as_array().map(|a| &a[..]) {
                Some([Value::String(w)]) if must && !self.all => Some(w.as_str()),
                _ => own["const"].as_str().filter(|_| must && !self.all),
            };
            let plain = |w: &str| {
                let fine = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
                !w.is_empty() && w.chars().all(fine)
            };
            // `?q={query}`, and `query` is said to be of the query.
            let hole = format!("{{{name}}}");
            let asks = path.split_once('?').is_some_and(|(_, q)| q.contains(&hole));
            match p["in"].as_str().unwrap_or("") {
                place if place == "path" || (place == "query" && asks && !self.all) => {
                    let (ty, _) = self.in_a_line(shape, &near);
                    let its = free(&inputs, name, "path", self.door);
                    path = path.replace(&format!("{{{name}}}"), &format!("{{{its}}}"));
                    in_path.insert(its.clone());
                    inputs.push(Input {
                        name: its,
                        ty,
                        sent: String::new(),
                        may_miss: false,
                        says,
                    });
                }
                // The key is the engine's to give.
                "query" if self.door.query.as_deref() == Some(name) => {}
                "query" if only.is_some_and(plain) && plain(name) => {
                    let joined = if path.contains('?') { '&' } else { '?' };
                    path.push_str(&format!("{joined}{name}={}", only.unwrap_or("")));
                }
                "query" => self.asked(o, p, name, must, says, &mut inputs),
                "header" => {
                    let low = name.to_ascii_lowercase();
                    if crate::parser::a_header_of_ours(&low)
                        || matches!(low.as_str(), "accept" | "user-agent" | "accept-encoding")
                        || (self.door.headers.iter()).any(|h| h.eq_ignore_ascii_case(name))
                        || !crate::endpoint::header_name(name)
                    {
                        continue;
                    }
                    if let Some(w) = only.filter(|w| w.chars().all(|c| matches!(c, ' '..='~'))) {
                        fixed.push((name.to_string(), w.to_string()));
                        continue;
                    }
                    let (ty, null) = self.in_a_line(shape, &near);
                    inputs.push(Input {
                        name: free(&inputs, name, "header", self.door),
                        ty: mark(ty, null || !must),
                        sent: format!(" as header {}", quoted(name)),
                        may_miss: !must,
                        says,
                    });
                }
                "cookie" if self.door.cookie.as_deref() == Some(name) => {}
                "cookie" if crate::endpoint::cookie_name(name) => {
                    let (ty, null) = self.in_a_line(shape, &near);
                    inputs.push(Input {
                        name: free(&inputs, name, "cookie", self.door),
                        ty: mark(ty, null || !must),
                        sent: format!(" as cookie {}", quoted(name)),
                        may_miss: !must,
                        says,
                    });
                }
                "cookie" if must => {
                    return Err(format!(
                        "it wants a cookie of no name that one can have, `{name}`"
                    ))
                }
                _ => {}
            }
        }
        // A path may name what the document never says.
        let named: Vec<String> = (path.split('{').skip(1))
            .map(|p| p.split('}').next().unwrap_or("").to_string())
            .collect();
        for name in named {
            let there = |i: &Input| self.all && i.name == name && i.sent.is_empty();
            if in_path.contains(&name) || inputs.iter().any(there) {
                continue;
            }
            let its = free(&inputs, &name, "path", self.door);
            path = path.replace(&format!("{{{name}}}"), &format!("{{{its}}}"));
            inputs.push(Input {
                name: its,
                ty: "Text".into(),
                sent: String::new(),
                may_miss: false,
                says: String::new(),
            });
        }
        let bodied = o.bodied();
        let mut after = String::new();
        if o.op["requestBody"].is_object() && bodied {
            let before = inputs.len();
            after = self.body(o, &mut inputs)?;
            if after.is_empty() && o.method == "DELETE" && inputs.len() > before {
                after = " as json".into();
            }
        }
        // None that the document tells of: a service may refuse the `{}` that
        // stands for nothing.
        let told = follow(self.doc, &o.op["requestBody"])
            .is_some_and(|(b, _)| b["content"].as_object().is_some_and(|c| !c.is_empty()));
        if !told && matches!(o.method.as_str(), "POST" | "PUT" | "PATCH") {
            after = " body none".into();
        }
        if bodied && after.starts_with(" body ") {
            // The others go in the address by themselves then.
            for i in inputs.iter_mut() {
                if let Some(name) = i.sent.strip_prefix(" as query ") {
                    i.sent = match name == quoted(&i.name) {
                        true => String::new(),
                        false => format!(" as {name}"),
                    };
                }
            }
        }
        let gives = match self.answer(o) {
            // A call that has nothing to answer.
            _ if o.method == "RPC" && o.op["responses"]["204"].is_object() => String::new(),
            gives => format!(" -> {gives}"),
        };
        let reads = match o.op["x-reads"] == json!(true) {
            true => "reads ",
            false => "",
        };
        // What must be said comes first, and what its address names before all.
        let there = |i: &Input| path.contains(&format!("{{{}}}", i.name));
        inputs.sort_by_key(|i| (i.may_miss, !there(i)));
        let says = {
            let of = |k: &str| words(o.op[k].as_str().unwrap_or(""), 240);
            let (short, long) = (of("summary"), of("description"));
            let mut says = match (short.is_empty(), long.is_empty()) {
                (true, true) if o.method == "RPC" => {
                    let said = o.name.replace('_', " ");
                    let first = said.chars().next().map(|c| c.to_uppercase().to_string());
                    format!(
                        "{}{}.",
                        first.unwrap_or_default(),
                        said.get(1..).unwrap_or("")
                    )
                }
                (true, true) => format!("{} {}", o.method, o.path.replace(['{', '}'], "")),
                (true, false) => long,
                (false, _) if long.len() > short.len() && long.starts_with(&short) => long,
                (false, false) if short.len() + long.len() < 240 && short != long => {
                    let dot = if short.ends_with(['.', '!', '?']) {
                        ""
                    } else {
                        "."
                    };
                    format!("{short}{dot} {long}")
                }
                (false, _) => short,
            };
            if o.op["deprecated"] == json!(true) {
                says = format!("Deprecated. {says}");
            }
            says
        };
        let name = &o.name;
        let verb = match o.method.as_str() {
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "RPC" => o.method.to_ascii_lowercase(),
            other => format!("method {}", quoted(other)),
        };
        if let Some(kind) = self.asks_for(o).filter(|_| !after.starts_with(" as xml")) {
            fixed.push(("Accept".into(), kind));
        }
        let heads: Vec<String> = (fixed.iter())
            .map(|(k, v)| format!("{}: {}", quoted(k), quoted(v)))
            .collect();
        if !heads.is_empty() {
            after.push_str(&format!(" headers {{ {} }}", heads.join("  ")));
        }
        let request = format!("{verb} {}{after}", quoted(&path));
        let one = |i: &Input| {
            let usual = if i.may_miss { " = none" } else { "" };
            format!("{}: {}{}{usual}", i.name, i.ty, i.sent)
        };
        let plain: Vec<String> = inputs.iter().map(one).collect();
        let flat = plain.join(", ");
        let quiet = inputs.iter().all(|i| i.says.is_empty());
        let mut lines = match quiet && flat.len() + name.len() < 70 {
            true => format!("  tool {name}({flat}){gives}\n"),
            false => {
                let mut l = format!("  tool {name}(\n");
                for (i, said) in inputs.iter().zip(&plain) {
                    if !i.says.is_empty() {
                        l.push_str(&format!("    /// {}\n", i.says));
                    }
                    l.push_str(&format!("    {said},\n"));
                }
                l.push_str(&format!("  ){gives}\n"));
                l
            }
        };
        lines.push_str(&format!("    {reads}{request} {}\n", quoted(&says)));
        Ok(Tool {
            name: name.clone(),
            lines,
        })
    }

    /// One of a query: as an input, or as one for each of its fields.
    fn asked(
        &mut self,
        o: &Op,
        p: &Value,
        name: &str,
        must: bool,
        says: String,
        inputs: &mut Vec<Input>,
    ) {
        self.asking += 1;
        self.asked_here(o, p, name, must, says, inputs);
        self.asking -= 1;
    }

    fn asked_here(
        &mut self,
        o: &Op,
        p: &Value,
        name: &str,
        must: bool,
        says: String,
        inputs: &mut Vec<Input>,
    ) {
        let bodied = o.bodied();
        let sent = |its: &str, called: &str| match (bodied, its == called) {
            (true, _) => format!(" as query {}", quoted(called)),
            (false, true) => String::new(),
            (false, false) => format!(" as {}", quoted(called)),
        };
        let near = format!("{} {name}", o.name);
        let any = p["content"].as_object().and_then(|c| c.values().next());
        if any.is_some() {
            // Said in the address as the JSON it is.
            let its = free(inputs, name, "query", self.door);
            inputs.push(Input {
                sent: sent(&its, name),
                name: its,
                ty: mark("Json".into(), !must),
                may_miss: !must,
                says,
            });
            return;
        }
        let shape = &p["schema"];
        let own = follow(self.doc, shape).map_or(shape, |(v, _)| v);
        let whole = self.joined(own, 0);
        let several = whole["type"] == json!("array") || whole["items"].is_object();
        let style = p["style"].as_str().unwrap_or("form");
        let apart = match &p["explode"] {
            Value::Bool(b) => *b,
            _ => style == "form",
        };
        // A value, or a range of them: `created=…`, or `created[gte]=…`.
        let ways = (whole["anyOf"].as_array().or(whole["oneOf"].as_array()))
            .filter(|_| style == "deepObject" && !self.all && self.asking < 8);
        if let Some(ways) = ways {
            let ways: Vec<Value> = (ways.iter())
                .filter_map(|w| follow(self.doc, w).map(|(v, _)| self.joined(v, 0)))
                .collect();
            let (of_fields, plain): (Vec<Value>, Vec<Value>) =
                (ways.into_iter()).partition(|w| w["properties"].is_object());
            if of_fields.len() == 1 && plain.len() < 2 {
                for shape in plain.into_iter().chain(of_fields) {
                    let one = json!({"style": style, "explode": p["explode"], "schema": shape});
                    let says = match shape["properties"].is_object() {
                        true => String::new(),
                        false => says.clone(),
                    };
                    self.asked(o, &one, name, false, says, inputs);
                }
                return;
            }
        }
        if let Some(fields) = whole["properties"].as_object().filter(|f| !f.is_empty()) {
            // `filter[name]=…`, or its fields by their own names.
            let needed = required(&whole);
            for (k, v) in fields {
                let called = match style {
                    "deepObject" => format!("{name}[{k}]"),
                    _ => k.clone(),
                };
                // One of no name; or of a name that another has there.
                if !self.all && (k.trim().is_empty() || !self.queries.insert(called.clone())) {
                    continue;
                }
                let must = must && needed.contains(k.as_str());
                // One inside another: `transitions[paid_at][gte]=…`.
                let own = follow(self.doc, v).map_or(v, |(v, _)| v);
                let deeper = own["properties"].is_object()
                    || own["type"] == json!("array")
                    || own["anyOf"].is_array()
                    || own["oneOf"].is_array();
                // (A record may hold itself.)
                let goes_on = self.asking < 5 && called.len() < 200;
                if deeper && style == "deepObject" && !self.all && goes_on {
                    let one = json!({"style": style, "explode": true, "schema": own});
                    self.asked(o, &one, &called, must, self.told(v, own), inputs);
                    continue;
                }
                let (ty, null) = self.in_a_line(v, &format!("{near} {k}"));
                let long = format!("{name} {k}");
                let its = free(
                    inputs,
                    if style == "deepObject" { &long } else { k },
                    "query",
                    self.door,
                );
                let of = follow(self.doc, v).map_or(v, |(v, _)| v);
                inputs.push(Input {
                    sent: sent(&its, &called),
                    name: its,
                    ty: mark(ty, null || !must),
                    may_miss: !must,
                    says: self.told(v, of),
                });
            }
            return;
        }
        let its = free(inputs, name, "query", self.door);
        let (ty, null, says) = match several {
            true if apart || style == "deepObject" => {
                let (ty, _) = self.in_a_line(&whole["items"], &one_of(&near));
                (format!("List<{ty}>"), false, says)
            }
            true => {
                let by = match style {
                    "spaceDelimited" => "spaces",
                    "pipeDelimited" => "`|`",
                    _ => "commas",
                };
                let dot = if says.is_empty() || says.ends_with(['.', '…']) {
                    ""
                } else {
                    "."
                };
                let gap = if says.is_empty() { "" } else { " " };
                (
                    "Text".into(),
                    false,
                    format!(
                        "{says}{dot}{gap}Several, with {by} between them{}",
                        self.few(&whole["items"])
                    ),
                )
            }
            false => {
                let (ty, null) = self.in_a_line(shape, &near);
                (ty, null, says)
            }
        };
        // (Which name each of a list has there, the style of an object says.)
        let called = match several && style == "deepObject" {
            true => format!("{name}[]"),
            false => name.to_string(),
        };
        // A field that two of its forms have.
        let place = [" as query ", " as "].map(|p| format!("{p}{}", quoted(&called)));
        if !self.all && self.asking > 1 && inputs.iter().any(|i| place.contains(&i.sent)) {
            return;
        }
        inputs.push(Input {
            sent: sent(&its, &called),
            name: its,
            ty: mark(ty, null || !must),
            may_miss: !must,
            says,
        });
    }

    /// `: one, two or three`: the words that each of several is one of.
    fn few(&self, item: &Value) -> String {
        let own = follow(self.doc, item).map_or(item, |(v, _)| v);
        let all = own["enum"].as_array().into_iter().flatten();
        let all: Vec<&str> = all.filter_map(Value::as_str).collect();
        let long: usize = all.iter().map(|w| w.len() + 2).sum();
        match all.is_empty() || long > 400 {
            true => String::new(),
            false => format!(": {}", words(&all.join(", "), 400)),
        }
    }

    /// Whether a list stands anywhere in this.
    fn lists(&self, v: &Value, deep: usize) -> bool {
        let Some((v, _)) = follow(self.doc, v).filter(|_| deep < 12) else {
            return false;
        };
        let of = |k: &str| (v[k].as_array().into_iter().flatten()).any(|v| self.lists(v, deep + 1));
        v["type"] == json!("array")
            || v["items"].is_object()
            || (v["properties"].as_object().into_iter().flatten())
                .any(|(_, v)| self.lists(v, deep + 1))
            || of("anyOf")
            || of("oneOf")
            || of("allOf")
    }

    /// The body of a request: its fields as inputs, or one input that is the
    /// whole of it. What is written after the path.
    fn body(&mut self, o: &Op, inputs: &mut Vec<Input>) -> Result<String, String> {
        let Some((body, _)) = follow(self.doc, &o.op["requestBody"]) else {
            return Err("its body is in another document".into());
        };
        let all = body["content"].as_object().filter(|c| !c.is_empty());
        let Some(all) = all else {
            return Ok(String::new());
        };
        let of = |like: &dyn Fn(&str) -> bool| all.iter().find(|(k, _)| like(k));
        let json_one = of(&is_json);
        let form = of(&|k| k.starts_with("application/x-www-form-urlencoded"));
        let parts = of(&|k| k.starts_with("multipart/form-data"));
        let says = |own: &Value| said_of(body, own, 160);
        let door = self.door.clone();
        let whole = |inputs: &mut Vec<Input>, ty: String, own: &Value| {
            let name = free(inputs, "payload", "body", &door);
            inputs.push(Input {
                name: name.clone(),
                ty,
                sent: String::new(),
                may_miss: false,
                says: says(own),
            });
            format!(" body {name}")
        };
        let xml = of(&crate::xml::values::is_its_type);
        let (kind, held) = match json_one.or(form).or(parts) {
            Some(x) => x,
            None => {
                if let Some((kind, held)) = xml {
                    return Ok(self.xml_body(o, body, kind, &held["schema"], inputs));
                }
                // Its type as the document says it, where that is one type
                // and not the one it has by itself.
                let as_said = |k: &str, usual: &str| match k.contains('*') || k.starts_with(usual) {
                    true => String::new(),
                    false => format!(" as {}", quoted(k)),
                };
                if let Some((k, _)) = of(&|k| k.starts_with("text/")) {
                    let body = whole(inputs, "Text".into(), &Value::Null);
                    return Ok(format!("{body}{}", as_said(k, "text/plain")));
                }
                let raw = |k: &str| {
                    ["application/octet-stream", "image/", "audio/", "video/"]
                        .iter()
                        .any(|p| k.starts_with(p))
                        || matches!(k, "application/pdf" | "application/zip")
                };
                if let Some((k, _)) = of(&raw) {
                    let body = whole(inputs, "File".into(), &Value::Null);
                    // (Of several, the file's own.)
                    let one = if all.len() == 1 {
                        as_said(k, "\0")
                    } else {
                        String::new()
                    };
                    return Ok(format!("{body}{one}"));
                }
                let kinds: Vec<&str> = all.keys().map(String::as_str).collect();
                return Err(format!("its body is {}", kinds.join(" or ")));
            }
        };
        let in_parts = json_one.is_none() && form.is_none();
        let shape = &held["schema"];
        let (own, named) = follow(self.doc, shape).unwrap_or((shape, None));
        // A field of a shape that has a name is named after it.
        let near = named.unwrap_or(&o.name).to_string();
        self.sending = true;
        let joined = self.joined(own, 0);
        let fields = (joined["properties"].as_object())
            .filter(|f| !f.is_empty() && joined["oneOf"].is_null() && joined["anyOf"].is_null());
        let done = (|| {
            let Some(fields) = fields else {
                if in_parts {
                    return Err(format!("its body is {kind}, and its fields are not said"));
                }
                if json_one.is_none() {
                    let body = whole(inputs, "Map<Text, Text>".into(), own);
                    return Ok(format!("{body} as form"));
                }
                let (ty, _) = self.ty(shape, &format!("{} body", o.name));
                // A text that is sent as JSON is in quotes there.
                let quotes = ty == "Text" && kind.contains("json");
                let ty = if quotes { "Json".into() } else { ty };
                let shown = self.shown(says(own), own, &ty);
                let sent = whole(inputs, ty, own);
                if let Some(i) = inputs.last_mut() {
                    i.says = shown;
                }
                return Ok(sent);
            };
            let must = required(&joined);
            // Many a document names the fields that must be there, and never
            // says that the body must: they are needed all the same.
            let whole_may_miss = match self.all {
                true => body["required"] != json!(true),
                false => body["required"] == json!(false),
            };
            let may_miss_all = whole_may_miss && json_one.is_some();
            for (k, v) in fields {
                if !self.goes(v) || k.trim().is_empty() {
                    continue;
                }
                let (ty, null) = self.ty(v, &format!("{near} {k}"));
                // An older way to say that a part is a file.
                let of = follow(self.doc, v).map_or(v, |(v, _)| v);
                let raw = in_parts
                    && (of["contentMediaType"].is_string() || of["contentEncoding"].is_string());
                let ty = if raw { "File".to_string() } else { ty };
                let must = must.contains(k.as_str()) && !may_miss_all && !self.not_needed(v);
                let its = free(inputs, k, "body", self.door);
                let shown = self.shown(self.told(v, of), of, &ty);
                inputs.push(Input {
                    sent: match its == *k {
                        true => String::new(),
                        false => format!(" as {}", quoted(k)),
                    },
                    name: its,
                    ty: mark(ty, null || !must),
                    may_miss: !must,
                    says: shown,
                });
            }
            // `items[]=a&items[]=b`, where it says that a list goes so.
            let brackets = json_one.is_none()
                && fields.iter().any(|(k, v)| {
                    held["encoding"][k]["style"] == json!("deepObject") && self.lists(v, 0)
                });
            let a_file = inputs.iter().any(|i| i.ty == "File" && !i.may_miss);
            Ok(match (in_parts, json_one.is_none()) {
                (true, _) if brackets && a_file => " as form[]".into(),
                (true, _) => " as parts".into(),
                (_, true) if brackets => " as form[]".into(),
                (_, true) => " as form".into(),
                _ => String::new(),
            })
        })();
        self.sending = false;
        done
    }

    /// The body of a request that is XML: its fields as the elements and
    /// attributes of one, where an input can say its name there; else the
    /// document itself, a text.
    fn xml_body(
        &mut self,
        o: &Op,
        body: &Value,
        kind: &str,
        shape: &Value,
        inputs: &mut Vec<Input>,
    ) -> String {
        let (own, named) = follow(self.doc, shape).unwrap_or((shape, None));
        let near = named.unwrap_or(&o.name).to_string();
        let joined = self.joined(own, 0);
        let root = own["xml"]["name"].as_str().or(named).unwrap_or("");
        let fields = joined["properties"]
            .as_object()
            .filter(|f| !f.is_empty() && joined["oneOf"].is_null() && joined["anyOf"].is_null());
        // What it is called there, when an input can say it.
        let called = |v: &Value, k: &str| -> Option<String> {
            let own = follow(self.doc, v).map_or(v, |(v, _)| v);
            let xml = match &v["xml"] {
                Value::Null => &own["xml"],
                xml => xml,
            };
            if xml["prefix"].is_string() || xml["namespace"].is_string() {
                return None;
            }
            let name = xml["name"].as_str().unwrap_or(k);
            if own["type"] == json!("array") || own["items"].is_object() {
                let items = follow(self.doc, &own["items"]).map_or(&own["items"], |(v, _)| v);
                let each = items["xml"]["name"].as_str().unwrap_or(k);
                let plain = xml["wrapped"] != json!(true) && self.plain_xml(items, 1);
                return plain.then(|| each.to_string());
            }
            if xml["attribute"] == json!(true) {
                return Some(format!("@{name}"));
            }
            self.plain_xml(own, 1).then(|| name.to_string())
        };
        let ready = !own["xml"]["namespace"].is_string()
            && !own["xml"]["prefix"].is_string()
            && crate::xml::values::a_name(root);
        let names: Option<Vec<(String, String)>> = fields.filter(|_| ready).and_then(|f| {
            f.iter()
                .filter(|(k, v)| self.goes(v) && !k.trim().is_empty())
                .map(|(k, v)| Some((k.clone(), called(v, k)?)))
                .collect()
        });
        let (Some(names), Some(fields)) = (names, fields) else {
            let name = free(inputs, "payload", "body", self.door);
            let mut says = said_of(body, own, 160);
            let mut like = String::new();
            let root = if root.is_empty() { "…" } else { root };
            self.xml_like(root, own, 0, &mut like);
            if like.chars().count() > 400 {
                like = like.chars().take(400).chain(['…']).collect();
            }
            if !says.is_empty() {
                let end = if says.ends_with(['.', '…']) {
                    " "
                } else {
                    ". "
                };
                says.push_str(end);
            }
            says.push_str(&format!("The document, in XML: {like}"));
            inputs.push(Input {
                name: name.clone(),
                ty: "Text".into(),
                sent: String::new(),
                may_miss: false,
                says,
            });
            return format!(" body {name} as {}", quoted(kind));
        };
        let must = required(&joined);
        self.sending = true;
        for (k, said) in names {
            let v = &fields[&k];
            let (ty, null) = self.ty(v, &format!("{near} {k}"));
            let must = must.contains(k.as_str()) && !self.not_needed(v);
            let its = free(inputs, &k, "body", self.door);
            let of = follow(self.doc, v).map_or(v, |(v, _)| v);
            inputs.push(Input {
                sent: match its == said {
                    true => String::new(),
                    false => format!(" as {}", quoted(&said)),
                },
                name: its,
                ty: mark(ty, null || !must),
                may_miss: !must,
                says: self.told(v, of),
            });
        }
        self.sending = false;
        format!(" as xml {}", quoted(root))
    }

    /// Whether a value of a shape is written in XML under the names that its
    /// fields have in it, none of them an attribute or in an element of its
    /// own.
    fn plain_xml(&self, shape: &Value, deep: usize) -> bool {
        self.xml_as(shape, deep, false, &mut HashSet::new())
    }

    /// The same, or (`read`) whether it is read so: an attribute is a field
    /// then, and what stands before a `:` is passed over.
    fn xml_as(
        &self,
        shape: &Value,
        deep: usize,
        read: bool,
        had: &mut HashSet<*const Value>,
    ) -> bool {
        let own = follow(self.doc, shape).map_or(shape, |(v, _)| v);
        // A shape may hold itself, and many others the same one.
        if deep > 12 || !had.insert(own as *const Value) {
            return true;
        }
        let whole = self.joined(own, 0);
        let fields = whole["properties"].as_object();
        fields.into_iter().flatten().all(|(k, v)| {
            let own = follow(self.doc, v).map_or(v, |(v, _)| v);
            let xml = match &v["xml"] {
                Value::Null => &own["xml"],
                xml => xml,
            };
            let same = |x: &Value| x["name"].as_str().is_none_or(|n| n == k);
            let marked = xml["prefix"].is_string() || xml["namespace"].is_string();
            if !read && (marked || xml["attribute"] == json!(true)) {
                return false;
            }
            if own["type"] == json!("array") || own["items"].is_object() {
                let items = follow(self.doc, &own["items"]).map_or(&own["items"], |(v, _)| v);
                return xml["wrapped"] != json!(true)
                    && same(&items["xml"])
                    && self.xml_as(items, deep + 1, read, had);
            }
            same(xml) && self.xml_as(own, deep + 1, read, had)
        })
    }

    /// `<order id="…"><line>…</line></order>`: how a document of a shape
    /// looks.
    fn xml_like(&self, name: &str, shape: &Value, deep: usize, out: &mut String) {
        let own = follow(self.doc, shape).map_or(shape, |(v, _)| v);
        let whole = self.joined(own, 0);
        let fields = whole["properties"].as_object().filter(|f| !f.is_empty());
        let xml = |v: &Value| -> Value {
            let own = follow(self.doc, v).map_or(v, |(v, _)| v);
            match &v["xml"] {
                Value::Null => own["xml"].clone(),
                xml => xml.clone(),
            }
        };
        let with = |x: &Value, name: &str| match x["prefix"].as_str() {
            Some(p) if !p.is_empty() => format!("{p}:{name}"),
            _ => name.to_string(),
        };
        let mine = xml(shape);
        let name = with(&mine, mine["name"].as_str().unwrap_or(name));
        out.push_str(&format!("<{name}"));
        if let Some(at) = mine["namespace"].as_str() {
            let prefix = mine["prefix"].as_str().filter(|p| !p.is_empty());
            let prefix = prefix.map(|p| format!(":{p}")).unwrap_or_default();
            out.push_str(&format!(" xmlns{prefix}='{at}'"));
        }
        let Some(fields) = fields.filter(|_| deep < 5 && out.len() < 2000) else {
            out.push_str(&format!(">…</{name}>"));
            return;
        };
        for (k, v) in fields {
            let x = xml(v);
            if x["attribute"] == json!(true) {
                let k = with(&x, x["name"].as_str().unwrap_or(k));
                out.push_str(&format!(" {k}='…'"));
            }
        }
        out.push('>');
        for (k, v) in fields {
            let x = xml(v);
            if x["attribute"] == json!(true) {
                continue;
            }
            let own = follow(self.doc, v).map_or(v, |(v, _)| v);
            if own["type"] == json!("array") || own["items"].is_object() {
                let around = with(&x, x["name"].as_str().unwrap_or(k));
                let wrapped = x["wrapped"] == json!(true);
                if wrapped {
                    out.push_str(&format!("<{around}>"));
                }
                let each = if wrapped { &around } else { k };
                self.xml_like(each, &own["items"], deep + 1, out);
                if wrapped {
                    out.push_str(&format!("</{around}>"));
                }
            } else {
                self.xml_like(k, v, deep + 1, out);
            }
        }
        out.push_str(&format!("</{name}>"));
    }

    /// The type of an answer in XML: that of its shape where its fields are
    /// found under their names, else what the document holds.
    fn xml_answer(&mut self, o: &Op, shape: &Value) -> String {
        let own = follow(self.doc, shape).map_or(shape, |(v, _)| v);
        let whole = self.joined(own, 0);
        let fields = whole["properties"]
            .as_object()
            .is_some_and(|f| !f.is_empty());
        let one = whole["oneOf"].is_null() && whole["anyOf"].is_null();
        if fields && one && self.xml_as(own, 0, true, &mut HashSet::new()) {
            let (ty, null) = self.ty(shape, &format!("{} answer", o.name));
            return mark(ty, null);
        }
        match fields {
            true => "Json".into(),
            false => "Text".into(),
        }
    }

    /// The type of what an operation answers.
    /// What its request says that it takes for an answer, where the document
    /// has an answer that is not `application/json`, which is asked for by
    /// itself: `application/vnd.shop.v2+json`, a page, a document in XML.
    fn asks_for(&self, o: &Op) -> Option<String> {
        if o.method == "RPC" {
            return None;
        }
        let all = o.op["responses"].as_object()?;
        // (`default` is an answer where no other is.)
        let any = all.keys().any(|k| k.starts_with('2'));
        let good = (all.iter()).filter(|(k, _)| k.starts_with('2') || (!any && *k == "default"));
        let good = good.filter_map(|(_, r)| follow(self.doc, r));
        let kinds: Vec<&String> = (good.map(|(r, _)| &r["content"]))
            .find_map(|c| c.as_object().filter(|c| !c.is_empty()))?
            .keys()
            .collect();
        let bare = |k: &str| {
            k.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        };
        if (kinds.iter()).any(|k| matches!(&*bare(k), "application/json" | "*/*" | "application/*"))
        {
            return None;
        }
        let first = |of: &dyn Fn(&str) -> bool| kinds.iter().find(|k| of(k)).map(|k| k.to_string());
        let kind = first(&is_json)
            .or_else(|| first(&crate::xml::values::is_its_type))
            // (A file is asked for as whatever it is.)
            .or_else(|| first(&|k| k.starts_with("text/")).filter(|k| kinds[0] == k))?;
        kind.chars().all(|c| matches!(c, ' '..='~')).then_some(kind)
    }

    fn answer(&mut self, o: &Op) -> String {
        let all = o.op["responses"].as_object();
        let good = |k: &str| k.starts_with('2') || k == "default";
        let mut good: Vec<(&String, &Value)> =
            all.into_iter().flatten().filter(|(k, _)| good(k)).collect();
        good.sort_by_key(|(k, _)| (*k == "default", (*k).clone()));
        for (code, r) in good {
            // What it says of its failures is no answer.
            if code == "default" && all.is_some_and(|a| a.keys().any(|k| k.starts_with('2'))) {
                break;
            }
            let Some((r, _)) = follow(self.doc, r) else {
                return "Json".into();
            };
            let Some(kinds) = r["content"].as_object().filter(|c| !c.is_empty()) else {
                continue;
            };
            if let Some((_, held)) = kinds.iter().find(|(k, _)| is_json(k)) {
                let shape = &held["schema"];
                let empty = shape.as_object().is_none_or(|s| s.is_empty());
                if empty {
                    return mark("Json".into(), !self.held);
                }
                let (ty, null) = self.ty(shape, &format!("{} answer", o.name));
                return mark(ty, null);
            }
            let kind = kinds.keys().next().map_or("", String::as_str);
            if let Some((_, held)) =
                (kinds.iter()).find(|(k, _)| crate::xml::values::is_its_type(k))
            {
                return self.xml_answer(o, &held["schema"]);
            }
            return match kind {
                k if k.starts_with("text/") => "Text",
                k if k.starts_with("image/") => "Image",
                k if k.starts_with("audio/") => "Audio",
                k if k.starts_with("video/") => "Video",
                "application/pdf" => "Document",
                _ => "File",
            }
            .into();
        }
        "Text".into()
    }
}

/// Whether one of several shapes only says that the value may be `null`. A
/// document of a version that has no such type writes a record of nothing
/// (`{ type: object, nullable: true }`, as all of Microsoft's do).
fn only_null(v: &Value) -> bool {
    if v["type"] == json!("null") || v["enum"] == json!([null]) {
        return true;
    }
    let plain = |(k, v): (&String, &Value)| match k.as_str() {
        "nullable" | "description" | "title" => true,
        "type" => *v == json!("object"),
        _ => false,
    };
    v["nullable"] == json!(true) && v.as_object().is_some_and(|o| o.iter().all(plain))
}

/// A record without the rules that tell which of its fields go together
/// (`anyOf: [{ required: [a] }, { required: [b] }]`): they are no shapes of
/// their own, and the service holds what it is sent to them.
fn without_rules(v: &Value) -> std::borrow::Cow<'_, Value> {
    let is_rule = |v: &Value| {
        let rule = |k: &String| matches!(k.as_str(), "required" | "not" | "title" | "description");
        v.as_object().is_some_and(|o| o.keys().all(rule))
    };
    let rules = |k: &&str| {
        let all = v[*k].as_array().filter(|a| !a.is_empty());
        all.is_some_and(|a| a.iter().all(is_rule))
    };
    let mut out = std::borrow::Cow::Borrowed(v);
    if v["properties"].is_object() || v["allOf"].is_array() {
        for k in ["oneOf", "anyOf"].iter().filter(|k| rules(k)) {
            if let Some(all) = out.to_mut().as_object_mut() {
                all.remove(*k);
            }
        }
    }
    out
}

/// The type of a value of which the document says the form alone.
fn kind_of_form(v: &Value) -> Option<&'static str> {
    match v["format"].as_str()? {
        "int32" | "int64" => Some("integer"),
        "float" | "double" => Some("number"),
        "date" | "date-time" | "uuid" | "email" | "uri" | "url" => Some("string"),
        _ => None,
    }
}

/// Whether a shape says nothing of what a value is.
fn says_no_type(v: &Value) -> bool {
    let says = [
        "type",
        "format",
        "enum",
        "const",
        "not",
        "properties",
        "items",
        "allOf",
        "oneOf",
        "anyOf",
    ];
    says.iter().all(|k| v.get(k).is_none_or(Value::is_null))
}

fn mark(ty: String, may: bool) -> String {
    if may {
        format!("{ty}?")
    } else {
        ty
    }
}

/// A name for an input that no other of the tool has: the service's own where
/// a program can say it.
fn free(inputs: &[Input], called: &str, place: &str, door: &Door) -> String {
    let own = match is_a_name(called) {
        true => called.to_string(),
        false => crate::tools_add::program_name(called),
    };
    // The name of the key in every address is the engine's to give.
    let taken = |n: &str| inputs.iter().any(|i| i.name == n) || door.query.as_deref() == Some(n);
    if !taken(&own) {
        return own;
    }
    (std::iter::once(format!("{place}_{own}")))
        .chain((2..).map(|n| format!("{own}_{n}")))
        .find(|n| !taken(n))
        .unwrap_or(own)
}

/// How a caller is let in: the settings of the `api`, and the variables that
/// hold what it is given.
#[derive(Default, Clone)]
struct Door {
    lines: Vec<String>,
    keys: Vec<String>,
    /// The headers and the names in a query that the engine writes: they are
    /// no inputs.
    headers: Vec<String>,
    query: Option<String>,
    cookie: Option<String>,
}

/// The way in that most of the operations ask for.
fn door(doc: &Value, set: &str, ops: &[&Op], at: Option<&str>) -> Door {
    let ways = &doc["components"]["securitySchemes"];
    let of = |name: &str| {
        ways.get(name)
            .and_then(|w| follow(doc, w))
            .map_or(&Value::Null, |(w, _)| w)
    };
    // The sooner, the less a person has to do for it.
    let rank = |w: &Value| match (w["type"].as_str(), w["scheme"].as_str(), w["in"].as_str()) {
        (Some("http"), Some(s), _) if s.eq_ignore_ascii_case("bearer") => 0,
        (Some("oauth2"), ..) if w["flows"]["clientCredentials"].is_object() => 1,
        (Some("apiKey"), _, Some("header")) => 2,
        (Some("apiKey"), _, Some("query" | "cookie")) => 3,
        (Some("oauth2" | "openIdConnect"), ..) => 4,
        (Some("http"), ..) => 5,
        _ => 9,
    };
    let mut asked: BTreeMap<Vec<String>, usize> = BTreeMap::new();
    for o in ops {
        let any = match o.op["security"].is_array() {
            true => &o.op["security"],
            false => &doc["security"],
        };
        let mut all: Vec<Vec<String>> = (any.as_array().into_iter().flatten())
            .filter_map(Value::as_object)
            .map(|a| a.keys().cloned().collect())
            .collect();
        // One that also lets in whoever says nothing asks for nothing.
        if all.is_empty() || all.iter().any(Vec::is_empty) {
            continue;
        }
        all.iter_mut().for_each(|a| a.sort_by_key(|n| rank(of(n))));
        all.sort_by_key(|a| (a.iter().map(|n| rank(of(n))).max(), a.len()));
        *asked.entry(all.remove(0)).or_default() += 1;
    }
    let up = set.to_ascii_uppercase();
    let mut d = Door::default();
    // Some documents name a way in, and never say which request asks for it.
    let never = || {
        let of = |v: &Value| v["security"].is_array();
        !of(doc) && !operations(doc).iter().any(|o| of(o.op))
    };
    let named = || {
        let all = ways.as_object().into_iter().flatten();
        let all = all.map(|(n, _)| (rank(of(n)), n.clone()));
        all.min().filter(|(r, _)| *r < 9).map(|(_, n)| vec![n])
    };
    let most = asked.into_iter().max_by_key(|(_, n)| *n).map(|(n, _)| n);
    let names = match most {
        Some(names) => names,
        None => match named().filter(|_| never()) {
            Some(names) => {
                d.lines.push(
                    "// The document names this way in, and not which requests ask for it: leave it out if none does."
                        .into(),
                );
                names
            }
            None => {
                // The header itself among what a request takes.
                let takes = |o: &&&Op| {
                    let all = [&o.op["parameters"], &o.item["parameters"]];
                    (all.into_iter().filter_map(Value::as_array).flatten())
                        .filter_map(|p| follow(doc, p))
                        .any(|(p, _)| {
                            let name = p["name"].as_str().unwrap_or("");
                            p["in"] == json!("header") && name.eq_ignore_ascii_case("authorization")
                        })
                };
                if ops.iter().any(|o| takes(&o)) {
                    let key = format!("{up}_KEY");
                    d.lines
                        .push(format!("// {key} holds the whole header: `Bearer …`."));
                    d.lines.push(format!("key: {key}"));
                    d.lines.push("header: \"Authorization\"".into());
                    d.keys.push(key);
                }
                return d;
            }
        },
    };
    let mut more = vec![];
    for (i, name) in names.iter().enumerate() {
        let w = of(name);
        // Each request is signed by itself (Amazon's Signature Version 4).
        if i == 0 && w["x-amazon-apigateway-authtype"] == json!("awsSigv4") {
            let of = |k: &str| format!("{up}_{k}");
            d.lines.push(format!(
                "aws {{ id: {}  secret: {} }}",
                of("ID"),
                of("SECRET")
            ));
            d.keys.extend([of("ID"), of("SECRET")]);
            let its = [
                "Content-Sha256",
                "Date",
                "Algorithm",
                "Credential",
                "Security-Token",
                "Signature",
                "SignedHeaders",
            ];
            d.headers.extend(its.iter().map(|h| format!("X-Amz-{h}")));
            continue;
        }
        let called = w["name"].as_str().unwrap_or("").to_string();
        let kind = w["type"].as_str().unwrap_or("");
        let place = w["in"].as_str().unwrap_or("");
        if i > 0 {
            // `key:` is one; another goes in the headers it is read from.
            if kind == "apiKey" && place == "header" && crate::endpoint::header_name(&called) {
                let var =
                    format!("{up}_{}", crate::tools_add::program_name(&called)).to_uppercase();
                more.push(format!("{}: {var}", quoted(&called)));
                d.keys.push(var);
                d.headers.push(called);
            } else {
                d.lines.push(format!(
                    "// The service also asks for `{}`, which is not written here.",
                    words(name, 60)
                ));
            }
            continue;
        }
        let key = format!("{up}_KEY");
        let in_header = |d: &mut Door, word: &str, more: &str| {
            d.lines
                .push(format!("// {key} holds `{word} ` and {more}."));
            d.lines.push(format!("key: {key}"));
            d.lines.push("header: \"Authorization\"".into());
            d.keys.push(key.clone());
        };
        // Where it signs in, which may be said from where the service is.
        let token = w["flows"]["clientCredentials"]["tokenUrl"].as_str();
        let token = token.and_then(|t| match t.contains("://") {
            true => Some(t.to_string()),
            false => Some(url::Url::parse(at?).ok()?.join(t).ok()?.to_string()),
        });
        match (kind, place) {
            ("http", _) => match w["scheme"].as_str().unwrap_or("bearer") {
                s if s.eq_ignore_ascii_case("bearer") => {
                    d.lines.push(format!("key: {key}"));
                    d.keys.push(key);
                }
                s if s.eq_ignore_ascii_case("basic") => {
                    in_header(&mut d, "Basic", "the base64 of `name:password`")
                }
                s => in_header(&mut d, &camel(s), "the key"),
            },
            ("apiKey", "header") if called.eq_ignore_ascii_case("authorization") => {
                d.lines.push(format!("key: {key}"));
                d.lines.push("header: \"Authorization\"".into());
                d.keys.push(key);
            }
            ("apiKey", "header") if crate::endpoint::header_name(&called) => {
                d.lines.push(format!("key: {key}"));
                d.lines.push(format!("header: {}", quoted(&called)));
                d.keys.push(key);
                d.headers.push(called);
            }
            ("apiKey", "query") if !called.is_empty() => {
                d.lines.push(format!("key: {key}"));
                d.lines.push(format!("query: {}", quoted(&called)));
                d.keys.push(key);
                d.query = Some(called);
            }
            ("apiKey", "cookie") if crate::endpoint::cookie_name(&called) => {
                d.lines.push(format!("key: {key}"));
                d.lines.push(format!("cookie: {}", quoted(&called)));
                d.keys.push(key);
                d.cookie = Some(called);
            }
            ("oauth2", _) if token.is_some() => {
                let mut scopes: Vec<String> = vec![];
                for o in ops {
                    let any = match o.op["security"].is_array() {
                        true => &o.op["security"],
                        false => &doc["security"],
                    };
                    for a in any.as_array().into_iter().flatten() {
                        for s in a[name].as_array().into_iter().flatten() {
                            if let Some(s) = s.as_str().filter(|s| !scopes.iter().any(|x| x == s)) {
                                scopes.push(s.to_string());
                            }
                        }
                    }
                }
                let said: Vec<String> = scopes.iter().map(|s| quoted(s)).collect();
                let said = match said.is_empty() {
                    true => String::new(),
                    false => format!(" scopes: [{}]", said.join(", ")),
                };
                d.lines.push(format!(
                    "oauth {{ token: {} client: {up}_CLIENT secret: {up}_SECRET{said} }}",
                    quoted(token.as_deref().unwrap_or(""))
                ));
                d.keys
                    .extend([format!("{up}_CLIENT"), format!("{up}_SECRET")]);
            }
            ("oauth2" | "openIdConnect", _) => {
                d.lines.push(format!(
                    "// {key} holds an access token of its sign-in (OAuth)."
                ));
                d.lines.push(format!("key: {key}"));
                d.keys.push(key);
            }
            _ => d.lines.push(format!(
                "// The service lets in by `{}`, which is not written here.",
                words(name, 60)
            )),
        }
    }
    if !more.is_empty() {
        d.lines.push(format!("headers {{ {} }}", more.join("  ")));
    }
    d
}

/// Where the document was, with no key an address may carry.
fn shown(from: &str) -> String {
    let Some(mut at) = (from.contains("://").then(|| url::Url::parse(from).ok())).flatten() else {
        return from.to_string();
    };
    let _ = (at.set_username(""), at.set_password(None));
    at.set_query(None);
    at.to_string()
}

/// Where the service is: its address, or None when the document does not say.
fn address(doc: &Value, from: &str) -> Option<String> {
    let mut first = &doc["servers"][0];
    // Named with `http` first and `https` after: the same one, in private.
    if let Some(open) = first["url"]
        .as_str()
        .and_then(|u| u.strip_prefix("http://"))
    {
        let its =
            |s: &&Value| s["url"].as_str().and_then(|u| u.strip_prefix("https://")) == Some(open);
        first = (doc["servers"].as_array().into_iter().flatten())
            .find(its)
            .unwrap_or(first);
    }
    let mut url = first["url"].as_str().unwrap_or("/").to_string();
    for (name, v) in first["variables"].as_object().into_iter().flatten() {
        let usual = v["default"].as_str().unwrap_or("");
        url = url.replace(&format!("{{{name}}}"), usual);
    }
    if url.contains(['{', '}', '"', '\\']) || url.contains(char::is_whitespace) {
        return None;
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        // From where the document was read.
        let at = url::Url::parse(from).ok().filter(|u| u.has_host())?;
        url = at.join(&url).ok()?.to_string();
    }
    let url = url.trim_end_matches('/').to_string();
    url::Url::parse(&url).ok()?.has_host().then_some(url)
}

/// One request of a document, as a tool of a file of its own, with the types
/// it needs.
pub(crate) fn answer_of(
    doc: &Value,
    which: &str,
) -> Result<std::sync::Arc<crate::ast::File>, String> {
    let which = [which.to_string()];
    let w = written(doc, "", Some("service"), &which, &HashSet::new(), true)?;
    let f = crate::parser::parse_whole(&w.text, 0, None).map_err(|e| e.join("; "))?;
    match f.tools.first().is_some_and(|e| e.apis.len() == 1) {
        true => Ok(std::sync::Arc::new(f)),
        false => Err("it cannot be a tool".into()),
    }
}

/// The same, of a service that speaks gRPC, by its `.proto`: `dir` is the
/// program's folder, and the file is in it, for a program reads it each time.
fn add_proto(
    dir: &Path,
    from: &str,
    set: Option<&str>,
    only: &[String],
    taken: &HashSet<String>,
) -> Result<Written, String> {
    let at = Path::new(from).real();
    let own = dir.real().unwrap_or_else(|_| dir.to_path_buf());
    let Some(path) = (at.as_ref().ok()).and_then(|p| p.strip_prefix(&own).ok()) else {
        // As the program would name it.
        let there = own.join(from);
        if !from.contains("://") && Path::new(from).is_relative() && there.is_file() {
            return add_proto(dir, &there.to_string_lossy(), set, only, taken);
        }
        return Err(match at {
            Err(e) if !from.contains("://") => format!("{from}: {e}"),
            _ => format!(
                "{from} is not in the program's folder, and the program reads it each time it is checked: put it there with the files it imports (`{}`), and name it there",
                dir.join("protos").display()
            ),
        });
    };
    let path = path.to_string_lossy().replace('\\', "/");
    let doc = crate::proto::read(&path, &own, &own)?.document();
    write(&doc, &path, set, only, taken)
}

/// The document as a file of a program. `taken` are the names of the types
/// the program has; `only` says which operations are wanted, all when empty.
pub fn write(
    doc: &Value,
    from: &str,
    set: Option<&str>,
    only: &[String],
    taken: &HashSet<String>,
) -> Result<Written, String> {
    written(doc, from, set, only, taken, false)
}

/// `all`: with the fields that only the service fills in, which it does not
/// need to be sent.
fn written(
    doc: &Value,
    from: &str,
    set: Option<&str>,
    only: &[String],
    taken: &HashSet<String>,
    all_fields: bool,
) -> Result<Written, String> {
    let set = set.map(str::to_string).unwrap_or_else(|| set_name(doc));
    if !is_a_name(&set) {
        return Err(format!("`{set}` is not a name a set of tools can have"));
    }
    let all = operations(doc);
    if all.is_empty() {
        return Err(match doc[RPC] == json!(true) {
            true => {
                "it has no `service`: that is where a `.proto` says which calls there are".into()
            }
            false => "the document describes no request (`paths` is empty)".into(),
        });
    }
    let mut hit = HashSet::new();
    let mut ops: Vec<&Op> = vec![];
    for o in &all {
        if wanted(only, o, &mut hit) {
            ops.push(o);
        }
    }
    if let Some((_, w)) = only.iter().enumerate().find(|(i, _)| !hit.contains(i)) {
        let known = (all.iter()).flat_map(|o| [&o.name, &o.id, &o.path].into_iter().chain(&o.tags));
        let near = crate::check::near(w, known.map(String::as_str));
        return Err(format!(
            "--only {w}: the document has no such request, tag or path{near}"
        ));
    }
    if only.is_empty() && ops.len() > MOST {
        return Err(too_many(&all));
    }
    let at = address(doc, from);
    let door = door(doc, &set, &ops, at.as_deref());
    let mut names = own_types();
    names.extend(taken.iter().cloned());
    let mut w = Writer {
        doc,
        set: set.clone(),
        names,
        named: HashMap::new(),
        choices: HashMap::new(),
        untold: HashSet::new(),
        cleared: false,
        types: BTreeMap::new(),
        next: 0,
        sending: false,
        door: &door,
        left_out: vec![],
        within: vec![],
        unnamed: vec![],
        bare: 0,
        queries: HashSet::new(),
        asking: 0,
        all: all_fields,
        held: false,
        under: String::new(),
        exact: None,
        looser: vec![],
        musts: vec![],
        fills: false,
        usual: vec![],
        met: Default::default(),
        read: Default::default(),
    };
    // By where each is asked: one that has a server of its own is there.
    let mut tools: Vec<(Option<String>, Vec<Tool>)> = vec![(None, vec![])];
    for o in &ops {
        let own = [o.op, o.item]
            .into_iter()
            .find(|v| v["servers"][0].is_object());
        let own = own
            .and_then(|v| address(v, from))
            .filter(|a| at.as_ref() != Some(a));
        match w.tool(o) {
            Ok(t) => match tools.iter_mut().find(|(a, _)| *a == own) {
                Some((_, all)) => all.push(t),
                None => tools.push((own, vec![t])),
            },
            Err(why) => w.left_out.push(format!("{} {}: {why}", o.method, o.path)),
        }
    }
    tools.retain(|(_, all)| !all.is_empty());
    if tools.is_empty() {
        return Err(format!(
            "none of its requests can be a tool:\n  {}",
            w.left_out.join("\n  ")
        ));
    }
    let info = |k: &str| words(doc["info"][k].as_str().unwrap_or(""), 80);
    let mut text = format!(
        "// {} {}, written by `leash tools add` from\n// {}\n// It is the program's from here on. Keep the tools it needs. Say `untrusted` of one that\n// answers with what others wrote, and `reads` of a {} that changes nothing.\n",
        info("title"),
        info("version"),
        shown(from),
        if doc[RPC] == json!(true) { "call" } else { "`post`" }
    )
    .replace("  ", " ");
    if let Some((far, less)) = if all_fields { None } else { w.cut(&tools) } {
        text.push_str(&format!(
            "// What stands inside more than {far} other{} is `Json`: the document has {less} more types for\n// that. Give one a type where the program reads it.\n",
            if far == 1 { "" } else { "s" }
        ));
    }
    // Which words an answer may hold is for the service to say, and it may
    // have more of them tomorrow.
    let opened = match all_fields {
        true => false,
        false => w.open(&mut tools),
    };
    if opened {
        text.push_str("// A type that ends in `| Text` is of what the service answers: the day it has a new word, the\n// call is done all the same, and the program reads that word.\n");
        let twice = w.types.values().any(|t| t.contains("\n\ntype "));
        if twice {
            text.push_str(
                "// One that is sent too has the words alone, under a name in `Input`.\n",
            );
        }
    }
    if w.cleared {
        text.push_str("// Where the service also takes an empty text, to clear a value, the input is of the value's\n// type: write `Json` in its place to send one.\n");
    }
    if !w.left_out.is_empty() {
        text.push_str("// Not written:\n");
        for l in &w.left_out {
            text.push_str(&format!(
                "// - {}\n",
                words(&l.replace(['{', '}'], ""), 160)
            ));
        }
    }
    let mut keys = door.keys.clone();
    let mut others: Vec<(String, String)> = vec![];
    for (i, (own, its)) in tools.iter().enumerate() {
        let url = match own.as_ref().or(at.as_ref()) {
            Some(url) => quoted(url),
            None => {
                let var = format!("{}_URL", set.to_ascii_uppercase());
                keys.insert(0, var.clone());
                var
            }
        };
        let name = match own.as_ref().filter(|_| i > 0) {
            Some(at) => {
                // `files.stripe.com`: `stripe_files`.
                let host = (url::Url::parse(at).ok()).and_then(|u| u.host_str().map(String::from));
                let first = snake(host.unwrap_or_default().split('.').next().unwrap_or(""));
                let taken = |n: &String| *n == set || others.iter().any(|(o, _)| o == n);
                let name = (std::iter::once(format!("{set}_{first}")))
                    .chain((2..).map(|n| format!("{set}_{n}")))
                    .find(|n| is_a_name(n) && !taken(n));
                let name = name.unwrap_or_else(|| set.clone());
                others.push((name.clone(), at.clone()));
                name
            }
            None => set.clone(),
        };
        text.push_str(&format!("\napi {name} {{\n  url: {url}\n"));
        if doc[RPC] == json!(true) {
            text.push_str(&format!("  proto: {}\n", quoted(from)));
        }
        for l in &door.lines {
            text.push_str(&format!("  {l}\n"));
        }
        for t in its {
            text.push('\n');
            text.push_str(&t.lines);
        }
        text.push_str("}\n");
    }
    for t in w.types.values() {
        text.push('\n');
        text.push_str(t);
    }
    let text = crate::format::format(&text)
        .map_err(|e| format!("what was written of it cannot be read back: {e}"))?;
    Ok(Written {
        set,
        text,
        tools: (tools.into_iter())
            .flat_map(|(_, all)| all.into_iter().map(|t| t.name))
            .collect(),
        others,
        left_out: w.left_out,
        keys,
    })
}

/// The names of the language's own types.
fn own_types() -> HashSet<String> {
    [
        "Text", "Int", "Number", "Bool", "Url", "Money", "Duration", "Json", "Audio", "Image",
        "Video", "Document", "Model3D", "File", "Approval", "Agent", "List", "Map", "Self",
    ]
    .iter()
    .map(|n| n.to_string())
    .collect()
}

/// More requests than are written unasked: what there is to choose from.
fn too_many(all: &[Op]) -> String {
    let mut tags: BTreeMap<&str, usize> = BTreeMap::new();
    for o in all {
        // Under a tag, or else under the first part of its path.
        match o.tags.first() {
            Some(t) => *tags.entry(t).or_default() += 1,
            None => {
                let end = o.path[1.min(o.path.len())..].find('/').map(|i| i + 1);
                *tags
                    .entry(&o.path[..end.unwrap_or(o.path.len())])
                    .or_default() += 1;
            }
        }
    }
    let mut tags: Vec<_> = tags.into_iter().collect();
    tags.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let some: Vec<String> = tags
        .iter()
        .take(30)
        .map(|(t, n)| format!("{t} ({n})"))
        .collect();
    let rest = match tags.len().saturating_sub(30) {
        0 => String::new(),
        n => format!(", and {n} more"),
    };
    format!(
        "the document describes {} requests, more than a program is given at once: say which with --only (a tag, a path as /pets, an operation's id, or `GET /pets/{{id}}`; several with commas; `all` for every one)\n  {}{rest}",
        all.len(),
        some.join(", ")
    )
}

/// The names of the types, agents and sets the program in a folder declares.
fn declared(dir: &Path) -> (HashSet<String>, HashSet<String>) {
    let (mut types, mut sets) = (HashSet::new(), HashSet::new());
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.path().extension().is_none_or(|x| x != "leash") {
            continue;
        }
        for line in std::fs::read_to_string(f.path())
            .unwrap_or_default()
            .lines()
        {
            let mut all = line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
            let mut first = all.next().unwrap_or("");
            if first == "public" {
                first = all.next().unwrap_or("");
            }
            let name = all.find(|w| !w.is_empty()).unwrap_or("").to_string();
            match first {
                "type" | "enum" | "struct" | "trait" => types.insert(name),
                "api" | "tools" | "handlers" | "db" => sets.insert(name),
                _ => continue,
            };
        }
    }
    (types, sets)
}

/// Writes the document into the program in `dir`, as a file of its own.
pub fn add(dir: &Path, from: &str, set: Option<&str>, only: &[String]) -> Result<Written, String> {
    if !dir.join("main.leash").is_file() {
        return Err(format!("{}: no main.leash here", dir.display()));
    }
    let (types, sets) = declared(dir);
    let w = match from.ends_with(".proto") {
        true => add_proto(dir, from, set, only, &types)?,
        false => write(&read(from)?, from, set, only, &types)?,
    };
    let to = dir.join(format!("{}.leash", w.set));
    if sets.contains(&w.set) || to.exists() {
        return Err(format!(
            "the program has a `{}` already: give another name with --as",
            w.set
        ));
    }
    crate::durable::rewrite(&to, w.text.as_bytes())
        .map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(w)
}
