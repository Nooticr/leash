//! Avro: the schemas that data teams keep of what goes over their brokers
//! (`parcel.avsc`), and the bytes that are written by them.
//!
//! `type Parcel from "parcel.avsc"` reads a record of one as a type of the
//! program, by way of the JSON Schema it stands for (`document`). An `events`
//! block with `data: avro` writes and reads its values by it. Avro's bytes say
//! nothing of themselves: they are read by the schema they were written by,
//! and then as what the reader's own asks for (`read`).

use serde_json::{json, Map, Number, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// How deep a value may be in others.
const DEEP: usize = 100;
/// The most items that may take no byte at all (a list of `null`).
const NOTHING: u64 = 100_000;

/// A schema, read. The types it names are kept beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Schema {
    pub root: Node,
    pub named: Arc<BTreeMap<String, Named>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Null,
    Bool,
    Int(Sort),
    Long(Sort),
    Float,
    Double,
    Bytes(Sort),
    Text(Sort),
    List(Box<Node>),
    Map(Box<Node>),
    Union(Vec<Node>),
    /// A record, a set of words or a run of bytes, by its whole name.
    Named(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Named {
    Record {
        fields: Vec<Field>,
        aliases: Vec<String>,
        doc: String,
    },
    Words {
        words: Vec<String>,
        usual: Option<String>,
        aliases: Vec<String>,
        doc: String,
    },
    Fixed {
        size: usize,
        sort: Sort,
        aliases: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub aliases: Vec<String>,
    pub ty: Node,
    pub usual: Option<Value>,
    pub doc: String,
}

/// What a plain value stands for (`logicalType`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sort {
    Plain,
    /// Of so many digits after the point.
    Decimal(u32),
    Uuid,
    Date,
    /// A time of day, of so many parts in a second.
    Time(i64),
    /// A moment.
    Stamp(i64),
    /// A date and a time that say no zone.
    Local(i64),
}

const PLAIN: [&str; 8] = [
    "null", "boolean", "int", "long", "float", "double", "bytes", "string",
];

fn text<'v>(v: &'v Value, name: &str) -> Option<&'v str> {
    v[name].as_str()
}

fn is_name(n: &str) -> bool {
    let start = |c: char| c.is_ascii_alphabetic() || c == '_';
    n.starts_with(start) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What a schema is read with.
struct Reader {
    named: BTreeMap<String, Named>,
    /// The names that are being read, which may stand inside themselves.
    open: Vec<String>,
    /// Those it does not have itself, when more are to come.
    missing: Vec<String>,
}

impl Reader {
    fn whole(&self, name: &str, space: &str) -> String {
        match name.contains('.') || space.is_empty() {
            true => name.trim_start_matches('.').to_string(),
            false => format!("{space}.{name}"),
        }
    }

    fn has(&self, name: &str) -> bool {
        self.named.contains_key(name) || self.open.iter().any(|n| n == name)
    }

    fn node(&mut self, v: &Value, space: &str, deep: usize) -> Result<Node, String> {
        if deep > DEEP {
            return Err(format!("it is nested more than {DEEP} deep"));
        }
        let own = match v {
            Value::String(s) => return self.by_name(s, space),
            Value::Array(all) => {
                let mut ways: Vec<Node> = vec![];
                for v in all {
                    let one = self.node(v, space, deep + 1)?;
                    if matches!(one, Node::Union(_)) {
                        return Err("a union stands right inside a union".into());
                    }
                    let twice = ways.iter().any(|w| kind(w) == kind(&one));
                    if twice {
                        return Err(format!("a union has {} twice", shown(&one)));
                    }
                    ways.push(one);
                }
                return Ok(Node::Union(ways));
            }
            Value::Object(o) => o,
            _ => return Err(format!("`{v}` is no schema")),
        };
        let ty = match &own.get("type") {
            Some(Value::String(t)) => t.as_str(),
            // `{"type": {"type": "array", ...}}`
            Some(inner) => return self.node(inner, space, deep + 1),
            None => return Err(format!("`{}` says no `type`", short(v))),
        };
        let part = |name: &str| {
            own.get(name)
                .ok_or_else(|| format!("{} says no `{name}`", an(ty)))
        };
        match ty {
            "array" => {
                let of = self.node(part("items")?, space, deep + 1)?;
                return Ok(Node::List(Box::new(of)));
            }
            "map" => {
                let of = self.node(part("values")?, space, deep + 1)?;
                return Ok(Node::Map(Box::new(of)));
            }
            "record" | "error" | "enum" | "fixed" => {}
            _ => {
                let of = self.by_name(ty, space)?;
                return Ok(sorted(of, v));
            }
        }
        let name = part("name")?.as_str().ok_or("a name is a text")?;
        let space = match (text(v, "namespace"), name.rsplit_once('.')) {
            (_, Some((s, _))) => s.to_string(),
            (Some(s), None) => s.to_string(),
            (None, None) => space.to_string(),
        };
        let full = self.whole(name, &space);
        if !full.split('.').all(is_name) {
            return Err(format!("`{full}` is no name of Avro's"));
        }
        if self.has(&full) {
            return Err(format!("`{full}` is declared twice"));
        }
        let names = |v: &Value| -> Vec<String> {
            let all = v["aliases"].as_array().into_iter().flatten();
            all.filter_map(|a| a.as_str().map(String::from)).collect()
        };
        let aliases: Vec<String> = names(v).iter().map(|a| self.whole(a, &space)).collect();
        let doc = text(v, "doc").unwrap_or("").to_string();
        let what = match ty {
            "enum" => {
                let all = part("symbols")?.as_array().ok_or("`symbols` is a list")?;
                let words: Vec<String> = (all.iter())
                    .filter_map(|w| w.as_str().map(String::from))
                    .collect();
                if words.len() != all.len() || words.is_empty() {
                    return Err(format!("`{full}`: `symbols` is a list of words"));
                }
                if let Some((_, w)) =
                    (words.iter().enumerate()).find(|(i, w)| words[..*i].contains(w))
                {
                    return Err(format!("`{full}`: `symbols` has {w:?} twice"));
                }
                if let Some(d) = text(v, "default").filter(|d| !words.iter().any(|w| w == d)) {
                    return Err(format!(
                        "`{full}`: its `default`, {d:?}, is none of its `symbols`"
                    ));
                }
                Named::Words {
                    words,
                    usual: text(v, "default").map(String::from),
                    aliases,
                    doc,
                }
            }
            "fixed" => {
                let size = part("size")?.as_u64().filter(|n| *n <= 16 * 1024 * 1024);
                let size = size.ok_or_else(|| format!("`{full}`: `size` is a number of bytes"))?;
                Named::Fixed {
                    size: size as usize,
                    sort: sort(v, "fixed"),
                    aliases,
                }
            }
            _ => {
                self.open.push(full.clone());
                let all = part("fields")?.as_array().ok_or("`fields` is a list")?;
                let mut fields: Vec<Field> = vec![];
                for f in all {
                    let name = text(f, "name").filter(|n| is_name(n));
                    let name = name
                        .ok_or_else(|| format!("a field of `{full}` has no name: {}", short(f)))?;
                    if fields.iter().any(|x| x.name == name) {
                        return Err(format!("`{full}` has two fields `{name}`"));
                    }
                    let ty =
                        (f.get("type")).ok_or_else(|| format!("`{full}.{name}` says no `type`"))?;
                    let ty = (self.node(ty, &space, deep + 1))
                        .map_err(|m| format!("`{full}.{name}`: {m}"))?;
                    fields.push(Field {
                        // (`"type": "int", "logicalType": "date"`, side by side.)
                        ty: match f.get("logicalType").is_some() && !matches!(ty, Node::Named(_)) {
                            true => sorted(ty, f),
                            false => ty,
                        },
                        name: name.to_string(),
                        aliases: names(f),
                        usual: f.get("default").cloned(),
                        doc: text(f, "doc").unwrap_or("").to_string(),
                    });
                }
                self.open.pop();
                Named::Record {
                    fields,
                    aliases,
                    doc,
                }
            }
        };
        self.named.insert(full.clone(), what);
        Ok(Node::Named(full))
    }

    fn by_name(&mut self, name: &str, space: &str) -> Result<Node, String> {
        Ok(match name {
            "null" => Node::Null,
            "boolean" => Node::Bool,
            "int" => Node::Int(Sort::Plain),
            "long" => Node::Long(Sort::Plain),
            "float" => Node::Float,
            "double" => Node::Double,
            "bytes" => Node::Bytes(Sort::Plain),
            "string" => Node::Text(Sort::Plain),
            _ => {
                let full = self.whole(name, space);
                let found = [full.clone(), name.to_string()];
                match found.into_iter().find(|n| self.has(n)) {
                    Some(n) => Node::Named(n),
                    None => {
                        self.missing.push(full.clone());
                        Node::Named(full)
                    }
                }
            }
        })
    }
}

/// What makes two branches of a union the same one.
fn kind(n: &Node) -> String {
    match n {
        Node::Named(n) => n.clone(),
        Node::Null => "null".into(),
        Node::Bool => "boolean".into(),
        Node::Int(_) => "int".into(),
        Node::Long(_) => "long".into(),
        Node::Float => "float".into(),
        Node::Double => "double".into(),
        Node::Bytes(_) => "bytes".into(),
        Node::Text(_) => "string".into(),
        Node::List(_) => "array".into(),
        Node::Map(_) => "map".into(),
        Node::Union(_) => "union".into(),
    }
}

fn an(ty: &str) -> String {
    let an = ty.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} `{ty}`", if an { "an" } else { "a" })
}

fn shown(n: &Node) -> String {
    an(&kind(n))
}

fn short(v: &Value) -> String {
    let all = v.to_string();
    match all.char_indices().nth(60) {
        Some((i, _)) => format!("{}…", &all[..i]),
        None => all,
    }
}

/// What a plain type stands for, as its `logicalType` says. One that does not
/// go with the type is left aside, as Avro has it.
fn sort(v: &Value, of: &str) -> Sort {
    let places = v["scale"].as_u64().unwrap_or(0);
    match (text(v, "logicalType").unwrap_or(""), of) {
        ("decimal", "bytes" | "fixed") if places <= 38 => Sort::Decimal(places as u32),
        ("uuid", "string") => Sort::Uuid,
        ("uuid", "fixed") if v["size"] == 16 => Sort::Uuid,
        ("date", "int") => Sort::Date,
        ("time-millis", "int") => Sort::Time(1_000),
        ("time-micros", "long") => Sort::Time(1_000_000),
        ("timestamp-millis", "long") => Sort::Stamp(1_000),
        ("timestamp-micros", "long") => Sort::Stamp(1_000_000),
        ("timestamp-nanos", "long") => Sort::Stamp(1_000_000_000),
        ("local-timestamp-millis", "long") => Sort::Local(1_000),
        ("local-timestamp-micros", "long") => Sort::Local(1_000_000),
        ("local-timestamp-nanos", "long") => Sort::Local(1_000_000_000),
        _ => Sort::Plain,
    }
}

fn sorted(n: Node, v: &Value) -> Node {
    match n {
        Node::Int(_) => Node::Int(sort(v, "int")),
        Node::Long(_) => Node::Long(sort(v, "long")),
        Node::Bytes(_) => Node::Bytes(sort(v, "bytes")),
        Node::Text(_) => Node::Text(sort(v, "string")),
        n => n,
    }
}

/// Finds a type that a schema names and has not: in a file beside it, or as
/// the registry says.
pub type Find<'f> = &'f mut dyn FnMut(&str) -> Result<Option<Value>, String>;

/// Whether a document is a schema of Avro's, not a JSON Schema: that has no
/// `"type": "record"`.
pub fn is_one(v: &Value) -> bool {
    let of = |v: &Value| match text(v, "type") {
        Some("record" | "error") => v["fields"].is_array(),
        Some("enum") => v["symbols"].is_array(),
        _ => false,
    };
    match v {
        Value::Array(all) => all.iter().any(of),
        v => of(v) || (v["protocol"].is_string() && v["types"].is_array()),
    }
}

impl Schema {
    pub fn read(text: &str) -> Result<Schema, String> {
        let v: Value =
            serde_json::from_str(text).or_else(|e| match PLAIN.contains(&text.trim()) {
                // (A registry gives a plain type without its quotes.)
                true => Ok(json!(text.trim())),
                false => Err(format!("it is no JSON: {e}")),
            })?;
        Schema::of(&v)
    }

    pub fn of(v: &Value) -> Result<Schema, String> {
        Schema::with(v, &mut |_| Ok(None))
    }

    /// The same of one that names types kept elsewhere.
    pub fn with(v: &Value, find: Find) -> Result<Schema, String> {
        let mut r = Reader {
            named: BTreeMap::new(),
            open: vec![],
            missing: vec![],
        };
        // The types of a service (`.avpr`).
        let v = match v["protocol"].is_string() {
            true => match text(v, "namespace") {
                Some(space) => &json!((v["types"].as_array().into_iter().flatten())
                    .map(|t| {
                        let mut t = t.clone();
                        if let Some(o) = t.as_object_mut() {
                            o.entry("namespace").or_insert(json!(space));
                        }
                        t
                    })
                    .collect::<Vec<_>>()),
                None => &v["types"],
            },
            false => v,
        };
        let root = r.node(v, "", 0)?;
        while let Some(n) = r.missing.pop() {
            // (One may stand before what declares it, in another branch.)
            if r.named.contains_key(&n) {
                continue;
            }
            if r.named.len() > 5_000 {
                return Err("it names more than 5000 types".into());
            }
            let Some(v) = find(&n)? else {
                let names = r.named.keys().map(String::as_str);
                let near = crate::check::near(&n, names.chain(PLAIN));
                return Err(format!("it names a type `{n}` that it does not have{near}"));
            };
            r.node(&v, "", 0).map_err(|m| format!("`{n}`: {m}"))?;
            if !r.named.contains_key(&n) {
                return Err(format!(
                    "what is kept as `{n}` declares no type of that name"
                ));
            }
        }
        let named = Arc::new(r.named);
        let own = Schema { root, named };
        for (name, n) in own.named.iter() {
            let Named::Record { fields, .. } = n else {
                continue;
            };
            for f in fields {
                if let Some(d) = &f.usual {
                    own.usual(&f.ty, d, 0)
                        .map_err(|m| format!("`{name}.{}`: its `default`: {m}", f.name))?;
                }
            }
        }
        Ok(own)
    }

    /// The one of its types that a program names, by its whole name or the
    /// last word of it; the whole where none is named.
    pub fn at(&self, name: &str) -> Result<Schema, String> {
        let of = |n: &str| Schema {
            root: Node::Named(n.to_string()),
            named: self.named.clone(),
        };
        let name = name.trim_start_matches('/');
        let all = self.named.keys().map(String::as_str);
        let some = || {
            let some: Vec<&str> = all.clone().take(12).collect();
            let more = if self.named.len() > 12 { ", …" } else { "" };
            format!("{}{more}", some.join(", "))
        };
        if name.is_empty() {
            return match &self.root {
                Node::Named(_) => Ok(self.clone()),
                Node::Union(_) if self.named.len() > 1 => Err(format!(
                    "it has several types: say which after a `#`. It has {}",
                    some()
                )),
                n => Err(format!(
                    "it is {}, and a type is read from a record or an enum",
                    shown(n)
                )),
            };
        }
        if self.named.contains_key(name) {
            return Ok(of(name));
        }
        let tail = format!(".{name}");
        let found: Vec<&str> = all.clone().filter(|n| n.ends_with(&tail)).collect();
        match found[..] {
            [one] => Ok(of(one)),
            [] => {
                let last = all.clone().map(|n| n.rsplit('.').next().unwrap_or(n));
                let near = crate::check::near(name, all.clone().chain(last));
                Err(match near.is_empty() {
                    true => format!("it has no type `{name}`. It has {}", some()),
                    false => format!("it has no type `{name}`{near}"),
                })
            }
            _ => Err(format!(
                "it has several of that name: say which with its namespace, {}",
                found.join(" or ")
            )),
        }
    }

    pub fn name(&self) -> String {
        kind(&self.root)
    }

    // ---- as a JSON Schema ----

    /// What it is as a JSON Schema, and where its root stands in it.
    pub fn document(&self) -> (Value, HashMap<String, String>) {
        let mut keys: HashMap<String, String> = HashMap::new();
        for full in self.named.keys() {
            let short = full.rsplit('.').next().unwrap_or(full).to_string();
            let mut tries =
                std::iter::once(short.clone()).chain((2..).map(|n| format!("{short}{n}")));
            let taken = |k: &String| keys.values().any(|x| x == k);
            let key = tries.find(|k| !taken(k)).unwrap_or(short);
            keys.insert(full.clone(), key);
        }
        let mut defs = Map::new();
        for (full, n) in self.named.iter() {
            let mut out = match n {
                Named::Record { fields, doc, .. } => {
                    let mut its = Map::new();
                    let mut must = vec![];
                    for f in fields {
                        let mut one = self.form(&f.ty, &keys);
                        if !f.doc.is_empty() {
                            one["description"] = json!(f.doc);
                        }
                        if !may_be_none(&f.ty) {
                            must.push(json!(f.name));
                        }
                        its.insert(f.name.clone(), one);
                    }
                    json!({"type": "object", "properties": its, "required": must, "description": doc})
                }
                Named::Words { words, doc, .. } => {
                    json!({"type": "string", "enum": words, "description": doc})
                }
                Named::Fixed { sort, .. } => plain_form("fixed", *sort),
            };
            if out["description"] == "" {
                out.as_object_mut().map(|o| o.remove("description"));
            }
            defs.insert(keys[full].clone(), out);
        }
        (json!({ "$defs": defs }), keys)
    }

    fn form(&self, n: &Node, keys: &HashMap<String, String>) -> Value {
        match n {
            Node::Null => json!({"type": "null"}),
            Node::Bool => json!({"type": "boolean"}),
            Node::Int(s) => plain_form("int", *s),
            Node::Long(s) => plain_form("long", *s),
            Node::Float | Node::Double => json!({"type": "number"}),
            Node::Bytes(s) => plain_form("bytes", *s),
            Node::Text(s) => plain_form("string", *s),
            Node::List(of) => json!({"type": "array", "items": self.form(of, keys)}),
            Node::Map(of) => {
                json!({"type": "object", "additionalProperties": self.form(of, keys)})
            }
            Node::Named(n) => match self.named.get(n) {
                // (Its form is said where it is used: it is no type of its own.)
                Some(Named::Fixed { sort, .. }) => plain_form("fixed", *sort),
                _ => json!({"$ref": format!("#/$defs/{}", keys[n])}),
            },
            Node::Union(all) => {
                let own: Vec<&Node> = all.iter().filter(|n| **n != Node::Null).collect();
                let mut ways: Vec<Value> = own.iter().map(|n| self.form(n, keys)).collect();
                match ways.len() {
                    0 => json!({"type": "null"}),
                    1 => ways.remove(0),
                    _ => json!({ "anyOf": ways }),
                }
            }
        }
    }

    // ---- what stands for the schema ----

    /// The schema in the form two that say the same have in common: whole
    /// names, no notes, no usual values.
    pub fn canonical(&self) -> String {
        self.canon(&self.root, &mut vec![], false)
    }

    /// Whether another writes the same bytes for the same value: what stands
    /// for something (`logicalType`) counts too.
    pub fn writes_as(&self, other: &Schema) -> bool {
        let of = |s: &Schema| s.canon(&s.root, &mut vec![], true);
        of(self) == of(other)
    }

    fn canon(&self, n: &Node, said: &mut Vec<String>, whole: bool) -> String {
        let of = |s: &Sort| match (whole, s) {
            (true, Sort::Plain) | (false, _) => String::new(),
            (true, s) => format!(" {s:?}"),
        };
        match n {
            Node::List(of) => format!(
                r#"{{"type":"array","items":{}}}"#,
                self.canon(of, said, whole)
            ),
            Node::Map(of) => format!(
                r#"{{"type":"map","values":{}}}"#,
                self.canon(of, said, whole)
            ),
            Node::Union(all) => {
                let all: Vec<String> = all.iter().map(|n| self.canon(n, said, whole)).collect();
                format!("[{}]", all.join(","))
            }
            Node::Named(name) => {
                if said.contains(name) {
                    return format!("\"{name}\"");
                }
                said.push(name.clone());
                match &self.named[name] {
                    Named::Record { fields, .. } => {
                        let all: Vec<String> = (fields.iter())
                            .map(|f| {
                                let ty = self.canon(&f.ty, said, whole);
                                format!(r#"{{"name":"{}","type":{ty}}}"#, f.name)
                            })
                            .collect();
                        let all = all.join(",");
                        format!(r#"{{"name":"{name}","type":"record","fields":[{all}]}}"#)
                    }
                    Named::Words { words, .. } => {
                        let all: Vec<String> = words.iter().map(|w| format!("\"{w}\"")).collect();
                        let all = all.join(",");
                        format!(r#"{{"name":"{name}","type":"enum","symbols":[{all}]}}"#)
                    }
                    Named::Fixed { size, sort, .. } => {
                        let sort = of(sort);
                        format!(r#"{{"name":"{name}","type":"fixed","size":{size}{sort}}}"#)
                    }
                }
            }
            Node::Int(s) | Node::Long(s) | Node::Bytes(s) | Node::Text(s) => {
                format!("\"{}\"{}", kind(n), of(s))
            }
            plain => format!("\"{}\"", kind(plain)),
        }
    }

    /// Avro's own sum of it (CRC-64-AVRO), which stands before a single
    /// object that says what it was written by.
    pub fn sum(&self) -> u64 {
        const EMPTY: u64 = 0xc15d_213a_a4d7_a795;
        let mut sum = EMPTY;
        for b in self.canonical().bytes() {
            let mut one = (sum ^ b as u64) & 0xff;
            for _ in 0..8 {
                one = (one >> 1) ^ (EMPTY & (one & 1).wrapping_neg());
            }
            sum = (sum >> 8) ^ one;
        }
        sum
    }
}

fn may_be_none(n: &Node) -> bool {
    matches!(n, Node::Null) || matches!(n, Node::Union(all) if all.contains(&Node::Null))
}

fn plain_form(of: &str, s: Sort) -> Value {
    match (of, s) {
        (_, Sort::Decimal(0)) => json!({"type": "integer"}),
        (_, Sort::Decimal(p)) => {
            let least = format!("0.{}1", "0".repeat(p as usize - 1));
            match serde_json::from_str::<Number>(&least) {
                Ok(n) if p <= 9 => json!({"type": "number", "multipleOf": n}),
                _ => json!({"type": "number"}),
            }
        }
        (_, Sort::Uuid) => json!({"type": "string", "format": "uuid"}),
        (_, Sort::Date) => json!({"type": "string", "format": "date"}),
        (_, Sort::Stamp(_)) => json!({"type": "string", "format": "date-time"}),
        (_, Sort::Time(_)) => {
            json!({"type": "string", "pattern": r"^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d(\.\d+)?)?$", "description": "a time of day: \"09:30:00\""})
        }
        (_, Sort::Local(_)) => {
            json!({"type": "string", "pattern": r"^\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d+)?)?$", "description": "a date and a time, with no zone: \"2026-05-01T09:30:00\""})
        }
        ("int" | "long", _) => json!({"type": "integer"}),
        ("string", _) => json!({"type": "string"}),
        _ => json!({"type": "string", "description": "bytes, in base64"}),
    }
}

// ---- moments ----

const DAY: i64 = 86_400;

fn date_of(days: i64) -> Option<chrono::NaiveDate> {
    let first = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    first.checked_add_signed(chrono::Duration::try_days(days)?)
}

/// The part of a second, as few digits as say it: `.250`, `.250001`, or none.
fn after_point(part: i64, parts: i64) -> String {
    let nanos = part * (1_000_000_000 / parts);
    match nanos {
        0 => String::new(),
        n if n % 1_000_000 == 0 => format!(".{:03}", n / 1_000_000),
        n if n % 1_000 == 0 => format!(".{:06}", n / 1_000),
        n => format!(".{n:09}"),
    }
}

fn clock(secs: i64, part: i64, parts: i64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    format!("{h:02}:{m:02}:{s:02}{}", after_point(part, parts))
}

/// A number that stands for a time, as the text a program reads.
fn said(s: Sort, n: i64) -> Result<Value, String> {
    let odd = || format!("{n} is no date that is written");
    Ok(match s {
        Sort::Date => json!(date_of(n).ok_or_else(odd)?.to_string()),
        Sort::Time(parts) => {
            let secs = n.div_euclid(parts);
            if !(0..DAY).contains(&secs) {
                return Err(format!("{n} is no time of day"));
            }
            json!(clock(secs, n.rem_euclid(parts), parts))
        }
        Sort::Stamp(parts) | Sort::Local(parts) => {
            let (secs, part) = (n.div_euclid(parts), n.rem_euclid(parts));
            let day = date_of(secs.div_euclid(DAY)).ok_or_else(odd)?;
            let zone = if matches!(s, Sort::Stamp(_)) { "Z" } else { "" };
            let at = clock(secs.rem_euclid(DAY), part, parts);
            json!(format!("{day}T{at}{zone}"))
        }
        _ => json!(n),
    })
}

/// The same the other way.
fn meant(s: Sort, v: &Value) -> Result<i64, String> {
    let of = || v.as_str().ok_or_else(|| format!("{} is no text", short(v)));
    // Finer than what is kept is no longer the same moment.
    let kept = |secs: i64, nanos: u32, parts: i64| {
        let one = 1_000_000_000 / parts;
        match nanos as i64 % one {
            0 => (secs.checked_mul(parts))
                .and_then(|n| n.checked_add(nanos as i64 / one))
                .ok_or_else(|| format!("{v} is too far away")),
            _ => Err(format!("{v} is finer than 1/{parts} of a second")),
        }
    };
    use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
    match s {
        Sort::Date => {
            let day = NaiveDate::parse_from_str(of()?, "%Y-%m-%d")
                .map_err(|_| format!("{v} is no date (\"2026-05-01\")"))?;
            Ok((day - date_of(0).unwrap_or_default()).num_days())
        }
        Sort::Time(parts) => {
            let text = of()?;
            let read = |f: &str| NaiveTime::parse_from_str(text, f);
            let t = read("%H:%M:%S%.f").or_else(|_| read("%H:%M"));
            let t = t.map_err(|_| format!("{v} is no time of day (\"09:30:00\")"))?;
            kept(t.num_seconds_from_midnight() as i64, t.nanosecond(), parts)
        }
        Sort::Stamp(parts) => {
            let t = chrono::DateTime::parse_from_rfc3339(of()?)
                .map_err(|_| format!("{v} is no moment (\"2026-05-01T09:30:00Z\")"))?;
            kept(t.timestamp(), t.timestamp_subsec_nanos(), parts)
        }
        Sort::Local(parts) => {
            let text = of()?.replacen(' ', "T", 1);
            let read = |f: &str| NaiveDateTime::parse_from_str(&text, f);
            let t = read("%Y-%m-%dT%H:%M:%S%.f").or_else(|_| read("%Y-%m-%dT%H:%M"));
            let t = t.map_err(|_| {
                format!("{v} is no date and time without a zone (\"2026-05-01T09:30:00\")")
            })?;
            let t = t.and_utc();
            kept(t.timestamp(), t.timestamp_subsec_nanos(), parts)
        }
        _ => match (v.as_i64(), v.as_f64()) {
            (Some(n), _) => Ok(n),
            (None, Some(n)) if n.fract() == 0.0 && n.abs() < 9.0e15 => Ok(n as i64),
            _ => Err(format!("{} is no whole number", short(v))),
        },
    }
}

// ---- numbers of a set number of places ----

fn decimal(bytes: &[u8], places: u32) -> Result<Value, String> {
    if bytes.len() > 16 {
        // What is longer may still be small: its first bytes say only the sign.
        let sign = if bytes[0] & 0x80 != 0 { 0xff } else { 0 };
        let over = bytes.len() - 16;
        let fits =
            bytes[..over].iter().all(|b| *b == sign) && (bytes[over] & 0x80 != 0) == (sign == 0xff);
        return match fits {
            true => decimal(&bytes[over..], places),
            false => Err("a decimal of more digits than a `Number` keeps".into()),
        };
    }
    let fill = if bytes.first().is_some_and(|b| b & 0x80 != 0) {
        0xff
    } else {
        0
    };
    let mut all = [fill; 16];
    all[16 - bytes.len()..].copy_from_slice(bytes);
    let mut n = i128::from_be_bytes(all);
    let mut places = places;
    while places > 0 && n % 10 == 0 {
        n /= 10;
        places -= 1;
    }
    let digits = n.unsigned_abs().to_string();
    if digits.len() > 15 || places > 18 {
        return Err(format!(
            "a decimal of {} digits, and a `Number` keeps 15",
            digits.len()
        ));
    }
    let places = places as usize;
    let digits = format!("{digits:0>w$}", w = places + 1);
    let (whole, part) = digits.split_at(digits.len() - places);
    let sign = if n < 0 { "-" } else { "" };
    let text = match part.is_empty() {
        true => format!("{sign}{whole}"),
        false => format!("{sign}{whole}.{part}"),
    };
    let n: Number = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(Value::Number(n))
}

/// The bytes of a number of so many places, as few as hold it, or `size`.
fn in_places(v: &Value, places: u32, size: Option<usize>) -> Result<Vec<u8>, String> {
    let n = v
        .as_number()
        .ok_or_else(|| format!("{} is no number", short(v)))?;
    let text = n.to_string().to_ascii_lowercase();
    let (text, e) = text.split_once('e').unwrap_or((&text, "0"));
    let e: i32 = e.parse().map_err(|_| format!("{n} is no number"))?;
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let part = part.trim_end_matches('0');
    let digits: i128 = format!("{whole}{part}")
        .parse()
        .map_err(|_| format!("{n} is no number"))?;
    let up = places as i32 + e - part.len() as i32;
    let n = match up {
        0.. => 10i128
            .checked_pow(up as u32)
            .and_then(|t| digits.checked_mul(t)),
        _ => {
            let by = 10i128.checked_pow(up.unsigned_abs()).unwrap_or(i128::MAX);
            match digits % by {
                0 => Some(digits / by),
                _ => return Err(format!("{n} has more than {places} digits after the point")),
            }
        }
    };
    let n = n.ok_or_else(|| format!("{v} is too great"))?;
    let all = n.to_be_bytes();
    let sign = if n < 0 { 0xff } else { 0 };
    let mut from = 0;
    while from < 15 && all[from] == sign && (all[from + 1] & 0x80 != 0) == (n < 0) {
        from += 1;
    }
    let own = &all[from..];
    match size {
        None => Ok(own.to_vec()),
        Some(size) if own.len() > size => Err(format!("{v} does not fit in {size} bytes")),
        Some(size) => Ok([vec![sign; size - own.len()], own.to_vec()].concat()),
    }
}

fn base64ed(b: &[u8]) -> Value {
    use base64::Engine as _;
    json!(base64::engine::general_purpose::STANDARD.encode(b))
}

fn from_base64(v: &Value) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let text = v
        .as_str()
        .ok_or_else(|| format!("{} is no text", short(v)))?;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| format!("{} is no base64, as bytes are written", short(v)))
}

fn uuid(b: &[u8]) -> Value {
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let part = |a: usize, b: usize| hex.get(a..b).unwrap_or("");
    json!([
        part(0, 8),
        part(8, 12),
        part(12, 16),
        part(16, 20),
        part(20, 32)
    ]
    .join("-"))
}

// ---- writing ----

fn number(out: &mut Vec<u8>, n: i64) {
    let mut n = ((n << 1) ^ (n >> 63)) as u64;
    while n > 0x7f {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn bytes(out: &mut Vec<u8>, b: &[u8]) {
    number(out, b.len() as i64);
    out.extend_from_slice(b);
}

impl Schema {
    /// A value of the program, in Avro's bytes.
    pub fn encoded(&self, v: &Value) -> Result<Vec<u8>, String> {
        let mut out = vec![];
        self.write(&self.root, v, &mut out, 0)?;
        Ok(out)
    }

    /// Whether a usual value is one: that of a union is of its first branch,
    /// and bytes are written as the signs of the same numbers.
    fn usual(&self, n: &Node, v: &Value, deep: usize) -> Result<Value, String> {
        if deep > DEEP {
            return Err(format!("it is nested more than {DEEP} deep"));
        }
        let signs = |v: &Value| -> Result<Vec<u8>, String> {
            let text = v
                .as_str()
                .ok_or_else(|| format!("{} is no text", short(v)))?;
            let one = |c: char| u8::try_from(c as u32).map_err(|_| format!("{v} is no bytes"));
            text.chars().map(one).collect()
        };
        let not = || Err(format!("{} is no {}", short(v), kind(n)));
        Ok(match n {
            Node::Union(all) => {
                // (Later libraries take any branch.)
                let mut ways = all.iter().map(|n| self.usual(n, v, deep + 1));
                match ways.find(Result::is_ok) {
                    Some(v) => v?,
                    None => return not(),
                }
            }
            Node::Null if v.is_null() => Value::Null,
            Node::Bool if v.is_boolean() => v.clone(),
            Node::Int(s) | Node::Long(s) if v.is_i64() => said(*s, v.as_i64().unwrap_or(0))?,
            Node::Float | Node::Double if v.is_number() => v.clone(),
            Node::Text(_) if v.is_string() => v.clone(),
            Node::Bytes(Sort::Decimal(p)) => decimal(&signs(v)?, *p)?,
            Node::Bytes(_) => base64ed(&signs(v)?),
            Node::List(of) => match v.as_array() {
                Some(all) => (all.iter())
                    .map(|v| self.usual(of, v, deep + 1))
                    .collect::<Result<_, _>>()?,
                None => return not(),
            },
            Node::Map(of) => match v.as_object() {
                Some(all) => Value::Object(
                    (all.iter())
                        .map(|(k, v)| Ok((k.clone(), self.usual(of, v, deep + 1)?)))
                        .collect::<Result<_, String>>()?,
                ),
                None => return not(),
            },
            Node::Named(name) => match (&self.named[name], v) {
                (Named::Words { words, .. }, Value::String(w)) if words.contains(w) => v.clone(),
                (Named::Fixed { size, sort, .. }, _) => {
                    let b = signs(v)?;
                    match (b.len() == *size, sort) {
                        (false, _) => return not(),
                        (_, Sort::Decimal(p)) => decimal(&b, *p)?,
                        (_, Sort::Uuid) => uuid(&b),
                        _ => base64ed(&b),
                    }
                }
                (Named::Record { fields, .. }, Value::Object(own)) => {
                    let mut out = Map::new();
                    for f in fields {
                        let v = match (own.get(&f.name), &f.usual) {
                            (Some(v), _) => self.usual(&f.ty, v, deep + 1)?,
                            (None, Some(v)) => self.usual(&f.ty, v, deep + 1)?,
                            (None, None) => return Err(format!("it says no `{}`", f.name)),
                        };
                        if !v.is_null() {
                            out.insert(f.name.clone(), v);
                        }
                    }
                    Value::Object(out)
                }
                _ => return not(),
            },
            _ => return not(),
        })
    }

    fn write(&self, n: &Node, v: &Value, out: &mut Vec<u8>, deep: usize) -> Result<(), String> {
        if deep > DEEP {
            return Err(format!("it is nested more than {DEEP} deep"));
        }
        let not = || Err(format!("{} is no {}", short(v), kind(n)));
        match n {
            Node::Null if v.is_null() => {}
            Node::Bool => match v.as_bool() {
                Some(b) => out.push(b as u8),
                None => return not(),
            },
            Node::Int(s) => {
                let n = meant(*s, v)?;
                match i32::try_from(n) {
                    Ok(n) => number(out, n as i64),
                    Err(_) => return Err(format!("{n} is no `int`, which is of four bytes")),
                }
            }
            Node::Long(s) => number(out, meant(*s, v)?),
            Node::Float => match v.as_f64() {
                Some(n) => out.extend((n as f32).to_le_bytes()),
                None => return not(),
            },
            Node::Double => match v.as_f64() {
                Some(n) => out.extend(n.to_le_bytes()),
                None => return not(),
            },
            Node::Text(_) => match v.as_str() {
                Some(t) => bytes(out, t.as_bytes()),
                None => return not(),
            },
            Node::Bytes(Sort::Decimal(p)) => bytes(out, &in_places(v, *p, None)?),
            Node::Bytes(_) => bytes(out, &from_base64(v)?),
            Node::List(of) => {
                let Some(all) = v.as_array() else {
                    return not();
                };
                if !all.is_empty() {
                    number(out, all.len() as i64);
                }
                for (i, v) in all.iter().enumerate() {
                    self.write(of, v, out, deep + 1)
                        .map_err(|m| within(&format!("[{}]", i + 1), m))?;
                }
                number(out, 0);
            }
            Node::Map(of) => {
                let Some(all) = v.as_object() else {
                    return not();
                };
                if !all.is_empty() {
                    number(out, all.len() as i64);
                }
                for (k, v) in all {
                    bytes(out, k.as_bytes());
                    self.write(of, v, out, deep + 1)
                        .map_err(|m| within(&format!("[{k:?}]"), m))?;
                }
                number(out, 0);
            }
            Node::Union(all) => {
                // The branch the value is of: none is none, and else the
                // first that takes it.
                let from = out.len();
                let mut why = vec![];
                for (i, n) in all.iter().enumerate() {
                    if v.is_null() != (*n == Node::Null) {
                        continue;
                    }
                    number(out, i as i64);
                    match self.write(n, v, out, deep + 1) {
                        Ok(()) => return Ok(()),
                        Err(m) => why.push(m),
                    }
                    out.truncate(from);
                }
                return match &why[..] {
                    [one] => Err(one.clone()),
                    _ => {
                        let all: Vec<String> = all.iter().map(kind).collect();
                        Err(format!("{} is none of {}", short(v), all.join(", ")))
                    }
                };
            }
            Node::Named(name) => match &self.named[name] {
                Named::Words { words, .. } => {
                    let at = v.as_str().and_then(|v| words.iter().position(|w| w == v));
                    match at {
                        Some(i) => number(out, i as i64),
                        None => {
                            return Err(format!("{} is none of {}", short(v), words.join(", ")))
                        }
                    }
                }
                Named::Fixed { size, sort, .. } => {
                    let b = match sort {
                        Sort::Decimal(p) => in_places(v, *p, Some(*size))?,
                        Sort::Uuid => {
                            let hex: String = (v.as_str().unwrap_or(""))
                                .chars()
                                .filter(|c| *c != '-')
                                .collect();
                            let part = |i: usize| {
                                let two = hex.get(2 * i..2 * i + 2)?;
                                u8::from_str_radix(two, 16).ok()
                            };
                            match (hex.len(), (0..16).map(part).collect::<Option<Vec<u8>>>()) {
                                (32, Some(b)) => b,
                                _ => return Err(format!("{} is no uuid", short(v))),
                            }
                        }
                        _ => from_base64(v)?,
                    };
                    if b.len() != *size {
                        return Err(format!("{} bytes, and `{name}` is of {size}", b.len()));
                    }
                    out.extend(b);
                }
                Named::Record { fields, .. } => {
                    let Some(own) = v.as_object() else {
                        return not();
                    };
                    let odd = own.keys().find(|k| !fields.iter().any(|f| f.name == **k));
                    if let Some(k) = odd {
                        return Err(format!("`{name}` has no field `{k}`"));
                    }
                    for f in fields {
                        let v = own.get(&f.name).unwrap_or(&Value::Null);
                        let given = match (&f.usual, v.is_null() && !may_be_none(&f.ty)) {
                            (Some(d), true) => Some(self.usual(&f.ty, d, 0)?),
                            (None, true) if !own.contains_key(&f.name) => {
                                return Err(format!("`{}` is not said", f.name))
                            }
                            _ => None,
                        };
                        self.write(&f.ty, given.as_ref().unwrap_or(v), out, deep + 1)
                            .map_err(|m| within(&f.name, m))?;
                    }
                }
            },
            _ => return not(),
        }
        Ok(())
    }
}

/// Where in a value something is wrong: `lines[2].price: ...`.
fn within(at: &str, m: String) -> String {
    match m.strip_prefix('\u{1}') {
        Some(rest) if rest.starts_with('[') => format!("\u{1}{at}{rest}"),
        Some(rest) => format!("\u{1}{at}.{rest}"),
        None => format!("\u{1}{at}: {m}"),
    }
}

/// As it is told.
pub fn told(m: String) -> String {
    match m.strip_prefix('\u{1}').and_then(|r| r.split_once(": ")) {
        Some((at, why)) => format!("`{at}`: {why}"),
        None => m,
    }
}

// ---- reading ----

struct Bytes<'b> {
    all: &'b [u8],
    at: usize,
    /// How many items took no byte.
    nothing: u64,
}

impl<'b> Bytes<'b> {
    fn take(&mut self, n: usize) -> Result<&'b [u8], String> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.all.len());
        let end = end.ok_or("it ends before what the schema says is there")?;
        let b = &self.all[self.at..end];
        self.at = end;
        Ok(b)
    }

    fn number(&mut self) -> Result<i64, String> {
        let mut n = 0u64;
        for i in 0..10 {
            let b = self.take(1)?[0];
            n |= ((b & 0x7f) as u64) << (7 * i);
            if b & 0x80 == 0 {
                return Ok((n >> 1) as i64 ^ -((n & 1) as i64));
            }
        }
        Err("a number that does not end".into())
    }

    fn long(&mut self) -> Result<usize, String> {
        let n = self.number()?;
        usize::try_from(n).map_err(|_| "a length below 0".into())
    }

    /// Each block of a list or a map, `one` item at a time.
    fn items(
        &mut self,
        mut one: impl FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        loop {
            let n = self.number()?;
            if n < 0 {
                self.number()?;
            }
            if n == 0 {
                return Ok(());
            }
            for _ in 0..n.unsigned_abs() {
                let before = self.at;
                one(self)?;
                if self.at == before {
                    self.nothing += 1;
                    if self.nothing > NOTHING {
                        return Err(format!("more than {NOTHING} items that hold nothing"));
                    }
                }
            }
        }
    }
}

/// Whether what one writes is, by its name, what the other reads.
pub fn same_name(writer: &Schema, reader: &Schema) -> bool {
    match (&writer.root, &reader.root) {
        (Node::Named(a), Node::Named(b)) => Both {
            w: writer,
            r: reader,
        }
        .named(a, b),
        _ => true,
    }
}

/// Whether what one writes can be read as what the other asks for, whatever
/// the value is, as far as their schemas say.
pub fn may_read(writer: &Schema, reader: &Schema) -> Result<(), String> {
    let both = Both {
        w: writer,
        r: reader,
    };
    both.fits(&writer.root, &reader.root, &mut vec![])
        .map_err(told)
}

/// Reads bytes that were written by `writer`, as what `reader` asks for.
pub fn read(writer: &Schema, reader: &Schema, all: &[u8]) -> Result<Value, String> {
    let mut b = Bytes {
        all,
        at: 0,
        nothing: 0,
    };
    let both = Both {
        w: writer,
        r: reader,
    };
    let v = both
        .read(&writer.root, &reader.root, &mut b, 0)
        .map_err(told)?;
    match all.len() - b.at {
        0 => Ok(v),
        n => Err(format!("{n} bytes are left after it")),
    }
}

struct Both<'s> {
    w: &'s Schema,
    r: &'s Schema,
}

/// A name without its namespace.
fn last(n: &str) -> &str {
    n.rsplit('.').next().unwrap_or(n)
}

impl Both<'_> {
    /// Whether what is written as one may be read as the other, as far as
    /// their kinds say.
    fn may(&self, w: &Node, r: &Node) -> bool {
        match (w, r) {
            (Node::Union(_), _) | (_, Node::Union(_)) => true,
            (Node::Int(_), Node::Int(_) | Node::Long(_) | Node::Float | Node::Double) => true,
            (Node::Long(_), Node::Long(_) | Node::Float | Node::Double) => true,
            (Node::Float, Node::Float | Node::Double) => true,
            (Node::Text(_) | Node::Bytes(_), Node::Text(_) | Node::Bytes(_)) => true,
            (Node::Named(a), Node::Named(b)) => self.named(a, b),
            _ => kind(w) == kind(r),
        }
    }

    fn named(&self, w: &str, r: &str) -> bool {
        let same = |aliases: &[String]| {
            last(w) == last(r) || aliases.iter().any(|a| a == w || last(a) == last(w))
        };
        match (&self.w.named[w], &self.r.named[r]) {
            (Named::Record { .. }, Named::Record { aliases, .. }) => same(aliases),
            (Named::Words { .. }, Named::Words { aliases, .. }) => same(aliases),
            (
                Named::Fixed { size: a, .. },
                Named::Fixed {
                    size: b, aliases, ..
                },
            ) => a == b && same(aliases),
            _ => false,
        }
    }

    fn fits(&self, w: &Node, r: &Node, met: &mut Vec<(String, String)>) -> Result<(), String> {
        let not = || {
            Err(format!(
                "it is written as {}, and read as {}",
                shown(w),
                shown(r)
            ))
        };
        match (w, r) {
            (Node::Union(all), _) => all.iter().try_for_each(|n| self.fits(n, r, met)),
            (_, Node::Union(all)) => match all.iter().find(|n| self.may(w, n)) {
                Some(n) => self.fits(w, n, met),
                None => not(),
            },
            _ if !self.may(w, r) => not(),
            (Node::List(a), Node::List(b)) => self.fits(a, b, met).map_err(|m| within("[1]", m)),
            (Node::Map(a), Node::Map(b)) => self.fits(a, b, met).map_err(|m| within("[…]", m)),
            (Node::Named(a), Node::Named(b)) => {
                let both = (a.clone(), b.clone());
                if met.contains(&both) {
                    return Ok(());
                }
                met.push(both);
                match (&self.w.named[a], &self.r.named[b]) {
                    (Named::Record { fields: wrote, .. }, Named::Record { fields, .. }) => {
                        for f in fields {
                            let named = |w: &&Field| w.name == f.name;
                            let w = (wrote.iter().find(named))
                                .or_else(|| wrote.iter().find(|w| f.aliases.contains(&w.name)));
                            match (w, &f.usual) {
                                (Some(w), _) => self
                                    .fits(&w.ty, &f.ty, met)
                                    .map_err(|m| within(&f.name, m))?,
                                (None, Some(_)) => {}
                                (None, None) => {
                                    return Err(format!(
                                        "it is written without `{}`, which has no `default`",
                                        f.name
                                    ))
                                }
                            }
                        }
                        Ok(())
                    }
                    (
                        Named::Words { words, .. },
                        Named::Words {
                            words: own, usual, ..
                        },
                    ) => match words.iter().find(|w| !own.contains(w)) {
                        Some(w) if usual.is_none() => {
                            Err(format!("{w:?} is none of {}", own.join(", ")))
                        }
                        _ => Ok(()),
                    },
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    fn read(&self, w: &Node, r: &Node, b: &mut Bytes, deep: usize) -> Result<Value, String> {
        if deep > DEEP {
            return Err(format!("it is nested more than {DEEP} deep"));
        }
        if let Node::Union(all) = w {
            let i = b.long()?;
            let one = all.get(i).ok_or("a branch that the union does not have")?;
            return self.read(one, r, b, deep + 1);
        }
        if let Node::Union(all) = r {
            // The same kind before one that it can be made into.
            let same = |n: &&Node| match (w, n) {
                (Node::Named(a), Node::Named(b)) => self.named(a, b),
                _ => kind(w) == kind(n),
            };
            let one = all
                .iter()
                .find(same)
                .or_else(|| all.iter().find(|n| self.may(w, n)));
            return match one {
                Some(one) => self.read(w, one, b, deep + 1),
                None => {
                    let all: Vec<String> = all.iter().map(kind).collect();
                    Err(format!(
                        "it was written as {}, and is read as {}",
                        shown(w),
                        all.join(" or ")
                    ))
                }
            };
        }
        if !self.may(w, r) {
            return Err(format!(
                "it was written as {}, and is read as {}",
                shown(w),
                shown(r)
            ));
        }
        Ok(match (w, r) {
            (Node::Null, _) => Value::Null,
            (Node::Bool, _) => match b.take(1)?[0] {
                0 => json!(false),
                1 => json!(true),
                n => return Err(format!("{n} is neither true nor false")),
            },
            (Node::Int(a) | Node::Long(a), _) => {
                let n = b.number()?;
                if matches!(w, Node::Int(_)) && i32::try_from(n).is_err() {
                    return Err(format!("{n} is no `int`"));
                }
                let s = match r {
                    Node::Int(s) | Node::Long(s) => match (a, s) {
                        // Both are moments, of a finer clock or a coarser.
                        (Sort::Stamp(_), Sort::Stamp(_))
                        | (Sort::Local(_), Sort::Local(_))
                        | (Sort::Time(_), Sort::Time(_)) => *a,
                        _ => *s,
                    },
                    _ => Sort::Plain,
                };
                said(s, n)?
            }
            (Node::Float, _) => {
                let n = f32::from_le_bytes(b.take(4)?.try_into().unwrap_or_default());
                // `0.1` of four bytes is 0.1, not 0.10000000149011612.
                let n: f64 = n
                    .to_string()
                    .parse()
                    .map_err(|_| format!("{n} is no number"))?;
                float(n)?
            }
            (Node::Double, _) => float(f64::from_le_bytes(
                b.take(8)?.try_into().unwrap_or_default(),
            ))?,
            (Node::Bytes(a) | Node::Text(a), _) => {
                let n = b.long()?;
                let all = b.take(n)?;
                let s = match r {
                    Node::Bytes(s) => *s,
                    _ => Sort::Plain,
                };
                match (r, a, s) {
                    (_, Sort::Decimal(p), Sort::Decimal(_)) => decimal(all, *p)?,
                    (_, _, Sort::Decimal(p)) => decimal(all, p)?,
                    (Node::Bytes(_), _, _) => base64ed(all),
                    _ => match std::str::from_utf8(all) {
                        Ok(t) => json!(t),
                        Err(_) => return Err("a text that is no UTF-8".into()),
                    },
                }
            }
            (Node::List(a), Node::List(of)) => {
                let mut out = vec![];
                b.items(|b| {
                    let v = self.read(a, of, b, deep + 1);
                    out.push(v.map_err(|m| within(&format!("[{}]", out.len() + 1), m))?);
                    Ok(())
                })?;
                Value::Array(out)
            }
            (Node::Map(a), Node::Map(of)) => {
                let mut out = Map::new();
                b.items(|b| {
                    let n = b.long()?;
                    let k =
                        std::str::from_utf8(b.take(n)?).map_err(|_| "a key that is no UTF-8")?;
                    let v = self.read(a, of, b, deep + 1);
                    out.insert(
                        k.to_string(),
                        v.map_err(|m| within(&format!("[{k:?}]"), m))?,
                    );
                    Ok(())
                })?;
                Value::Object(out)
            }
            (Node::Named(a), Node::Named(name)) => match (&self.w.named[a], &self.r.named[name]) {
                (
                    Named::Words { words, .. },
                    Named::Words {
                        words: own, usual, ..
                    },
                ) => {
                    let word = words
                        .get(b.long()?)
                        .ok_or("a word that the enum does not have")?;
                    match (own.contains(word), usual) {
                        (true, _) => json!(word),
                        (false, Some(d)) => json!(d),
                        (false, None) => {
                            return Err(format!("{word:?} is none of {}", own.join(", ")))
                        }
                    }
                }
                (Named::Fixed { size, sort: a, .. }, Named::Fixed { sort, .. }) => {
                    let all = b.take(*size)?;
                    match (a, sort) {
                        (Sort::Decimal(p), Sort::Decimal(_)) | (_, Sort::Decimal(p)) => {
                            decimal(all, *p)?
                        }
                        (_, Sort::Uuid) => uuid(all),
                        _ => base64ed(all),
                    }
                }
                (Named::Record { fields: a, .. }, Named::Record { fields, .. }) => {
                    self.record(a, fields, b, deep)?
                }
                _ => return Err("it is of another kind".into()),
            },
            _ => return Err(format!("it was written as {}", shown(w))),
        })
    }

    fn record(
        &self,
        wrote: &[Field],
        own: &[Field],
        b: &mut Bytes,
        deep: usize,
    ) -> Result<Value, String> {
        let of = |w: &Field| {
            let named = own.iter().position(|f| f.name == w.name);
            named.or_else(|| own.iter().position(|f| f.aliases.contains(&w.name)))
        };
        let mut got: Vec<Option<Value>> = vec![None; own.len()];
        for w in wrote {
            let one = match of(w).filter(|i| got[*i].is_none()) {
                Some(i) => {
                    let v = self.read(&w.ty, &own[i].ty, b, deep + 1);
                    v.map(|v| got[i] = Some(v))
                }
                // What nobody here asks for is read, and left.
                None => {
                    let both = Both {
                        w: self.w,
                        r: self.w,
                    };
                    both.read(&w.ty, &w.ty, b, deep + 1).map(drop)
                }
            };
            one.map_err(|m| within(&w.name, m))?;
        }
        let mut out = Map::new();
        for (f, v) in own.iter().zip(got) {
            let v = match (v, &f.usual) {
                (Some(v), _) => v,
                (None, Some(d)) => self.r.usual(&f.ty, d, 0)?,
                (None, None) => {
                    return Err(format!(
                        "it was written without `{}`, which has no `default`",
                        f.name
                    ))
                }
            };
            // One that is none is not there, as in any other value.
            if !v.is_null() {
                out.insert(f.name.clone(), v);
            }
        }
        Ok(Value::Object(out))
    }
}

fn float(n: f64) -> Result<Value, String> {
    if !n.is_finite() {
        return Err(format!("{n} is no number a program can hold"));
    }
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        return Ok(json!(n as i64));
    }
    Ok(json!(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(v: Value) -> Schema {
        Schema::of(&v).unwrap_or_else(|e| panic!("{e}"))
    }

    fn round(s: Value, v: Value) -> Vec<u8> {
        let s =
            schema(json!({"type": "record", "name": "R", "fields": [{"name": "a", "type": s}]}));
        let v = json!({ "a": v });
        let b = s
            .encoded(&v)
            .map_err(told)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read(&s, &s, &b).unwrap(), v);
        b
    }

    /// The bytes of the specification's own examples.
    #[test]
    fn the_examples_of_the_specification() {
        let t = schema(json!({"type": "record", "name": "test", "fields": [
            {"name": "a", "type": "long"}, {"name": "b", "type": "string"}]}));
        assert_eq!(
            t.encoded(&json!({"a": 27, "b": "foo"})).unwrap(),
            [0x36, 0x06, 0x66, 0x6f, 0x6f]
        );
        assert_eq!(
            round(json!({"type": "array", "items": "long"}), json!([3, 27])),
            [0x04, 0x06, 0x36, 0x00]
        );
        assert_eq!(
            round(json!(["null", "string"]), json!("a")),
            [0x02, 0x02, 0x61]
        );
        for (n, b) in [
            (0, vec![0]),
            (-1, vec![1]),
            (1, vec![2]),
            (-64, vec![0x7f]),
            (64, vec![0x80, 1]),
        ] {
            assert_eq!(round(json!("long"), json!(n)), b);
        }
        // The sum of `"int"` in its own form.
        let of = |s: &str| schema(json!(s));
        assert_eq!(of("int").canonical(), "\"int\"");
        assert_eq!(of("int").sum(), 0x7275_d51a_3f39_5c8f);
    }

    #[test]
    fn what_stands_for_something_is_written_as_a_program_writes_it() {
        let l = |t: &str, l: &str| json!({"type": t, "logicalType": l});
        round(l("int", "date"), json!("2026-05-01"));
        round(l("int", "date"), json!("1931-12-31"));
        round(l("int", "time-millis"), json!("09:30:00.250"));
        round(l("long", "time-micros"), json!("23:59:59.000001"));
        round(l("long", "timestamp-millis"), json!("2026-05-01T09:30:00Z"));
        round(
            l("long", "timestamp-micros"),
            json!("1969-12-31T23:59:59.999999Z"),
        );
        round(
            l("long", "local-timestamp-millis"),
            json!("2026-05-01T09:30:00.010"),
        );
        round(
            l("string", "uuid"),
            json!("0f8fad5b-d9cb-469f-a165-70867728950e"),
        );
        let money = json!({"type": "bytes", "logicalType": "decimal", "precision": 9, "scale": 2});
        assert_eq!(round(money.clone(), json!(18.5)), [4, 7, 58]);
        round(money.clone(), json!(-0.01));
        round(money.clone(), json!(0));
        round(money.clone(), json!(1200));
        let fixed = json!({"type": "fixed", "name": "F", "size": 6, "logicalType": "decimal", "precision": 9, "scale": 3});
        round(fixed, json!(-12.125));
        round(
            json!({"type": "fixed", "name": "I", "size": 16, "logicalType": "uuid"}),
            json!("0f8fad5b-d9cb-469f-a165-70867728950e"),
        );
        let s = schema(money);
        assert!(s
            .encoded(&json!(0.005))
            .unwrap_err()
            .contains("more than 2 digits"));
        let day = schema(l("long", "timestamp-millis"));
        assert!(day
            .encoded(&json!("2026-05-01T09:30:00.0005Z"))
            .unwrap_err()
            .contains("finer"));
        assert!(day
            .encoded(&json!("tomorrow"))
            .unwrap_err()
            .contains("no moment"));
        // A moment is the same whatever its zone.
        assert_eq!(
            day.encoded(&json!("2026-05-01T11:30:00+02:00")).unwrap(),
            day.encoded(&json!("2026-05-01T09:30:00Z")).unwrap()
        );
    }

    #[test]
    fn it_is_read_by_what_it_was_written_by() {
        let old = schema(json!({"type": "record", "name": "a.Parcel", "fields": [
            {"name": "number", "type": "string"},
            {"name": "gone", "type": {"type": "map", "values": {"type": "array", "items": "double"}}},
            {"name": "weight", "type": "int"},
            {"name": "state", "type": {"type": "enum", "name": "State", "symbols": ["OUT", "LOST"]}},
            {"name": "at", "type": {"type": "long", "logicalType": "timestamp-millis"}},
        ]}));
        let new = schema(json!({"type": "record", "name": "b.Parcel", "fields": [
            {"name": "state", "type": {"type": "enum", "name": "State", "symbols": ["OUT", "OTHER"], "default": "OTHER"}},
            {"name": "kilos", "aliases": ["weight"], "type": ["null", "double"]},
            {"name": "number", "type": "string"},
            {"name": "at", "type": {"type": "long", "logicalType": "timestamp-micros"}},
            {"name": "note", "type": "string", "default": "none said"},
            {"name": "by", "type": ["null", "string"], "default": null},
        ]}));
        let v = json!({"number": "P1", "gone": {"x": [1.5]}, "weight": 3, "state": "LOST", "at": "2026-05-01T09:30:00.250Z"});
        let b = old.encoded(&v).unwrap();
        assert_eq!(
            read(&old, &new, &b).unwrap(),
            json!({"state": "OTHER", "kilos": 3, "number": "P1", "at": "2026-05-01T09:30:00.250Z", "note": "none said"})
        );
        assert!(read(
            &new,
            &old,
            &new.encoded(&json!({"state": "OUT", "number": "P", "at": "2026-05-01T09:30:00Z"}))
                .unwrap()
        )
        .unwrap_err()
        .contains("written without `gone`"));
        // By its own alone, other bytes are not read as if they were.
        assert!(read(&new, &new, &b).is_err());
        assert_eq!(may_read(&old, &new), Ok(()));
        assert!(may_read(&new, &old).unwrap_err().contains("without `gone`"));
        assert!(read(&old, &old, &b[..b.len() - 1])
            .unwrap_err()
            .contains("ends before"));
        assert!(read(&old, &old, &[b, vec![0]].concat())
            .unwrap_err()
            .contains("1 bytes are left"));
    }

    #[test]
    fn what_is_wrong_is_said_where_it_is() {
        let s = schema(json!({"type": "record", "name": "Order", "fields": [
            {"name": "lines", "type": {"type": "array", "items": {"type": "record", "name": "Line", "fields": [{"name": "qty", "type": "int"}]}}}]}));
        let why = |v: Value| told(s.encoded(&v).unwrap_err());
        assert_eq!(
            why(json!({"lines": [{"qty": 1}, {"qty": 9_000_000_000i64}]})),
            "`lines[2].qty`: 9000000000 is no `int`, which is of four bytes"
        );
        assert_eq!(
            why(json!({"lines": [{"qty": 1, "x": 2}]})),
            "`lines[1]`: `Line` has no field `x`"
        );
        for (bad, says) in [
            (
                json!({"type": "record", "name": "R", "fields": [{"name": "a", "type": "Lin"}]}),
                "a type `Lin` that it does not have",
            ),
            (
                json!({"type": "record", "name": "R", "fields": [{"name": "a", "type": "int", "default": "x"}]}),
                "its `default`",
            ),
            (json!({"type": "array"}), "an `array` says no `items`"),
            (json!(["null", "null"]), "twice"),
        ] {
            let m = Schema::of(&bad).unwrap_err();
            assert!(m.contains(says), "{m}");
        }
    }

    #[test]
    fn a_few_bytes_do_not_become_a_great_value() {
        let s = schema(json!({"type": "array", "items": "null"}));
        let many = [0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f, 0];
        assert!(read(&s, &s, &many).unwrap_err().contains("hold nothing"));
        let own = schema(
            json!({"type": "record", "name": "L", "fields": [{"name": "next", "type": ["null", "L"]}]}),
        );
        assert!(read(&own, &own, &[2; 5000]).unwrap_err().contains("deep"));
        let t = schema(json!("string"));
        assert!(read(&t, &t, &many).unwrap_err().contains("ends before"));
    }

    /// What is damaged on its way is refused or is another value: it never
    /// ends the program, or makes much of little.
    #[test]
    fn damaged_bytes_are_an_error_or_a_value() {
        let of = schema(json!({"type": "record", "name": "R", "fields": [
            {"name": "a", "type": {"type": "array", "items": "null"}},
            {"name": "b", "type": {"type": "map", "values": ["null", "R", "double"]}},
            {"name": "c", "type": {"type": "bytes", "logicalType": "decimal", "precision": 20, "scale": 3}},
            {"name": "d", "type": {"type": "long", "logicalType": "timestamp-micros"}},
            {"name": "e", "type": {"type": "fixed", "name": "F", "size": 12, "logicalType": "duration"}},
            {"name": "f", "type": {"type": "string", "logicalType": "uuid"}},
            {"name": "g", "type": {"type": "int", "logicalType": "date"}}
        ]}));
        let one = |b: Value| {
            json!({"a": [null, null], "b": b, "c": 12.5, "d": "2026-05-01T09:30:00Z",
                "e": "AQAAAAIAAAADAAAA", "f": "00000000-0000-4000-8000-000000000000", "g": "2026-05-01"})
        };
        let inner = one(json!({}));
        let good = of
            .encoded(&one(json!({"x": 1.5, "y": inner})))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(read(&of, &of, &good).is_ok());
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let start = std::time::Instant::now();
        for _ in 0..20_000 {
            let mut b = good.clone();
            for _ in 0..=next(3) {
                let at = next(b.len());
                match next(3) {
                    0 => b[at] = next(256) as u8,
                    1 => b.truncate(at + 1),
                    _ => b.splice(at..at, [0xff; 9]).for_each(drop),
                }
            }
            if let Ok(v) = read(&of, &of, &b) {
                assert!(v.to_string().len() < 1_000_000);
            }
        }
        assert!(start.elapsed().as_secs() < 60);
    }
}
